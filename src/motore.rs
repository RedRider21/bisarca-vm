// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Il «motore» incluso nel pacchetto portatile: QEMU, qemu-img, qemu-io,
//! swtpm, virtiofsd e il firmware UEFI nella cartella `motore/` accanto a
//! Bisarca (costruita da `strumenti/costruisci-motore.sh`). Se c'è, Bisarca
//! usa quello; altrimenti i programmi installati nel sistema.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// Cartella del motore: `$BISARCA_MOTORE`, poi `motore/` accanto
/// all'eseguibile, poi (sviluppo) `target/terzi/motore`.
pub fn cartella() -> Option<PathBuf> {
    static C: OnceLock<Option<PathBuf>> = OnceLock::new();
    C.get_or_init(|| {
        let mut candidati = Vec::new();
        if let Some(m) = std::env::var_os("BISARCA_MOTORE") {
            candidati.push(PathBuf::from(m));
        }
        if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
            candidati.push(d.join("motore"));
            candidati.push(d.join("..").join("terzi").join("motore"));
        }
        candidati.into_iter().find(|c| c.join("bin").join(eseguibile("qemu-system-x86_64")).is_file())
    })
    .clone()
}

fn eseguibile(nome: &str) -> String {
    if cfg!(windows) {
        format!("{nome}.exe")
    } else {
        nome.to_string()
    }
}

/// Il programma da lanciare: quello del motore se c'è, altrimenti il nome
/// semplice (cercato nel PATH).
pub fn programma(nome: &'static str) -> &'static str {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut c = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    c.entry(nome).or_insert_with(|| {
        let exe = eseguibile(nome);
        let percorso = cartella().map(|m| m.join("bin").join(&exe)).filter(|p| p.is_file());
        Box::leak(percorso.map(|p| p.to_string_lossy().into_owned()).unwrap_or(exe).into_boxed_str())
    })
}

/// Cartella del firmware UEFI del motore.
pub fn cartella_ovmf() -> Option<PathBuf> {
    cartella().map(|m| m.join("share").join("OVMF")).filter(|p| p.is_dir())
}
