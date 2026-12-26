// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Macchina → Clona, come VirtualBox 7.2: clone completo (copia dei dischi con
//! `qemu-img convert`) o collegato (dischi differenziali QCOW2 che usano come
//! base i dischi della macchina d'origine), criterio degli indirizzi MAC,
//! nomi dei dischi e UUID hardware.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::config::{self, Globale, Supporto};
use crate::supporti;
use crate::vm::{genera_mac, Connessione, StatoVm, TipoDispositivo, Vm};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TipoClone {
    Completo,
    Collegato,
}

/// «Criterio indirizzi MAC» di VirtualBox.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CriterioMac {
    Tutti,
    SoloNat,
    Nuovi,
}

pub const CRITERI_MAC: [&str; 3] = [
    "Includi tutti gli indirizzi MAC delle schede di rete",
    "Includi solo gli indirizzi MAC delle schede di rete con NAT",
    "Genera nuovi indirizzi MAC per tutte le schede di rete",
];

#[derive(Clone, Debug)]
pub struct Opzioni {
    pub nome: String,
    pub cartella: PathBuf,
    pub tipo: TipoClone,
    /// Istantanee: «Tutto» invece di «Stato corrente della macchina».
    pub tutto: bool,
    pub mac: CriterioMac,
    pub mantieni_nomi_dischi: bool,
    pub mantieni_uuid_hardware: bool,
}

/// Un'operazione su un disco.
#[derive(Clone, Debug, PartialEq)]
pub enum Operazione {
    /// Copia completa (`qemu-img convert`, che unisce anche le eventuali basi).
    Converti { da: PathBuf, a: PathBuf, formato: String },
    /// Copia del file così com'è (tiene le istantanee interne).
    CopiaFile { da: PathBuf, a: PathBuf },
    /// Nuovo disco differenziale QCOW2 sopra `base`.
    Differenziale { base: PathBuf, formato_base: String, a: PathBuf },
    /// Copia completa di un disco cifrato che dipende da altri.
    UnisciCifrato { da: PathBuf, a: PathBuf },
}

#[derive(Debug)]
pub struct Piano {
    pub percorso_vm: PathBuf,
    pub vm: Vm,
    pub operazioni: Vec<Operazione>,
    /// Peso di ogni operazione (byte) per la barra di avanzamento.
    pub pesi: Vec<u64>,
    /// File accessori da copiare (NVRAM, stato del TPM).
    pub accessori: Vec<(PathBuf, PathBuf)>,
    /// Clone collegato: la macchina d'origine passa ai suoi nuovi dischi
    /// differenziali, le basi diventano di sola lettura.
    pub origine: Option<(PathBuf, Vm)>,
    pub basi: Vec<PathBuf>,
    /// Dischi cifrati di cui serve la password, e le password (le mette chi le chiede).
    pub da_aprire: Vec<String>,
    pub chiavi: crate::cifratura::Chiavi,
}

/// Caratteri che non possono stare nel nome (diventa una cartella).
pub fn errore_nome(nome: &str, cartella: &Path) -> Option<String> {
    let n = nome.trim();
    if n.is_empty() {
        return Some("Il nome della nuova macchina non può essere vuoto.".into());
    }
    if n.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) || n == "." || n == ".." {
        return Some("Il nome non può contenere i caratteri / \\ : * ? \" < > |".into());
    }
    if cartella.as_os_str().is_empty() {
        return Some("Manca il percorso della nuova macchina.".into());
    }
    let dir = cartella.join(n);
    if dir.exists() {
        return Some(format!("La cartella {} esiste già: scegli un altro nome o un altro percorso.", dir.display()));
    }
    None
}

fn estensione(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "img".into())
}

