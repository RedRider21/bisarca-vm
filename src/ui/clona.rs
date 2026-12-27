// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Finestra «Clona macchina virtuale» (Macchina → Clona, Ctrl+O), con le
//! stesse voci di VirtualBox 7.2: nome e percorso, tipo di clone, istantanee
//! (solo se la macchina ne ha), criterio degli indirizzi MAC, nomi dei dischi
//! e UUID hardware.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gtk::prelude::*;
use gtk::{gio, glib};

use super::icone;
use super::impostazioni::campi::{casella, tendina, tendina_percorso};
use super::util::tr;
use crate::clonazione::{self, CriterioMac, Opzioni, Quali, TipoClone, CRITERI_MAC};
use crate::config::Globale;
use crate::vm::Vm;

/// Gruppo con il titolo sopra e il riquadro sotto, come nei dialoghi Qt.
fn gruppo(titolo: &str, contenuto: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let t = gtk::Label::new(Some(&tr(titolo)));
    t.set_xalign(0.0);
    b.append(&t);
    let r = gtk::Box::new(gtk::Orientation::Vertical, 6);
    r.add_css_class("riquadro-clona");
    r.append(contenuto);
    r.set_vexpand(true);
    b.append(&r);
    b
}

fn etichetta(testo: &str, campo: &impl IsA<gtk::Widget>) -> gtk::Label {
    let l = gtk::Label::with_mnemonic(&tr(testo));
    l.set_xalign(1.0);
    l.set_mnemonic_widget(Some(campo));
    l
}

