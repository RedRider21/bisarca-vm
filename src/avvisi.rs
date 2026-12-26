// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Avvisi che l'utente ha scelto di non rivedere («Non mostrare ancora questo messaggio»).
//!
//! Stanno in un file tutto loro, un nome per riga (gli stessi nomi di VirtualBox): il gestore e le
//! finestre delle macchine sono programmi separati e così nessuno cancella le scelte dell'altro.

use std::path::PathBuf;

const FILE: &str = "avvisi-nascosti.txt";

fn file() -> PathBuf {
    crate::config::cartella_utente().join(FILE)
}

fn leggi(testo: &str) -> Vec<String> {
    testo.lines().map(str::trim).filter(|r| !r.is_empty()).map(str::to_string).collect()
}

/// L'elenco con `nome` aggiunto o tolto.
fn con(mut elenco: Vec<String>, nome: &str, si: bool) -> Vec<String> {
    elenco.retain(|n| n != nome);
    if si {
        elenco.push(nome.to_string());
    }
    elenco
}

fn elenco() -> Vec<String> {
    leggi(&std::fs::read_to_string(file()).unwrap_or_default())
}

pub fn nascosto(nome: &str) -> bool {
    elenco().iter().any(|n| n == nome)
}

pub fn nascondi(nome: &str, si: bool) {
    let righe: String = con(elenco(), nome, si).iter().map(|n| format!("{n}\n")).collect();
    let f = file();
    let esito = f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| crate::config::scrivi_atomico(&f, &righe));
    if let Err(e) = esito {
        eprintln!("{}: {e}", f.display());
    }
}

/// Tornano tutti; restituisce quanti erano nascosti.
pub fn ripristina() -> std::io::Result<usize> {
    let n = elenco().len();
    match std::fs::remove_file(file()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(n),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn elenco_degli_avvisi() {
        let e = leggi("confirmResetMachine\n\n  confirmGoingScale \n");
        assert_eq!(e, ["confirmResetMachine", "confirmGoingScale"]);
        let e = con(e, "confirmResetMachine", true);
        assert_eq!(e, ["confirmGoingScale", "confirmResetMachine"]);
        assert_eq!(con(e, "confirmGoingScale", false), ["confirmResetMachine"]);
    }
}
