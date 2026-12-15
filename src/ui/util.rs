// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Piccole funzioni di supporto per l'interfaccia.

use gtk::prelude::*;

/// Traduzione dei testi. Per ora l'interfaccia è in italiano; il punto unico
/// di passaggio permetterà di aggiungere le altre lingue senza toccare il codice.
pub fn tr(s: &str) -> String {
    s.to_string()
}

/// Dimensione in formato italiano, come VirtualBox: "25,00 GB", "2,00 MB".
pub fn dimensione(byte: u64) -> String {
    const UNITA: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = byte as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITA.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{byte} B")
    } else {
        format!("{v:.2} {}", UNITA[i]).replace('.', ",")
    }
}

/// Etichetta allineata a sinistra.
pub fn etichetta(testo: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(testo));
    l.set_xalign(0.0);
    l
}

/// Etichetta con markup Pango.
pub fn etichetta_markup(markup: &str) -> gtk::Label {
    let l = gtk::Label::new(None);
    l.set_markup(markup);
    l.set_xalign(0.0);
    l
}

pub fn svuota(contenitore: &gtk::Box) {
    while let Some(figlio) = contenitore.first_child() {
        contenitore.remove(&figlio);
    }
}

/// Finestra di avviso "funzione non ancora disponibile".
pub fn non_disponibile(parent: Option<&gtk::Window>, funzione: &str) {
    let d = gtk::MessageDialog::new(
        parent,
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        gtk::MessageType::Info,
        gtk::ButtonsType::Ok,
        &format!("«{funzione}» non è ancora disponibile in questa versione di Bisarca VM."),
    );
    d.set_title(Some("Bisarca VM"));
    d.connect_response(|d, _| d.close());
    d.present();
}

#[cfg(test)]
mod test {
    #[test]
    fn dimensioni_italiane() {
        assert_eq!(super::dimensione(25 * 1024 * 1024 * 1024), "25,00 GB");
        assert_eq!(super::dimensione(2 * 1024 * 1024), "2,00 MB");
        assert_eq!(super::dimensione(512), "512 B");
    }
}
