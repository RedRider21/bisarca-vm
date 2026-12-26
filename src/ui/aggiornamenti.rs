// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! File → «Controlla aggiornamenti...» e controllo periodico (Preferenze →
//! Aggiornamento), con i messaggi di VirtualBox.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use super::util::{dimensione, tr};
use crate::aggiornamenti::{cerca, da_fare, segna, Nuova, VERSIONE};
use crate::config::Globale;

fn finestra(padre: Option<&gtk::Window>, tipo: gtk::MessageType, markup: &str) -> gtk::MessageDialog {
    let d = gtk::MessageDialog::new(padre, gtk::DialogFlags::MODAL, tipo, gtk::ButtonsType::None, "");
    d.set_title(Some(&tr("Controlla aggiornamenti")));
    d.set_markup(markup);
    d
}

fn annuncia(padre: Option<&gtk::Window>, n: &Nuova) {
    let e = |t: &str| glib::markup_escape_text(t).to_string();
    let mut testo = format!(
        "È stata rilasciata una nuova versione di Bisarca VM!\n\nLa versione <b>{}</b> è disponibile su <a href=\"{}\">GitHub</a>. Stai usando la {VERSIONE}.",
        e(&n.versione),
        e(&n.pagina)
    );
    if let Some((nome, indirizzo, byte)) = &n.pacchetto {
        testo += &format!("\n\nPuoi scaricare questa versione utilizzando il collegamento:\n<a href=\"{}\">{}</a> ({})\n\nPoi scompattala e avvia <tt>installa.sh</tt>: le tue macchine restano dove sono.", e(indirizzo), e(nome), dimensione(*byte));
    }
    let d = finestra(padre, gtk::MessageType::Info, &testo);
    d.add_button(&tr("Chiudi"), gtk::ResponseType::Close);
    d.connect_response(|d, _| d.close());
    d.present();
}

/// Controllo chiesto dall'utente: risponde sempre.
pub fn controlla(padre: Option<gtk::Window>) {
    let attesa = finestra(padre.as_ref(), gtk::MessageType::Info, &tr("Verifica la presenza di nuova versione..."));
    attesa.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
    let annullato = Rc::new(Cell::new(false));
    {
        let a = annullato.clone();
        attesa.connect_response(move |d, _| {
            a.set(true);
            d.close();
        });
    }
    attesa.present();
    glib::spawn_future_local(async move {
        let p = Globale::carica().preferenze;
        let esito = gio::spawn_blocking(move || cerca(&p)).await.unwrap_or_else(|_| Err("errore interno".into()));
        if esito.is_ok() {
            segna();
        }
        if annullato.get() {
            return;
        }
        attesa.destroy();
        let (tipo, testo) = match esito {
            Ok(Some(n)) => return annuncia(padre.as_ref(), &n),
            Ok(None) => (gtk::MessageType::Info, format!("Stai già usando la versione più recente di Bisarca VM ({VERSIONE}).")),
            Err(e) => (gtk::MessageType::Error, format!("Non è stato possibile controllare se c'è una nuova versione.\n\n{}", glib::markup_escape_text(&e))),
        };
        let d = finestra(padre.as_ref(), tipo, &testo);
        d.add_button(&tr("OK"), gtk::ResponseType::Ok);
        d.connect_response(|d, _| d.close());
        d.present();
    });
}

/// Controllo periodico, poco dopo l'avvio e poi ogni ora: parla solo se c'è una
/// versione nuova; se la rete manca riprova da solo.
pub fn periodico(finestra: &gtk::Window) {
    let controllo = |f: glib::WeakRef<gtk::Window>| {
        glib::spawn_future_local(async move {
            let g = Globale::carica();
            if !da_fare(&g, super::preferenze::giorni(&g.preferenze.frequenza_aggiornamenti)) {
                return;
            }
            if let Ok(Ok(nuova)) = gio::spawn_blocking(move || cerca(&g.preferenze)).await {
                segna();
                if let (Some(n), Some(f)) = (nuova, f.upgrade()) {
                    annuncia(Some(&f), &n);
                }
            }
        });
    };
    let f = finestra.downgrade();
    glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || controllo(f));
    let f = finestra.downgrade();
    glib::timeout_add_seconds_local(3600, move || {
        if f.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        controllo(f.clone());
        glib::ControlFlow::Continue
    });
}
