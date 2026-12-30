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
use crate::vm::{StatoVm, TipoDispositivo, Vm};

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

/// Dischi della macchina e le loro basi (cloni collegati), senza ripetizioni.
fn strati<'a>(vm: impl IntoIterator<Item = &'a Vm>) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for s in vm.into_iter().flat_map(dischi).flat_map(|d| supporti::strati(&d)) {
        if !v.contains(&s) {
            v.push(s);
        }
    }
    v
}

/// File cifrati della macchina, basi dei cloni collegati comprese.
pub fn cifrati(vm: &Vm) -> Vec<String> {
    strati([vm]).into_iter().filter(|d| cifrato(Path::new(d))).collect()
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

/// Il solo file `disco`, senza aprire la sua base.
fn da_solo(disco: &str, id: &str) -> String {
    format!("json:{}", serde_json::json!({ "driver": "qcow2", "encrypt.key-secret": id, "backing": null, "file": { "driver": "file", "filename": disco } }))
}

/// Il disco con tutte le sue basi, per qemu-img con `--image-opts`. `chiave`
/// dà l'id del segreto di ogni strato cifrato.
fn con_basi(disco: &str, formato: &str, chiave: &mut dyn FnMut(&str) -> Result<String, String>) -> Result<String, String> {
    let mut o = format!("driver={formato},file.filename={}", esc(disco));
    for (i, s) in supporti::strati(disco).iter().enumerate().filter(|(_, s)| cifrato(Path::new(s))) {
        o.push_str(&format!(",{}encrypt.key-secret={}", "backing.".repeat(i), chiave(s)?));
    }
    Ok(o)
}

fn chiave_di<'a>(chiavi: &'a Chiavi, d: &str) -> Result<&'a str, String> {
    chiavi.get(d).map(String::as_str).ok_or_else(|| format!("Manca la password del disco «{d}»."))
}

/// Comando qemu-img con i segreti che servono ad aprire `disco`.
fn con_segreti<'a>(c: &'a mut Command, s: &'a Segreti, chiavi: &'a Chiavi) -> impl FnMut(&str) -> Result<String, String> + 'a {
    let mut n = 0;
    move |d| {
        n += 1;
        let id = format!("s{n}");
        c.args(s.oggetto(&id, chiave_di(chiavi, d)?)?);
        Ok(id)
    }
}

fn opzioni_luks(id: &str, bit: u32) -> String {
    format!("encrypt.format=luks,encrypt.key-secret={id},encrypt.cipher-alg=aes-{bit}{TEMPO_LUKS}")
}