/// Prepara il clone senza toccare niente su disco.
pub fn prepara(origine: &Vm, percorso_origine: &Path, op: &Opzioni, formato: impl Fn(&Path) -> String) -> Result<Piano, String> {
    if matches!(origine.stato, StatoVm::InEsecuzione | StatoVm::InPausa) {
        return Err("Spegni la macchina o salvane lo stato prima di clonarla.".into());
    }
    if let Some(e) = errore_nome(&op.nome, &op.cartella) {
        return Err(e);
    }
    let nome = op.nome.trim().to_string();
    let percorso_vm = config::percorso_nuova_vm(&op.cartella, &nome);
    let dir = percorso_vm.parent().unwrap().to_path_buf();

    let mut vm = origine.clone();
    vm.uuid = gtk::glib::uuid_string_random().to_string();
    vm.nome = nome.clone();
    vm.uuid_hardware = if op.mantieni_uuid_hardware { origine.uuid_hw().to_string() } else { String::new() };
    vm.stato = StatoVm::Spenta;
    vm.non_presidiata = None;
    if !op.tutto {
        vm.istantanee = None;
        vm.istantanea_corrente = None;
    }
    for s in &mut vm.rete {
        let tieni = match op.mac {
            CriterioMac::Tutti => true,
            CriterioMac::SoloNat => s.connessione == Connessione::Nat,
            CriterioMac::Nuovi => false,
        };
        if !tieni {
            s.mac = genera_mac();
        }
    }

    let mut operazioni = Vec::new();
    let mut pesi = Vec::new();
    let mut fatti: Vec<(String, String)> = Vec::new(); // disco d'origine → disco del clone
    let mut usati: Vec<PathBuf> = Vec::new();
    let mut nuova_origine = origine.clone();
    let mut basi = Vec::new();
    let mut n_disco = 0;
    let mut da_aprire: Vec<String> = Vec::new();
    for (ci, c) in vm.archiviazione.iter_mut().enumerate() {
        for (di, d) in c.dispositivi.iter_mut().enumerate() {
            if d.tipo != TipoDispositivo::DiscoFisso {
                continue;
            }
            let Some(da) = d.supporto.clone() else { continue };
            if let Some((_, a)) = fatti.iter().find(|(o, _)| *o == da) {
                d.supporto = Some(a.clone());
                continue;
            }
            let da_p = PathBuf::from(&da);
            let peso = supporti::info(&da_p).dimensione_effettiva.max(1);
            let a = match op.tipo {
                TipoClone::Collegato => {
                    // i due differenziali prendono la password del disco
                    if let Some((d, _)) = crate::cifratura::modello(&da) {
                        da_aprire.push(d);
                    }
                    let fmt = formato(&da_p);
                    let mio = dir.join("Snapshots").join(format!("{{{}}}.qcow2", gtk::glib::uuid_string_random()));
                    operazioni.push(Operazione::Differenziale { base: da_p.clone(), formato_base: fmt.clone(), a: mio.clone() });
                    pesi.push(1);
                    // anche l'origine scrive da ora in poi su un suo differenziale
                    let dir_o = percorso_origine.parent().unwrap_or(Path::new("."));
                    let suo = dir_o.join(&origine.cartella_istantanee).join(format!("{{{}}}.qcow2", gtk::glib::uuid_string_random()));
                    operazioni.push(Operazione::Differenziale { base: da_p.clone(), formato_base: fmt, a: suo.clone() });
                    pesi.push(1);
                    if let Some(x) = nuova_origine.archiviazione.get_mut(ci).and_then(|c| c.dispositivi.get_mut(di)) {
                        x.supporto = Some(suo.to_string_lossy().into_owned());
                    }
                    basi.push(da_p.clone());
                    mio
                }
                TipoClone::Completo => {
                    let nome_file = if op.mantieni_nomi_dischi {
                        da_p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| format!("{nome}.img"))
                    } else if n_disco == 0 {
                        format!("{nome}.{}", estensione(&da_p))
                    } else {
                        format!("{nome}-disk{n_disco}.{}", estensione(&da_p))
                    };
                    n_disco += 1;
                    let mut a = dir.join(&nome_file);
                    let mut k = 1;
                    while usati.contains(&a) {
                        a = dir.join(format!("{}-{k}.{}", Path::new(&nome_file).file_stem().unwrap_or_default().to_string_lossy(), estensione(&da_p)));
                        k += 1;
                    }
                    // un disco cifrato si copia com'è: stessa password, senza doverla chiedere
                    let strati = supporti::strati(&da);
                    let cifrati: Vec<String> = strati.iter().filter(|s| crate::cifratura::cifrato(Path::new(s))).cloned().collect();
                    if strati.len() > 1 && !cifrati.is_empty() {
                        da_aprire.extend(cifrati);
                        operazioni.push(Operazione::UnisciCifrato { da: da_p.clone(), a: a.clone() });
                    } else if !cifrati.is_empty() || op.tutto && supporti::catena(&da_p).is_empty() {
                        operazioni.push(Operazione::CopiaFile { da: da_p.clone(), a: a.clone() });
                    } else {
                        operazioni.push(Operazione::Converti { da: da_p.clone(), a: a.clone(), formato: formato(&da_p) });
                    }
                    pesi.push(peso);
                    a
                }
            };
            usati.push(a.clone());
            let a_s = a.to_string_lossy().into_owned();
            fatti.push((da, a_s.clone()));
            d.supporto = Some(a_s);
        }
    }
    let mut accessori = Vec::new();
    let nv = crate::esecuzione::file_nvram(percorso_origine);
    if nv.is_file() {
        accessori.push((nv, crate::esecuzione::file_nvram(&percorso_vm)));
    }
    let tpm = percorso_origine.parent().unwrap_or(Path::new(".")).join("tpm");
    if tpm.is_dir() {
        accessori.push((tpm, dir.join("tpm")));
    }
    let origine_aggiornata = (op.tipo == TipoClone::Collegato && !basi.is_empty()).then(|| (percorso_origine.to_path_buf(), nuova_origine));
    Ok(Piano { percorso_vm, vm, operazioni, pesi, accessori, origine: origine_aggiornata, basi, da_aprire, chiavi: Default::default() })
}

