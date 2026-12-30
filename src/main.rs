// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Bisarca VM: gestore di macchine virtuali con l'interfaccia familiare di
//! VirtualBox, che usa QEMU come motore. Funziona su Linux e Windows.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod aggiornamenti;
mod avvisi;
mod caldo;
mod cifratura;
mod componenti;
mod config;
mod clonazione;
mod cripta;
#[cfg_attr(windows, path = "egl_windows.rs")]
mod egl;
mod esecuzione;
mod gruppi;
mod host;
mod iso9660;
mod iso_crea;
mod istantanee;
mod non_presidiata;
mod qemu;
mod registrazione;
mod registri;
mod remoto;
mod rete;
mod reti;
#[cfg(target_os = "linux")]
mod nat;
mod rete_host;
mod risorse;
mod ritocco;
mod media;
mod motore;
mod esporta;
mod ovf;
mod vbox;
mod vbox_file;
mod strati;
mod xml;
mod presa;
#[cfg_attr(windows, path = "puntatore_windows.rs")]
mod puntatore_x11;
mod schermo_dbus;
mod scorciatoia;
#[cfg(windows)]
mod sistema_windows;
mod so;
mod spostamento;
mod supporti;
mod tasti;
mod trascina;
mod gestore_file;
#[path = "../ospite/file.rs"]
#[allow(dead_code)] // una parte serve solo all'aiutante dell'ospite
mod file;
mod appunti;
mod udf;
mod usb;
mod ui;
mod vm;

use gtk::glib;
use gtk::prelude::*;

const ID_APP: &str = "io.github.redrider21.BisarcaVM";

/// Con questo nome (lo stesso del file .desktop) i desktop riconoscono le
/// finestre di Bisarca e danno loro l'icona giusta.
fn identita() {
    gtk::glib::set_prgname(Some(ID_APP));
}

fn main() -> glib::ExitCode {
    // opzioni che rispondono e basta, senza aprire finestre
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--version" | "-v" => {
                println!("Bisarca VM {}", env!("CARGO_PKG_VERSION"));
                return glib::ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!(
                    "Bisarca VM {}\n\nUso:\n  bisarca                         apre il gestore\n  bisarca <file.ova|.ovf|.vbox>   importa una macchina (OVA, OVF o VirtualBox)\n  bisarca --startvm <nome|uuid>   avvia solo quella macchina (come VirtualBoxVM --startvm)\n  bisarca --version               mostra la versione\n\nGuida: {}",
                    env!("CARGO_PKG_VERSION"),
                    ui::finestra::SITO_GUIDA
                );
                return glib::ExitCode::SUCCESS;
            }
            _ => {}
        }
    }
    // processo che registra lo schermo di una macchina (lo avvia Bisarca)
    let arg: Vec<String> = std::env::args().collect();
    if arg.get(1).map(String::as_str) == Some("--registra") {
        return match registrazione::da_riga(arg.get(2).map(String::as_str).unwrap_or_default()) {
            Ok(()) => glib::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                glib::ExitCode::FAILURE
            }
        };
    }
    // porta sulla rete lo schermo di una macchina (lo avvia Bisarca)
    if arg.get(1).map(String::as_str) == Some("--remoto") {
        return match remoto::servi(std::path::Path::new(arg.get(2).map(String::as_str).unwrap_or_default())) {
            Ok(()) => glib::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                glib::ExitCode::FAILURE
            }
        };
    }
    // switch di una rete condivisa fra macchine (lo avvia Bisarca)
    if arg.get(1).map(String::as_str) == Some("--rete") {
        let a = |i: usize| arg.get(i).map(String::as_str).unwrap_or_default();
        return match rete::da_riga(a(2), a(3)) {
            Ok(()) => glib::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                glib::ExitCode::FAILURE
            }
        };
    }
    // canale degli appunti di una macchina (lo avvia Bisarca)
    if arg.get(1).map(String::as_str) == Some("--appunti") {
        return match appunti::da_riga(std::path::Path::new(arg.get(2).map(String::as_str).unwrap_or_default())) {
            Ok(()) => glib::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                glib::ExitCode::FAILURE
            }
        };
    }
    // finestra di una macchina accesa (la avvia Bisarca)
    if arg.get(1).map(String::as_str) == Some("--finestra") {
        return ui::macchina::esegui(arg.get(2).map(String::as_str).unwrap_or_default());
    }
    identita();
    let app = gtk::Application::builder().application_id(ID_APP).flags(gtk::gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    ui::icona_finestre(&app);
    app.connect_startup(|app| {
        ui::carica_stile();
        ui::finestra::installa_azioni_app(app);
    });
    app.connect_activate(|app| {
        // Una sola finestra del gestore, come VirtualBox (anche se era nascosta
        // perché una macchina è partita da una scorciatoia).
        ui::finestra::mostra(app);
    });
    // `bisarca --startvm <uuid o nome>` (anche con --comment, come
    // VirtualBoxVM): usato dalle scorciatoie sul desktop. Se il gestore è già
    // aperto la riga arriva a lui; altrimenti si avvia solo la macchina.
    app.connect_command_line(|app, riga| {
        let argomenti: Vec<String> = riga.arguments().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let mut startvm = None;
        let mut applicazione = None;
        let mut i = 1;
        while i < argomenti.len() {
            match argomenti[i].as_str() {
                "--startvm" | "-startvm" => {
                    startvm = argomenti.get(i + 1).cloned();
                    i += 1;
                }
                a if a.starts_with("--startvm=") => startvm = Some(a["--startvm=".len()..].to_string()),
                "--comment" | "-comment" => i += 1,
                // un file .ova, .ovf o .vbox aperto dal gestore dei file
                a if [".ova", ".ovf", ".vbox"].iter().any(|e| a.to_lowercase().ends_with(e)) => {
                    applicazione = riga.create_file_for_arg(a).path();
                }
                _ => {}
            }
            i += 1;
        }
        match startvm {
            Some(chiave) => ui::finestra::avvia_da_riga(app, &scorciatoia::chiave_startvm(&chiave)),
            None => {
                app.activate();
                if let Some(f) = applicazione {
                    ui::finestra::importa_file(app, Some(f));
                }
            }
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}
