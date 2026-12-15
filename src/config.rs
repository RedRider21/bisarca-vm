// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Configurazione globale: elenco delle VM registrate, supporti conosciuti,
//! cartella predefinita delle macchine. Equivale a VirtualBox.xml.
//!
//! Posizione: `$BISARCA_USER_HOME` se impostata (come VBOX_USER_HOME),
//! altrimenti la cartella di configurazione dell'utente + "BisarcaVM".
//! Ogni VM vive in `<cartella macchine>/<nome>/<nome>.bvm` (JSON).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::vm::Vm;

pub const FILE_GLOBALE: &str = "Bisarca.json";
pub const ESTENSIONE_VM: &str = "bvm";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VoceMacchina {
    pub uuid: String,
    pub percorso: PathBuf,
}

/// Un file di supporto (disco, ISO, floppy) noto al gestore dei supporti.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Supporto {
    pub uuid: String,
    pub percorso: PathBuf,
    /// "VDI", "VMDK", "VHD", "QCOW2", "RAW", "ISO"
    pub formato: String,
    /// "Normale", "Immutabile", "Scrivibile", "Multi-collegamento"
    #[serde(default = "normale")]
    pub tipo: String,
    #[serde(default)]
    pub dimensione_virtuale: u64,
    #[serde(default)]
    pub genitore: Option<String>,
}

fn normale() -> String {
    "Normale".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Globale {
    pub cartella_macchine: PathBuf,
    pub macchine: Vec<VoceMacchina>,
    pub supporti: Vec<Supporto>,
    pub lingua: String,
}

impl Default for Globale {
    fn default() -> Self {
        Globale {
            cartella_macchine: cartella_home().join("Bisarca VMs"),
            macchine: Vec::new(),
            supporti: Vec::new(),
            lingua: "it".into(),
        }
    }
}

fn cartella_home() -> PathBuf {
    gtk::glib::home_dir()
}

/// Cartella dei dati utente di Bisarca VM.
pub fn cartella_utente() -> PathBuf {
    match std::env::var_os("BISARCA_USER_HOME") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => gtk::glib::user_config_dir().join("BisarcaVM"),
    }
}

impl Globale {
    pub fn carica() -> Globale {
        let file = cartella_utente().join(FILE_GLOBALE);
        match fs::read_to_string(&file) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                eprintln!("bisarca: {} non leggibile ({e}); uso i valori predefiniti", file.display());
                Globale::default()
            }),
            Err(_) => Globale::default(),
        }
    }

    pub fn salva(&self) -> io::Result<()> {
        let dir = cartella_utente();
        fs::create_dir_all(&dir)?;
        scrivi_atomico(&dir.join(FILE_GLOBALE), &serde_json::to_string_pretty(self)?)
    }

    /// Carica tutte le VM registrate. Quelle non leggibili sono segnalate
    /// e saltate (VirtualBox le mostra come "inaccessibili": lo faremo più avanti).
    pub fn carica_macchine(&self) -> Vec<(PathBuf, Vm)> {
        let mut out = Vec::new();
        for voce in &self.macchine {
            match carica_vm(&voce.percorso) {
                Ok(vm) => out.push((voce.percorso.clone(), vm)),
                Err(e) => eprintln!("bisarca: VM {} non caricata: {e}", voce.percorso.display()),
            }
        }
        out
    }

    pub fn supporto(&self, percorso: &str) -> Option<&Supporto> {
        self.supporti.iter().find(|s| s.percorso == Path::new(percorso))
    }

    /// Registra una VM nuova (o già esistente su disco) nell'elenco.
    pub fn registra(&mut self, vm: &Vm, percorso: &Path) {
        if !self.macchine.iter().any(|m| m.uuid == vm.uuid) {
            self.macchine.push(VoceMacchina { uuid: vm.uuid.clone(), percorso: percorso.to_path_buf() });
        }
    }
}

