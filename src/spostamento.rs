// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Macchina → Sposta, come VirtualBox 7.2: la cartella della macchina (file
//! .bvm, dischi, NVRAM, TPM, stato salvato, registri, differenziali) va dentro
//! la cartella di destinazione scelta. I percorsi vengono aggiornati nella
//! macchina, nelle altre macchine che usano gli stessi dischi e nel registro
//! dei supporti; i dischi differenziali che dipendono da file spostati vengono
//! ricollegati (`qemu-img rebase -u`). I dischi fuori dalla cartella restano
//! dove sono.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::{self, Globale};
use crate::supporti;
use crate::vm::{StatoVm, TipoDispositivo, Vm};

/// Nuovo percorso di `p` se sta dentro `da`.
fn trasla(p: &Path, da: &Path, a: &Path) -> Option<PathBuf> {
    p.strip_prefix(da).ok().map(|r| a.join(r))
}

fn dischi(vm: &Vm) -> Vec<PathBuf> {
    vm.archiviazione
        .iter()
        .flat_map(|c| c.dispositivi.iter())
        .filter(|d| d.tipo == TipoDispositivo::DiscoFisso)
        .filter_map(|d| d.supporto.as_ref().map(PathBuf::from))
        .collect()
}

/// Sostituisce nei collegamenti della VM i percorsi dentro `da`.
fn aggiorna_vm(vm: &mut Vm, da: &Path, a: &Path) -> bool {
    let mut cambiato = false;
    for c in &mut vm.archiviazione {
        for d in &mut c.dispositivi {
            if let Some(n) = d.supporto.as_ref().and_then(|s| trasla(Path::new(s), da, a)) {
                d.supporto = Some(n.to_string_lossy().into_owned());
                cambiato = true;
            }
        }
    }
    cambiato
}

/// Controlli prima di spostare: restituisce la nuova cartella della macchina.
pub fn verifica(vm: &Vm, percorso_vm: &Path, destinazione: &Path) -> Result<PathBuf, String> {
    if !matches!(vm.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata) {
        return Err("La macchina deve essere spenta per spostarla.".into());
    }
    let dir = percorso_vm.parent().ok_or("Percorso della macchina non valido.")?;
    if !destinazione.is_dir() {
        return Err(format!("La cartella {} non esiste.", destinazione.display()));
    }
    let nome = dir.file_name().ok_or("Percorso della macchina non valido.")?;
    let nuova = destinazione.join(nome);
    let can = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (dir_c, dest_c) = (can(dir), can(destinazione));
    if dest_c == dir_c.parent().unwrap_or(Path::new("")) {
        return Err("La macchina si trova già in questa cartella.".into());
    }
    if dest_c.starts_with(&dir_c) {
        return Err("Non si può spostare la macchina dentro la sua stessa cartella.".into());
    }
    if nuova.exists() {
        return Err(format!("La cartella {} esiste già.", nuova.display()));
    }
    Ok(nuova)
}

/// Dischi differenziali (di tutte le macchine) la cui base sta in `da`:
/// (disco, base attuale, formato della base).
fn differenziali_da_ricollegare(tutte: &[(PathBuf, Vm)], da: &Path) -> Vec<(PathBuf, PathBuf, String)> {
    let mut out = Vec::new();
    for d in tutte.iter().flat_map(|(_, v)| dischi(v)) {
        // anche i dischi intermedi della catena
        let mut catena = vec![d.clone()];
        catena.extend(supporti::catena(&d));
        for coppia in catena.windows(2) {
            let (figlio, base) = (&coppia[0], &coppia[1]);
            if base.starts_with(da) && !out.iter().any(|(f, _, _): &(PathBuf, PathBuf, String)| f == figlio) {
                out.push((figlio.clone(), base.clone(), supporti::formato_qemu(base)));
            }
        }
    }
    out
}

fn rebase(disco: &Path, base: &Path, formato: &str) -> Result<(), String> {
    if crate::cifratura::cifrato(disco) {
        return supporti::cambia_percorso_base(disco, base);
    }
    let o = supporti::scrivibile(disco, || Command::new(supporti::qemu_img()).args(["rebase", "-u", "-F", formato, "-b"]).arg(base).arg(disco).output())
        .map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
    }
}

