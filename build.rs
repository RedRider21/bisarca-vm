// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Incorpora nell'eseguibile tutte le icone SVG di data/icons.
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
}
