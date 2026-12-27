// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Sezioni "USB", "Cartelle condivise" e "Interfaccia utente".

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use super::campi::*;
use crate::caldo::Accesso;
use crate::ui::icone;
use crate::ui::util::tr;
use crate::vm::{CartellaCondivisa, ControllerUsb, FiltroUsb};

fn pulsante_icona(icona: &str, suggerimento: &str) -> gtk::Button {
    let b = gtk::Button::new();
    b.set_child(Some(&icone::immagine(icona, 16)));
    b.set_tooltip_text(Some(&tr(suggerimento)));
    b.add_css_class("flat");
    b
}

pub fn usb(m: &Modello, accesso: Accesso) -> Sezione {
    let u = m.borrow().usb.clone();
    let corpo = gtk::Box::new(gtk::Orientation::Vertical, 6);
    corpo.set_margin_start(10);
    corpo.set_margin_end(10);
    corpo.set_margin_bottom(8);
    let abil = casella("Abilita controller _USB", u.abilitato);
    corpo.append(&abil);
    let radio = gtk::Box::new(gtk::Orientation::Vertical, 4);
    radio.set_margin_start(20);
    let r1 = casella("Controller USB _1.1 (OHCI)", u.controller == ControllerUsb::Ohci);
    let r2 = casella("Controller USB _2.0 (OHCI + EHCI)", u.controller == ControllerUsb::Ehci);
    let r3 = casella("Controller USB _3.0 (xHCI)", u.controller == ControllerUsb::Xhci);
    r2.set_group(Some(&r1));
    r3.set_group(Some(&r1));
    for (r, c) in [(&r1, ControllerUsb::Ohci), (&r2, ControllerUsb::Ehci), (&r3, ControllerUsb::Xhci)] {
        radio.append(r);
        let m = m.clone();
        r.connect_toggled(move |b| {
            if b.is_active() {
                m.borrow_mut().usb.controller = c;
            }
        });
    }
    corpo.append(&radio);
    let lf = gtk::Label::with_mnemonic(&tr("_Filtri dispositivi USB"));
    lf.set_xalign(0.0);
    corpo.append(&lf);

    // elenco come VirtualBox: casella + nome; doppio clic = Modifica
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let lista = gtk::ListBox::new();
    lf.set_mnemonic_widget(Some(&lista));
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_child(Some(&lista));
    scorri.set_min_content_height(120);
    scorri.set_hexpand(true);
    scorri.add_css_class("riquadro");
    h.append(&scorri);
    let colonna = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let nuovo = pulsante_icona("apri", "Aggiunge un nuovo filtro USB con tutti i campi vuoti");
    let da_disp = gtk::MenuButton::new();
    da_disp.set_child(Some(&icone::immagine("sez-usb", 16)));
    da_disp.set_tooltip_text(Some(&tr("Aggiunge un nuovo filtro USB per uno dei dispositivi collegati al computer")));
    da_disp.add_css_class("flat");
    let modifica = pulsante_icona("modifica", "Modifica il filtro USB selezionato");
    let rimuovi = pulsante_icona("elimina", "Rimuove il filtro USB selezionato");
    let su = pulsante_icona("su", "Sposta in su il filtro USB selezionato");
    let giu = pulsante_icona("giu", "Sposta in giù il filtro USB selezionato");
    for b in [nuovo.upcast_ref::<gtk::Widget>(), da_disp.upcast_ref(), modifica.upcast_ref(), rimuovi.upcast_ref(), su.upcast_ref(), giu.upcast_ref()] {
        colonna.append(b);
    }
    h.append(&colonna);
    corpo.append(&h);

    // permesso di passare i dispositivi alle macchine (una volta sola)
    let permesso = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    permesso.append(&icone::immagine("avviso", 16));
    let testo_permesso = gtk::Label::new(Some(&tr("Bisarca VM non ha ancora il permesso di usare i dispositivi USB del computer: i filtri non possono passarli alle macchine.")));
    testo_permesso.set_wrap(true);
    testo_permesso.set_xalign(0.0);
    testo_permesso.set_hexpand(true);
    permesso.append(&testo_permesso);
    let concedi = gtk::Button::with_mnemonic(&tr("_Consenti l'accesso..."));
    concedi.set_tooltip_text(Some(&tr("Installa una regola di sistema (chiede la password di amministratore) che dà all'utente collegato l'accesso ai dispositivi USB, come il gruppo vboxusers di VirtualBox")));
    permesso.append(&concedi);
    permesso.set_visible(crate::usb::permesso_mancante());
    corpo.append(&permesso);
    {
        let (permesso, testo) = (permesso.clone(), testo_permesso.clone());
        concedi.connect_clicked(move |b| {
            b.set_sensitive(false);
            let (permesso, testo, b) = (permesso.clone(), testo.clone(), b.clone());
            glib::spawn_future_local(async move {
                let esito = gio::spawn_blocking(crate::usb::concedi_permesso).await.unwrap_or_else(|_| Err("errore interno".into()));
                b.set_sensitive(true);
                match esito {
                    Ok(()) if !crate::usb::permesso_mancante() => permesso.set_visible(false),
                    Ok(()) => testo.set_text(&tr("Regola installata, ma alcuni dispositivi non sono ancora accessibili: scollegali e ricollegali, oppure esci e rientra nella sessione.")),
                    Err(e) => testo.set_text(&format!("{} {e}", tr("Permesso non concesso:"))),
                }
            });
        });
    }

    let riempi: Rc<dyn Fn(Option<usize>)> = {
        let (m, lista) = (m.clone(), lista.clone());
        Rc::new(move |sel| {
            while let Some(r) = lista.row_at_index(0) {
                lista.remove(&r);
            }
            let filtri = m.borrow().usb.filtri.clone();
            for (i, f) in filtri.iter().enumerate() {
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                let c = gtk::CheckButton::new();
                c.set_active(f.attivo);
                let e = gtk::Label::new(Some(&f.nome));
                e.set_xalign(0.0);
                e.set_hexpand(true);
                r.append(&c);
                r.append(&e);
                {
                    let m = m.clone();
                    c.connect_toggled(move |c| m.borrow_mut().usb.filtri[i].attivo = c.is_active());
                }
                lista.append(&r);
            }
            if let Some(i) = sel {
                lista.select_row(lista.row_at_index(i as i32).as_ref());
            }
        })
    };
    riempi(None);
    {
        let (m, rf) = (m.clone(), riempi.clone());
        nuovo.connect_clicked(move |_| {
            // come VirtualBox: «Nuovo filtro N» col primo N libero, tutti i campi vuoti
            let nomi: Vec<String> = m.borrow().usb.filtri.iter().map(|f| f.nome.clone()).collect();
            let n = (1..).find(|n| !nomi.contains(&format!("{} {n}", tr("Nuovo filtro")))).unwrap_or(1);
            let i = nomi.len();
            m.borrow_mut().usb.filtri.push(FiltroUsb { nome: format!("{} {n}", tr("Nuovo filtro")), attivo: true, ..Default::default() });
            rf(Some(i));
        });
    }
    let apri_modifica: Rc<dyn Fn()> = {
        let (m, lista, rf) = (m.clone(), lista.clone(), riempi.clone());
        Rc::new(move || {
            let Some(r) = lista.selected_row() else { return };
            let i = r.index() as usize;
            let Some(f) = m.borrow().usb.filtri.get(i).cloned() else { return };
            let padre = lista.root().and_then(|w| w.downcast::<gtk::Window>().ok());
            let (m, rf) = (m.clone(), rf.clone());
            finestra_filtro(padre.as_ref(), f, move |nuovo| {
                if let Some(x) = m.borrow_mut().usb.filtri.get_mut(i) {
                    *x = nuovo;
                }
                rf(Some(i));
            });
        })
    };
    {
        let a = apri_modifica.clone();
        modifica.connect_clicked(move |_| a());
    }
    {
        let a = apri_modifica.clone();
        lista.connect_row_activated(move |_, _| a());
    }
    {
        let (modifica, rimuovi, su, giu) = (modifica.clone(), rimuovi.clone(), su.clone(), giu.clone());
        let aggiorna = move |l: &gtk::ListBox| {
            let sel = l.selected_row().map(|r| r.index());
            let n = l.observe_children().n_items() as i32;
            modifica.set_sensitive(sel.is_some());
            rimuovi.set_sensitive(sel.is_some());
            su.set_sensitive(sel.is_some_and(|i| i > 0));
            giu.set_sensitive(sel.is_some_and(|i| i + 1 < n));
        };
        aggiorna(&lista);
        lista.connect_selected_rows_changed(aggiorna);
    }
    // Il menu dei dispositivi si riempie al momento dell'apertura.
    let azioni = gio::SimpleActionGroup::new();
    let a = gio::SimpleAction::new("aggiungi", Some(glib::VariantTy::STRING));
    {
        let (m, rf) = (m.clone(), riempi.clone());
        a.connect_activate(move |_, p| {
            let Some(chiave) = p.and_then(|v| v.get::<String>()) else { return };
            if let Some(d) = crate::usb::collegati().into_iter().find(|d| d.id_qemu() == chiave) {
                let n = m.borrow().usb.filtri.len();
                m.borrow_mut().usb.filtri.push(d.filtro());
                rf(Some(n));
            }
        });
    }
    azioni.add_action(&a);
    da_disp.insert_action_group("usb", Some(&azioni));
    let aggiorna_menu = {
        let da_disp = da_disp.clone();
        move || {
            let menu = gio::Menu::new();
            let disp = crate::usb::collegati();
            if disp.is_empty() {
                menu.append(Some(&tr("<nessun dispositivo disponibile>")), None);
            }
            for d in disp {
                menu.append(Some(&d.descrizione().replace('_', "__")), Some(&format!("usb.aggiungi::{}", d.id_qemu())));
            }
            da_disp.set_menu_model(Some(&menu));
        }
    };
    aggiorna_menu();
    {
        // dispositivi inseriti mentre le Impostazioni sono aperte
        let aggiorna_menu = aggiorna_menu.clone();
        let tocco = gtk::GestureClick::new();
        tocco.set_propagation_phase(gtk::PropagationPhase::Capture);
        tocco.connect_pressed(move |_, _, _, _| aggiorna_menu());
        da_disp.add_controller(tocco);
    }
    {
        let (m, lista, rf) = (m.clone(), lista.clone(), riempi.clone());
        rimuovi.connect_clicked(move |_| {
            if let Some(r) = lista.selected_row() {
                let i = r.index() as usize;
                m.borrow_mut().usb.filtri.remove(i);
                let n = m.borrow().usb.filtri.len();
                rf(if n == 0 { None } else { Some(i.min(n - 1)) });
            }
        });
    }
    for (b, delta) in [(&su, -1i32), (&giu, 1)] {
        let (m, lista, rf) = (m.clone(), lista.clone(), riempi.clone());
        b.connect_clicked(move |_| {
            let Some(r) = lista.selected_row() else { return };
            let i = r.index();
            let j = i + delta;
            let n = m.borrow().usb.filtri.len() as i32;
            if j >= 0 && j < n {
                m.borrow_mut().usb.filtri.swap(i as usize, j as usize);
                rf(Some(j as usize));
            }
        });
    }

    let dip: Vec<gtk::Widget> = vec![radio.clone().upcast(), lf.upcast(), h.upcast(), permesso.upcast()];
    let attiva = move |on: bool| dip.iter().for_each(|w| w.set_sensitive(on));
    let radio2 = radio.clone();
    attiva(u.abilitato);
    if !accesso.pieno() {
        abil.set_sensitive(false);
        radio2.set_sensitive(false);
    }
    {
        let m = m.clone();
        abil.connect_toggled(move |c| {
            m.borrow_mut().usb.abilitato = c.is_active();
            attiva(c.is_active());
        });
    }
    Sezione { id: "usb", titolo: "USB", icona: "sez-usb", corpo: gruppo("USB", &corpo).upcast(), esperto: vec![], solo_esperto: false }
}

