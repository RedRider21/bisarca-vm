// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Richiesta della password dei dischi cifrati: all'avvio della macchina e
//! prima di cambiare la cifratura nelle Impostazioni.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use super::util::tr;
use crate::cifratura::{self, Chiavi};

/// Chiede la password finché tutti i `dischi` si aprono, poi chiama `poi` con
/// le password. Se i dischi hanno password diverse le chiede una alla volta.
pub fn chiedi(padre: &gtk::Window, nome_vm: &str, dischi: Vec<String>, poi: impl FnOnce(Chiavi) + 'static) {
    if dischi.is_empty() {
        return poi(Chiavi::new());
    }
    let d = gtk::Window::builder().title(format!("{nome_vm} - {}", tr("Cifratura del disco"))).transient_for(padre).modal(true).resizable(false).default_width(460).build();
    d.add_css_class("bisarca");
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        f(radice.upcast_ref(), 14);
    }
    let testo = |t: &str| {
        let l = gtk::Label::new(Some(t));
        l.set_wrap(true);
        l.set_xalign(0.0);
        l.set_max_width_chars(56);
        l
    };
    radice.append(&testo(&tr("Questa macchina virtuale è protetta da password. Inserisci la password di cifratura dei dischi:")));
    let elenco = testo("");
    radice.append(&elenco);
    let campo = gtk::PasswordEntry::new();
    campo.set_show_peek_icon(true);
    radice.append(&campo);
    let esito = testo("");
    radice.append(&esito);
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.set_halign(gtk::Align::End);
    let annulla = gtk::Button::with_mnemonic(&tr("A_nnulla"));
    let ok = gtk::Button::with_mnemonic(&tr("_OK"));
    ok.add_css_class("predefinito");
    ok.set_sensitive(false);
    fondo.append(&annulla);
    fondo.append(&ok);
    radice.append(&fondo);
    d.set_child(Some(&radice));

    let mostra = |l: &gtk::Label, v: &[String]| {
        l.set_text(&v.iter().map(|p| format!("• {}", Path::new(p).file_name().unwrap_or_default().to_string_lossy())).collect::<Vec<_>>().join("\n"))
    };
    mostra(&elenco, &dischi);
    let mancanti = Rc::new(RefCell::new(dischi));
    let chiavi = Rc::new(RefCell::new(Chiavi::new()));
    let poi = Rc::new(RefCell::new(Some(poi)));
    {
        let d = d.clone();
        annulla.connect_clicked(move |_| d.close());
    }
    {
        let ok = ok.clone();
        campo.connect_changed(move |c| ok.set_sensitive(!c.text().is_empty()));
    }
    {
        let ok = ok.clone();
        campo.connect_activate(move |_| {
            if ok.is_sensitive() {
                ok.emit_clicked();
            }
        });
    }
    {
        let tasti = gtk::EventControllerKey::new();
        let d2 = d.clone();
        tasti.connect_key_pressed(move |_, k, _, _| {
            if k == gtk::gdk::Key::Escape {
                d2.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        d.add_controller(tasti);
    }
    {
        let (d, campo) = (d.clone(), campo.clone());
        ok.connect_clicked(move |ok| {
            let (d, campo, ok, esito, elenco) = (d.clone(), campo.clone(), ok.clone(), esito.clone(), elenco.clone());
            let (mancanti, chiavi, poi) = (mancanti.clone(), chiavi.clone(), poi.clone());
            campo.set_editable(false);
            ok.set_sensitive(false);
            esito.set_text(&tr("Verifica della password..."));
            glib::spawn_future_local(async move {
                let (pw, prova) = (campo.text().to_string(), mancanti.borrow().clone());
                let pw2 = pw.clone();
                let r = gio::spawn_blocking(move || cifratura::aperti_da(&prova, &pw2)).await.unwrap_or_else(|_| Err("errore interno".into()));
                if !d.is_visible() {
                    return; // annullata durante la verifica
                }
                let messaggio = match r {
                    Err(e) => e,
                    Ok(aperti) => {
                        mancanti.borrow_mut().retain(|x| !aperti.contains(x));
                        let trovati = !aperti.is_empty();
                        chiavi.borrow_mut().extend(aperti.into_iter().map(|x| (x, pw.clone())));
                        if mancanti.borrow().is_empty() {
                            d.close();
                            if let Some(f) = poi.borrow_mut().take() {
                                f(chiavi.take());
                            }
                            return;
                        }
                        mostra(&elenco, &mancanti.borrow());
                        tr(if trovati { "Questi dischi hanno un'altra password." } else { "Password errata." })
                    }
                };
                esito.set_text(&messaggio);
                campo.set_editable(true);
                campo.set_text("");
                campo.grab_focus();
            });
        });
    }
    d.present();
    campo.grab_focus();
}