fn riesce(mut c: Command) -> Result<(), String> {
    let o = c.output().map_err(|e| format!("{}: {e}", supporti::qemu_img()))?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

/// Primo strato cifrato di un disco e bit del suo cifrario: un nuovo disco che
/// ne dipende si cifra allo stesso modo, o i dati nuovi sarebbero in chiaro.
pub fn modello(disco: &str) -> Option<(String, u32)> {
    let s = supporti::strati(disco).into_iter().find(|s| cifrato(Path::new(s)))?;
    let bit = info(&s).ok().as_ref().and_then(bit_cifrario).unwrap_or(256);
    Some((s, bit))
}

/// Nuovo disco differenziale cifrato sopra `base`.
pub fn crea_differenziale(base: &str, formato: &str, a: &Path, password: &str, bit: u32) -> Result<(), String> {
    let virtuale = info(base)?.get("virtual-size").and_then(|v| v.as_u64()).ok_or("dimensione del disco sconosciuta")?;
    let s = Segreti::nuovi()?;
    let mut c = Command::new(supporti::qemu_img());
    // -u: la base non si apre, quindi non serve la sua password
    c.args(["create", "-q"]).args(s.oggetto("a", password)?).args(["-f", "qcow2", "-u", "-b", base, "-F", formato, "-o", &opzioni_luks("a", bit)]).arg(a).arg(virtuale.to_string());
    riesce(c)
}

/// Copia di un disco e delle sue basi in un solo file cifrato.
pub fn unisci(da: &str, a: &Path, chiavi: &Chiavi, password: &str, bit: u32, avanzamento: &dyn Fn(f64)) -> Result<(), String> {
    let s = Segreti::nuovi()?;
    let mut c = Command::new(supporti::qemu_img());
    c.args(["convert", "-p"]).args(s.oggetto("a", password)?);
    let origine = con_basi(da, "qcow2", &mut con_segreti(&mut c, &s, chiavi))?;
    c.args(["-O", "qcow2", "-o", &opzioni_luks("a", bit), "--image-opts", &origine]).arg(a);
    crate::clonazione::con_avanzamento(c, avanzamento, None).inspect_err(|_| {
        let _ = std::fs::remove_file(a);
    })
}

/// Copia un disco con le sue basi, cifrati o no, in chiaro dentro un'immagine
/// vuota che esiste già (`a` è nel formato di `--target-image-opts`).
pub fn converti_in(da: &str, formato: &str, chiavi: &Chiavi, a: &str, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
    let s = Segreti::nuovi()?;
    let mut c = Command::new(supporti::qemu_img());
    c.args(["convert", "-p", "-n", "--target-is-zero"]);
    let origine = con_basi(da, formato, &mut con_segreti(&mut c, &s, chiavi))?;
    c.args(["--target-image-opts", "--image-opts", &origine, a]);
    crate::clonazione::con_avanzamento(c, avanzamento, Some(annulla))
}

/// Ingrandisce un disco cifrato, o un differenziale con una base cifrata.
pub fn ridimensiona(disco: &str, byte: u64, chiavi: &Chiavi) -> Result<(), String> {
    let s = Segreti::nuovi()?;
    let mut c = Command::new(supporti::qemu_img());
    c.args(["resize", "-q"]);
    let o = con_basi(disco, "qcow2", &mut con_segreti(&mut c, &s, chiavi))?;
    c.args(["--image-opts", &o, &byte.to_string()]);
    riesce(c)
}

/// Fonde un differenziale nel disco che gli sta subito sotto (`qemu-img commit`),
/// cifrati o no. Il differenziale resta com'è: finché c'è, la catena vale ancora.
pub fn fondi(figlio: &str, disco: &str, chiavi: &Chiavi, avanzamento: &dyn Fn(f64)) -> Result<(), String> {
    let mut c = Command::new(supporti::qemu_img());
    c.args(["commit", "-p", "-d"]);
    if !supporti::strati(figlio).iter().any(|s| cifrato(Path::new(s))) {
        c.args(["-f", "qcow2", "-b", disco, figlio]);
        return crate::clonazione::con_avanzamento(c, avanzamento, None);
    }
    // con le password non si può nominare la base: è comunque quella subito sotto
    let s = Segreti::nuovi()?;
    let o = con_basi(figlio, "qcow2", &mut con_segreti(&mut c, &s, chiavi))?;
    c.args(["--image-opts", &o]);
    crate::clonazione::con_avanzamento(c, avanzamento, None)
}

/// La password apre il disco? `qemu-img map` apre davvero il disco (`info` non
/// controlla la password, `bench` nelle versioni vecchie non accetta segreti). LUKS è lento di proposito: circa due secondi.
pub fn password_giusta(disco: &str, password: &str) -> Result<bool, String> {
    let s = Segreti::nuovi()?;
    let o = Command::new(supporti::qemu_img())
        .args(["map", "-U", "--max-length=512", "--output=json"])
        .args(s.oggetto("k", password)?)
        .arg(da_solo(disco, "k"))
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
    virtuale: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Piano {
    passi: Vec<Passo>,
    password: Option<String>,
    /// Dischi di cui serve la password attuale.
    pub da_aprire: Vec<String>,
    /// Altre macchine che condividono i dischi: cambia anche per loro.
    pub altre: Vec<String>,
}

impl Piano {
    pub fn vuoto(&self) -> bool {
        self.passi.is_empty()
    }
}

/// Aggiunge a `famiglia` i dischi delle altre macchine che ne condividono la
/// base, e restituisce quelle macchine. Come in VirtualBox, un disco e i suoi
/// differenziali hanno la stessa cifratura.
fn estendi(famiglia: &mut Vec<String>, vm: &Vm, glob: &Globale) -> Vec<Vm> {
    let mut resto: Vec<(Vm, Vec<Vec<String>>)> = glob
        .macchine
        .iter()
        .filter(|m| m.uuid != vm.uuid)
        .filter_map(|m| config::carica_vm(&m.percorso).ok())
        .map(|v| {
            let s = v.tutte().into_iter().flat_map(dischi).map(|d| supporti::strati(&d)).collect();
            (v, s)
        })
        .collect();
    let mut altre: Vec<Vm> = Vec::new();
    loop {
        let prima = famiglia.len() + altre.len();
        resto.retain(|(v, catene)| {
            let mut tocca = false;
            for c in catene.iter().filter(|c| c.iter().any(|s| famiglia.contains(s))).cloned().collect::<Vec<_>>() {
                tocca = true;
                for s in c {
                    if !famiglia.contains(&s) {
                        famiglia.push(s);
                    }
                }
            }
            if tocca && !altre.iter().any(|a| a.uuid == v.uuid) {
                altre.push(v.clone());
            }
            true
        });
        if famiglia.len() + altre.len() == prima {
            return altre;
        }
    }
}

/// Decide che cosa fare di ogni disco, senza toccare niente.
pub fn prepara(vm: &Vm, r: &Richiesta, glob: &Globale) -> Result<Piano, String> {
    // anche quelli delle istantanee: una sola password per tutta la macchina
    let mut tutti = strati(vm.tutte());
    let mie = passi(&tutti, r)?;
    let mut p = Piano { password: r.password.clone(), ..Default::default() };
    if mie.is_empty() {
        return Ok(p);
    }
    let altre = estendi(&mut tutti, vm, glob);
    if let Some(a) = altre.iter().find(|a| !matches!(a.stato, StatoVm::Spenta | StatoVm::Interrotta)) {
        return Err(format!("I dischi sono condivisi con la macchina «{}», che è accesa o ha uno stato salvato: spegnila prima di cambiare la cifratura.", a.nome));
    }
    p.altre = altre.into_iter().map(|a| a.nome).collect();
    p.passi = passi(&tutti, r)?;
    // prima le basi, poi i dischi che ne dipendono
    p.passi.sort_by_key(|x| supporti::strati(&x.disco).len());
    let gia: Vec<String> = tutti.iter().filter(|d| cifrato(Path::new(d))).cloned().collect();
    if r.attiva && r.password.is_none() && gia.is_empty() {
        return Err("Scrivi la password di cifratura.".into());
    }
    // un disco nuovo senza password nuova prende quella degli altri
    p.da_aprire = if r.attiva && r.password.is_none() {
        gia
    } else {
        let servono: Vec<String> = p.passi.iter().flat_map(|x| supporti::strati(&x.disco)).collect();
        gia.into_iter().filter(|d| servono.contains(d)).collect()
    };
    let serve: u64 = p.passi.iter().filter(|x| x.lavoro != Lavoro::CambiaPassword).map(|x| x.byte).sum();
    for x in p.passi.iter().filter(|x| x.lavoro != Lavoro::CambiaPassword) {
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

fn passi(tutti: &[String], r: &Richiesta) -> Result<Vec<Passo>, String> {
    let mut passi: Vec<Passo> = Vec::new();
    let mut bit_attuali = None;
    for d in tutti {
        let c = cifrato(Path::new(d));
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
        if lavoro != Lavoro::CambiaPassword && i.get("snapshots").and_then(|s| s.as_array()).is_some_and(|s| !s.is_empty()) {
            return Err(format!("Il disco «{d}» contiene istantanee interne, che andrebbero perse: eliminale prima di cambiare la cifratura."));
        }
        let formato: String = i.get("format").and_then(|f| f.as_str()).unwrap_or("raw").into();
        let con_base = i.get("backing-filename").is_some();
        if con_base && supporti::base(Path::new(d)).is_none() {
            return Err(format!("Il disco «{d}» dipende da un altro disco in un modo che Bisarca non sa cifrare: crea prima un clone completo della macchina."));
        }
        let n = |k: &str| i.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
        passi.push(Passo {
            disco: d.clone(),
            lavoro,
            formato,
            fisso: !con_base && n("actual-size") + (1 << 20) >= n("virtual-size"),
            byte: n("actual-size").max(1),
            virtuale: n("virtual-size"),
        });
    }
    for x in &mut passi {
        if x.lavoro == Lavoro::Cifra(0) {
            x.lavoro = Lavoro::Cifra(bit_attuali.unwrap_or(256));
        }
    }
    Ok(passi)
}

#[cfg(unix)]
pub fn spazio_libero(p: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

#[cfg(not(unix))]
pub fn spazio_libero(p: &Path) -> Option<u64> {
    crate::sistema_windows::spazio(p).map(|s| s.1)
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
    let totale: f64 = p.passi.iter().map(|x| x.byte as f64).sum::<f64>().max(1.0);
    let mut fatto = 0.0;
    // file nuovo di ogni disco da riscrivere, già deciso: serve ai differenziali
    let mut nuovi: Vec<(&Passo, PathBuf, PathBuf)> = Vec::new();
    for x in p.passi.iter().filter(|x| x.lavoro != Lavoro::CambiaPassword) {
        let vecchio = PathBuf::from(&x.disco);
        let usati: Vec<PathBuf> = nuovi.iter().map(|n| n.2.clone()).collect();
        let nuovo = if x.formato == "qcow2" { vecchio } else { nome_libero(&vecchio, &usati) };
        nuovi.push((x, format!("{}.cifratura-tmp", x.disco).into(), nuovo));
    }
    let via = |r: String| {
        for (_, tmp, _) in &nuovi {
            let _ = std::fs::remove_file(tmp);
        }
        r
    };
    for (x, tmp, _) in &nuovi {
        copia(x, tmp, password.as_deref(), chiavi, &|f| avanzamento((fatto + f * x.byte as f64) / totale), annulla).map_err(|e| via(format!("{}: {e}", x.disco)))?;
        // la base ha cambiato nome (era VDI, VHD...)
        if let Some((_, _, b)) = supporti::base(Path::new(&x.disco)).and_then(|b| nuovi.iter().find(|n| Path::new(&n.0.disco) == b && n.2 != b)) {
            ricollega(tmp, b, password.as_deref()).map_err(|e| via(format!("{}: {e}", x.disco)))?;
        }
        // tutto sul disco prima di sostituire l'originale
        std::fs::File::open(tmp).and_then(|f| f.sync_all()).map_err(|e| via(format!("{}: {e}", tmp.display())))?;
        if let Ok(m) = std::fs::metadata(&x.disco) {
            let _ = std::fs::set_permissions(tmp, m.permissions());
        }
        fatto += x.byte as f64;
    }
    cambia_password(p, chiavi, password.as_deref().unwrap_or_default()).map_err(via)?;
    // prima le basi: ogni file dice da sé se è cifrato, quindi la catena si
    // apre anche se ci si ferma a metà
    let mut esito = Esito::default();
    for (x, tmp, nuovo) in &nuovi {
        std::fs::rename(tmp, nuovo).map_err(|e| via(format!("{}: {e}", nuovo.display())))?;
        if nuovo != Path::new(&x.disco) {
            esito.cambiati.push((x.disco.clone(), nuovo.to_string_lossy().into_owned()));
        }
    }
    avanzamento(1.0);
    Ok(esito)
}

/// Copia un disco con la nuova cifratura (o senza). Di un differenziale copia
/// solo ciò che è suo: la base resta condivisa.
fn copia(x: &Passo, tmp: &Path, password: Option<&str>, chiavi: &Chiavi, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
    let _ = std::fs::remove_file(tmp);
    let s = Segreti::nuovi()?;
    let mut nuova = Vec::new();
    let mut opzioni: Vec<String> = Vec::new();
    if let Lavoro::Cifra(bit) = x.lavoro {
        nuova.extend(s.oggetto("a", password.ok_or("Scrivi la password di cifratura.")?)?);
        opzioni.push(opzioni_luks("a", bit));
    }
    if x.fisso {
        opzioni.push("preallocation=falloc".into());
    }
    let mut c = Command::new(supporti::qemu_img());
    c.args(["convert", "-p"]).args(&nuova);
    let origine = con_basi(&x.disco, &x.formato, &mut con_segreti(&mut c, &s, chiavi))?;
    let Some(base) = supporti::base(Path::new(&x.disco)) else {
        c.args(["-O", "qcow2"]);
        if !opzioni.is_empty() {
            c.args(["-o", &opzioni.join(",")]);
        }
        c.args(["--image-opts", &origine]).arg(tmp);
        return crate::clonazione::con_avanzamento(c, avanzamento, Some(annulla));
    };
    let base = base.to_string_lossy().into_owned();
    let formato = supporti::formato_qemu(Path::new(&base));
    let mut crea = Command::new(supporti::qemu_img());
    crea.args(["create", "-q"]).args(&nuova).args(["-f", "qcow2", "-u", "-b", &base, "-F", &formato]);
    if !opzioni.is_empty() {
        crea.args(["-o", &opzioni.join(",")]);
    }
    crea.arg(tmp).arg(x.virtuale.to_string());
    riesce(crea)?;
    // la copia si appoggia alla stessa base dell'originale, aperta con gli stessi segreti
    let basi: String = origine.split(',').filter(|o| o.starts_with("backing.")).map(|o| format!(",{o}")).collect();
    let cifra = if nuova.is_empty() { "" } else { ",encrypt.key-secret=a" };
    let arrivo = format!("driver=qcow2,file.filename={}{cifra}{basi}", esc(&tmp.to_string_lossy()));
    c.args(["-n", "-B", &base, "-F", &formato, "--image-opts", "--target-image-opts", &origine, &arrivo]);
    crate::clonazione::con_avanzamento(c, avanzamento, Some(annulla))
}

fn ricollega(disco: &Path, base: &Path, password: Option<&str>) -> Result<(), String> {
    let s = Segreti::nuovi()?;
    let mut c = Command::new(supporti::qemu_img());
    c.args(["rebase", "-u"]);
    let mut o = format!("driver=qcow2,file.filename={}", esc(&disco.to_string_lossy()));
    if cifrato(disco) {
        c.args(s.oggetto("a", password.unwrap_or_default())?);
        o.push_str(",encrypt.key-secret=a");
    }
    c.args(["-F", "qcow2", "-b"]).arg(base).args(["--image-opts", &o]);
    riesce(c)
}

/// "disco.vdi" → "disco.qcow2" (o "disco-1.qcow2" se c'è già).
fn nome_libero(p: &Path, usati: &[PathBuf]) -> PathBuf {
    let base = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    std::iter::once(p.with_file_name(format!("{base}.qcow2")))
        .chain((1..).map(|k| p.with_file_name(format!("{base}-{k}.qcow2"))))
        .find(|n| !n.exists() && !usati.contains(n))
        .unwrap_or_else(|| p.with_extension("qcow2"))
}

/// Un passo del cambio di password: aggiunge `nuova` o toglie `vecchia`.
/// I dati non si riscrivono.
fn modifica_password(disco: &str, vecchia: &str, nuova: &str, togli: bool) -> Result<(), String> {
    let s = Segreti::nuovi()?;
    let (apre, opzioni) = if togli { ("n", "encrypt.state=inactive,encrypt.old-secret=v".to_string()) } else { ("v", format!("encrypt.state=active,encrypt.new-secret=n{TEMPO_LUKS}")) };
    let mut c = Command::new(supporti::qemu_img());
    c.arg("amend").args(s.oggetto("v", vecchia)?).args(s.oggetto("n", nuova)?).args(["-o", &opzioni]).arg(da_solo(disco, apre));
    supporti::scrivibile(Path::new(disco), || riesce(c)).map_err(|e| format!("{disco}: {e}"))
}

/// Prima aggiunge la password nuova a tutti i dischi, poi toglie la vecchia:
/// in nessun momento un disco resta senza password valida, e se qualcosa non
/// riesce la vecchia vale ancora ovunque.
fn cambia_password(p: &Piano, chiavi: &Chiavi, nuova: &str) -> Result<(), String> {
    let mut da_fare = Vec::new();
    for x in p.passi.iter().filter(|x| x.lavoro == Lavoro::CambiaPassword) {
        let v = chiave_di(chiavi, &x.disco)?;
        if v != nuova {
            da_fare.push((x.disco.as_str(), v));
        }
    }
    for (i, (d, v)) in da_fare.iter().enumerate() {
        if let Err(e) = modifica_password(d, v, nuova, false) {
            for (d, v) in &da_fare[..i] {
                let _ = modifica_password(d, nuova, v, true);
            }
            return Err(e);
        }
    }
    da_fare.iter().try_for_each(|(d, v)| modifica_password(d, v, nuova, true))
}

/// Aggiorna macchina e registro salvati con i dischi che hanno cambiato file,
/// poi cancella i vecchi file in chiaro delle cartelle delle macchine.
/// Restituisce quelli lasciati dove sono perché stanno altrove: potrebbero
/// servire a un altro programma, per esempio VirtualBox.
pub fn applica(percorso_vm: &Path, esito: &Esito) -> Result<Vec<String>, String> {
    if esito.cambiati.is_empty() {
        return Ok(Vec::new());
    }
    let mut g = Globale::carica();
    applica_a(percorso_vm, esito, &mut g)
}

fn applica_a(percorso_vm: &Path, esito: &Esito, g: &mut Globale) -> Result<Vec<String>, String> {
    // anche le altre macchine che usano gli stessi dischi
    let mut percorsi = vec![percorso_vm.to_path_buf()];
    percorsi.extend(g.macchine.iter().map(|m| m.percorso.clone()).filter(|p| p != percorso_vm));
    let mut cartelle = Vec::new();
    for p in &percorsi {
        let mut vm = match config::carica_vm(p) {
            Ok(vm) => vm,
            Err(e) if p == percorso_vm => return Err(e.to_string()),
            Err(_) => continue,
        };
        cartelle.extend(p.parent().and_then(|d| d.canonicalize().ok()));
        if vm.tutte().into_iter().flat_map(dischi).any(|d| esito.cambiati.iter().any(|(v, _)| *v == d)) {
            aggiorna_vm(&mut vm, esito);
            config::salva_vm(&vm, p).map_err(|e| e.to_string())?;
        }
    }
    aggiorna_registro(g, esito);
    g.salva().map_err(|e| e.to_string())?;
    let mut lasciati = Vec::new();
    for (vecchio, _) in &esito.cambiati {
        let dentro = Path::new(vecchio).canonicalize().is_ok_and(|v| cartelle.iter().any(|m| v.starts_with(m)));
        if !dentro || std::fs::remove_file(vecchio).is_err() {
            lasciati.push(vecchio.clone());
        }
    }
    Ok(lasciati)
}

pub fn aggiorna_vm(vm: &mut Vm, esito: &Esito) {
    vm.per_ogni(&mut |vm| {
        for d in vm.archiviazione.iter_mut().flat_map(|c| &mut c.dispositivi) {
            if let Some((_, n)) = esito.cambiati.iter().find(|(v, _)| d.supporto.as_ref() == Some(v)) {
                d.supporto = Some(n.clone());
            }
        }
    });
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

        let op = |tipo| clonazione::Opzioni { nome: "Copia".into(), cartella: dir.clone(), tipo, quali: clonazione::Quali::Corrente, istantanea: None, mac: clonazione::CriterioMac::Nuovi, mantieni_nomi_dischi: false, mantieni_uuid_hardware: false };
        let f = |p: &Path| supporti::formato_qemu(p);
        let piano = clonazione::prepara(&vm, &bvm, &op(clonazione::TipoClone::Completo), f).unwrap();
        clonazione::esegui(&piano, &|_| ()).unwrap();
        let copia = cifrati(&piano.vm);
        assert_eq!(copia.len(), 1);
        assert_eq!(aperti_da(&copia, "pw").unwrap(), copia);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Cloni collegati: tutta la famiglia cambia insieme, la base resta
    /// condivisa e ogni macchina vede sempre gli stessi dati.
    #[test]
    #[ignore]
    fn cifratura_dei_cloni_collegati() {
        use crate::{clonazione, esecuzione, qemu::Schermata};
        use std::time::{Duration, Instant};
        let dir = std::env::temp_dir().join(format!("bisarca, cloni-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bvm = config::percorso_nuova_vm(&dir, "Prova");
        let base = bvm.with_file_name("Prova.vdi");
        std::fs::create_dir_all(base.parent().unwrap()).unwrap();
        let raw = dir.join("dati.img");
        supporti::crea_disco(&raw, "raw", 64 << 20, false, false).unwrap();
        assert!(qemu_io(&["-f", "raw", "-c", "write -P 0x11 0 4M", &raw.to_string_lossy()]));
        assert!(Command::new(supporti::qemu_img()).args(["convert", "-O", "vdi"]).arg(&raw).arg(&base).status().unwrap().success());
        let mut vm = macchina(&[&base]);
        vm.uuid = gtk::glib::uuid_string_random().to_string();
        vm.sistema.memoria_mb = 64;
        vm.audio.abilitato = false;
        vm.cartella_istantanee = "Snapshots".into();
        vm.rete.iter_mut().for_each(|r| r.abilitata = false);
        config::salva_vm(&vm, &bvm).unwrap();
        let mut g = Globale { cartella_macchine: dir.clone(), ..Default::default() };
        g.registra(&vm, &bvm);
        let op = |nome: &str, tipo| clonazione::Opzioni { nome: nome.into(), cartella: dir.clone(), tipo, quali: clonazione::Quali::Corrente, istantanea: None, mac: clonazione::CriterioMac::Nuovi, mantieni_nomi_dischi: false, mantieni_uuid_hardware: false };
        let collegato = clonazione::TipoClone::Collegato;
        let p = clonazione::prepara(&vm, &bvm, &op("Due", collegato), supporti::formato_qemu).unwrap();
        assert!(p.da_aprire.is_empty());
        clonazione::esegui(&p, &|_| ()).unwrap();
        clonazione::registra(&mut g, &p);
        let due = p.percorso_vm.clone();
        let disco = |b: &Path| dischi(&config::carica_vm(b).unwrap())[0].clone();
        // dati propri di ciascuna, compreso un blocco azzerato che copre la base
        assert!(qemu_io(&["-c", "write -P 0x22 1M 1M", "-c", "write -z 2M 1M", &disco(&bvm)]));
        assert!(qemu_io(&["-c", "write -P 0x33 3M 1M", &disco(&due)]));
        let attesi: Vec<PathBuf> = [&bvm, &due].iter().enumerate().map(|(i, b)| {
            let a = dir.join(format!("atteso{i}.img"));
            assert!(Command::new(supporti::qemu_img()).args(["convert", "-O", "raw", &disco(b)]).arg(&a).status().unwrap().success());
            a
        }).collect();
        let uguale = |d: &str, chiavi: &Chiavi, atteso: &Path| {
            let s = Segreti::nuovi().unwrap();
            let mut c = Command::new(supporti::qemu_img());
            c.arg("compare");
            let o = con_basi(d, "qcow2", &mut con_segreti(&mut c, &s, chiavi)).unwrap();
            c.args(["--image-opts", &o, &format!("driver=raw,file.filename={}", esc(&atteso.to_string_lossy()))]);
            riesce(c).unwrap_or_else(|e| panic!("{d}: {e}"));
        };
        let no = AtomicBool::new(false);
        let fai = |g: &mut Globale, r: Richiesta, pw: &str| {
            let vm = config::carica_vm(&due).unwrap();
            let p = prepara(&vm, &r, g).unwrap();
            assert_eq!(p.altre, ["Prova"]);
            assert_eq!(p.passi.len(), 3);
            let k: Chiavi = p.da_aprire.iter().map(|d| (d.clone(), pw.to_string())).collect();
            let e = esegui(&p, &k, &|_| (), &no).unwrap();
            applica_a(&due, &e, g).unwrap()
        };
        let controlla = |pw: &str| {
            for (b, a) in [&bvm, &due].iter().zip(&attesi) {
                let c = cifrati(&config::carica_vm(b).unwrap());
                assert_eq!(c.len(), if pw.is_empty() { 0 } else { 2 });
                assert_eq!(aperti_da(&c, pw).unwrap(), c);
                uguale(&disco(b), &c.into_iter().map(|d| (d, pw.to_string())).collect(), a);
            }
        };
        let sola_lettura = |b: &str| std::fs::metadata(supporti::base(Path::new(b)).unwrap()).unwrap().permissions().readonly();

        // una macchina accesa della famiglia blocca il cambio
        let mut x = config::carica_vm(&bvm).unwrap();
        x.stato = StatoVm::InEsecuzione;
        config::salva_vm(&x, &bvm).unwrap();
        let r = Richiesta { attiva: true, bit: None, password: Some("uno".into()) };
        assert!(prepara(&config::carica_vm(&due).unwrap(), &r, &g).unwrap_err().contains("Prova"));
        x.stato = StatoVm::Spenta;
        config::salva_vm(&x, &bvm).unwrap();

        // cifra: la base VDI diventa QCOW2 e resta una sola
        assert!(fai(&mut g, r, "").is_empty());
        assert!(!base.exists() && base.with_extension("qcow2").exists());
        controlla("uno");
        assert!(sola_lettura(&disco(&due)));
        fai(&mut g, Richiesta { attiva: true, bit: None, password: Some("due".into()) }, "uno");
        controlla("due");
        assert!(aperti_da(&cifrati(&config::carica_vm(&bvm).unwrap()), "uno").unwrap().is_empty());
        assert!(sola_lettura(&disco(&due)));
        fai(&mut g, Richiesta { attiva: true, bit: Some(128), password: None }, "due");
        controlla("due");

        // un altro clone collegato, di una macchina già cifrata
        let vm2 = config::carica_vm(&due).unwrap();
        let mut p = clonazione::prepara(&vm2, &due, &op("Tre", collegato), supporti::formato_qemu).unwrap();
        assert_eq!(p.da_aprire, dischi(&vm2));
        p.chiavi = p.da_aprire.iter().map(|d| (d.clone(), "due".to_string())).collect();
        clonazione::esegui(&p, &|_| ()).unwrap();
        clonazione::registra(&mut g, &p);
        let tre = p.percorso_vm.clone();
        let vm3 = config::carica_vm(&tre).unwrap();
        let k: Chiavi = cifrati(&vm3).into_iter().map(|d| (d, "due".to_string())).collect();
        assert_eq!(k.len(), 3);
        uguale(&disco(&tre), &k, &attesi[1]);

        // si avvia con tutte le password, non con una sola
        let solo: Chiavi = [(disco(&tre), "due".to_string())].into();
        assert!(esecuzione::avvia(&vm3, &tre, Schermata::Nessuna, &solo).err().unwrap().contains("password"));
        let (mut s, _) = esecuzione::avvia(&vm3, &tre, Schermata::Nessuna, &k).unwrap();
        let t = Instant::now();
        while esecuzione::stato(&s.qmp).is_none() {
            assert!(t.elapsed() < Duration::from_secs(20), "{}", esecuzione::coda_registro(&tre, 20));
            std::thread::sleep(Duration::from_millis(100));
        }
        s.termina();
        s.chiudi();

        // clone completo: un disco solo, stessa password
        let mut p = clonazione::prepara(&vm3, &tre, &op("Quattro", clonazione::TipoClone::Completo), supporti::formato_qemu).unwrap();
        p.chiavi = k.clone();
        clonazione::esegui(&p, &|_| ()).unwrap();
        let c = cifrati(&p.vm);
        assert_eq!((c.len(), dischi(&p.vm).len()), (1, 1));
        uguale(&c[0], &[(c[0].clone(), "due".to_string())].into(), &attesi[1]);

        // spostare la macchina che ha la base ricollega i dischi cifrati altrui
        let altrove = dir.join("Altrove, con un nome più lungo");
        std::fs::create_dir_all(&altrove).unwrap();
        let nuovo = crate::spostamento::sposta(&mut g, &bvm, &altrove, &|_| {}).unwrap();
        for (b, a) in [(&nuovo, &attesi[0]), (&due, &attesi[1]), (&tre, &attesi[1])] {
            let c = cifrati(&config::carica_vm(b).unwrap());
            assert!(c.last().unwrap().starts_with(altrove.to_str().unwrap()));
            uguale(&disco(b), &c.into_iter().map(|d| (d, "due".to_string())).collect(), a);
        }
        // e tolta la cifratura i dati sono ancora quelli
        let p = prepara(&config::carica_vm(&tre).unwrap(), &Richiesta::default(), &g).unwrap();
        assert_eq!((p.passi.len(), p.altre.len()), (5, 2));
        let k: Chiavi = p.da_aprire.iter().map(|d| (d.clone(), "due".to_string())).collect();
        esegui(&p, &k, &|_| (), &no).unwrap();
        for (b, a) in [(&nuovo, &attesi[0]), (&due, &attesi[1]), (&tre, &attesi[1])] {
            assert!(cifrati(&config::carica_vm(b).unwrap()).is_empty());
            uguale(&disco(b), &Chiavi::new(), a);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
