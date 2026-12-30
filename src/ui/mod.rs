// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Interfaccia grafica GTK4 di Bisarca VM.

pub mod aggiornamenti;
pub mod anteprima;
pub mod avvisi;
pub mod clona;
pub mod dettagli;
pub mod finestra;
pub mod generatore_iso;
pub mod icone;
pub mod icone_menu;
pub mod importa;
pub mod esporta;
pub mod impostazioni;
#[cfg(unix)]
pub mod macchina;
pub mod inoltro;
pub mod istantanee;
pub mod menu;
pub mod modalita;
pub mod nuova_vm;
pub mod password;
pub mod preferenze;
#[cfg(unix)]
pub mod schermo;
pub mod registri;
pub mod risorse;
pub mod scorciatoie;
#[cfg(unix)]
pub mod gestore_file;
#[cfg(unix)]
pub mod appunti;
#[cfg(unix)]
pub mod uscita_file;
pub mod strumento_estensioni;
pub mod strumento_rete;
pub mod strumento_supporti;
pub mod util;

use gtk::gdk;

/// Carica il foglio di stile che riproduce l'aspetto di VirtualBox.
pub fn carica_stile() {
    let css = gtk::CssProvider::new();
    css.load_from_data(include_str!("../../data/style.css"));
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

/// Dà a tutte le finestre l'icona di Bisarca, che è dentro il programma: non
/// serve che sia installata. Con Wayland la prende invece dal file .desktop.
pub fn icona_finestre(app: &gtk::Application) {
    use gtk::prelude::*;
    app.connect_window_added(|_, w| {
        w.connect_realize(|w| {
            let icone: Vec<gdk::Texture> = [16, 24, 32, 48, 64, 128].iter().filter_map(|px| icone::texture("bisarca", *px)).collect();
            if let Some(t) = w.surface().and_downcast::<gdk::Toplevel>() {
                t.set_icon_list(&icone);
            }
        });
    });
}
