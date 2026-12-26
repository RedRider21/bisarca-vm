// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Modalità Base / Esperto: una sola scelta per tutto il programma, come in
//! VirtualBox. Si cambia dalla Home, dalle Preferenze o dalle Impostazioni e
//! vale subito, anche se poi si preme Annulla.

use crate::config::{Globale, Modalita};

pub fn esperto() -> bool {
    Globale::carica().modalita == Modalita::Esperto
}

pub fn imposta(esperto: bool) {
    let voluta = if esperto { Modalita::Esperto } else { Modalita::Base };
    // si rilegge dal disco: altre finestre possono aver salvato nel frattempo
    let mut g = Globale::carica();
    if g.modalita != voluta {
        g.modalita = voluta;
        if let Err(e) = g.salva() {
            eprintln!("modalità Base/Esperto: {e}");
        }
    }
    super::finestra::modalita_cambiata();
}
