// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Incorpora nell'eseguibile tutte le icone SVG di data/icons e l'aiutante
//! per i sistemi ospiti Linux (ospite/bisarca-ospite.rs), compilato statico.
use std::{env, fs, path::Path};

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/icons");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut nomi: Vec<String> = fs::read_dir(&dir)
        .expect("data/icons mancante")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".svg"))
        .collect();
    nomi.sort();
    let mut codice = String::from("pub fn dati_icona(nome: &str) -> Option<&'static [u8]> {\n    match nome {\n");
    for n in &nomi {
        let base = n.trim_end_matches(".svg");
        codice += &format!(
            "        {base:?} => Some(include_bytes!({:?})),\n",
            dir.join(n).display().to_string()
        );
    }
    codice += "        _ => None,\n    }\n}\n";
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("icone.rs");
    fs::write(out, codice).unwrap();
    aiutante_ospite();
}

fn aiutante_ospite() {
    let sorgente = Path::new(env!("CARGO_MANIFEST_DIR")).join("ospite/bisarca-ospite.rs");
    println!("cargo:rerun-if-changed={}", sorgente.parent().unwrap().display());
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("bisarca-ospite");
    // la versione per Windows prende quello già fatto dalla versione per Linux
    println!("cargo:rerun-if-env-changed=BISARCA_OSPITE");
    if let Some(gia) = env::var_os("BISARCA_OSPITE") {
        fs::copy(gia, &out).expect("BISARCA_OSPITE");
        return;
    }
    let fatto = env::var("TARGET").is_ok_and(|t| t == "x86_64-unknown-linux-gnu")
        && std::process::Command::new(env::var("RUSTC").unwrap_or("rustc".into()))
            .args(["--edition", "2021", "-C", "opt-level=z", "-C", "panic=abort", "-C", "strip=symbols", "-C", "target-feature=+crt-static"])
            // niente percorsi del computer di chi compila dentro il programma
            .arg(format!("--remap-path-prefix={}=/bisarca", env!("CARGO_MANIFEST_DIR")))
            .arg(format!("--remap-path-prefix={}=/bisarca", env::var("HOME").unwrap_or("/home".into())))
            .arg(&sorgente)
            .arg("-o")
            .arg(&out)
            .status()
            .is_ok_and(|s| s.success());
    if !fatto {
        println!("cargo:warning=aiutante per gli ospiti Linux non compilato: niente trascinamento di file");
        fs::write(&out, []).unwrap();
    }
}
