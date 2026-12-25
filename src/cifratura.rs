// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Cifratura dei dischi (Impostazioni → Generale → Cifratura del disco):
//! LUKS dentro i file QCOW2, con le funzioni di QEMU. Un disco è cifrato se lo
//! dice il suo file, non le impostazioni. I dischi di altri formati (VDI,
//! VHD, VMDK, RAW), che QEMU non sa cifrare, diventano QCOW2 cifrati.
//!
//! Le password non si salvano mai: passano a QEMU in file leggibili solo
//! dall'utente, in memoria (`$XDG_RUNTIME_DIR`), cancellati subito dopo l'uso.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::config::{self, Globale};
use crate::supporti;
use crate::vm::{TipoDispositivo, Vm};

/// Password di ogni disco cifrato (percorso del disco → password).
pub type Chiavi = HashMap<String, String>;

/// Il file è un QCOW2 cifrato con LUKS? (intestazione: `crypt_method` = 2)
pub fn cifrato(p: &Path) -> bool {
    let mut b = [0u8; 36];
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b[..4] == b"QFI\xfb" && b[32..36] == [0, 0, 0, 2]
}

/// Dischi fissi della macchina, senza ripetizioni.
pub fn dischi(vm: &Vm) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for d in vm.archiviazione.iter().flat_map(|c| &c.dispositivi).filter(|d| d.tipo == TipoDispositivo::DiscoFisso) {
        if let Some(s) = d.supporto.as_ref().filter(|s| !s.is_empty() && !v.contains(s)) {
            v.push(s.clone());
        }
    }
    v
}

/// Dischi cifrati della macchina.
pub fn cifrati(vm: &Vm) -> Vec<String> {
    dischi(vm).into_iter().filter(|d| cifrato(Path::new(d))).collect()
}

/// Nei test la derivazione della chiave dura 50 ms invece dei 2 secondi
/// predefiniti di QEMU, che servono contro chi prova password a tentativi.
const TEMPO_LUKS: &str = if cfg!(test) { ",encrypt.iter-time=50" } else { "" };

/// File temporanei con le password, cancellati all'uscita dal blocco.
struct Segreti(PathBuf);

impl Segreti {
    fn nuovi() -> Result<Segreti, String> {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = crate::esecuzione::cartella_run(&format!("chiavi-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        Ok(Segreti(d))
    }

    /// Argomenti `--object secret` per una password.
    fn oggetto(&self, id: &str, password: &str) -> Result<[String; 2], String> {
        let f = self.0.join(id);
        crate::esecuzione::scrivi_privato(&f, password.as_bytes()).map_err(|e| format!("{}: {e}", f.display()))?;
        Ok(["--object".into(), format!("secret,id={id},file={}", esc(&f.to_string_lossy()))])
    }
}

impl Drop for Segreti {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn esc(s: &str) -> String {
    s.replace(',', ",,")
}

fn aperto_con(disco: &str, id: &str) -> String {
    format!("driver=qcow2,encrypt.key-secret={id},file.filename={}", esc(disco))
}

/// La password apre il disco? `qemu-img map` apre davvero il disco (`info` non
/// controlla la password, `bench` nelle versioni vecchie non accetta segreti). LUKS è lento di proposito: circa due secondi.
pub fn password_giusta(disco: &str, password: &str) -> Result<bool, String> {
    let s = Segreti::nuovi()?;
    let o = Command::new(supporti::qemu_img())
        .args(["map", "-U", "--max-length=512", "--output=json"])
        .args(s.oggetto("k", password)?)
        .args(["--image-opts", &aperto_con(disco, "k")])
        .output()
        .map_err(|e| format!("{}: {e}", supporti::qemu_img()))?;
    if o.status.success() {
        return Ok(true);
    }
    let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
    if e.contains("Invalid password") {
        Ok(false)
    } else {
        Err(e)
    }
}

/// Prova una password su più dischi insieme: quelli che apre.
pub fn aperti_da(dischi: &[String], password: &str) -> Result<Vec<String>, String> {
    let esiti: Vec<_> = std::thread::scope(|s| {
        let h: Vec<_> = dischi.iter().map(|d| s.spawn(move || password_giusta(d, password))).collect();
        h.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("errore interno".into()))).collect()
    });
    let mut v = Vec::new();
    for (d, r) in dischi.iter().zip(esiti) {
        if r.map_err(|e| format!("{d}: {e}"))? {
            v.push(d.clone());
        }
    }
    Ok(v)
}

/// Bit della chiave AES del disco (256 o 128), letti dall'intestazione LUKS.
fn bit_cifrario(info: &serde_json::Value) -> Option<u32> {
    info.pointer("/format-specific/data/encrypt/cipher-alg")?.as_str()?.strip_prefix("aes-")?.parse().ok()
}

fn info(disco: &str) -> Result<serde_json::Value, String> {
    let o = Command::new(supporti::qemu_img()).args(["info", "--output=json", "-U", disco]).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
    }
    serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())
}

