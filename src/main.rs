// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Bisarca VM: gestore di macchine virtuali con l'interfaccia familiare di
//! VirtualBox, che usa QEMU come motore. Funziona su Linux e Windows.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod config;
mod clonazione;
mod cripta;
mod esecuzione;
mod gruppi;
mod host;
mod iso9660;
mod non_presidiata;
mod qemu;
mod ritocco;
mod so;
mod spostamento;
mod supporti;
mod udf;
mod ui;
mod vm;

use gtk::glib;
use gtk::prelude::*;

const ID_APP: &str = "io.github.redrider21.BisarcaVM";

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id(ID_APP).build();
    app.connect_startup(|app| {
        ui::carica_stile();
        ui::finestra::installa_azioni_app(app);
    });
    app.connect_activate(|app| {
        // Una sola finestra del gestore, come VirtualBox.
        if let Some(w) = app.active_window() {
            w.present();
            return;
        }
        ui::finestra::costruisci(app);
    });
    app.run()
}