fn copia_cartella(da: &Path, a: &Path) -> std::io::Result<()> {
    fs::create_dir_all(a)?;
    for e in fs::read_dir(da)? {
        let e = e?;
        let dest = a.join(e.file_name());
        if e.file_type()?.is_dir() {
            copia_cartella(&e.path(), &dest)?;
        } else {
            fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}

/// `qemu-img convert -p`, con l'avanzamento (0..1) letto dalla sua uscita.
fn converti(da: &Path, a: &Path, formato: &str, avanzamento: &dyn Fn(f64)) -> Result<(), String> {
    let mut c = Command::new(supporti::qemu_img());
    c.args(["convert", "-p", "-O", formato]).arg(da).arg(a);
    con_avanzamento(c, avanzamento, None).inspect_err(|_| {
        let _ = fs::remove_file(a);
    })
}

/// Esegue un `qemu-img ... -p` seguendone l'avanzamento; con `annulla` vero lo ferma.
pub fn con_avanzamento(mut c: Command, avanzamento: &dyn Fn(f64), annulla: Option<&AtomicBool>) -> Result<(), String> {
    let fermo = || annulla.is_some_and(|a| a.load(Ordering::Relaxed));
    let mut figlio = c
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", supporti::qemu_img()))?;
    let mut uscita = figlio.stdout.take().unwrap();
    let mut buf = [0u8; 256];
    let mut riga = String::new();
    while let Ok(n) = uscita.read(&mut buf) {
        if fermo() {
            let _ = figlio.kill();
        }
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if b == b'\r' || b == b'\n' {
                // "    (45.00/100%)"
                if let Some(v) = riga.trim().trim_start_matches('(').split('/').next().and_then(|x| x.parse::<f64>().ok()) {
                    avanzamento(v / 100.0);
                }
                riga.clear();
            } else {
                riga.push(b as char);
            }
        }
    }
    let o = figlio.wait_with_output().map_err(|e| e.to_string())?;
    if fermo() {
        Err("Operazione annullata.".into())
    } else if o.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
    }
}