/// Che cosa si chiede nelle Impostazioni.
#[derive(Clone, Debug, Default)]
pub struct Richiesta {
    pub attiva: bool,
    /// Bit della chiave AES; None = «Lascia inalterato».
    pub bit: Option<u32>,
    /// Nuova password; None = resta quella che c'è.
    pub password: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Lavoro {
    /// Copia cifrata (anche per cambiare cifrario).
    Cifra(u32),
    CambiaPassword,
    Decifra,
}

#[derive(Clone, Debug)]
struct Passo {
    disco: String,
    lavoro: Lavoro,
    formato: String,
    fisso: bool,
    byte: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Piano {
    passi: Vec<Passo>,
    password: Option<String>,
    /// Dischi di cui serve la password attuale.
    pub da_aprire: Vec<String>,
}

impl Piano {
    pub fn vuoto(&self) -> bool {
        self.passi.is_empty()
    }
}

/// Decide che cosa fare di ogni disco, senza toccare niente.
pub fn prepara(vm: &Vm, r: &Richiesta, glob: &Globale) -> Result<Piano, String> {
    let tutti = dischi(vm);
    let gia: Vec<String> = tutti.iter().filter(|d| cifrato(Path::new(d))).cloned().collect();
    let mut p = Piano { password: r.password.clone(), ..Default::default() };
    let mut bit_attuali = None;
    for d in &tutti {
        let c = gia.contains(d);
        if !c && !r.attiva {
            continue;
        }
        let i = info(d).map_err(|e| format!("{d}: {e}"))?;
        let bit = bit_cifrario(&i);
        bit_attuali = bit_attuali.or(bit);
        let lavoro = match (r.attiva, c) {
            (false, _) => Lavoro::Decifra,
            // 0 = come gli altri dischi della macchina, deciso sotto
            (true, false) => Lavoro::Cifra(r.bit.unwrap_or(0)),
            (true, true) if r.bit.is_some() && r.bit != bit => Lavoro::Cifra(r.bit.unwrap_or(256)),
            (true, true) if r.password.is_some() => Lavoro::CambiaPassword,
            _ => continue,
        };
        if lavoro != Lavoro::CambiaPassword {
            if i.get("snapshots").and_then(|s| s.as_array()).is_some_and(|s| !s.is_empty()) {
                return Err(format!("Il disco «{d}» contiene istantanee interne, che andrebbero perse: eliminale prima di cambiare la cifratura."));
            }
            if i.get("backing-filename").is_some() {
                return Err(format!("Il disco «{d}» fa parte di un clone collegato e dipende da un altro disco: crea prima un clone completo della macchina e cifra quello."));
            }
        }
        let n = |k: &str| i.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
        let fisso = n("actual-size") + (1 << 20) >= n("virtual-size");
        p.passi.push(Passo {
            disco: d.clone(),
            lavoro,
            formato: i.get("format").and_then(|f| f.as_str()).unwrap_or("raw").into(),
            fisso,
            byte: n("actual-size").max(1),
        });
    }
    for x in &mut p.passi {
        if x.lavoro == Lavoro::Cifra(0) {
            x.lavoro = Lavoro::Cifra(bit_attuali.unwrap_or(256));
        }
    }
    if p.vuoto() {
        return Ok(p);
    }
    if r.attiva && r.password.is_none() && gia.is_empty() {
        return Err("Scrivi la password di cifratura.".into());
    }
    // un disco nuovo senza password nuova prende quella degli altri
    p.da_aprire = if r.attiva && r.password.is_none() {
        gia
    } else {
        p.passi.iter().map(|x| x.disco.clone()).filter(|d| gia.contains(d)).collect()
    };
    // dischi in uso da altre macchine: cambierebbero anche per loro
    for m in glob.macchine.iter().filter(|m| m.uuid != vm.uuid) {
        let Ok(altra) = config::carica_vm(&m.percorso) else { continue };
        for d in dischi(&altra) {
            let catena = supporti::catena(Path::new(&d));
            if let Some(x) = p.passi.iter().find(|x| x.disco == d || catena.iter().any(|b| b == Path::new(&x.disco))) {
                return Err(format!("Il disco «{}» è usato anche dalla macchina «{}»: staccalo da lì prima di cambiare la cifratura.", x.disco, altra.nome));
            }
        }
    }
    let serve: u64 = p.passi.iter().filter(|x| x.lavoro != Lavoro::CambiaPassword).map(|x| x.byte).sum();
    if let Some(x) = p.passi.iter().find(|x| x.lavoro != Lavoro::CambiaPassword) {
        if let Some(libero) = spazio_libero(Path::new(&x.disco)) {
            if libero < serve + serve / 50 + (64 << 20) {
                return Err(format!(
                    "Spazio insufficiente: durante l'operazione serve una copia dei dischi ({} MB) e ne restano {} MB liberi.",
                    serve >> 20,
                    libero >> 20
                ));
            }
        }
    }
    Ok(p)
}

#[cfg(unix)]
fn spazio_libero(p: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

#[cfg(not(unix))]
fn spazio_libero(_p: &Path) -> Option<u64> {
    None
}

/// Dischi che hanno cambiato file (vecchio → nuovo): erano in un altro formato.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Esito {
    pub cambiati: Vec<(String, String)>,
}

/// Prima prepara tutte le copie, poi le mette al posto dei dischi: se qualcosa
/// va storto o si annulla prima, i dischi sono quelli di sempre.
pub fn esegui(p: &Piano, chiavi: &Chiavi, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<Esito, String> {
    let password = p.password.clone().or_else(|| p.da_aprire.first().and_then(|d| chiavi.get(d)).cloned());
    let attuale = |d: &str| chiavi.get(d).cloned().ok_or_else(|| format!("Manca la password del disco «{d}»."));
    let totale: f64 = p.passi.iter().map(|x| x.byte as f64).sum::<f64>().max(1.0);
    let mut fatto = 0.0;
    let mut copie: Vec<(PathBuf, &Passo)> = Vec::new();
    let mut prepara_copie = || -> Result<(), String> {
        for x in p.passi.iter().filter(|x| x.lavoro != Lavoro::CambiaPassword) {
            let tmp = PathBuf::from(format!("{}.cifratura-tmp", x.disco));
            let _ = std::fs::remove_file(&tmp);
            copie.push((tmp.clone(), x));
            let s = Segreti::nuovi()?;
            let mut c = Command::new(supporti::qemu_img());
            c.args(["convert", "-p"]);
            if cifrato(Path::new(&x.disco)) {
                c.args(s.oggetto("da", &attuale(&x.disco)?)?);
            }
            let mut opzioni: Vec<String> = Vec::new();
            if let Lavoro::Cifra(bit) = x.lavoro {
                c.args(s.oggetto("a", password.as_deref().ok_or("Scrivi la password di cifratura.")?)?);
                opzioni.push(format!("encrypt.format=luks,encrypt.key-secret=a,encrypt.cipher-alg=aes-{bit}{TEMPO_LUKS}"));
            }
            if x.fisso {
                opzioni.push("preallocation=falloc".into());
            }
            c.args(["-O", "qcow2"]);
            if !opzioni.is_empty() {
                c.args(["-o", &opzioni.join(",")]);
            }
            if cifrato(Path::new(&x.disco)) {
                c.args(["--image-opts", &aperto_con(&x.disco, "da")]);
            } else {
                c.args(["-f", &x.formato, &x.disco]);
            }
            c.arg(&tmp);
            crate::clonazione::con_avanzamento(c, &|f| avanzamento((fatto + f * x.byte as f64) / totale), Some(annulla)).map_err(|e| format!("{}: {e}", x.disco))?;
            // tutto sul disco prima di sostituire l'originale
            std::fs::File::open(&tmp).and_then(|f| f.sync_all()).map_err(|e| format!("{}: {e}", tmp.display()))?;
            if let Ok(m) = std::fs::metadata(&x.disco) {
                let _ = std::fs::set_permissions(&tmp, m.permissions());
            }
            fatto += x.byte as f64;
        }
        Ok(())
    };
    if let Err(e) = prepara_copie() {
        for (tmp, _) in &copie {
            let _ = std::fs::remove_file(tmp);
        }
        return Err(e);
    }
    for x in p.passi.iter().filter(|x| x.lavoro == Lavoro::CambiaPassword) {
        let r = attuale(&x.disco).and_then(|v| cambia_password(&x.disco, &v, password.as_deref().unwrap_or_default()));
        if let Err(e) = r {
            for (tmp, _) in &copie {
                let _ = std::fs::remove_file(tmp);
            }
            return Err(format!("{}: {e}", x.disco));
        }
        fatto += x.byte as f64;
        avanzamento(fatto / totale);
    }
    let mut esito = Esito::default();
    for (tmp, x) in &copie {
        let vecchio = Path::new(&x.disco);
        let nuovo = if x.formato == "qcow2" { vecchio.to_path_buf() } else { nome_libero(vecchio) };
        std::fs::rename(tmp, &nuovo).map_err(|e| format!("{}: {e}", nuovo.display()))?;
        if nuovo != vecchio {
            esito.cambiati.push((x.disco.clone(), nuovo.to_string_lossy().into_owned()));
        }
    }
    Ok(esito)
}

/// "disco.vdi" → "disco.qcow2" (o "disco-1.qcow2" se c'è già).
fn nome_libero(p: &Path) -> PathBuf {
    let base = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    std::iter::once(p.with_file_name(format!("{base}.qcow2")))
        .chain((1..).map(|k| p.with_file_name(format!("{base}-{k}.qcow2"))))
        .find(|n| !n.exists())
        .unwrap_or_else(|| p.with_extension("qcow2"))
}

/// Aggiunge la password nuova e toglie la vecchia: in nessun momento il disco
/// resta senza una password valida. I dati non si riscrivono.
fn cambia_password(disco: &str, vecchia: &str, nuova: &str) -> Result<(), String> {
    if vecchia == nuova {
        return Ok(());
    }
    let s = Segreti::nuovi()?;
    let (v, n) = (s.oggetto("v", vecchia)?, s.oggetto("n", nuova)?);
    for (apre, opzioni) in [("v", &format!("encrypt.state=active,encrypt.new-secret=n{TEMPO_LUKS}")), ("n", &"encrypt.state=inactive,encrypt.old-secret=v".to_string())] {
        let o = Command::new(supporti::qemu_img())
            .arg("amend")
            .args(&v)
            .args(&n)
            .args(["--image-opts", "-o", opzioni, &aperto_con(disco, apre)])
            .output()
            .map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
        }
    }
    Ok(())
}

/// Aggiorna macchina e registro salvati con i dischi che hanno cambiato file,
/// poi cancella i vecchi file in chiaro della cartella della macchina.
/// Restituisce quelli lasciati dove sono perché stanno altrove: potrebbero
/// servire a un altro programma, per esempio VirtualBox.
pub fn applica(percorso_vm: &Path, esito: &Esito) -> Result<Vec<String>, String> {
    if esito.cambiati.is_empty() {
        return Ok(Vec::new());
    }
    let mut vm = config::carica_vm(percorso_vm).map_err(|e| e.to_string())?;
    aggiorna_vm(&mut vm, esito);
    config::salva_vm(&vm, percorso_vm).map_err(|e| e.to_string())?;
    let mut g = Globale::carica();
    aggiorna_registro(&mut g, esito);
    g.salva().map_err(|e| e.to_string())?;
    let mia = percorso_vm.parent().and_then(|d| d.canonicalize().ok());
    let mut lasciati = Vec::new();
    for (vecchio, _) in &esito.cambiati {
        let dentro = Path::new(vecchio).canonicalize().ok().zip(mia.as_ref()).is_some_and(|(v, m)| v.starts_with(m));
        if !dentro || std::fs::remove_file(vecchio).is_err() {
            lasciati.push(vecchio.clone());
        }
    }
    Ok(lasciati)
}

pub fn aggiorna_vm(vm: &mut Vm, esito: &Esito) {
    for d in vm.archiviazione.iter_mut().flat_map(|c| &mut c.dispositivi) {
        if let Some((_, n)) = esito.cambiati.iter().find(|(v, _)| d.supporto.as_ref() == Some(v)) {
            d.supporto = Some(n.clone());
        }
    }
}

pub fn aggiorna_registro(g: &mut Globale, esito: &Esito) {
    for s in &mut g.supporti {
        if let Some((_, n)) = esito.cambiati.iter().find(|(v, _)| s.percorso == Path::new(v)) {
            s.percorso = n.into();
            s.formato = "QCOW2".into();
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::vm::{Controller, TipoBus};

    fn qemu_io(args: &[&str]) -> bool {
        Command::new(crate::motore::programma("qemu-img").replace("qemu-img", "qemu-io")).args(args).output().is_ok_and(|o| o.status.success())
    }

    fn macchina(dischi: &[&Path]) -> Vm {
        let mut c: Controller = serde_json::from_value(serde_json::json!({"nome": "SATA", "bus": TipoBus::Sata, "modello": "AHCI", "porte": 4})).unwrap();
        for (i, d) in dischi.iter().enumerate() {
            c.dispositivi.push(serde_json::from_value(serde_json::json!({"porta": i, "dispositivo": 0, "tipo": TipoDispositivo::DiscoFisso, "supporto": d})).unwrap());
        }
        Vm { uuid: "u".into(), nome: "Prova".into(), archiviazione: vec![c], ..Default::default() }
    }

    /// Tutto il giro con qemu-img vero: cifra (QCOW2 e VDI), cambia password,
    /// cambia cifrario, decifra; il contenuto deve restare identico.
    #[test]
    #[ignore]
    fn giro_completo_cifratura() {
        let dir = std::env::temp_dir().join(format!("bisarca, cifra-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (raw, q, v) = (dir.join("a.img"), dir.join("a.qcow2"), dir.join("b.vdi"));
        supporti::crea_disco(&raw, "raw", 64 << 20, false, false).unwrap();
        assert!(qemu_io(&["-f", "raw", "-c", "write -P 0x41 1M 20M", &raw.to_string_lossy()]));
        for (f, x) in [("qcow2", &q), ("vdi", &v)] {
            assert!(Command::new(supporti::qemu_img()).args(["convert", "-O", f]).arg(&raw).arg(x).status().unwrap().success());
        }
        let mut vm = macchina(&[&q, &v]);
        let g = Globale::default();
        let no = AtomicBool::new(false);
        let fai = |vm: &mut Vm, r: Richiesta, chiavi: &Chiavi| -> Result<Esito, String> {
            let p = prepara(vm, &r, &g)?;
            let e = esegui(&p, chiavi, &|_| (), &no)?;
            aggiorna_vm(vm, &e);
            Ok(e)
        };
        let tutte = |d: &[String], pw: &str| -> Chiavi { d.iter().map(|d| (d.clone(), pw.to_string())).collect() };
        assert!(prepara(&vm, &Richiesta { attiva: true, ..Default::default() }, &g).unwrap_err().contains("password"));

        // annullata: niente cambia e niente resta
        let p = prepara(&vm, &Richiesta { attiva: true, bit: None, password: Some("x".into()) }, &g).unwrap();
        assert!(esegui(&p, &Chiavi::new(), &|_| (), &AtomicBool::new(true)).is_err());
        assert!(cifrati(&vm).is_empty() && std::fs::read_dir(&dir).unwrap().count() == 3);

        let e = fai(&mut vm, Richiesta { attiva: true, bit: Some(256), password: Some("perché, no=1".into()) }, &Chiavi::new()).unwrap();
        assert_eq!(e.cambiati.len(), 1);
        let d = dischi(&vm);
        assert!(d[1].ends_with("b.qcow2") && cifrati(&vm) == d);
        assert_eq!(aperti_da(&d, "sbagliata").unwrap(), Vec::<String>::new());
        assert_eq!(aperti_da(&d, "perché, no=1").unwrap(), d);

        fai(&mut vm, Richiesta { attiva: true, bit: None, password: Some("due".into()) }, &tutte(&d, "perché, no=1")).unwrap();
        assert_eq!(aperti_da(&d, "perché, no=1").unwrap(), Vec::<String>::new());
        assert_eq!(aperti_da(&d, "due").unwrap(), d);

        fai(&mut vm, Richiesta { attiva: true, bit: Some(128), password: None }, &tutte(&d, "due")).unwrap();
        assert_eq!(bit_cifrario(&info(&d[0]).unwrap()), Some(128));
        assert!(prepara(&vm, &Richiesta { attiva: true, bit: Some(128), password: None }, &g).unwrap().vuoto());

        fai(&mut vm, Richiesta::default(), &tutte(&d, "due")).unwrap();
        assert!(cifrati(&vm).is_empty());
        for x in &d {
            let o = Command::new(supporti::qemu_img()).args(["compare", "-f", "raw", "-F", "qcow2"]).arg(&raw).arg(x).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Macchina vera con il disco cifrato: senza password non parte; con la
    /// password parte, salva lo stato e riprende. Il clone tiene la password.
    #[test]
    #[ignore]
    fn avvio_stato_e_clone_cifrati() {
        use crate::{clonazione, esecuzione, qemu::Schermata};
        use std::time::{Duration, Instant};
        let dir = std::env::temp_dir().join(format!("bisarca-avvio-cifrato-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let disco = dir.join("d.qcow2");
        supporti::crea_disco(&disco, "qcow2", 64 << 20, false, false).unwrap();
        let mut vm = macchina(&[&disco]);
        vm.uuid = gtk::glib::uuid_string_random().to_string();
        vm.sistema.memoria_mb = 64;
        vm.audio.abilitato = false;
        vm.rete.iter_mut().for_each(|r| r.abilitata = false);
        let bvm = dir.join("Prova.bvm");
        config::salva_vm(&vm, &bvm).unwrap();
        let p = prepara(&vm, &Richiesta { attiva: true, bit: None, password: Some("pw".into()) }, &Globale::default()).unwrap();
        esegui(&p, &Chiavi::new(), &|_| (), &AtomicBool::new(false)).unwrap();
        let chiavi: Chiavi = dischi(&vm).into_iter().map(|d| (d, "pw".to_string())).collect();

        assert!(esecuzione::avvia(&vm, &bvm, Schermata::Nessuna, &Chiavi::new()).err().unwrap().contains("password"));
        let accesa = |s: &esecuzione::Sessione| {
            let t = Instant::now();
            while esecuzione::stato(&s.qmp).is_none() {
                assert!(t.elapsed() < Duration::from_secs(20), "{}", esecuzione::coda_registro(&bvm, 20));
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        let (mut s, _) = esecuzione::avvia(&vm, &bvm, Schermata::Nessuna, &chiavi).unwrap();
        accesa(&s);
        let stato = esecuzione::file_stato(&bvm);
        esecuzione::salva_stato(&s.qmp, &stato).unwrap();
        s.termina();
        s.chiudi();
        let (mut s, _) = esecuzione::avvia(&vm, &bvm, Schermata::Nessuna, &chiavi).unwrap();
        accesa(&s);
        esecuzione::completa_ripristino(&s.qmp, &stato).unwrap();
        assert_eq!(esecuzione::stato(&s.qmp).as_deref(), Some("running"));
        s.termina();
        s.chiudi();

        let op = |tipo| clonazione::Opzioni { nome: "Copia".into(), cartella: dir.clone(), tipo, tutto: false, mac: clonazione::CriterioMac::Nuovi, mantieni_nomi_dischi: false, mantieni_uuid_hardware: false };
        let f = |p: &Path| supporti::formato_qemu(p);
        assert!(clonazione::prepara(&vm, &bvm, &op(clonazione::TipoClone::Collegato), f).unwrap_err().contains("cifrati"));
        let piano = clonazione::prepara(&vm, &bvm, &op(clonazione::TipoClone::Completo), f).unwrap();
        clonazione::esegui(&piano, &|_| ()).unwrap();
        let copia = cifrati(&piano.vm);
        assert_eq!(copia.len(), 1);
        assert_eq!(aperti_da(&copia, "pw").unwrap(), copia);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