/// Finestra «Dettagli filtro USB», con i campi di VirtualBox 7.2.
fn finestra_filtro(padre: Option<&gtk::Window>, f: FiltroUsb, fatto: impl Fn(FiltroUsb) + 'static) {
    let d = gtk::Window::builder().title(tr("Dettagli filtro USB")).modal(true).default_width(380).resizable(false).build();
    d.add_css_class("bisarca");
    if let Some(p) = padre {
        d.set_transient_for(Some(p));
    }
    let g = griglia();
    let campi: Vec<(&str, gtk::Entry)> = vec![
        ("_Nome", campo_testo(&f.nome)),
        ("ID _venditore", campo_testo(&f.id_produttore)),
        ("ID p_rodotto", campo_testo(&f.id_prodotto)),
        ("_Revisione", campo_testo(&f.revisione)),
        ("Pr_oduttore", campo_testo(&f.produttore)),
        ("Pro_dotto", campo_testo(&f.prodotto)),
        ("Num. di _serie", campo_testo(&f.numero_serie)),
        ("Por_ta", campo_testo(&f.porta)),
    ];
    for (i, (etichetta, e)) in campi.iter().enumerate() {
        e.set_hexpand(true);
        e.set_width_chars(26);
        crate::ui::util::proteggi_campo(e);
        riga(&g, i as i32, etichetta, e);
    }
    campi[1].1.set_tooltip_text(Some(&tr("Codice esadecimale di 4 cifre (es. 046d); si possono usare elenchi a,b, intervalli a-b e *")));
    campi[2].1.set_tooltip_text(Some(&tr("Codice esadecimale di 4 cifre (es. c52b); si possono usare elenchi a,b, intervalli a-b e *")));
    const REMOTO: [&str; 3] = ["Qualsiasi", "Sì", "No"];
    let remoto = tendina(&REMOTO, Some(REMOTO.iter().position(|r| *r == f.remoto).unwrap_or(0)));
    riga(&g, campi.len() as i32, "R_emoto", &remoto);
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 6);
    radice.append(&g);
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.set_halign(gtk::Align::End);
    fondo.set_margin_end(10);
    fondo.set_margin_bottom(10);
    let annulla = gtk::Button::new();
    annulla.set_child(Some(&icona_testo("annulla", "_Annulla")));
    let ok = gtk::Button::new();
    ok.set_child(Some(&icona_testo("ok", "_OK")));
    fondo.append(&annulla);
    fondo.append(&ok);
    radice.append(&fondo);
    d.set_child(Some(&radice));
    d.set_default_widget(Some(&ok));
    for (_, e) in &campi {
        e.set_activates_default(true);
    }
    {
        let d = d.clone();
        annulla.connect_clicked(move |_| d.close());
    }
    {
        let d = d.clone();
        ok.connect_clicked(move |_| {
            let t = |i: usize| campi[i].1.text().trim().to_string();
            let remoto = match REMOTO[remoto.selected() as usize % 3] {
                "Qualsiasi" => String::new(),
                r => r.to_string(),
            };
            fatto(FiltroUsb {
                nome: t(0),
                attivo: f.attivo,
                id_produttore: t(1).to_lowercase(),
                id_prodotto: t(2).to_lowercase(),
                revisione: t(3).to_lowercase(),
                produttore: t(4),
                prodotto: t(5),
                numero_serie: t(6),
                porta: t(7),
                remoto,
            });
            d.close();
        });
    }
    let tasti = gtk::EventControllerKey::new();
    {
        let d = d.clone();
        tasti.connect_key_pressed(move |_, k, _, _| {
            if k == gtk::gdk::Key::Escape {
                d.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    d.add_controller(tasti);
    d.present();
}

/// Icona + testo con sottolineatura, come i pulsanti OK/Annulla di VirtualBox.
fn icona_testo(icona: &str, testo: &str) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    b.append(&icone::immagine(icona, 16));
    let l = gtk::Label::with_mnemonic(&tr(testo));
    b.append(&l);
    b
}

/// Finestra "Aggiungi/Modifica condivisione".
fn finestra_cartella(padre: Option<&gtk::Window>, accesa: bool, iniziale: Option<CartellaCondivisa>, fatto: impl Fn(CartellaCondivisa) + 'static) {
    let modifica = iniziale.is_some();
    let c = iniziale.unwrap_or_default();
    let d = gtk::Window::builder()
        .title(tr(if modifica { "Modifica condivisione" } else { "Aggiungi condivisione" }))
        .modal(true)
        .default_width(460)
        .build();
    d.add_css_class("bisarca");
    if let Some(p) = padre {
        d.set_transient_for(Some(p));
    }
    let g = griglia();
    let percorso = campo_testo(&c.percorso);
    let sfoglia = gtk::Button::new();
    sfoglia.set_child(Some(&icone::immagine("cartella", 16)));
    sfoglia.add_css_class("flat");
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    percorso.set_hexpand(true);
    h.append(&percorso);
    h.append(&sfoglia);
    riga(&g, 0, "_Percorso cartella:", &h);
    let nome = campo_testo(&c.nome);
    riga(&g, 1, "_Nome cartella:", &nome);
    let sola = casella("_Sola lettura", c.sola_lettura);
    g.attach(&sola, 1, 2, 1, 1);
    let auto = casella("_Montaggio automatico", c.montaggio_automatico);
    g.attach(&auto, 1, 3, 1, 1);
    let punto = campo_testo(&c.punto_di_montaggio);
    riga(&g, 4, "Punto di m_ontaggio:", &punto);
    // solo a macchina accesa: senza la spunta la cartella dura fino allo spegnimento
    let permanente = casella("_Rendi permanente", modifica && !c.di_passaggio);
    if accesa {
        g.attach(&permanente, 1, 5, 1, 1);
    }
    {
        // il nome segue il percorso finché non lo si scrive a mano
        let nome = nome.clone();
        let proposto = RefCell::new(nome.text().to_string());
        percorso.connect_changed(move |p| {
            if nome.text().is_empty() || (!modifica && nome.text() == *proposto.borrow()) {
                let n = std::path::Path::new(p.text().trim()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                proposto.replace(n.clone());
                nome.set_text(&n);
            }
        });
    }
    {
        let (percorso, d) = (percorso.clone(), d.clone());
        sfoglia.connect_clicked(move |_| {
            let fc = gtk::FileChooserNative::new(Some(&tr("Cartella da condividere")), Some(&d), gtk::FileChooserAction::SelectFolder, Some(&tr("_Scegli")), Some(&tr("_Annulla")));
            let percorso = percorso.clone();
            let tieni = Rc::new(RefCell::new(None::<gtk::FileChooserNative>));
            let t2 = tieni.clone();
            fc.connect_response(move |fc, r| {
                if r == gtk::ResponseType::Accept {
                    if let Some(p) = fc.file().and_then(|f| f.path()) {
                        percorso.set_text(&p.to_string_lossy());
                    }
                }
                t2.borrow_mut().take();
            });
            fc.show();
            *tieni.borrow_mut() = Some(fc);
        });
    }
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 6);
    radice.append(&g);
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.set_halign(gtk::Align::End);
    fondo.set_margin_end(10);
    fondo.set_margin_bottom(10);
    let annulla = gtk::Button::with_mnemonic(&tr("_Annulla"));
    let ok = gtk::Button::with_mnemonic(&tr("_OK"));
    fondo.append(&annulla);
    fondo.append(&ok);
    radice.append(&fondo);
    d.set_child(Some(&radice));
    {
        let d = d.clone();
        annulla.connect_clicked(move |_| d.close());
    }
    {
        let d2 = d.clone();
        ok.connect_clicked(move |_| {
            let p = percorso.text().trim().to_string();
            let n = nome.text().trim().to_string();
            if p.is_empty() || n.is_empty() {
                return;
            }
            fatto(CartellaCondivisa {
                nome: n,
                percorso: p,
                sola_lettura: sola.is_active(),
                montaggio_automatico: auto.is_active(),
                punto_di_montaggio: punto.text().trim().to_string(),
                di_passaggio: accesa && !permanente.is_active(),
                ..Default::default()
            });
            d2.close();
        });
    }
    d.present();
}

pub fn cartelle(m: &Modello, finestra: Rc<RefCell<Option<gtk::Window>>>, a: Accesso) -> Sezione {
    // riga dell'elenco → cartella (None = intestazione)
    let righe: Rc<RefCell<Vec<Option<usize>>>> = Rc::default();
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    h.set_margin_start(10);
    h.set_margin_end(10);
    h.set_margin_bottom(8);
    let tabella = gtk::Grid::new();
    tabella.set_column_spacing(14);
    tabella.set_row_spacing(3);
    let lista = gtk::ListBox::new();
    let v = gtk::Box::new(gtk::Orientation::Vertical, 0);
    v.append(&tabella);
    v.append(&lista);
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_child(Some(&v));
    scorri.set_min_content_height(120);
    scorri.set_hexpand(true);
    scorri.add_css_class("riquadro");
    h.append(&scorri);
    let colonna = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let aggiungi = pulsante_icona("apri", "Aggiunge una nuova cartella condivisa");
    let modifica = pulsante_icona("modifica", "Modifica la cartella condivisa selezionata");
    let rimuovi = pulsante_icona("elimina", "Rimuove la cartella condivisa selezionata");
    colonna.append(&aggiungi);
    colonna.append(&modifica);
    colonna.append(&rimuovi);
    h.append(&colonna);

    for (c, t) in ["Nome", "Percorso", "Accesso", "Montaggio automatico", "Su"].iter().enumerate() {
        let l = gtk::Label::new(Some(&tr(t)));
        l.add_css_class("intestazione-colonna");
        l.set_xalign(0.0);
        if c == 1 {
            l.set_hexpand(true);
        }
        tabella.attach(&l, c as i32, 0, 1, 1);
    }

    let riempi: Rc<dyn Fn()> = {
        let (m, lista, righe) = (m.clone(), lista.clone(), righe.clone());
        Rc::new(move || {
            while let Some(r) = lista.row_at_index(0) {
                lista.remove(&r);
            }
            righe.borrow_mut().clear();
            for di_passaggio in [false, true] {
                if di_passaggio && !a.accesa() {
                    break;
                }
            let intest = gtk::Label::new(Some(&tr(if di_passaggio { "Cartelle di passaggio" } else { "Cartelle della macchina" })));
            intest.set_xalign(0.0);
            intest.set_margin_start(16);
            let r0 = gtk::ListBoxRow::new();
            r0.set_child(Some(&intest));
            r0.set_selectable(false);
            r0.set_activatable(false);
            lista.append(&r0);
            righe.borrow_mut().push(None);
            for (i, c) in m.borrow().cartelle_condivise.iter().enumerate().filter(|(_, c)| c.di_passaggio == di_passaggio) {
                let g = gtk::Grid::new();
                g.set_column_spacing(14);
                g.set_margin_start(30);
                let campi = [
                    c.nome.clone(),
                    c.percorso.clone(),
                    tr(if c.sola_lettura { "Sola lettura" } else { "Completo" }),
                    tr(if c.montaggio_automatico { "Sì" } else { "" }),
                    c.punto_di_montaggio.clone(),
                ];
                for (i, t) in campi.iter().enumerate() {
                    let l = gtk::Label::new(Some(t));
                    l.set_xalign(0.0);
                    if i == 1 {
                        l.set_hexpand(true);
                        l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                    }
                    g.attach(&l, i as i32, 0, 1, 1);
                }
                lista.append(&g);
                righe.borrow_mut().push(Some(i));
            }
            }
        })
    };
    riempi();
    let indice = {
        let lista = lista.clone();
        move || lista.selected_row().and_then(|r| righe.borrow().get(r.index() as usize).copied().flatten())
    };
    {
        let (m, rf, f) = (m.clone(), riempi.clone(), finestra.clone());
        aggiungi.connect_clicked(move |_| {
            let (m, rf) = (m.clone(), rf.clone());
            finestra_cartella(f.borrow().as_ref(), a.accesa(), None, move |c| {
                m.borrow_mut().cartelle_condivise.push(c);
                rf();
            });
        });
    }
    {
        let (m, rf, f, ind) = (m.clone(), riempi.clone(), finestra.clone(), indice.clone());
        modifica.connect_clicked(move |_| {
            let Some(i) = ind() else { return };
            let attuale = m.borrow().cartelle_condivise.get(i).cloned();
            let (m, rf) = (m.clone(), rf.clone());
            finestra_cartella(f.borrow().as_ref(), a.accesa(), attuale, move |c| {
                m.borrow_mut().cartelle_condivise[i] = c;
                rf();
            });
        });
    }
    {
        let (m, rf) = (m.clone(), riempi.clone());
        rimuovi.connect_clicked(move |_| {
            if let Some(i) = indice() {
                m.borrow_mut().cartelle_condivise.remove(i);
                rf();
            }
        });
    }
    Sezione { id: "cartelle", titolo: "Cartelle condivise", icona: "sez-cartelle", corpo: gruppo("Cartelle condivise", &h).upcast(), esperto: vec![], solo_esperto: false }
}

const ASPETTO: [&str; 3] = ["Normale (finestra)", "Schermo intero", "Scalata"];

pub fn interfaccia(m: &Modello) -> Sezione {
    let i = m.borrow().interfaccia.clone();
    let corpo = gtk::Box::new(gtk::Orientation::Vertical, 8);
    corpo.set_margin_start(10);
    corpo.set_margin_end(10);
    corpo.set_margin_bottom(8);

    // Barra dei menu della finestra della VM: un pulsante per menu.
    let barra_menu = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    barra_menu.add_css_class("editor-barra");
    for (k, (nome, on)) in i.menu.iter().enumerate() {
        let b = gtk::ToggleButton::with_label(&tr(nome));
        b.set_active(*on);
        let m = m.clone();
        b.connect_toggled(move |b| m.borrow_mut().interfaccia.menu[k].1 = b.is_active());
        barra_menu.append(&b);
    }
    let spazio = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spazio.set_hexpand(true);
    barra_menu.append(&spazio);
    let mostra_menu = gtk::CheckButton::new();
    mostra_menu.set_active(i.barra_menu);
    mostra_menu.set_tooltip_text(Some(&tr("Mostra la barra dei menu")));
    {
        let m = m.clone();
        mostra_menu.connect_toggled(move |c| m.borrow_mut().interfaccia.barra_menu = c.is_active());
    }
    barra_menu.append(&mostra_menu);
    corpo.append(&barra_menu);

    let g = griglia();
    let aspetto = tendina_valore(&ASPETTO, &i.aspetto);
    riga(&g, 0, "_Aspetto", &aspetto);
    {
        let m = m.clone();
        aspetto.connect_selected_notify(move |d| m.borrow_mut().interfaccia.aspetto = valore_tendina(&ASPETTO, d));
    }
    riga_titolo(&g, 1, "Barra degli strumenti piccola");
    let mb1 = casella("Mostra a schermo _intero/trasparente", i.mini_barra_schermo_intero);
    g.attach(&mb1, 1, 1, 1, 1);
    let mb2 = casella("Mostra nella parte _alta dello schermo", i.mini_barra_in_alto);
    g.attach(&mb2, 1, 2, 1, 1);
    {
        let m = m.clone();
        mb1.connect_toggled(move |c| m.borrow_mut().interfaccia.mini_barra_schermo_intero = c.is_active());
    }
    {
        let m = m.clone();
        mb2.connect_toggled(move |c| m.borrow_mut().interfaccia.mini_barra_in_alto = c.is_active());
    }
    corpo.append(&g);

    // Barra di stato: indicatori attivabili.
    let barra_stato = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    barra_stato.add_css_class("editor-barra");
    let mostra_stato = gtk::CheckButton::new();
    mostra_stato.set_active(i.barra_stato);
    mostra_stato.set_tooltip_text(Some(&tr("Mostra la barra di stato")));
    {
        let m = m.clone();
        mostra_stato.connect_toggled(move |c| m.borrow_mut().interfaccia.barra_stato = c.is_active());
    }
    barra_stato.append(&mostra_stato);
    let spazio = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spazio.set_hexpand(true);
    barra_stato.append(&spazio);
    let icone_ind = [
        "disco", "cd", "floppy", "sez-audio", "sez-rete", "sez-usb", "sez-cartelle", "sez-schermo", "tab-risorse", "sez-sistema",
        "tab-dettagli", "sez-interfaccia",
    ];
    for (k, (nome, on)) in i.indicatori.iter().enumerate() {
        let b = gtk::ToggleButton::new();
        b.set_child(Some(&icone::immagine(icone_ind.get(k).copied().unwrap_or("sez-generale"), 16)));
        b.set_tooltip_text(Some(&tr(nome)));
        b.set_active(*on);
        b.add_css_class("flat");
        let m = m.clone();
        b.connect_toggled(move |b| m.borrow_mut().interfaccia.indicatori[k].1 = b.is_active());
        barra_stato.append(&b);
    }
    corpo.append(&barra_stato);
    Sezione { id: "interfaccia", titolo: "Interfaccia utente", icona: "sez-interfaccia", corpo: gruppo("Interfaccia utente", &corpo).upcast(), esperto: vec![], solo_esperto: true }
}