/// Esegue il piano. `avanzamento` riceve la frazione totale (0..1).
pub fn esegui(piano: &Piano, avanzamento: &(dyn Fn(f64) + Sync)) -> Result<(), String> {
    let dir = piano.percorso_vm.parent().unwrap();
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let totale: u64 = piano.pesi.iter().sum::<u64>().max(1);
    let mut fatto = 0u64;
    let mut creati: Vec<PathBuf> = Vec::new();
    let annulla = |creati: &[PathBuf], e: String| -> String {
        for f in creati {
            let _ = fs::remove_file(f);
        }
        let _ = fs::remove_dir_all(dir.join("Snapshots"));
        let _ = fs::remove_dir(dir);
        e
    };
    for (op, peso) in piano.operazioni.iter().zip(&piano.pesi) {
        let parziale = |f: f64| avanzamento((fatto as f64 + f * *peso as f64) / totale as f64);
        let r = match op {
            Operazione::Converti { da, a, formato } => converti(da, a, formato, &parziale).map(|_| a.clone()),
            Operazione::CopiaFile { da, a } => fs::copy(da, a).map(|_| a.clone()).map_err(|e| format!("{}: {e}", da.display())),
            Operazione::UnisciCifrato { da, a } => {
                let da = da.to_string_lossy();
                let (d, bit) = crate::cifratura::modello(&da).unwrap_or_default();
                let pw = piano.chiavi.get(&d).cloned().unwrap_or_default();
                crate::cifratura::unisci(&da, a, &piano.chiavi, &pw, bit, &parziale).map(|_| a.clone())
            }
            Operazione::Differenziale { base, formato_base, a } => {
                if let Some(d) = a.parent() {
                    let _ = fs::create_dir_all(d);
                }
                let base_s = base.to_string_lossy();
                let cifra = crate::cifratura::modello(&base_s).map(|(d, bit)| (piano.chiavi.get(&d).cloned().unwrap_or_default(), bit));
                if let Some((pw, bit)) = cifra {
                    creati.push(a.clone());
                    crate::cifratura::crea_differenziale(&base_s, formato_base, a, &pw, bit).map_err(|e| annulla(&creati, e))?;
                    fatto += peso;
                    avanzamento(fatto as f64 / totale as f64);
                    continue;
                }
                let o = Command::new(supporti::qemu_img())
                    .args(["create", "-q", "-f", "qcow2", "-b"])
                    .arg(base)
                    .args(["-F", formato_base])
                    .arg(a)
                    .output()
                    .map_err(|e| e.to_string());
                match o {
                    Ok(o) if o.status.success() => Ok(a.clone()),
                    Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
                    Err(e) => Err(e),
                }
            }
        };
        match r {
            Ok(f) => creati.push(f),
            Err(e) => return Err(annulla(&creati, e)),
        }
        fatto += peso;
        avanzamento(fatto as f64 / totale as f64);
    }
    for (da, a) in &piano.accessori {
        let r = if da.is_dir() { copia_cartella(da, a) } else { fs::copy(da, a).map(|_| ()) };
        if let Err(e) = r {
            return Err(annulla(&creati, format!("{}: {e}", da.display())));
        }
    }
    if let Err(e) = config::salva_vm(&piano.vm, &piano.percorso_vm) {
        return Err(annulla(&creati, e.to_string()));
    }
    if let Some((p, vm)) = &piano.origine {
        if let Err(e) = config::salva_vm(vm, p) {
            let _ = fs::remove_file(&piano.percorso_vm);
            return Err(annulla(&creati, e.to_string()));
        }
        // le basi non vanno più modificate: sola lettura, come i dischi
        // «immutabili» di VirtualBox
        #[cfg(unix)]
        for b in &piano.basi {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(b, fs::Permissions::from_mode(0o444));
        }
    }
    Ok(())
}