pub fn carica_vm(percorso: &Path) -> io::Result<Vm> {
    let s = fs::read_to_string(percorso)?;
    serde_json::from_str(&s).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn salva_vm(vm: &Vm, percorso: &Path) -> io::Result<()> {
    if let Some(dir) = percorso.parent() {
        fs::create_dir_all(dir)?;
    }
    scrivi_atomico(percorso, &serde_json::to_string_pretty(vm)?)
}

/// Scrive in un file temporaneo e poi lo rinomina: niente file a metà se si spegne il PC.
fn scrivi_atomico(percorso: &Path, contenuto: &str) -> io::Result<()> {
    let tmp = percorso.with_extension("tmp");
    fs::write(&tmp, contenuto)?;
    // Solo l'utente legge i file delle VM (possono contenere la password
    // dell'installazione non presidiata, finché non viene usata).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, percorso)
}

/// Dopo un cambio di nome rinomina, come VirtualBox, la cartella della VM
/// (se porta il vecchio nome) e il file .bvm, e aggiorna i percorsi dei dischi
/// che stavano dentro la cartella. Restituisce il nuovo percorso del file.
pub fn rinomina_vm(glob: &mut Globale, percorso: &Path, vm: &mut Vm, vecchio_nome: &str) -> io::Result<PathBuf> {
    if vm.nome == vecchio_nome {
        return Ok(percorso.to_path_buf());
    }
    let Some(dir) = percorso.parent() else { return Ok(percorso.to_path_buf()) };
    let mut nuova_dir = dir.to_path_buf();
    if dir.file_name().map(|n| n == vecchio_nome).unwrap_or(false) {
        if let Some(sopra) = dir.parent() {
            let candidata = sopra.join(&vm.nome);
            if candidata.exists() {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("La cartella {} esiste già", candidata.display())));
            }
            fs::rename(dir, &candidata)?;
            nuova_dir = candidata;
        }
    }
    let mut nuovo = nuova_dir.join(percorso.file_name().unwrap_or_default());
    if percorso.file_stem().map(|n| n == vecchio_nome).unwrap_or(false) {
        let rinominato = nuova_dir.join(format!("{}.{ESTENSIONE_VM}", vm.nome));
        fs::rename(&nuovo, &rinominato)?;
        nuovo = rinominato;
    }
    if nuova_dir != dir {
        let sposta = |p: &Path| -> Option<PathBuf> { p.strip_prefix(dir).ok().map(|r| nuova_dir.join(r)) };
        for c in &mut vm.archiviazione {
            for d in &mut c.dispositivi {
                if let Some(s) = d.supporto.as_ref().and_then(|s| sposta(Path::new(s))) {
                    d.supporto = Some(s.to_string_lossy().into_owned());
                }
            }
        }
        for s in &mut glob.supporti {
            if let Some(n) = sposta(&s.percorso) {
                s.percorso = n;
            }
        }
    }
    for m in &mut glob.macchine {
        if m.percorso == percorso {
            m.percorso = nuovo.clone();
        }
    }
    Ok(nuovo)
}

/// Percorso predefinito del file di una nuova VM.
pub fn percorso_nuova_vm(cartella_macchine: &Path, nome: &str) -> PathBuf {
    cartella_macchine.join(nome).join(format!("{nome}.{ESTENSIONE_VM}"))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn salva_e_ricarica_in_cartella_isolata() {
        let dir = std::env::temp_dir().join(format!("bisarca-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let vm = Vm { uuid: "u1".into(), nome: "Prova".into(), ..Default::default() };
        let p = percorso_nuova_vm(&dir, &vm.nome);
        salva_vm(&vm, &p).unwrap();
        let r = carica_vm(&p).unwrap();
        assert_eq!(r.nome, "Prova");
        let mut g = Globale { cartella_macchine: dir.clone(), ..Default::default() };
        g.registra(&vm, &p);
        g.registra(&vm, &p);
        assert_eq!(g.macchine.len(), 1);
        assert_eq!(g.carica_macchine().len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rinomina_cartella_file_e_dischi() {
        let dir = std::env::temp_dir().join(format!("bisarca-rin-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut vm = Vm { uuid: "u2".into(), nome: "Vecchia".into(), ..Default::default() };
        let p = percorso_nuova_vm(&dir, "Vecchia");
        let disco = dir.join("Vecchia").join("disco.qcow2");
        vm.archiviazione.push(crate::vm::Controller {
            nome: "SATA".into(),
            bus: crate::vm::TipoBus::Sata,
            modello: "AHCI".into(),
            porte: 1,
            cache_host: false,
            dispositivi: vec![crate::vm::Collegamento {
                porta: 0,
                dispositivo: 0,
                tipo: crate::vm::TipoDispositivo::DiscoFisso,
                supporto: Some(disco.to_string_lossy().into_owned()),
                ssd: false,
                collegabile_a_caldo: false,
                live_cd: false,
            }],
        });
        salva_vm(&vm, &p).unwrap();
        fs::write(&disco, b"x").unwrap();
        let mut g = Globale { cartella_macchine: dir.clone(), ..Default::default() };
        g.registra(&vm, &p);
        vm.nome = "Nuova".into();
        let nuovo = rinomina_vm(&mut g, &p, &mut vm, "Vecchia").unwrap();
        assert_eq!(nuovo, dir.join("Nuova").join("Nuova.bvm"));
        assert!(nuovo.exists());
        assert!(dir.join("Nuova").join("disco.qcow2").exists());
        assert_eq!(g.macchine[0].percorso, nuovo);
        let d = vm.archiviazione[0].dispositivi[0].supporto.clone().unwrap();
        assert!(d.contains("Nuova"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
