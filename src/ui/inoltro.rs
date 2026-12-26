// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Tabella delle regole di inoltro delle porte, uguale nella scheda NAT di una
//! macchina e nelle «Reti con NAT» dello strumento Rete.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;

use super::icone;
use super::impostazioni::campi::{campo_testo, tendina_valore, valore_tendina};
use super::util::{proteggi_campo, tr};
use crate::vm::InoltroPorta;

pub type Regole = Rc<RefCell<Vec<InoltroPorta>>>;

const COLONNE: [&str; 6] = ["Nome", "Protocollo", "IP dell'host", "Porta dell'host", "IP del guest", "Porta del guest"];

#[derive(Clone)]
pub struct Tabella {
    pub radice: gtk::Box,
    pub regole: Regole,
    ridisegna: Rc<dyn Fn()>,
}

impl Tabella {
    /// `cambio` viene chiamato a ogni modifica fatta dall'utente.
    pub fn nuova(regole: Regole, cambio: Rc<dyn Fn()>) -> Tabella {
        let radice = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let griglia = gtk::Grid::new();
        griglia.set_column_spacing(4);
        griglia.set_row_spacing(3);
        let scorri = gtk::ScrolledWindow::new();
        scorri.set_child(Some(&griglia));
        scorri.set_hexpand(true);
        scorri.set_vexpand(true);
        scorri.add_css_class("riquadro");
        radice.append(&scorri);
        let pulsanti = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let pulsante = |icona: &str, testo: &str| {
            let b = gtk::Button::new();
            b.set_child(Some(&icone::immagine(icona, 16)));
            b.set_tooltip_text(Some(&tr(testo)));
            b.add_css_class("flat");
            pulsanti.append(&b);
            b
        };
        let aggiungi = pulsante("apri", "Aggiungi nuova regola");
        let copia = pulsante("clona", "Copia regola selezionata");
        let rimuovi = pulsante("elimina", "Elimina regola selezionata");
        radice.append(&pulsanti);

        let scelta: Rc<Cell<Option<usize>>> = Rc::default();
        let scegli: Rc<dyn Fn(Option<usize>)> = {
            let (scelta, copia, rimuovi) = (scelta.clone(), copia.clone(), rimuovi.clone());
            Rc::new(move |n| {
                scelta.set(n);
                copia.set_sensitive(n.is_some());
                rimuovi.set_sensitive(n.is_some());
            })
        };
        let ridisegna: Rc<dyn Fn()> = {
            let (regole, scegli, cambio) = (regole.clone(), scegli.clone(), cambio.clone());
            Rc::new(move || {
                scegli(None);
                while let Some(f) = griglia.first_child() {
                    griglia.remove(&f);
                }
                for (c, t) in COLONNE.iter().enumerate() {
                    let l = gtk::Label::new(Some(&tr(t)));
                    l.add_css_class("intestazione-colonna");
                    l.set_hexpand(c == 0);
                    griglia.attach(&l, c as i32, 0, 1, 1);
                }
                let copia = regole.borrow().clone();
                for (r, reg) in copia.into_iter().enumerate() {
                    let testi = [reg.nome, String::new(), reg.ip_host, reg.porta_host.to_string(), reg.ip_ospite, reg.porta_ospite.to_string()];
                    for (c, testo) in testi.iter().enumerate() {
                        let w: gtk::Widget = if c == 1 {
                            let p = tendina_valore(&["TCP", "UDP"], &reg.protocollo);
                            let (regole, cambio) = (regole.clone(), cambio.clone());
                            p.connect_selected_notify(move |d| {
                                regole.borrow_mut()[r].protocollo = valore_tendina(&["TCP", "UDP"], d);
                                cambio();
                            });
                            p.upcast()
                        } else {
                            let e = campo_testo(testo);
                            proteggi_campo(&e);
                            e.set_hexpand(c == 0);
                            e.set_width_chars([14, 0, 12, 7, 12, 7][c]);
                            let (regole, cambio) = (regole.clone(), cambio.clone());
                            e.connect_changed(move |e| {
                                let t = e.text().trim().to_string();
                                {
                                    let x = &mut regole.borrow_mut()[r];
                                    match c {
                                        0 => x.nome = t,
                                        2 => x.ip_host = t,
                                        3 => x.porta_host = t.parse().unwrap_or(0),
                                        4 => x.ip_ospite = t,
                                        _ => x.porta_ospite = t.parse().unwrap_or(0),
                                    }
                                }
                                cambio();
                            });
                            e.upcast()
                        };
                        // la regola selezionata è quella in cui si scrive
                        let fuoco = gtk::EventControllerFocus::new();
                        let scegli = scegli.clone();
                        fuoco.connect_enter(move |_| scegli(Some(r)));
                        w.add_controller(fuoco);
                        griglia.attach(&w, c as i32, r as i32 + 1, 1, 1);
                    }
                }
            })
        };
        ridisegna();
        let aggiungi_regola = {
            let (regole, ridisegna, cambio) = (regole.clone(), ridisegna.clone(), cambio.clone());
            Rc::new(move |mut r: InoltroPorta, base: &str| {
                let usati: Vec<String> = regole.borrow().iter().map(|r| r.nome.clone()).collect();
                r.nome = (1..).map(|n| format!("{base} {n}")).find(|n| !usati.contains(n)).unwrap();
                regole.borrow_mut().push(r);
                ridisegna();
                cambio();
            })
        };
        {
            let f = aggiungi_regola.clone();
            aggiungi.connect_clicked(move |_| {
                let vuota = InoltroPorta { nome: String::new(), protocollo: "TCP".into(), ip_host: String::new(), porta_host: 0, ip_ospite: String::new(), porta_ospite: 0 };
                f(vuota, "Regola");
            });
        }
        {
            let (regole, scelta) = (regole.clone(), scelta.clone());
            copia.connect_clicked(move |_| {
                let r = scelta.get().and_then(|i| regole.borrow().get(i).cloned());
                if let Some(r) = r {
                    aggiungi_regola(r, "Regola");
                }
            });
        }
        {
            let (regole, ridisegna) = (regole.clone(), ridisegna.clone());
            rimuovi.connect_clicked(move |_| {
                if let Some(i) = scelta.get().filter(|i| *i < regole.borrow().len()) {
                    regole.borrow_mut().remove(i);
                    ridisegna();
                    cambio();
                }
            });
        }
        Tabella { radice, regole, ridisegna }
    }

