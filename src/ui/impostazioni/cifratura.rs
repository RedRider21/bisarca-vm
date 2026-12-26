// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Impostazioni → OK con la cifratura dei dischi da cambiare: chiede la
//! password attuale, lavora con una barra di avanzamento, poi salva.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use gtk::prelude::*;
use gtk::{gio, glib};

use super::campi::Modello;
use crate::cifratura::{self, Chiavi, Piano, Richiesta};
use crate::config::Globale;
use crate::ui::util::tr;

fn avviso(padre: &gtk::Window, tipo: gtk::MessageType, testo: &str, poi: impl Fn() + 'static) {
    let d = gtk::MessageDialog::new(Some(padre), gtk::DialogFlags::MODAL, tipo, gtk::ButtonsType::Ok, testo);
    d.connect_response(move |d, _| {
        d.close();
        poi();
    });
    d.present();
}

pub fn prima_di_salvare(f: &gtk::Window, m: &Modello, glob: &Rc<RefCell<Globale>>, percorso: &Path, salva: Rc<dyn Fn()>) {
    let vm = m.borrow().clone();
    let gia = !cifratura::cifrati(&vm).is_empty();
    let password = Some(vm.nuova_cifratura.0.clone()).filter(|p| vm.cifra_dischi && !p.is_empty());
    if !vm.cifra_dischi && !gia {
        return salva();
    }
    let bit = if vm.cifrario.contains("256") {
        Some(256)
    } else if vm.cifrario.contains("128") {
        Some(128)
    } else {
        None
    };
    let r = Richiesta { attiva: vm.cifra_dischi, bit, password };
    let piano = match cifratura::prepara(&vm, &r, &glob.borrow()) {
        Ok(p) if p.vuoto() => return salva(),
        Ok(p) => p,
        Err(e) => return avviso(f, gtk::MessageType::Error, &tr(&e), || ()),
    };
    let (f2, m, glob, percorso) = (f.clone(), m.clone(), glob.clone(), percorso.to_path_buf());
    let (altre, nome) = (piano.altre.clone(), vm.nome.clone());
    let vai = move || {
        let f = f2.clone();
        crate::ui::password::chiedi(&f2, &nome, piano.da_aprire.clone(), move |chiavi| lavora(&f, m, glob, &percorso, piano, chiavi, salva));
    };
    if altre.is_empty() {
        return vai();
    }
    // cloni collegati: la base è comune, quindi anche la cifratura
    let testo = format!(
        "{}\n\n{}\n\n{}",
        tr("I dischi di questa macchina sono in parte condivisi con altre macchine (cloni collegati). La cifratura e la password cambieranno anche per:"),
        altre.iter().map(|a| format!("• {a}")).collect::<Vec<_>>().join("\n"),
        tr("Vuoi continuare?")
    );
    let d = gtk::MessageDialog::new(Some(f), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, &testo);
    d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
    d.add_button(&tr("Continua"), gtk::ResponseType::Accept);
    let vai = RefCell::new(Some(vai));
    d.connect_response(move |d, r| {
        // chiudere manda una seconda risposta: l'azione va presa prima
        let vai = vai.take().filter(|_| r == gtk::ResponseType::Accept);
        d.close();
        if let Some(vai) = vai {
            vai();
        }
    });
    d.present();
}

fn lavora(f: &gtk::Window, m: Modello, glob: Rc<RefCell<Globale>>, percorso: &Path, piano: Piano, chiavi: Chiavi, salva: Rc<dyn Fn()>) {
    let d = gtk::Window::builder().title(tr("Cifratura del disco")).transient_for(f).modal(true).resizable(false).deletable(false).default_width(420).build();
    d.add_css_class("bisarca");
    let v = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for g in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        g(v.upcast_ref(), 14);
    }
    let l = gtk::Label::new(Some(&tr("Aggiornamento della cifratura dei dischi in corso. Non spegnere il computer.")));
    l.set_wrap(true);
    l.set_xalign(0.0);
    v.append(&l);
    let barra = gtk::ProgressBar::new();
    barra.set_show_text(true);
    v.append(&barra);
    let annulla = gtk::Button::with_mnemonic(&tr("A_nnulla"));
    annulla.set_halign(gtk::Align::End);
    v.append(&annulla);
    d.set_child(Some(&v));
    d.connect_close_request(|_| glib::Propagation::Stop);

    let ferma = Arc::new(AtomicBool::new(false));
    let quanto = Arc::new(Mutex::new(0.0f64));
    {
        let ferma = ferma.clone();
        annulla.connect_clicked(move |b| {
            b.set_sensitive(false);
            ferma.store(true, Ordering::Relaxed);
        });
    }
    {
        let (q, barra) = (quanto.clone(), barra.downgrade());
        glib::timeout_add_local(std::time::Duration::from_millis(150), move || {
            let Some(b) = barra.upgrade() else { return glib::ControlFlow::Break };
            b.set_fraction(q.lock().unwrap().clamp(0.0, 1.0));
            glib::ControlFlow::Continue
        });
    }
    d.present();
    let (f, percorso) = (f.clone(), percorso.to_path_buf());
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || {
            let e = cifratura::esegui(&piano, &chiavi, &|x| *quanto.lock().unwrap() = x, &ferma)?;
            let lasciati = cifratura::applica(&percorso, &e)?;
            Ok::<_, String>((e, lasciati))
        })
        .await
        .unwrap_or_else(|_| Err("errore interno".into()));
        d.destroy();
        match r {
            Err(e) => avviso(&f, gtk::MessageType::Error, &format!("{}\n\n{}", tr("La cifratura dei dischi non è stata cambiata."), tr(&e)), || ()),
            Ok((e, lasciati)) => {
                cifratura::aggiorna_vm(&mut m.borrow_mut(), &e);
                cifratura::aggiorna_registro(&mut glob.borrow_mut(), &e);
                m.borrow_mut().nuova_cifratura = Default::default();
                if lasciati.is_empty() {
                    return salva();
                }
                let testo = format!(
                    "{}\n\n{}",
                    tr("La macchina ora usa la copia nuova dei dischi. I file originali, non cifrati, sono fuori dalla sua cartella e sono rimasti al loro posto: se non servono ad altri programmi, cancellali."),
                    lasciati.join("\n")
                );
                avviso(&f, gtk::MessageType::Warning, &testo, move || salva());
            }
        }
    });
}