fn copia_tutto(da: &Path, a: &Path, fatti: &mut u64, totale: u64, avanzamento: &dyn Fn(f64)) -> std::io::Result<()> {
    fs::create_dir_all(a)?;
    for e in fs::read_dir(da)? {
        let e = e?;
        let dest = a.join(e.file_name());
        let t = e.file_type()?;
        if t.is_dir() {
            copia_tutto(&e.path(), &dest, fatti, totale, avanzamento)?;
        } else if t.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(e.path())?, &dest)?;
        } else {
            *fatti += fs::copy(e.path(), &dest)?;
            fs::set_permissions(&dest, e.metadata()?.permissions())?;
            avanzamento(*fatti as f64 / totale.max(1) as f64);
        }
    }
    Ok(())
}

fn dimensione(p: &Path) -> u64 {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::read_dir(p).map(|r| r.flatten().map(|e| dimensione(&e.path())).sum()).unwrap_or(0),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// Sposta la cartella: rinomina se si può (stesso disco), altrimenti copia e
/// cancella l'originale solo a copia riuscita.
fn sposta_cartella(da: &Path, a: &Path, avanzamento: &dyn Fn(f64)) -> Result<(), String> {
    if fs::rename(da, a).is_ok() {
        avanzamento(1.0);
        return Ok(());
    }
    let totale = dimensione(da);
    let mut fatti = 0;
    if let Err(e) = copia_tutto(da, a, &mut fatti, totale, avanzamento) {
        let _ = fs::remove_dir_all(a);
        return Err(format!("{}: {e}", a.display()));
    }
    fs::remove_dir_all(da).map_err(|e| format!("{}: {e}", da.display()))
}

/// Sposta la macchina in `destinazione`. Restituisce il nuovo percorso del
/// file della macchina. `avanzamento` riceve la frazione (0..1).
pub fn sposta(glob: &mut Globale, percorso_vm: &Path, destinazione: &Path, avanzamento: &dyn Fn(f64)) -> Result<PathBuf, String> {
    let vm = config::carica_vm(percorso_vm).map_err(|e| e.to_string())?;
    let nuova_dir = verifica(&vm, percorso_vm, destinazione)?;
    let dir = percorso_vm.parent().unwrap().to_path_buf();
    let tutte = glob.carica_macchine();

    // 1. differenziali da ricollegare (prima, finché le basi esistono)
    let ricollega = differenziali_da_ricollegare(&tutte, &dir);
    let mut fatti: Vec<&(PathBuf, PathBuf, String)> = Vec::new();
    for r in &ricollega {
        let (disco, base, fmt) = r;
        let nuova_base = trasla(base, &dir, &nuova_dir).unwrap();
        if let Err(e) = rebase(disco, &nuova_base, fmt) {
            for (d, b, f) in fatti {
                let _ = rebase(d, b, f);
            }
            return Err(format!("{}: {e}", disco.display()));
        }
        fatti.push(r);
    }

    // 2. la cartella
    if let Err(e) = sposta_cartella(&dir, &nuova_dir, avanzamento) {
        for (d, b, f) in &ricollega {
            let _ = rebase(d, b, f);
        }
        return Err(e);
    }

    // 3. percorsi: questa macchina, le altre, il registro
    let nuovo_percorso = trasla(percorso_vm, &dir, &nuova_dir).unwrap();
    let mut errori = Vec::new();
    for (p, mut v) in tutte {
        let p_attuale = trasla(&p, &dir, &nuova_dir).unwrap_or(p.clone());
        if aggiorna_vm(&mut v, &dir, &nuova_dir) {
            if let Err(e) = config::salva_vm(&v, &p_attuale) {
                errori.push(format!("{}: {e}", p_attuale.display()));
            }
        }
    }
    for m in &mut glob.macchine {
        if let Some(n) = trasla(&m.percorso, &dir, &nuova_dir) {
            m.percorso = n;
        }
    }
    for s in &mut glob.supporti {
        if let Some(n) = trasla(&s.percorso, &dir, &nuova_dir) {
            s.percorso = n;
        }
    }
    if errori.is_empty() {
        Ok(nuovo_percorso)
    } else {
        Err(errori.join("\n"))
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::vm::{Collegamento, Controller, TipoBus};

    fn con_disco(nome: &str, disco: &Path) -> Vm {
        let mut vm = Vm { uuid: gtk::glib::uuid_string_random().to_string(), nome: nome.into(), ..Default::default() };
        vm.archiviazione.push(Controller {
            nome: "SATA".into(),
            bus: TipoBus::Sata,
            modello: "AHCI".into(),
            porte: 1,
            cache_host: false,
            dispositivi: vec![Collegamento {
                porta: 0,
                dispositivo: 0,
                tipo: TipoDispositivo::DiscoFisso,
                supporto: Some(disco.to_string_lossy().into_owned()),
                ssd: false,
                collegabile_a_caldo: false,
                live_cd: false,
                passthrough: false,
            }],
        });
        vm
    }

    #[test]
    fn controlli() {
        let dir = std::env::temp_dir().join(format!("bisarca-sposta-c-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p = config::percorso_nuova_vm(&dir, "A");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::create_dir_all(dir.join("altrove")).unwrap();
        let mut vm = Vm { nome: "A".into(), ..Default::default() };
        assert!(verifica(&vm, &p, &dir).is_err(), "stessa cartella");
        assert!(verifica(&vm, &p, p.parent().unwrap()).is_err(), "dentro sé stessa");
        assert!(verifica(&vm, &p, &dir.join("non-esiste")).is_err());
        assert_eq!(verifica(&vm, &p, &dir.join("altrove")).unwrap(), dir.join("altrove").join("A"));
        vm.stato = StatoVm::InEsecuzione;
        assert!(verifica(&vm, &p, &dir.join("altrove")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Con dischi veri (serve qemu-img): una macchina con un clone collegato
    /// la cui base sta nella cartella della macchina spostata.
    #[test]
    fn sposta_e_ricollega_i_differenziali() {
        if Command::new(supporti::qemu_img()).arg("--version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("bisarca-sposta-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let pa = config::percorso_nuova_vm(&dir, "A");
        let base = pa.parent().unwrap().join("A.qcow2");
        supporti::crea_disco(&base, "qcow2", 32 * 1024 * 1024, false, false).unwrap();
        let mio = pa.parent().unwrap().join("Snapshots").join("a.qcow2");
        fs::create_dir_all(mio.parent().unwrap()).unwrap();
        rebase_crea(&base, &mio);
        let pb = config::percorso_nuova_vm(&dir, "B");
        let suo = pb.parent().unwrap().join("b.qcow2");
        fs::create_dir_all(pb.parent().unwrap()).unwrap();
        rebase_crea(&base, &suo);
        let (va, vb) = (con_disco("A", &mio), con_disco("B", &suo));
        config::salva_vm(&va, &pa).unwrap();
        config::salva_vm(&vb, &pb).unwrap();
        let mut g = Globale { cartella_macchine: dir.clone(), ..Default::default() };
        g.registra(&va, &pa);
        g.registra(&vb, &pb);

        let dest = dir.join("Altrove");
        fs::create_dir_all(&dest).unwrap();
        let nuovo = sposta(&mut g, &pa, &dest, &|_| {}).unwrap();
        assert_eq!(nuovo, dest.join("A").join("A.bvm"));
        assert!(!pa.exists());
        let va2 = config::carica_vm(&nuovo).unwrap();
        let mio2 = PathBuf::from(va2.archiviazione[0].dispositivi[0].supporto.clone().unwrap());
        assert_eq!(mio2, dest.join("A").join("Snapshots").join("a.qcow2"));
        let nuova_base = dest.join("A").join("A.qcow2");
        assert_eq!(supporti::catena(&mio2), vec![nuova_base.clone()]);
        // il clone di un'altra cartella ora punta alla base spostata
        assert_eq!(supporti::catena(&suo), vec![nuova_base]);
        assert_eq!(g.macchine.iter().find(|m| m.uuid == va.uuid).unwrap().percorso, nuovo);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn rebase_crea(base: &Path, nuovo: &Path) {
        let o = Command::new(supporti::qemu_img())
            .args(["create", "-q", "-f", "qcow2", "-F", "qcow2", "-b"])
            .arg(base)
            .arg(nuovo)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
}
