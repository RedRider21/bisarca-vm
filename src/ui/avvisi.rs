// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Conferme e promemoria che si possono non rivedere, e «Ripristina tutti gli avvisi».

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use super::util::tr;
use crate::avvisi::{nascondi, nascosto, ripristina};

const NON_MOSTRARE: &str = "Non mostrare ancora questo messaggio";

/// La casella «Non mostrare ancora questo messaggio» sotto il testo.
fn casella(d: &gtk::MessageDialog) -> gtk::CheckButton {
    let c = gtk::CheckButton::with_label(&tr(NON_MOSTRARE));
    c.set_halign(gtk::Align::Center);
    c.set_margin_top(8);
    if let Some(b) = d.message_area().downcast_ref::<gtk::Box>() {
        b.append(&c);
    }
    c
}

/// Conferma con la casella «Non mostrare ancora questo messaggio». Se l'utente l'ha già spuntata
/// risponde subito sì. La casella vale solo confermando: con Annulla la domanda si rifà.
/// `testo` è markup Pango.
pub fn conferma(padre: &impl IsA<gtk::Window>, nome: &'static str, testo: &str, no: &str, si: &str, poi: impl FnOnce(bool) + 'static) {
    if nascosto(nome) {
        return poi(true);
    }
    let d = gtk::MessageDialog::new(Some(padre), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, "");
    d.set_markup(testo);
    d.add_button(&tr(no), gtk::ResponseType::Cancel);
    d.add_button(&tr(si), gtk::ResponseType::Accept);
    let casella = casella(&d);
    // Invio conferma, tranne dove si perdono dati
    let pericolosa = ["confirmResetMachine", "confirmPowerOffMachine", "confirmSettingsDiscarding"].contains(&nome);
    let scelta = if pericolosa { gtk::ResponseType::Cancel } else { gtk::ResponseType::Accept };
    d.set_default_response(scelta);
    if let Some(b) = d.widget_for_response(scelta) {
        b.grab_focus();
    }
    let poi = Cell::new(Some(poi));
    d.connect_response(move |d, r| {
        // chiudere la finestra manda un'altra risposta: conta la prima
        let Some(poi) = poi.take() else { return };
        let ok = r == gtk::ResponseType::Accept;
        if ok && casella.is_active() {
            nascondi(nome, true);
        }
        d.close();
        poi(ok);
    });
    d.present();
}

fn nome_avvio(avviso: &str) -> String {
    format!("avvio: {}", avviso.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Avvisi all'accensione di una macchina: ognuno si nasconde per conto suo, gli altri restano.
pub fn all_avvio(padre: &impl IsA<gtk::Window>, macchina: &str, avvisi: &[String]) {
    let da_dire: Vec<&String> = avvisi.iter().filter(|a| !nascosto(&nome_avvio(a))).collect();
    if da_dire.is_empty() {
        return;
    }
    let testo = format!("«{macchina}»:\n\n• {}", da_dire.iter().map(|a| tr(a)).collect::<Vec<_>>().join("\n• "));
    let nomi: Vec<String> = da_dire.iter().map(|a| nome_avvio(a)).collect();
    let d = gtk::MessageDialog::new(Some(padre), gtk::DialogFlags::MODAL, gtk::MessageType::Warning, gtk::ButtonsType::Ok, &testo);
    let c = casella(&d);
    if let Some(b) = d.widget_for_response(gtk::ResponseType::Ok) {
        b.grab_focus();
    }
    d.connect_response(move |d, _| {
        if c.is_active() {
            nomi.iter().for_each(|n| nascondi(n, true));
        }
        d.close();
    });
    d.present();
}

/// Una finestra di impostazioni con modifiche chiede prima di buttarle via.
/// Chi salva mette a vero la cella restituita e poi chiude.
pub fn conferma_chiusura(finestra: &gtk::Window, cambiata: impl Fn() -> bool + 'static) -> Rc<Cell<bool>> {
    let libera = Rc::new(Cell::new(false));
    let l = libera.clone();
    finestra.connect_close_request(move |f| {
        if l.get() || !cambiata() {
            return glib::Propagation::Proceed;
        }
        let testo = format!("{}\n\n{}", tr("Le impostazioni sono state modificate."), tr("Vuoi annullare le modifiche o continuare a modificarle?"));
        let (l, f2) = (l.clone(), f.clone());
        conferma(f, "confirmSettingsDiscarding", &testo, "Continua a modificare", "Annulla le modifiche", move |si| {
            if si {
                l.set(true);
                // non da dentro la richiesta di chiusura
                glib::idle_add_local_once(move || f2.close());
            }
        });
        glib::Propagation::Stop
    });
    libera
}

/// Promemoria nell'angolo della finestra della macchina, come le notifiche di VirtualBox:
/// non ferma il lavoro e non prende la tastiera. `testo` è markup Pango.
pub fn promemoria(colonna: &gtk::Box, nome: &'static str, titolo: &str, testo: &str) {
    togli(colonna, nome);
    if nascosto(nome) {
        return;
    }
    let riquadro = gtk::Box::new(gtk::Orientation::Vertical, 6);
    riquadro.set_widget_name(nome);
    riquadro.add_css_class("promemoria");
    let testa = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let t = super::util::etichetta_markup(&format!("<b>{}</b>", glib::markup_escape_text(&tr(titolo))));
    t.set_hexpand(true);
    let chiudi = gtk::Button::from_icon_name("window-close-symbolic");
    chiudi.set_tooltip_text(Some(&tr("Chiudi")));
    chiudi.add_css_class("flat");
    testa.append(&t);
    testa.append(&chiudi);
    let l = super::util::etichetta_markup(testo);
    l.set_wrap(true);
    l.set_max_width_chars(46);
    let casella = gtk::CheckButton::with_label(&tr(NON_MOSTRARE));
    casella.connect_toggled(move |c| nascondi(nome, c.is_active()));
    // i tasti restano alla macchina
    for w in [chiudi.upcast_ref::<gtk::Widget>(), casella.upcast_ref()] {
        w.set_focusable(false);
        w.set_focus_on_click(false);
    }
    riquadro.append(&testa);
    riquadro.append(&l);
    riquadro.append(&casella);
    let c = colonna.downgrade();
    chiudi.connect_clicked(move |_| {
        if let Some(c) = c.upgrade() {
            togli(&c, nome);
        }
    });
    colonna.append(&riquadro);
    colonna.set_visible(true);
}

pub fn togli(colonna: &gtk::Box, nome: &str) {
    let mut figlio = colonna.first_child();
    while let Some(w) = figlio {
        figlio = w.next_sibling();
        if w.widget_name() == nome {
            colonna.remove(&w);
        }
    }
    colonna.set_visible(colonna.first_child().is_some());
}

/// File → Ripristina tutti gli avvisi.
pub fn ripristina_tutti(padre: Option<&gtk::Window>) {
    let (tipo, testo) = match ripristina() {
        Ok(0) => (gtk::MessageType::Info, tr("Nessun avviso è nascosto: sono già tutti attivi.")),
        Ok(_) => (gtk::MessageType::Info, tr("Tutti gli avvisi e i messaggi nascosti torneranno a comparire.")),
        Err(e) => (gtk::MessageType::Error, format!("{}\n\n{e}", tr("Impossibile ripristinare gli avvisi."))),
    };
    let d = gtk::MessageDialog::new(padre, gtk::DialogFlags::MODAL, tipo, gtk::ButtonsType::Ok, &testo);
    d.connect_response(|d, _| d.close());
    d.present();
}