/// Dopo l'esecuzione: registra il clone e i suoi dischi nel registro globale.
pub fn registra(glob: &mut Globale, piano: &Piano) {
    glob.registra(&piano.vm, &piano.percorso_vm);
    let mut nuovi: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for op in &piano.operazioni {
        match op {
            Operazione::Converti { a, .. } | Operazione::CopiaFile { a, .. } | Operazione::UnisciCifrato { a, .. } => nuovi.push((a.clone(), None)),
            Operazione::Differenziale { base, a, .. } => nuovi.push((a.clone(), Some(base.clone()))),
        }
    }
    for b in &piano.basi {
        if let Some(s) = glob.supporti.iter_mut().find(|s| s.percorso == *b) {
            s.tipo = "Immutabile".into();
        } else {
            let info = supporti::info(b);
            glob.supporti.push(Supporto {
                uuid: gtk::glib::uuid_string_random().to_string(),
                percorso: b.clone(),
                formato: info.formato,
                tipo: "Immutabile".into(),
                dimensione_virtuale: info.dimensione_virtuale,
                genitore: None,
            });
        }
    }
    for (p, base) in nuovi {
        if glob.supporti.iter().any(|s| s.percorso == p) {
            continue;
        }
        let genitore = base.and_then(|b| glob.supporti.iter().find(|s| s.percorso == b).map(|s| s.uuid.clone()));
        let info = supporti::info(&p);
        glob.supporti.push(Supporto {
            uuid: gtk::glib::uuid_string_random().to_string(),
            percorso: p,
            formato: info.formato,
            tipo: "Normale".into(),
            dimensione_virtuale: info.dimensione_virtuale,
            genitore,
        });
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::vm::{Collegamento, Controller, TipoBus};

    fn origine() -> Vm {
        let mut vm = Vm { uuid: "11111111-2222-3333-4444-555555555555".into(), nome: "Prova".into(), ..Default::default() };
        vm.archiviazione.push(Controller {
            nome: "SATA".into(),
            bus: TipoBus::Sata,
            modello: "AHCI".into(),
            porte: 2,
            cache_host: false,
            dispositivi: vec![
                Collegamento { porta: 0, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: Some("/x/Prova/Prova.vdi".into()), ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false },
                Collegamento { porta: 1, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: Some("/x/Prova/Dati.qcow2".into()), ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false },
                Collegamento { porta: 2, dispositivo: 0, tipo: TipoDispositivo::LettoreOttico, supporto: Some("/iso/a.iso".into()), ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false },
            ],
        });
        vm.rete[1].abilitata = true;
        vm.rete[1].connessione = Connessione::Bridge;
        vm
    }

    fn opzioni(cartella: &Path) -> Opzioni {
        Opzioni {
            nome: "Clone di Prova".into(),
            cartella: cartella.to_path_buf(),
            tipo: TipoClone::Completo,
            tutto: false,
            mac: CriterioMac::SoloNat,
            mantieni_nomi_dischi: false,
            mantieni_uuid_hardware: false,
        }
    }

    #[test]
    fn clone_completo_come_virtualbox() {
        let dir = std::env::temp_dir().join(format!("bisarca-clona-{}", std::process::id()));
        let o = origine();
        let p = prepara(&o, Path::new("/x/Prova/Prova.bvm"), &opzioni(&dir), |_| "qcow2".into()).unwrap();
        assert_ne!(p.vm.uuid, o.uuid);
        assert_eq!(p.vm.uuid_hardware, "");
        assert_eq!(p.percorso_vm, dir.join("Clone di Prova").join("Clone di Prova.bvm"));
        let dischi: Vec<_> = p.operazioni.iter().map(|op| match op {
            Operazione::Converti { a, .. } => a.file_name().unwrap().to_string_lossy().to_string(),
            _ => panic!(),
        }).collect();
        assert_eq!(dischi, ["Clone di Prova.vdi", "Clone di Prova-disk1.qcow2"]);
        // l'ISO resta la stessa, non si copia
        assert_eq!(p.vm.archiviazione[0].dispositivi[2].supporto.as_deref(), Some("/iso/a.iso"));
        // NAT tiene il MAC, la scheda bridge ne riceve uno nuovo
        assert_eq!(p.vm.rete[0].mac, o.rete[0].mac);
        assert_ne!(p.vm.rete[1].mac, o.rete[1].mac);
        assert!(p.origine.is_none());
    }

    #[test]
    fn opzioni_nomi_uuid_e_mac() {
        let dir = std::env::temp_dir().join(format!("bisarca-clona2-{}", std::process::id()));
        let o = origine();
        let mut op = opzioni(&dir);
        op.mantieni_nomi_dischi = true;
        op.mantieni_uuid_hardware = true;
        op.mac = CriterioMac::Nuovi;
        let p = prepara(&o, Path::new("/x/Prova/Prova.bvm"), &op, |_| "vdi".into()).unwrap();
        assert_eq!(p.vm.uuid_hw(), o.uuid);
        assert_eq!(p.vm.archiviazione[0].dispositivi[0].supporto.as_deref(), Some(dir.join("Clone di Prova").join("Prova.vdi").to_str().unwrap()));
        assert!(p.vm.rete.iter().zip(&o.rete).all(|(a, b)| a.mac != b.mac));
        op.mac = CriterioMac::Tutti;
        let p = prepara(&o, Path::new("/x/Prova/Prova.bvm"), &op, |_| "vdi".into()).unwrap();
        assert!(p.vm.rete.iter().zip(&o.rete).all(|(a, b)| a.mac == b.mac));
    }

    #[test]
    fn clone_collegato_usa_basi_comuni() {
        let dir = std::env::temp_dir().join(format!("bisarca-clona3-{}", std::process::id()));
        let o = origine();
        let mut op = opzioni(&dir);
        op.tipo = TipoClone::Collegato;
        let p = prepara(&o, Path::new("/x/Prova/Prova.bvm"), &op, |_| "vdi".into()).unwrap();
        assert_eq!(p.basi.len(), 2);
        let (po, vo) = p.origine.as_ref().unwrap();
        assert_eq!(po, Path::new("/x/Prova/Prova.bvm"));
        let suo = vo.archiviazione[0].dispositivi[0].supporto.clone().unwrap();
        assert!(suo.starts_with("/x/Prova/Snapshots/{") && suo.ends_with("}.qcow2"));
        let mio = p.vm.archiviazione[0].dispositivi[0].supporto.clone().unwrap();
        assert!(mio.starts_with(dir.join("Clone di Prova").join("Snapshots").to_str().unwrap()));
        assert!(p.operazioni.iter().all(|x| matches!(x, Operazione::Differenziale { .. })));
    }

    #[test]
    fn nomi_non_validi_e_macchina_accesa() {
        let dir = std::env::temp_dir();
        assert!(errore_nome("", &dir).is_some());
        assert!(errore_nome("a/b", &dir).is_some());
        assert!(errore_nome("Va bene", Path::new("")).is_some());
        let mut o = origine();
        o.stato = StatoVm::InEsecuzione;
        assert!(prepara(&o, Path::new("/x/Prova/Prova.bvm"), &opzioni(&dir), |_| "raw".into()).is_err());
    }

    /// Con dischi veri (serve qemu-img): clone collegato, poi eliminazione
    /// dell'originale (la base resta) e del clone (la base sparisce).
    #[test]
    fn clone_collegato_ed_eliminazione_con_qemu_img() {
        if Command::new(supporti::qemu_img()).arg("--version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("bisarca-clona-vero-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p_orig = config::percorso_nuova_vm(&dir, "Prova");
        let disco = p_orig.parent().unwrap().join("Prova.qcow2");
        supporti::crea_disco(&disco, "qcow2", 64 * 1024 * 1024, false, false).unwrap();
        let mut o = origine();
        o.archiviazione[0].dispositivi.truncate(1);
        o.archiviazione[0].dispositivi[0].supporto = Some(disco.to_string_lossy().into_owned());
        config::salva_vm(&o, &p_orig).unwrap();
        let mut g = Globale { cartella_macchine: dir.clone(), ..Default::default() };
        g.registra(&o, &p_orig);

        let mut op = opzioni(&dir);
        op.tipo = TipoClone::Collegato;
        let piano = prepara(&o, &p_orig, &op, supporti::formato_qemu).unwrap();
        esegui(&piano, &|_| {}).unwrap();
        registra(&mut g, &piano);
        let mio = PathBuf::from(piano.vm.archiviazione[0].dispositivi[0].supporto.clone().unwrap());
        assert_eq!(supporti::catena(&mio), vec![disco.clone()]);

        // via l'originale: la base serve ancora al clone
        let o2 = config::carica_vm(&p_orig).unwrap();
        let suo = PathBuf::from(o2.archiviazione[0].dispositivi[0].supporto.clone().unwrap());
        assert!(config::elimina_vm(&mut g, &p_orig, &o2).is_empty());
        assert!(!suo.exists());
        assert!(disco.exists());
        // via il clone: nessuno usa più la base
        assert!(config::elimina_vm(&mut g, &piano.percorso_vm, &piano.vm).is_empty());
        assert!(!mio.exists());
        assert!(!disco.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
