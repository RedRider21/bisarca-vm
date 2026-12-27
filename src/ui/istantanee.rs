// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Scheda «Istantanee» del gestore, come in VirtualBox 7.2: l'albero con lo
//! «Stato attuale», sotto le Proprietà (Attributi e Informazioni) e le
//! domande per creare, ripristinare ed eliminare. La domanda e la barra di
//! avanzamento della creazione servono anche alla finestra della macchina.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::impostazioni::campi::schede;
use super::util::{dimensione, etichetta, proteggi_campo, tr};
use super::{dettagli, icone, icone_menu, password};
use crate::cifratura::Chiavi;
use crate::config::Globale;
use crate::istantanee::{self as nucleo, Avanzamento};
use crate::vm::{Istantanea, StatoVm, Vm};

const RIENTRO: i32 = 20;

fn accesa(vm: &Vm) -> bool {
    matches!(vm.stato, StatoVm::InEsecuzione | StatoVm::InPausa)
}

fn data(creata: i64) -> String {
    glib::DateTime::from_unix_local(creata).and_then(|d| d.format("%d/%m/%y %H:%M")).map(|s| s.to_string()).unwrap_or_default()
}

/// «27/12/26 13:31 (18 secondi fa)»; dopo un mese solo la data, come VirtualBox.
fn quando(creata: i64, adesso: i64) -> String {
    let s = (adesso - creata).max(0);
    let (n, uno, molti) = match s {
        0..=59 => (s, "secondo fa", "secondi fa"),
        60..=3599 => (s / 60, "minuto fa", "minuti fa"),
        3600..=86399 => (s / 3600, "ora fa", "ore fa"),
        _ => (s / 86400, "giorno fa", "giorni fa"),
    };
    if n > 30 && s >= 86400 {
        return data(creata);
    }
    format!("{} ({n} {})", data(creata), tr(if n == 1 { uno } else { molti }))
}

fn adesso() -> i64 {
    glib::DateTime::now_utc().map(|d| d.to_unix()).unwrap_or(0)
}

/// Una riga dell'albero: `uuid` None = lo stato attuale.
#[derive(Clone, Debug, PartialEq)]
struct Voce {
    uuid: Option<String>,
    livello: i32,
    figli: bool,
}

/// Le righe visibili. Lo stato attuale sta sotto l'istantanea corrente, dopo
/// le altre che ne dipendono; senza istantanee è l'unica riga.
fn voci(vm: &Vm, chiuse: &HashSet<String>) -> Vec<Voce> {
    fn scendi(i: &Istantanea, livello: i32, corrente: Option<&str>, chiuse: &HashSet<String>, v: &mut Vec<Voce>) {
        let mia = corrente == Some(i.uuid.as_str());
        v.push(Voce { uuid: Some(i.uuid.clone()), livello, figli: mia || !i.figli.is_empty() });
        if chiuse.contains(&i.uuid) {
            return;
        }
        i.figli.iter().for_each(|f| scendi(f, livello + 1, corrente, chiuse, v));
        if mia {
            v.push(Voce { uuid: None, livello: livello + 1, figli: false });
        }
    }
    let mut v = Vec::new();
    if let Some(r) = &vm.istantanee {
        scendi(r, 0, vm.istantanea_corrente.as_deref(), chiuse, &mut v);
    }
    if vm.istantanee.is_none() || vm.istantanea_corrente.is_none() {
        v.push(Voce { uuid: None, livello: 0, figli: false });
    }
    v
}

/// Che cosa si può fare con la riga scelta.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Puo {
    pub crea: bool,
    /// Elimina e Proprietà dell'istantanea scelta.
    pub elimina: bool,
    pub ripristina: bool,
    pub clona: bool,
}

pub struct Scheda {
    pub radice: gtk::Paned,
    lista: gtk::ListBox,
    colonna: gtk::SizeGroup,
    macchina: RefCell<Option<(PathBuf, Vm)>>,
    /// Ciò che è disegnato: se non cambia non si rifà niente.
    firma: RefCell<String>,
    righe: RefCell<Vec<Voce>>,
    date: RefCell<Vec<(gtk::Label, i64)>>,
    chiuse: RefCell<HashSet<String>>,
    scelta: RefCell<Option<String>>,
    riempiendo: Cell<bool>,
    proprieta: gtk::Notebook,
    nome: gtk::Entry,
    descrizione: gtk::TextView,
    miniatura: gtk::Button,
    annulla: gtk::Button,
    applica: gtk::Button,
    scritta_applica: gtk::Label,
    informazioni: gtk::Box,
    /// La scelta o la macchina sono cambiate (azioni e pulsanti da rivedere).
    cambiata: RefCell<Option<Rc<dyn Fn()>>>,
    ricarica: RefCell<Option<Rc<dyn Fn()>>>,
}

pub(super) fn pulsante(icona: &str, testo: &str) -> (gtk::Button, gtk::Label) {
    let b = gtk::Button::new();
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    h.append(&icone::immagine(icona, 16));
    let l = gtk::Label::with_mnemonic(&tr(testo));
    h.append(&l);
    b.set_child(Some(&h));
    (b, l)
}