    pub fn imposta(&self, regole: &[InoltroPorta]) {
        *self.regole.borrow_mut() = regole.to_vec();
        (self.ridisegna)();
    }
}

/// Finestra "Regole di inoltro delle porte" della scheda NAT di una macchina.
pub fn finestra(padre: Option<&gtk::Window>, regole: &[InoltroPorta], ok: impl Fn(Vec<InoltroPorta>) + 'static) {
    let d = gtk::Window::builder().title(tr("Regole di inoltro delle porte")).modal(true).default_width(760).default_height(320).build();
    d.add_css_class("bisarca");
    d.set_transient_for(padre);
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 6);
    radice.set_margin_top(8);
    radice.set_margin_bottom(8);
    radice.set_margin_start(8);
    radice.set_margin_end(8);
    let t = Tabella::nuova(Rc::new(RefCell::new(regole.to_vec())), Rc::new(|| {}));
    radice.append(&t.radice);
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.set_halign(gtk::Align::End);
    let annulla = gtk::Button::with_mnemonic(&tr("_Annulla"));
    let conferma = gtk::Button::with_mnemonic(&tr("_OK"));
    fondo.append(&annulla);
    fondo.append(&conferma);
    radice.append(&fondo);
    d.set_child(Some(&radice));
    {
        let d = d.clone();
        annulla.connect_clicked(move |_| d.close());
    }
    {
        let d = d.clone();
        conferma.connect_clicked(move |_| {
            let r = t.regole.borrow().clone();
            if let Err(e) = crate::reti::controlla_regole(&r, false, false) {
                return errore(Some(&d), &e);
            }
            ok(r);
            d.close();
        });
    }
    d.present();
}

pub fn errore(padre: Option<&gtk::Window>, testo: &str) {
    let d = gtk::MessageDialog::new(padre, gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT, gtk::MessageType::Error, gtk::ButtonsType::Ok, testo);
    d.set_title(Some("Bisarca VM"));
    d.connect_response(|d, _| d.close());
    d.present();
}