/// Apre la procedura per la macchina `vm` salvata in `percorso`, com'è adesso
/// o com'era in un'istantanea. `clonata`
/// riceve l'UUID del clone quando è pronto.
pub fn apri(padre: &gtk::Window, percorso: PathBuf, vm: Vm, istantanea: Option<String>, clonata: Rc<dyn Fn(String)>) {
    let glob = Globale::carica();
    let finestra = gtk::Window::builder()
        .title(tr("Clona macchina virtuale"))
        .transient_for(padre)
        .modal(true)
        .default_width(766)
        .default_height(409)
        .build();
    finestra.add_css_class("bisarca");
    finestra.add_css_class("procedura");
    let rif: Rc<RefCell<Option<gtk::Window>>> = Rc::new(RefCell::new(Some(finestra.clone())));

    // ---------- Nome e percorso della nuova macchina ----------
    let g = gtk::Grid::new();
    g.set_column_spacing(6);
    g.set_row_spacing(10);
    let nome = gtk::Entry::new();
    nome.set_text(&format!("{} {}", tr("Clone di"), vm.nome));
    nome.set_hexpand(true);
    nome.set_activates_default(true);
    g.attach(&etichetta("_Nome:", &nome), 0, 0, 1, 1);
    g.attach(&nome, 1, 0, 1, 1);
    let cartella = Rc::new(RefCell::new(glob.cartella_macchine.clone()));
    let controlla: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let percorso_campo = {
        let (c, ctl) = (cartella.clone(), controlla.clone());
        tendina_percorso(
            &glob.cartella_macchine.to_string_lossy(),
            true,
            glob.cartella_macchine.to_string_lossy().to_string(),
            rif.clone(),
            Rc::new(move |v| {
                *c.borrow_mut() = PathBuf::from(v);
                if let Some(f) = ctl.borrow().clone() {
                    f();
                }
            }),
        )
    };
    g.attach(&etichetta("_Percorso:", &percorso_campo), 0, 1, 1, 1);
    g.attach(&percorso_campo, 1, 1, 1, 1);
    let nome_percorso = gruppo("Nome e percorso della nuova macchina", &g);

    // ---------- Tipo di clone | Istantanee ----------
    let tipo = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let completo = casella("Clone com_pleto", true);
    let collegato = casella("C_lone collegato", false);
    collegato.set_group(Some(&completo));
    completo.set_tooltip_text(Some(&tr("Copia tutti i dischi fissi virtuali: il clone non dipende dalla macchina d'origine.")));
    collegato.set_tooltip_text(Some(&tr("Il clone usa i dischi della macchina d'origine come base e scrive solo le differenze: si crea subito e occupa poco spazio, ma la macchina d'origine deve restare disponibile.")));
    tipo.append(&completo);
    tipo.append(&collegato);
    let ist = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let corrente = casella("Stato corrente della _macchina", true);
    let tutto = casella("T_utto", false);
    tutto.set_group(Some(&corrente));
    ist.append(&corrente);
    let ramo = casella("Ramo corrente dell'albero delle _istantanee", false);
    ramo.set_group(Some(&corrente));
    // come VirtualBox: solo da un'istantanea da cui ne dipendono altre
    ramo.set_visible(istantanea.as_ref().and_then(|u| vm.istantanee.as_ref()?.trova(u)).is_some_and(|i| !i.figli.is_empty()));
    corrente.set_tooltip_text(Some(&tr("La nuova macchina rifletterà lo stato corrente della macchina originale e non avrà istantanee.")));
    ramo.set_tooltip_text(Some(&tr("La nuova macchina ripartirà dall'istantanea scelta e avrà lei e tutte quelle che ne dipendono.")));
    tutto.set_tooltip_text(Some(&tr("La nuova macchina rifletterà lo stato corrente della macchina di origine e avrà tutte le istantanee della macchina di origine.")));
    ist.append(&ramo);
    ist.append(&tutto);
    let riga2 = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    riga2.set_homogeneous(true);
    riga2.append(&gruppo("Tipo di clone", &tipo));
    let gruppo_ist = gruppo("Istantanee", &ist);
    // come VirtualBox: la scelta compare solo se la macchina ha istantanee
    gruppo_ist.set_visible(vm.istantanee.is_some());
    riga2.append(&gruppo_ist);

    // ---------- Opzioni d'installazione SO ----------
    let g3 = gtk::Grid::new();
    g3.set_column_spacing(6);
    g3.set_row_spacing(8);
    let mac = tendina(&CRITERI_MAC, Some(1));
    mac.set_hexpand(true);
    g3.attach(&etichetta("Criterio ind_irizzi MAC:", &mac), 0, 0, 1, 1);
    g3.attach(&mac, 1, 0, 1, 1);
    let l = gtk::Label::new(Some(&tr("Opzioni di installazione SO:")));
    l.set_xalign(1.0);
    g3.attach(&l, 0, 1, 1, 1);
    let nomi_dischi = casella("Mantieni i nomi dei _dischi", false);
    let uuid_hw = casella("Mantieni UUID hard_ware", false);
    g3.attach(&nomi_dischi, 1, 1, 1, 1);
    g3.attach(&uuid_hw, 1, 2, 1, 1);
    let opzioni = gruppo("Opzioni d'installazione SO", &g3);
    {
        // i dischi di un clone collegato sono differenziali: il nome non si sceglie
        let nd = nomi_dischi.clone();
        let gi = gruppo_ist.clone();
        collegato.connect_toggled(move |c| {
            nd.set_sensitive(!c.is_active());
            gi.set_sensitive(!c.is_active());
        });
    }

    let colonna = gtk::Box::new(gtk::Orientation::Vertical, 8);
    colonna.set_margin_start(6);
    colonna.set_margin_end(10);
    colonna.set_margin_top(8);
    colonna.set_margin_bottom(8);
    colonna.set_hexpand(true);
    colonna.append(&nome_percorso);
    colonna.append(&riga2);
    colonna.append(&opzioni);

    let illustrazione = gtk::Picture::new();
    if let Some(t) = icone::texture("clona-illustrazione", 367) {
        illustrazione.set_paintable(Some(&t));
    }
    illustrazione.set_can_shrink(true);
    illustrazione.set_size_request(145, 367);
    illustrazione.set_valign(gtk::Align::Fill);
    let centro = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    centro.append(&illustrazione);
    centro.append(&colonna);
    centro.set_vexpand(true);

    // ---------- fondo ----------
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.add_css_class("fondo-procedura");
    let aiuto = gtk::Button::with_mnemonic(&tr("_Aiuto"));
    fondo.append(&aiuto);
    let stato = gtk::Label::new(None);
    stato.set_hexpand(true);
    stato.set_xalign(1.0);
    stato.set_ellipsize(gtk::pango::EllipsizeMode::End);
    fondo.append(&stato);
    let barra = gtk::ProgressBar::new();
    barra.set_valign(gtk::Align::Center);
    barra.set_size_request(160, -1);
    barra.set_visible(false);
    fondo.append(&barra);
    let fine = gtk::Button::with_mnemonic(&tr("_Fine"));
    fine.add_css_class("predefinito");
    let annulla = gtk::Button::with_mnemonic(&tr("A_nnulla"));
    fondo.append(&fine);
    fondo.append(&annulla);
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    radice.append(&centro);
    radice.append(&fondo);
    finestra.set_child(Some(&radice));
    finestra.set_default_widget(Some(&fine));

    // nome valido = segno verde nel campo, come VirtualBox; altrimenti avviso
    let verifica: Rc<dyn Fn()> = {
        let (nome, cartella, fine) = (nome.clone(), cartella.clone(), fine.clone());
        Rc::new(move || {
            let errore = clonazione::errore_nome(&nome.text(), &cartella.borrow());
            let icona = icone::texture(if errore.is_some() { "avviso" } else { "ok" }, 12);
            nome.set_icon_from_paintable(gtk::EntryIconPosition::Secondary, icona.as_ref());
            nome.set_icon_tooltip_text(gtk::EntryIconPosition::Secondary, errore.as_deref().map(tr).as_deref());
            fine.set_sensitive(errore.is_none());
        })
    };
    *controlla.borrow_mut() = Some(verifica.clone());
    verifica();
    {
        let v = verifica.clone();
        nome.connect_changed(move |_| v());
    }
    {
        let f = finestra.clone();
        annulla.connect_clicked(move |_| f.close());
    }
    {
        let f = finestra.clone();
        aiuto.connect_clicked(move |_| crate::ui::finestra::apri_guida(&f, "file"));
    }
    {
        let tasti = gtk::EventControllerKey::new();
        let (f, annulla) = (finestra.clone(), annulla.clone());
        tasti.connect_key_pressed(move |_, k, _, _| {
            if k == gtk::gdk::Key::Escape && annulla.is_sensitive() {
                f.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        finestra.add_controller(tasti);
    }

    let primo = nome.clone();
    // ---------- Fine ----------
    {
        let f = finestra.clone();
        let controlli: Vec<gtk::Widget> = vec![colonna.clone().upcast(), fine.clone().upcast(), annulla.clone().upcast()];
        fine.connect_clicked(move |_| {
            let op = Opzioni {
                nome: nome.text().trim().to_string(),
                cartella: cartella.borrow().clone(),
                tipo: if collegato.is_active() { TipoClone::Collegato } else { TipoClone::Completo },
                quali: if tutto.is_active() && gruppo_ist.is_sensitive() { Quali::Tutto } else if ramo.is_active() && gruppo_ist.is_sensitive() { Quali::Ramo } else { Quali::Corrente },
                istantanea: istantanea.clone(),
                mac: match mac.selected() {
                    0 => CriterioMac::Tutti,
                    2 => CriterioMac::Nuovi,
                    _ => CriterioMac::SoloNat,
                },
                mantieni_nomi_dischi: nomi_dischi.is_active() && nomi_dischi.is_sensitive(),
                mantieni_uuid_hardware: uuid_hw.is_active(),
            };
            // si rilegge la macchina: lo stato può essere cambiato
            let attuale = crate::config::carica_vm(&percorso).unwrap_or_else(|_| vm.clone());
            let piano = match clonazione::prepara(&attuale, &percorso, &op, |p: &Path| crate::supporti::formato_qemu(p)) {
                Ok(p) => p,
                Err(e) => {
                    errore(&f, &tr(&e));
                    return;
                }
            };
            let (f2, controlli, stato, barra, clonata) = (f.clone(), controlli.clone(), stato.clone(), barra.clone(), clonata.clone());
            let mut piano = piano;
            super::password::chiedi(&f, &attuale.nome.clone(), piano.da_aprire.clone(), move |chiavi| {
                let f = f2;
                piano.chiavi = chiavi;
                for w in &controlli {
                    w.set_sensitive(false);
                }
                stato.set_text(&format!("{} «{}»...", tr("Clonazione della macchina virtuale"), attuale.nome));
                barra.set_fraction(0.0);
                barra.set_visible(true);
                let avanzamento = Arc::new(Mutex::new(0.0f64));
                {
                    let (a, barra, w) = (avanzamento.clone(), barra.clone(), f.downgrade());
                    glib::timeout_add_local(std::time::Duration::from_millis(150), move || {
                        if w.upgrade().is_none() || !barra.is_visible() {
                            return glib::ControlFlow::Break;
                        }
                        barra.set_fraction(*a.lock().unwrap());
                        glib::ControlFlow::Continue
                    });
                }
                let (f, controlli, stato, barra, clonata) = (f.clone(), controlli.clone(), stato.clone(), barra.clone(), clonata.clone());
                glib::spawn_future_local(async move {
                    let a = avanzamento.clone();
                    let (r, piano) = gio::spawn_blocking(move || {
                        let r = clonazione::esegui(&piano, &move |x| *a.lock().unwrap() = x);
                        (r, piano)
                    })
                    .await
                    .unwrap_or_else(|_| panic!("clonazione interrotta"));
                    let r = r.and_then(|_| {
                        let mut g = Globale::carica();
                        clonazione::registra(&mut g, &piano);
                        g.salva().map_err(|e| e.to_string())
                    });
                    barra.set_visible(false);
                    match r {
                        Ok(()) => {
                            f.close();
                            clonata(piano.vm.uuid.clone());
                        }
                        Err(e) => {
                            stato.set_text("");
                            for w in &controlli {
                                w.set_sensitive(true);
                            }
                            errore(&f, &format!("{}\n\n{e}", tr("Impossibile clonare la macchina virtuale.")));
                        }
                    }
                });
            });
        });
    }
    finestra.present();
    primo.grab_focus();
}

fn errore(padre: &gtk::Window, testo: &str) {
    let d = gtk::MessageDialog::new(Some(padre), gtk::DialogFlags::MODAL, gtk::MessageType::Error, gtk::ButtonsType::Ok, testo);
    d.connect_response(|d, _| d.close());
    d.present();
}