impl Scheda {
    pub fn nuova() -> Rc<Scheda> {
        let lista = gtk::ListBox::new();
        lista.set_activate_on_single_click(false);
        let colonna = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let testa = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        testa.add_css_class("testa-istantanee");
        let (t_nome, t_creata) = (etichetta(&tr("Nome")), etichetta(&tr("Creata")));
        t_nome.set_hexpand(true);
        colonna.add_widget(&t_creata);
        testa.append(&t_nome);
        testa.append(&t_creata);
        let scorri = gtk::ScrolledWindow::new();
        scorri.set_vexpand(true);
        scorri.set_child(Some(&lista));
        let albero = gtk::Box::new(gtk::Orientation::Vertical, 0);
        albero.add_css_class("albero-istantanee");
        albero.append(&testa);
        albero.append(&scorri);

        // --- Attributi ---
        let nome = gtk::Entry::new();
        nome.set_hexpand(true);
        proteggi_campo(&nome);
        let descrizione = gtk::TextView::new();
        descrizione.set_wrap_mode(gtk::WrapMode::WordChar);
        descrizione.set_accepts_tab(false);
        proteggi_campo(&descrizione);
        let sd = gtk::ScrolledWindow::new();
        sd.add_css_class("riquadro");
        sd.set_vexpand(true);
        sd.set_child(Some(&descrizione));
        let voce = |t: &str, w: &gtk::Widget| {
            let l = gtk::Label::with_mnemonic(&tr(t));
            l.set_mnemonic_widget(Some(w));
            l.set_xalign(1.0);
            l.set_valign(gtk::Align::Start);
            l.set_margin_top(4);
            l
        };
        let miniatura = gtk::Button::new();
        miniatura.add_css_class("miniatura-istantanea");
        miniatura.set_valign(gtk::Align::Start);
        miniatura.set_tooltip_text(Some(&tr("Fai clic per ingrandire la schermata.")));
        let g = gtk::Grid::new();
        g.set_row_spacing(6);
        g.set_column_spacing(6);
        g.attach(&voce("_Nome:", nome.upcast_ref()), 0, 0, 1, 1);
        g.attach(&nome, 1, 0, 1, 1);
        g.attach(&miniatura, 2, 0, 1, 2);
        g.attach(&voce("_Descrizione:", descrizione.upcast_ref()), 0, 1, 1, 1);
        g.attach(&sd, 1, 1, 1, 1);
        let (annulla, _) = pulsante("annulla", "Ripristina");
        annulla.set_tooltip_text(Some(&tr("Ripristina le modifiche ai dettagli dell'istantanea attuale")));
        let (applica, scritta_applica) = pulsante("ok", "Applica");
        let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        fondo.set_halign(gtk::Align::End);
        fondo.append(&annulla);
        fondo.append(&applica);
        let attributi = gtk::Box::new(gtk::Orientation::Vertical, 6);
        for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
            f(attributi.upcast_ref(), 10);
        }
        attributi.append(&g);
        attributi.append(&fondo);

        let informazioni = gtk::Box::new(gtk::Orientation::Vertical, 10);
        informazioni.add_css_class("informazioni-istantanea");
        let si = gtk::ScrolledWindow::new();
        si.set_child(Some(&informazioni));
        let proprieta = schede(&[("_Attributi", attributi.upcast()), ("_Informazioni", si.upcast())]);
        proprieta.set_visible(Globale::carica().istantanee_proprieta);

        let radice = gtk::Paned::new(gtk::Orientation::Vertical);
        radice.add_css_class("strumento-rete");
        radice.set_wide_handle(true);
        radice.set_start_child(Some(&albero));
        radice.set_end_child(Some(&proprieta));
        radice.set_shrink_start_child(false);
        radice.set_shrink_end_child(false);
        radice.set_resize_end_child(false);

        let s = Rc::new(Scheda {
            radice,
            lista,
            colonna,
            macchina: RefCell::default(),
            firma: RefCell::default(),
            righe: RefCell::default(),
            date: RefCell::default(),
            chiuse: RefCell::default(),
            scelta: RefCell::default(),
            riempiendo: Cell::new(false),
            proprieta,
            nome,
            descrizione,
            miniatura,
            annulla,
            applica,
            scritta_applica,
            informazioni,
            cambiata: RefCell::default(),
            ricarica: RefCell::default(),
        });
        s.collega();
        s
    }

    pub fn quando_cambia(&self, cambiata: Rc<dyn Fn()>, ricarica: Rc<dyn Fn()>) {
        *self.cambiata.borrow_mut() = Some(cambiata);
        *self.ricarica.borrow_mut() = Some(ricarica);
    }

    fn collega(self: &Rc<Self>) {
        let con = |f: fn(&Rc<Scheda>)| {
            let d = Rc::downgrade(self);
            move || {
                if let Some(s) = d.upgrade() {
                    f(&s);
                }
            }
        };
        let f = con(|s| {
            if s.riempiendo.get() {
                return;
            }
            let Some(r) = s.lista.selected_row() else { return };
            let scelta = s.righe.borrow().get(r.index() as usize).and_then(|v| v.uuid.clone());
            if *s.scelta.borrow() != scelta {
                *s.scelta.borrow_mut() = scelta;
                s.scrivi_proprieta();
                s.avvisa();
            }
        });
        self.lista.connect_row_selected(move |_, _| f());
        let d = Rc::downgrade(self);
        self.lista.connect_row_activated(move |_, r| {
            if let Some(s) = d.upgrade() {
                s.apri_chiudi(r.index() as usize, None);
            }
        });
        let tasti = gtk::EventControllerKey::new();
        let d = Rc::downgrade(self);
        tasti.connect_key_pressed(move |_, k, _, _| {
            let Some((s, i)) = d.upgrade().and_then(|s| s.lista.selected_row().map(|r| (s.clone(), r.index() as usize))) else { return glib::Propagation::Proceed };
            match k {
                gdk::Key::Right => s.apri_chiudi(i, Some(true)),
                gdk::Key::Left => s.apri_chiudi(i, Some(false)),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.lista.add_controller(tasti);
        let destro = gtk::GestureClick::new();
        destro.set_button(3);
        let d = Rc::downgrade(self);
        destro.connect_pressed(move |g, _, x, y| {
            let Some(s) = d.upgrade() else { return };
            let Some(r) = s.lista.row_at_y(y as i32) else { return };
            g.set_state(gtk::EventSequenceState::Claimed);
            s.lista.select_row(Some(&r));
            let esperto = Globale::carica().modalita == crate::config::Modalita::Esperto;
            let modello = super::menu::contestuale_istantanea(s.scelta.borrow().is_some(), esperto);
            // agganciato alla finestra: lì ci sono le azioni e tutto lo spazio
            let Some(radice) = s.lista.root() else { return };
            let radice: gtk::Widget = radice.upcast();
            let (rx, ry) = s.lista.translate_coordinates(&radice, x, y).unwrap_or((x, y));
            let pop = icone_menu::contestuale(&radice, rx, ry, &modello);
            // il suggerimento della riga coprirebbe il menu
            r.set_has_tooltip(false);
            pop.connect_closed(move |_| r.set_has_tooltip(true));
        });
        self.lista.add_controller(destro);
        // la prima volta il riquadro prende metà dello spazio, come l'originale
        let (d, fatto) = (Rc::downgrade(self), Cell::new(false));
        self.proprieta.connect_map(move |_| {
            if fatto.replace(true) {
                return;
            }
            let d = d.clone();
            glib::idle_add_local_once(move || {
                if let Some(s) = d.upgrade() {
                    s.radice.set_position(s.radice.height() * 52 / 100);
                }
            });
        });

        let f = con(|s| s.testi_cambiati());
        self.nome.connect_changed(move |_| f());
        let f = con(|s| s.testi_cambiati());
        self.descrizione.buffer().connect_changed(move |_| f());
        let f = con(|s| s.scrivi_attributi());
        self.annulla.connect_clicked(move |_| f());
        let f = con(|s| s.applica());
        self.applica.connect_clicked(move |_| f());
        let a = self.applica.clone();
        self.nome.connect_activate(move |_| {
            if a.is_sensitive() {
                a.emit_clicked();
            }
        });
        let f = con(|s| s.ingrandisci());
        self.miniatura.connect_clicked(move |_| f());
        let d = Rc::downgrade(self);
        glib::timeout_add_seconds_local(5, move || match d.upgrade() {
            Some(s) => {
                if s.lista.is_mapped() {
                    let ora = adesso();
                    s.date.borrow().iter().for_each(|(l, t)| l.set_text(&quando(*t, ora)));
                }
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }

    fn avvisa(&self) {
        let f = self.cambiata.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    fn rileggi(&self) {
        let f = self.ricarica.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    fn finestra(&self) -> Option<gtk::Window> {
        self.radice.root().and_downcast()
    }

    /// La macchina scelta nell'elenco (None = nessuna, o più di una).
    pub fn imposta(self: &Rc<Self>, m: Option<(PathBuf, Vm)>) {
        let altra = m.as_ref().map(|(p, _)| p) != self.macchina.borrow().as_ref().map(|(p, _)| p);
        let firma = m
            .as_ref()
            .map(|(p, v)| format!("{}\n{:?}\n{}", p.display(), v.stato, serde_json::to_string(v).unwrap_or_default()))
            .unwrap_or_default();
        if firma == *self.firma.borrow() {
            return;
        }
        *self.firma.borrow_mut() = firma;
        *self.macchina.borrow_mut() = m;
        // quello che si sta scrivendo resta, se la macchina è la stessa
        let scritto = (!altra && self.annulla.is_sensitive()).then(|| self.testi());
        let prima = self.scelta.borrow().clone();
        if altra {
            *self.scelta.borrow_mut() = None;
        }
        self.riempi();
        self.scrivi_proprieta();
        if let Some((n, d)) = scritto.filter(|_| prima == *self.scelta.borrow()) {
            self.nome.set_text(&n);
            self.descrizione.buffer().set_text(&d);
        }
    }

    fn con_vm<T>(&self, f: impl FnOnce(&Path, &Vm) -> T) -> Option<T> {
        self.macchina.borrow().as_ref().map(|(p, v)| f(p, v))
    }

    /// L'istantanea scelta (None = lo stato attuale).
    pub fn scelta(&self) -> Option<String> {
        self.scelta.borrow().clone()
    }

    pub fn puo(&self) -> Puo {
        let ist = self.scelta.borrow().is_some();
        self.con_vm(|_, vm| Puo { crea: !ist, elimina: ist, ripristina: ist && !accesa(vm), clona: true }).unwrap_or_default()
    }

    fn riempi(self: &Rc<Self>) {
        self.riempiendo.set(true);
        while let Some(r) = self.lista.first_child() {
            self.lista.remove(&r);
        }
        self.date.borrow_mut().clear();
        self.righe.borrow_mut().clear();
        let ora = adesso();
        self.con_vm(|_, vm| {
            let modificata = nucleo::modificata(vm);
            let righe = voci(vm, &self.chiuse.borrow());
            for v in &righe {
                let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                h.set_margin_start(3 + RIENTRO * v.livello);
                let freccia = gtk::Image::new();
                freccia.set_pixel_size(16);
                freccia.set_size_request(16, 16);
                if v.figli {
                    let chiusa = v.uuid.as_ref().is_some_and(|u| self.chiuse.borrow().contains(u));
                    freccia.set_icon_name(Some(if chiusa { "pan-end-symbolic" } else { "pan-down-symbolic" }));
                    let clic = gtk::GestureClick::new();
                    let (d, u) = (Rc::downgrade(self), v.uuid.clone());
                    clic.connect_pressed(move |g, _, _, _| {
                        g.set_state(gtk::EventSequenceState::Claimed);
                        let Some(s) = d.upgrade() else { return };
                        let i = s.righe.borrow().iter().position(|x| x.uuid == u);
                        if let Some(i) = i {
                            // la riga non può sparire mentre gestisce il suo clic
                            glib::idle_add_local_once(move || s.apri_chiudi(i, None));
                        }
                    });
                    freccia.add_controller(clic);
                }
                h.append(&freccia);
                let i = v.uuid.as_deref().and_then(|u| vm.istantanee.as_ref()?.trova(u));
                let sicuro = |t: &str| glib::markup_escape_text(t).to_string();
                let (icona, testo, grassetto, spiega) = match i {
                    Some(i) => (
                        if i.online { "istantanea-accesa" } else { "istantanea-spenta" },
                        i.nome.clone(),
                        vm.istantanea_corrente.as_ref() == Some(&i.uuid),
                        format!(
                            "<b>{}</b> ({})\n{} {}{}{}",
                            sicuro(&i.nome),
                            tr(if i.online { "in linea" } else { "non in linea" }),
                            tr("Creata il"),
                            data(i.creata),
                            if i.interrotta { format!("\n\n{}", tr("L'eliminazione si è interrotta a metà: si può solo ripeterla.")) } else { String::new() },
                            if i.descrizione.trim().is_empty() { String::new() } else { format!("\n\n{}", sicuro(i.descrizione.trim())) }
                        ),
                    ),
                    None => {
                        let t = tr(if modificata { "Stato attuale (modificato)" } else { "Stato attuale" });
                        let nota = match (modificata, vm.istantanee.is_some()) {
                            (true, _) => tr("Lo stato attuale è diverso da quello memorizzato nell'istantanea corrente."),
                            (_, true) => tr("Lo stato attuale è identico a quello memorizzato nell'istantanea corrente."),
                            _ => String::new(),
                        };
                        let spiega = format!("<b>{t}</b>\n{}{}{nota}", tr(vm.stato.etichetta()), if nota.is_empty() { "" } else { "\n\n" });
                        (vm.stato.icona(), t, true, spiega)
                    }
                };
                h.append(&icone::immagine(icona, 16));
                let n = etichetta(&testo);
                n.set_hexpand(true);
                n.set_ellipsize(gtk::pango::EllipsizeMode::End);
                if grassetto {
                    n.add_css_class("corrente");
                }
                h.append(&n);
                let l = etichetta(&i.map(|i| quando(i.creata, ora)).unwrap_or_default());
                l.add_css_class("data");
                self.colonna.add_widget(&l);
                h.append(&l);
                if let Some(i) = i {
                    self.date.borrow_mut().push((l, i.creata));
                }
                let r = gtk::ListBoxRow::new();
                r.set_child(Some(&h));
                r.set_tooltip_markup(Some(&spiega));
                self.lista.append(&r);
            }
            *self.righe.borrow_mut() = righe;
        });
        // se la riga scelta non c'è più: lo stato attuale, o l'istantanea che lo nasconde
        let righe = self.righe.borrow().clone();
        let posto = righe.iter().position(|v| v.uuid == *self.scelta.borrow());
        let posto = posto.or_else(|| righe.iter().position(|v| v.uuid.is_none())).unwrap_or(0);
        *self.scelta.borrow_mut() = righe.get(posto).and_then(|v| v.uuid.clone());
        self.lista.select_row(self.lista.row_at_index(posto as i32).as_ref());
        self.riempiendo.set(false);
    }

    /// Apre o chiude un ramo (`si` None = il contrario di adesso).
    fn apri_chiudi(self: &Rc<Self>, i: usize, si: Option<bool>) {
        let Some(Voce { uuid: Some(u), figli: true, .. }) = self.righe.borrow().get(i).cloned() else { return };
        let aperta = !self.chiuse.borrow().contains(&u);
        let apri = si.unwrap_or(!aperta);
        if apri == aperta {
            return;
        }
        if apri {
            self.chiuse.borrow_mut().remove(&u);
        } else {
            self.chiuse.borrow_mut().insert(u.clone());
        }
        let prima = self.scelta.borrow().clone();
        let nascosta = !apri && !self.con_vm(|_, vm| voci(vm, &self.chiuse.borrow()).iter().any(|v| v.uuid == prima)).unwrap_or(true);
        if nascosta {
            *self.scelta.borrow_mut() = Some(u);
        }
        self.riempi();
        if nascosta {
            self.scrivi_proprieta();
            self.avvisa();
        }
        if let Some(r) = self.lista.selected_row() {
            r.grab_focus();
        }
    }

    // ------------------------------------------------------------ Proprietà

    pub fn mostra_proprieta(self: &Rc<Self>, si: bool) {
        self.proprieta.set_visible(si);
        let mut g = Globale::carica();
        g.istantanee_proprieta = si;
        if let Err(e) = g.salva() {
            eprintln!("bisarca: {e}");
        }
        if si {
            self.scrivi_proprieta();
        }
    }

    fn testi(&self) -> (String, String) {
        let b = self.descrizione.buffer();
        (self.nome.text().to_string(), b.text(&b.start_iter(), &b.end_iter(), false).to_string())
    }

    fn testi_salvati(&self) -> (String, String) {
        let u = self.scelta.borrow().clone();
        self.con_vm(|_, vm| u.and_then(|u| vm.istantanee.as_ref()?.trova(&u)).map(|i| (i.nome.clone(), i.descrizione.clone()))).flatten().unwrap_or_default()
    }

    fn testi_cambiati(&self) {
        let (adesso, prima) = (self.testi(), self.testi_salvati());
        let diversi = adesso != prima;
        self.annulla.set_sensitive(diversi);
        self.applica.set_sensitive(diversi && !adesso.0.trim().is_empty());
    }

    fn scrivi_attributi(&self) {
        let (n, d) = self.testi_salvati();
        self.nome.set_text(&n);
        self.descrizione.buffer().set_text(&d);
        self.testi_cambiati();
    }

    fn miniatura_di(&self) -> Option<PathBuf> {
        let u = self.scelta.borrow().clone()?;
        self.con_vm(|p, vm| nucleo::accessorio(vm, p, &u, "png")).filter(|f| f.is_file())
    }

    fn scrivi_proprieta(&self) {
        if !self.proprieta.is_visible() {
            return;
        }
        let attuale = self.scelta.borrow().is_none();
        self.proprieta.set_sensitive(self.macchina.borrow().is_some());
        self.nome.set_placeholder_text(Some(&tr(if attuale { "Digita un nome per la nuova istantanea..." } else { "Digita un nome per questa istantanea..." })));
        self.scritta_applica.set_label(&tr(if attuale { "Crea" } else { "Applica" }));
        self.applica.set_tooltip_text(Some(&tr(if attuale { "Crea un'istantanea dello stato corrente della macchina" } else { "Applica le modifiche ai dettagli dell'istantanea attuale" })));
        self.scrivi_attributi();
        let foto = self.miniatura_di().and_then(|f| gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(f, 180, 180, true).ok());
        self.miniatura.set_visible(foto.is_some());
        if let Some(p) = foto {
            self.miniatura.set_child(Some(&gtk::Picture::for_paintable(&gdk::Texture::for_pixbuf(&p))));
        }
        super::util::svuota(&self.informazioni);
        let u = self.scelta.borrow().clone();
        self.con_vm(|p, vm| {
            let Some(allora) = u.as_ref().map_or(Some(vm), |u| vm.istantanee.as_ref()?.trova(u)?.macchina.as_deref()) else { return };
            // il nome e la descrizione non fanno parte dell'istantanea
            let allora = Vm { nome: vm.nome.clone(), gruppo: vm.gruppo.clone(), descrizione: vm.descrizione.clone(), ..allora.clone() };
            for w in dettagli::informazioni(&allora, vm, p, &Globale::carica()) {
                self.informazioni.append(&w);
            }
        });
    }

    fn applica(self: &Rc<Self>) {
        let (n, d) = self.testi();
        let Some(padre) = self.finestra() else { return };
        let Some((percorso, vm)) = self.macchina.borrow().clone() else { return };
        let Some(u) = self.scelta() else {
            self.scrivi_attributi();
            return self.esegui_creazione(&padre, percorso, vm, n, d);
        };
        if let Err(e) = nucleo::cambia_testi(&percorso, &u, &n, &d) {
            errore(&padre, &format!("{}\n\n{e}", tr("Impossibile modificare l'istantanea.")));
        }
        // salvati: non sono più modifiche in corso
        self.annulla.set_sensitive(false);
        self.rileggi();
    }

    fn ingrandisci(&self) {
        let Some(t) = self.miniatura_di().and_then(|f| gdk::Texture::from_filename(f).ok()) else { return };
        let w = gtk::Window::builder().title(self.testi_salvati().0).default_width(t.width().min(1100)).default_height(t.height().min(700)).build();
        w.add_css_class("bisarca");
        w.set_transient_for(self.finestra().as_ref());
        w.set_child(Some(&gtk::Picture::for_paintable(&t)));
        chiudi_con_esc(&w);
        w.present();
    }

    // ------------------------------------------------------------ comandi

    fn esegui_creazione(self: &Rc<Self>, padre: &gtk::Window, percorso: PathBuf, vm: Vm, nome: String, descr: String) {
        let s = self.clone();
        crea(padre, percorso, vm, nome, descr, move |_| s.rileggi());
    }

    pub fn crea(self: &Rc<Self>) {
        let (Some(padre), Some((percorso, vm))) = (self.finestra(), self.macchina.borrow().clone()) else { return };
        let s = self.clone();
        chiedi_nome(&padre, &vm.clone(), move |padre, nome, descr| s.esegui_creazione(padre, percorso, vm, nome, descr));
    }

    fn bersaglio(&self) -> Option<(gtk::Window, PathBuf, Vm, Istantanea)> {
        let u = self.scelta()?;
        let (p, vm) = self.macchina.borrow().clone()?;
        let i = vm.istantanee.as_ref()?.trova(&u)?.clone();
        Some((self.finestra()?, p, vm, i))
    }

    pub fn elimina(self: &Rc<Self>) {
        let Some((padre, percorso, vm, i)) = self.bersaglio() else { return };
        let piano = match nucleo::prepara_eliminazione(&vm, &i.uuid) {
            Ok(p) => p,
            Err(e) => return errore(&padre, &e),
        };
        let nome = glib::markup_escape_text(&i.nome);
        let testo = format!(
            "{}\n\n{} <b>{nome}</b>?",
            tr("Eliminando un'istantanea, le informazioni di stato in essa memorizzate andranno perse, e i dati su disco sparsi sui diversi file immagine creati da Bisarca VM insieme all'istantanea saranno riuniti in un singolo file. Tale processo può risultare lungo, e le informazioni nell'istantanea non possono essere ripristinate."),
            tr("Sei sicuro di voler eliminare l'istantanea selezionata"),
        );
        let s = self.clone();
        domanda(&padre.clone(), &testo, "Elimina", None, move |_| {
            let (s2, padre2) = (s.clone(), padre.clone());
            let nome_vm = vm.nome.clone();
            let da_aprire = piano.da_aprire.clone();
            let avanti = move || {
                password::chiedi(&padre2.clone(), &nome_vm, da_aprire, move |chiavi| {
                    let u = i.uuid.clone();
                    lavora(&padre2.clone(), &format!("{} «{}»...", tr("Eliminazione dell'istantanea"), i.nome), None, move |av| nucleo::elimina(&percorso, &u, &chiavi, av), move |r| {
                        s2.rileggi();
                        if let Err(e) = r {
                            errore(&padre2, &format!("{} «{}».\n\n{e}", tr("Impossibile eliminare l'istantanea"), i.nome));
                        }
                    });
                });
            };
            let Some((disco, serve, libero)) = &piano.spazio else { return avanti() };
            let disco = glib::markup_escape_text(&Path::new(disco).file_name().unwrap_or_default().to_string_lossy()).to_string();
            let testo = format!(
                "{} <b>{nome}</b> {} <b>{disco}</b> {} {}, {} {} {}\n\n{}",
                tr("L'eliminazione dell'istantanea"),
                tr("richiederà temporaneamente altro spazio su disco. Nel peggiore dei casi la dimensione dell'immagine"),
                tr("crescerà di"),
                dimensione(*serve),
                tr("ma sul filesystem ci sono solo"),
                dimensione(*libero),
                tr("liberi."),
                tr("Puoi continuare con l'eliminazione dell'istantanea a tuo rischio.")
            );
            domanda(&padre, &testo, "Elimina", None, move |_| avanti());
        });
    }

    pub fn ripristina(self: &Rc<Self>) {
        let Some((padre, percorso, vm, i)) = self.bersaglio() else { return };
        let nome = glib::markup_escape_text(&i.nome).to_string();
        // senza niente da perdere non c'è niente da mettere al sicuro
        let da_perdere = nucleo::modificata(&vm) || vm.stato == StatoVm::Salvata;
        let testo = if da_perdere {
            format!(
                "{} <b>{nome}</b>.\n\n{}",
                tr("Stai per ripristinare l'istantanea"),
                tr("Puoi creare subito un'istantanea dello stato corrente della macchina marcando la casella seguente; se non lo fai, lo stato corrente della macchina sarà perso definitivamente. Desideri continuare?")
            )
        } else {
            format!("{} <b>{nome}</b>?", tr("Sei sicuro di voler ripristinare l'istantanea"))
        };
        let s = self.clone();
        let casella = da_perdere.then_some("Crea un'istantanea dello stato corrente della macchina");
        domanda(&padre.clone(), &testo, "Ripristina", casella, move |prima| {
            let (p2, vm2) = (percorso.clone(), vm.clone());
            let avanti = {
                let (s, padre) = (s.clone(), padre.clone());
                move || esegui_ripristino(&padre, percorso, &vm, &i, move |_| s.rileggi())
            };
            if !prima {
                return avanti();
            }
            // come VirtualBox: prima si chiede il nome, poi si ripristina
            let s = s.clone();
            chiedi_nome(&padre, &vm2.clone(), move |padre, nome, descr| {
                crea(padre, p2, vm2, nome, descr, move |ok| {
                    s.rileggi();
                    if ok {
                        avanti();
                    }
                });
            });
        });
    }
}

/// Chiede le password se servono e ripristina; `poi(true)` se è riuscito.
fn esegui_ripristino(padre: &gtk::Window, percorso: PathBuf, vm: &Vm, i: &Istantanea, poi: impl FnOnce(bool) + 'static) {
    let da_aprire = i.macchina.as_deref().map(nucleo::da_aprire).unwrap_or_default();
    let (padre2, i) = (padre.clone(), i.clone());
    password::chiedi(padre, &vm.nome, da_aprire, move |chiavi| {
        let u = i.uuid.clone();
        lavora(&padre2.clone(), &format!("{} «{}»...", tr("Ripristino dell'istantanea"), i.nome), None, move |_| nucleo::ripristina(&percorso, &u, &chiavi), move |r| {
            poi(r.is_ok());
            if let Err(e) = r {
                errore(&padre2, &format!("{} «{}».\n\n{e}", tr("Impossibile ripristinare l'istantanea"), i.nome));
            }
        });
    });
}

/// Crea l'istantanea con la barra di avanzamento; `poi(true)` se è riuscita.
pub fn crea(padre: &gtk::Window, percorso: PathBuf, vm: Vm, nome: String, descr: String, poi: impl FnOnce(bool) + 'static) {
    // a macchina accesa la password ce l'ha già QEMU
    let da_aprire = if accesa(&vm) { Vec::new() } else { nucleo::da_aprire(&vm) };
    let padre2 = padre.clone();
    password::chiedi(padre, &vm.nome, da_aprire, move |chiavi: Chiavi| {
        let n = nome.clone();
        lavora(&padre2.clone(), &format!("{} «{n}»...", tr("Creazione dell'istantanea")), None, move |av| nucleo::crea(&percorso, &nome, &descr, &chiavi, av), move |r| {
            poi(r.is_ok());
            if let Err(e) = r {
                errore(&padre2, &format!("{} «{n}».\n\n{e}", tr("Impossibile creare l'istantanea")));
            }
        });
    });
}

pub fn errore(padre: &gtk::Window, testo: &str) {
    let d = gtk::MessageDialog::new(Some(padre), gtk::DialogFlags::MODAL, gtk::MessageType::Error, gtk::ButtonsType::Ok, testo);
    d.connect_response(|d, _| d.close());
    d.present();
}

/// Domanda con Annulla e `si`; `poi` riceve la casella e si chiama solo col sì.
pub(super) fn domanda(padre: &gtk::Window, markup: &str, si: &str, casella: Option<&str>, poi: impl FnOnce(bool) + 'static) {
    let d = gtk::MessageDialog::new(Some(padre), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, "");
    d.set_markup(markup);
    let c = casella.map(|t| {
        let c = gtk::CheckButton::with_label(&tr(t));
        c.set_active(true);
        c.set_margin_start(12);
        d.message_area().downcast::<gtk::Box>().unwrap().append(&c);
        c
    });
    d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
    d.add_button(&tr(si), gtk::ResponseType::Accept);
    d.set_default_response(gtk::ResponseType::Accept);
    let poi = Cell::new(Some(poi));
    d.connect_response(move |d, r| {
        // si prende prima: close() richiama questa stessa funzione
        let f = if r == gtk::ResponseType::Accept { poi.take() } else { None };
        d.close();
        if let Some(f) = f {
            f(c.as_ref().is_some_and(|c| c.is_active()));
        }
    });
    d.present();
    if let Some(b) = d.widget_for_response(gtk::ResponseType::Accept) {
        b.grab_focus();
    }
}

pub(super) fn chiudi_con_esc(w: &gtk::Window) {
    let tasti = gtk::EventControllerKey::new();
    let d = w.downgrade();
    tasti.connect_key_pressed(move |_, k, _, _| {
        if let (gdk::Key::Escape, Some(w)) = (k, d.upgrade()) {
            w.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    w.add_controller(tasti);
}

/// «Crea istantanea della macchina virtuale»: nome e descrizione.
pub fn chiedi_nome(padre: &gtk::Window, vm: &Vm, poi: impl FnOnce(&gtk::Window, String, String) + 'static) {
    let d = gtk::Window::builder().title(tr("Crea istantanea della macchina virtuale")).transient_for(padre).modal(true).default_width(324).default_height(354).build();
    d.add_css_class("bisarca");
    let corpo = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let icona = icone::immagine(vm.tipo().icona, 32);
    icona.set_valign(gtk::Align::Start);
    corpo.append(&icona);
    let campi = gtk::Box::new(gtk::Orientation::Vertical, 4);
    campi.set_hexpand(true);
    let voce = |t: &str, w: &gtk::Widget| {
        let l = gtk::Label::with_mnemonic(&tr(t));
        l.set_mnemonic_widget(Some(w));
        l.set_xalign(0.0);
        l
    };
    let nome = gtk::Entry::new();
    nome.set_text(&nucleo::nome_proposto(vm, &tr("Istantanea")));
    let descr = gtk::TextView::new();
    descr.set_wrap_mode(gtk::WrapMode::WordChar);
    descr.set_accepts_tab(false);
    let sd = gtk::ScrolledWindow::new();
    sd.add_css_class("riquadro");
    sd.set_vexpand(true);
    sd.set_child(Some(&descr));
    campi.append(&voce("_Nome dell'istantanea", nome.upcast_ref()));
    campi.append(&nome);
    let l = voce("_Descrizione dell'istantanea", descr.upcast_ref());
    l.set_margin_top(10);
    campi.append(&l);
    campi.append(&sd);
    corpo.append(&campi);
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let (aiuto, _) = pulsante("aiuto", "_Aiuto");
    let (annulla, _) = pulsante("annulla", "A_nnulla");
    let (ok, _) = pulsante("ok", "_Ok");
    ok.add_css_class("predefinito");
    let vuoto = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    vuoto.set_hexpand(true);
    fondo.append(&aiuto);
    fondo.append(&vuoto);
    fondo.append(&annulla);
    fondo.append(&ok);
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        f(radice.upcast_ref(), 11);
    }
    corpo.set_vexpand(true);
    radice.append(&corpo);
    radice.append(&fondo);
    d.set_child(Some(&radice));
    d.set_default_widget(Some(&ok));
    nome.set_activates_default(true);
    chiudi_con_esc(&d);
    {
        let ok = ok.clone();
        nome.connect_changed(move |n| ok.set_sensitive(!n.text().trim().is_empty()));
    }
    {
        let d = d.clone();
        annulla.connect_clicked(move |_| d.close());
    }
    {
        let d = d.clone();
        aiuto.connect_clicked(move |_| super::finestra::apri_guida(&d, "istantanee"));
    }
    {
        let (d, nome, padre) = (d.clone(), nome.clone(), padre.clone());
        let poi = Cell::new(Some(poi));
        ok.connect_clicked(move |_| {
            d.close();
            let b = descr.buffer();
            if let Some(f) = poi.take() {
                f(&padre, nome.text().trim().to_string(), b.text(&b.start_iter(), &b.end_iter(), false).to_string());
            }
        });
    }
    d.present();
    nome.grab_focus();
    nome.select_region(0, -1);
}

thread_local! {
    static OCCUPATO: Cell<bool> = const { Cell::new(false) };
}

/// Esegue `lavoro` in un altro thread. La barra compare solo se dura più di
/// un attimo, come in VirtualBox. Con `annulla` c'è il pulsante per fermarlo.
pub(super) fn lavora<T: Send + 'static>(padre: &gtk::Window, testo: &str, annulla: Option<Arc<AtomicBool>>, lavoro: impl FnOnce(Avanzamento) -> Result<T, String> + Send + 'static, poi: impl FnOnce(Result<T, String>) + 'static) {
    if OCCUPATO.with(|o| o.replace(true)) {
        return;
    }
    let attesa = gtk::Window::builder().title("Bisarca VM").transient_for(padre).modal(true).deletable(false).resizable(false).build();
    attesa.add_css_class("bisarca");
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        f(b.upcast_ref(), 16);
    }
    let l = etichetta(testo);
    l.set_wrap(true);
    l.set_max_width_chars(56);
    let barra = gtk::ProgressBar::new();
    barra.set_show_text(true);
    barra.set_size_request(400, -1);
    b.append(&l);
    b.append(&barra);
    if let Some(a) = annulla {
        let (ferma, _) = pulsante("annulla", "A_nnulla");
        ferma.set_halign(gtk::Align::End);
        ferma.connect_clicked(move |f| {
            f.set_sensitive(false);
            a.store(true, Ordering::Relaxed);
        });
        b.append(&ferma);
    }
    attesa.set_child(Some(&b));
    let fatto = Arc::new(Mutex::new(0.0f64));
    let finito = Rc::new(Cell::new(false));
    {
        let (fatto, finito, attesa) = (fatto.clone(), finito.clone(), attesa.clone());
        glib::timeout_add_local(std::time::Duration::from_millis(300), move || {
            if finito.get() {
                return glib::ControlFlow::Break;
            }
            barra.set_fraction(fatto.lock().map(|x| *x).unwrap_or(0.0));
            if !attesa.is_visible() {
                attesa.present();
            }
            glib::ControlFlow::Continue
        });
    }
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || {
            lavoro(&move |x| {
                if let Ok(mut f) = fatto.lock() {
                    *f = x.clamp(0.0, 1.0);
                }
            })
        })
        .await
        .unwrap_or_else(|_| Err("errore interno".into()));
        finito.set(true);
        attesa.destroy();
        OCCUPATO.with(|o| o.set(false));
        poi(r);
    });
}

#[cfg(test)]
mod test {
    use super::*;

    fn ist(u: &str, figli: Vec<Istantanea>) -> Istantanea {
        Istantanea { uuid: u.into(), nome: u.into(), descrizione: String::new(), creata: 0, online: false, macchina: None, interrotta: false, figli }
    }

    #[test]
    fn righe_dell_albero() {
        let mostra = |vm: &Vm, chiuse: &[&str]| {
            let c = chiuse.iter().map(|s| s.to_string()).collect();
            voci(vm, &c).iter().map(|v| format!("{}{}", v.livello, v.uuid.as_deref().unwrap_or("*"))).collect::<Vec<_>>().join(" ")
        };
        let mut vm = Vm::default();
        assert_eq!(mostra(&vm, &[]), "0*");
        vm.istantanee = Some(ist("a", vec![ist("b", vec![]), ist("c", vec![ist("d", vec![])])]));
        vm.istantanea_corrente = Some("c".into());
        assert_eq!(mostra(&vm, &[]), "0a 1b 1c 2d 2*");
        assert_eq!(mostra(&vm, &["c"]), "0a 1b 1c");
        assert_eq!(mostra(&vm, &["a", "c"]), "0a");
    }

    #[test]
    fn da_quanto_tempo() {
        let q = |s: i64| quando(1_700_000_000, 1_700_000_000 + s).split_once(" (").map(|(_, r)| r.trim_end_matches(')').to_string()).unwrap_or_default();
        assert_eq!([q(-5), q(1), q(59), q(60), q(7200), q(86400), q(30 * 86400), q(31 * 86400)], ["0 secondi fa", "1 secondo fa", "59 secondi fa", "1 minuto fa", "2 ore fa", "1 giorno fa", "30 giorni fa", ""]);
    }
}
