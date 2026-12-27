// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Strumento Supporti, come il «Media» di VirtualBox 7.2: schede dei dischi
//! fissi, ottici e floppy, ricerca in fondo all'elenco e, con Proprietà, gli
//! attributi e le informazioni del supporto scelto.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::finestra::{barra_pulsanti, contenuto_pulsante, pulsante_grande};
use super::impostazioni::campi::schede;
use super::istantanee::{chiudi_con_esc, domanda, errore, lavora, pulsante};
use super::util::{dimensione, etichetta, proteggi_campo, tr};
use super::{icone, icone_menu, menu};
use crate::cifratura::Chiavi;
use crate::config::Globale;
use crate::media::{self, Nuovo, Voce};
use crate::supporti::{self, FORMATI_DISCO};
use crate::vm::{TipoDispositivo, Vm};

const GENERI: [TipoDispositivo; 3] = [TipoDispositivo::DiscoFisso, TipoDispositivo::LettoreOttico, TipoDispositivo::LettoreFloppy];

/// Prefisso delle icone di un genere di supporti.
fn famiglia(g: TipoDispositivo) -> &'static str {
    match g {
        TipoDispositivo::DiscoFisso => "supporto",
        TipoDispositivo::LettoreOttico => "ottico",
        TipoDispositivo::LettoreFloppy => "floppy",
    }
}

pub type Macchine = Vec<(PathBuf, Vm)>;

/// Il registro e le macchine come sono adesso su disco.
fn situazione() -> (Globale, Macchine) {
    let g = Globale::carica();
    let m = g.carica_macchine();
    (g, m)
}

/// Rilegge il registro, lo cambia e lo salva.
fn cambia<T>(f: impl FnOnce(&mut Globale, &Macchine) -> Result<T, String>) -> Result<T, String> {
    let (mut g, m) = situazione();
    let r = f(&mut g, &m);
    // anche dopo un errore: qualcosa può essere già cambiato
    g.salva().map_err(|e| e.to_string())?;
    r
}

// ------------------------------------------------------------------ elenco

/// Elenco con intestazione, ordinabile, con i differenziali sotto la loro base.
struct Elenco {
    genere: TipoDispositivo,
    radice: gtk::Box,
    lista: gtk::ListBox,
    frecce: Vec<gtk::Label>,
    ordine: Cell<(usize, bool)>,
    /// Percorsi nell'ordine mostrato.
    righe: RefCell<Vec<PathBuf>>,
    aperti: RefCell<HashSet<PathBuf>>,
}

const LARGHEZZA: i32 = 170;

impl Elenco {
    fn nuovo(genere: TipoDispositivo) -> Elenco {
        let colonne: &[&str] = if genere == TipoDispositivo::DiscoFisso { &["Nome", "Dimensione virtuale", "Dimensione effettiva"] } else { &["Nome", "Dimensione"] };
        let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
        radice.add_css_class("albero-istantanee");
        radice.add_css_class("albero-supporti");
        for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
            f(radice.upcast_ref(), 10);
        }
        let testa = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        testa.add_css_class("testa-supporti");
        let mut frecce = Vec::new();
        for (i, c) in colonne.iter().enumerate() {
            let b = gtk::Button::new();
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let l = etichetta(&tr(c));
            l.set_hexpand(true);
            let f = etichetta("");
            h.append(&l);
            h.append(&f);
            b.set_child(Some(&h));
            b.set_hexpand(i == 0);
            if i > 0 {
                b.set_width_request(LARGHEZZA);
            }
            frecce.push(f);
            testa.append(&b);
        }
        radice.append(&testa);
        let lista = gtk::ListBox::new();
        lista.set_activate_on_single_click(false);
        let scorri = gtk::ScrolledWindow::new();
        scorri.set_vexpand(true);
        scorri.set_child(Some(&lista));
        radice.append(&scorri);
        Elenco { genere, radice, lista, frecce, ordine: Cell::new((0, true)), righe: RefCell::default(), aperti: RefCell::default() }
    }

    fn intestazioni(&self) -> Vec<gtk::Button> {
        std::iter::successors(self.radice.first_child().and_then(|t| t.first_child()), |w| w.next_sibling()).filter_map(|w| w.downcast().ok()).collect()
    }

    /// Ridisegna l'elenco e sceglie `scelto` (o la prima riga).
    fn riempi(&self, voci: &[Voce], scelto: Option<&Path>, apri: &Rc<dyn Fn(PathBuf)>) {
        let mie: Vec<&Voce> = voci.iter().filter(|v| v.genere == self.genere).collect();
        let sta = |p: &Path| mie.iter().any(|v| v.s.percorso == p);
        let (c, crescente) = self.ordine.get();
        let ordina = |v: &mut Vec<&Voce>| {
            v.sort_by(|a, b| {
                let o = match c {
                    0 => nome(&a.s.percorso).to_lowercase().cmp(&nome(&b.s.percorso).to_lowercase()),
                    1 if self.genere == TipoDispositivo::DiscoFisso => a.s.dimensione_virtuale.cmp(&b.s.dimensione_virtuale),
                    _ => a.effettiva.cmp(&b.effettiva),
                };
                if crescente { o } else { o.reverse() }
            })
        };
        for (i, f) in self.frecce.iter().enumerate() {
            f.set_text(if i != c { "" } else if crescente { "▾" } else { "▴" });
        }
        // chi si sceglie si deve vedere
        let mut su = scelto.map(Path::to_path_buf);
        while let Some(b) = su.and_then(|p| mie.iter().find(|v| v.s.percorso == p).and_then(|v| v.base.clone())) {
            self.aperti.borrow_mut().insert(b.clone());
            su = Some(b);
        }
        let mut radici: Vec<&Voce> = mie.iter().copied().filter(|v| v.base.as_ref().is_none_or(|b| !sta(b))).collect();
        ordina(&mut radici);
        let mut pila: Vec<(&Voce, i32)> = radici.into_iter().rev().map(|v| (v, 0)).collect();
        while let Some(r) = self.lista.first_child() {
            self.lista.remove(&r);
        }
        let mut righe = Vec::new();
        while let Some((v, livello)) = pila.pop() {
            let mut figli: Vec<&Voce> = mie.iter().copied().filter(|x| x.base.as_ref() == Some(&v.s.percorso)).collect();
            let aperto = self.aperti.borrow().contains(&v.s.percorso);
            self.lista.append(&self.riga(v, livello, (!figli.is_empty()).then_some(aperto), apri));
            righe.push(v.s.percorso.clone());
            if aperto {
                ordina(&mut figli);
                pila.extend(figli.into_iter().rev().map(|f| (f, livello + 1)));
            }
        }
        let i = scelto.and_then(|s| righe.iter().position(|r| r == s)).unwrap_or(0);
        *self.righe.borrow_mut() = righe;
        self.lista.select_row(self.lista.row_at_index(i as i32).as_ref());
    }

    fn riga(&self, v: &Voce, livello: i32, aperto: Option<bool>, apri: &Rc<dyn Fn(PathBuf)>) -> gtk::ListBoxRow {
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let freccia = etichetta(match aperto {
            Some(true) => "▾",
            Some(false) => "▸",
            None => "",
        });
        freccia.set_width_request(22);
        freccia.set_xalign(0.5);
        freccia.set_margin_start(livello * 20);
        if aperto.is_some() {
            let t = gtk::GestureClick::new();
            let (p, apri) = (v.s.percorso.clone(), apri.clone());
            t.connect_released(move |_, _, _, _| apri(p.clone()));
            freccia.add_controller(t);
        }
        h.append(&freccia);
        if v.effettiva.is_none() {
            let i = icone::immagine("avviso", 14);
            i.set_margin_end(4);
            h.append(&i);
        }
        let n = etichetta(&nome(&v.s.percorso));
        n.set_hexpand(true);
        n.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        h.append(&n);
        let effettiva = v.effettiva.map(dimensione).unwrap_or_else(|| "--".into());
        let mut celle = vec![effettiva];
        if self.genere == TipoDispositivo::DiscoFisso {
            celle.insert(0, dimensione(v.s.dimensione_virtuale));
        }
        for c in celle {
            let l = etichetta(&c);
            l.add_css_class("data");
            l.set_width_request(LARGHEZZA);
            l.set_max_width_chars(1);
            h.append(&l);
        }
        let r = gtk::ListBoxRow::new();
        r.set_child(Some(&h));
        let e = |t: &str| glib::markup_escape_text(t).to_string();
        let uso = if v.usi.is_empty() { tr("Non connesso") } else { media::collegato_a(&v.usi) };
        let mut testo = format!("<b>{}</b>\n{}: {}", e(&v.s.percorso.to_string_lossy()), tr("Collegato a"), e(&uso));
        if v.effettiva.is_none() {
            testo.push_str(&format!("\n{}", tr("Il file non è accessibile: è stato spostato, cancellato, o sta su un disco scollegato.")));
        }
        r.set_tooltip_markup(Some(&testo));
        r
    }

    fn scelto(&self) -> Option<PathBuf> {
        self.righe.borrow().get(self.lista.selected_row()?.index() as usize).cloned()
    }
}

fn nome(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// --------------------------------------------------------------- dimensione

const MB: u64 = 1 << 20;
const MINIMA: u64 = 4 * MB;
const MASSIMA: u64 = 2 << 40;

/// Cursore logaritmico della dimensione di un disco, col campo di testo.
pub struct Dimensione {
    pub radice: gtk::Grid,
    scala: gtk::Scale,
    testo: gtk::Entry,
    byte: Cell<u64>,
    almeno: Cell<u64>,
    dentro: Cell<bool>,
}

impl Dimensione {
    pub fn nuova(byte: u64, almeno: u64, cambiata: Rc<dyn Fn()>) -> Rc<Dimensione> {
        let l = |b: u64| (b as f64).log2();
        let adj = gtk::Adjustment::new(l(byte.max(1)), l(MINIMA), l(MASSIMA), 0.05, 1.0, 0.0);
        let scala = gtk::Scale::new(gtk::Orientation::Horizontal, Some(&adj));
        scala.set_draw_value(false);
        scala.set_hexpand(true);
        for k in 0..20 {
            scala.add_mark(l(MINIMA) + k as f64, gtk::PositionType::Bottom, None);
        }
        let testo = gtk::Entry::new();
        testo.set_width_chars(10);
        EntryExt::set_alignment(&testo, 1.0);
        testo.set_valign(gtk::Align::Start);
        proteggi_campo(&testo);
        let radice = gtk::Grid::new();
        radice.set_column_spacing(8);
        radice.attach(&scala, 0, 0, 2, 1);
        radice.attach(&testo, 2, 0, 1, 1);
        for (c, b) in [(0, MINIMA), (1, MASSIMA)] {
            let e = gtk::Label::new(Some(&dimensione(b)));
            e.add_css_class("etichetta-limite");
            e.set_hexpand(true);
            e.set_xalign(c as f32);
            radice.attach(&e, c, 1, 1, 1);
        }
        let d = Rc::new(Dimensione { radice, scala, testo, byte: Cell::new(byte), almeno: Cell::new(almeno), dentro: Cell::new(false) });
        d.mostra(true);
        {
            let (w, cambiata) = (Rc::downgrade(&d), cambiata.clone());
            adj.connect_value_changed(move |a| {
                let Some(d) = w.upgrade().filter(|d| !d.dentro.get()) else { return };
                // valori tondi: GB interi, o MB sotto il GB
                let b = a.value().exp2();
                let passo = if b >= (1u64 << 30) as f64 { 1u64 << 30 } else { MB };
                d.prendi((b / passo as f64).round() as u64 * passo, true);
                cambiata();
            });
        }
        let w = Rc::downgrade(&d);
        let leggi = Rc::new(move || {
            let Some(d) = w.upgrade() else { return };
            // il testo già mostrato non arrotonda la dimensione vera
            if d.testo.text() == dimensione(d.byte.get()) {
                return;
            }
            if let Some(b) = super::nuova_vm::leggi_dimensione(&d.testo.text()) {
                d.prendi(b.clamp(MINIMA, MASSIMA.max(d.almeno.get())) / 512 * 512, true);
                cambiata();
            } else {
                d.mostra(false);
            }
        });
        let f = leggi.clone();
        d.testo.connect_activate(move |_| f());
        let fuoco = gtk::EventControllerFocus::new();
        fuoco.connect_leave(move |_| leggi());
        d.testo.add_controller(fuoco);
        d
    }

    fn prendi(&self, b: u64, scala: bool) {
        self.byte.set(b.max(self.almeno.get()));
        self.mostra(scala);
    }

    fn mostra(&self, scala: bool) {
        self.dentro.set(true);
        self.testo.set_text(&dimensione(self.byte.get()));
        if scala {
            self.scala.set_value((self.byte.get().max(1) as f64).log2());
        }
        self.dentro.set(false);
    }

    pub fn byte(&self) -> u64 {
        self.byte.get()
    }

    /// Dimensione di un altro disco, che si può solo ingrandire.
    pub fn imposta(&self, byte: u64) {
        self.almeno.set(byte);
        self.prendi(byte, true);
    }
}

// ------------------------------------------------------------------ strumento

struct Attributi {
    radice: gtk::Notebook,
    griglia: gtk::Grid,
    tipo: gtk::DropDown,
    posto: gtk::Entry,
    sfoglia: gtk::Button,
    descrizione: gtk::TextView,
    dimensione: Rc<Dimensione>,
    ripristina: gtk::Button,
    applica: gtk::Button,
    informazioni: gtk::Grid,
}

pub struct Strumento {
    pub radice: gtk::Box,
    finestra: gtk::ApplicationWindow,
    barre: gtk::Stack,
    quaderno: gtk::Notebook,
    elenchi: Vec<Rc<Elenco>>,
    ricerca: gtk::Box,
    cerca: gtk::Entry,
    cerca_uuid: gtk::DropDown,
    a: Attributi,
    voci: RefCell<Vec<Voce>>,
    riempiendo: Cell<bool>,
    aperto: Cell<bool>,
    /// Le macchine sono cambiate: il gestore le rilegge.
    cambiato: Rc<dyn Fn()>,
}

/// (azione, scritta, icona, pulsante a due stati)
const AZIONI: [(&str, &str, &str, bool); 11] = [
    ("aggiungi", "Aggiungi", "aggiungi", false),
    ("crea", "Crea", "crea", false),
    ("modifica", "Modifica", "modifica", false),
    ("copia", "Copia", "copia", false),
    ("sposta", "Sposta", "sposta", false),
    ("rimuovi", "Rimuovi", "rimuovi", false),
    ("rilascia", "Rilascia", "rilascia", false),
    ("cancella", "Cancella", "cancella", false),
    ("cerca", "Cerca", "cerca", true),
    ("proprieta", "Proprietà", "proprieta", true),
    ("aggiorna", "Aggiorna", "aggiorna", false),
];

/// Azioni che ci sono in una scheda, come nell'originale.
fn c_e(genere: TipoDispositivo, azione: &str) -> bool {
    match azione {
        "modifica" => genere == TipoDispositivo::LettoreOttico,
        "cancella" => genere != TipoDispositivo::DiscoFisso,
        _ => true,
    }
}

fn barra(genere: TipoDispositivo) -> gtk::Box {
    let b = barra_pulsanti();
    for (id, testo, icona, due) in AZIONI.iter().filter(|a| c_e(genere, a.0)) {
        if matches!(*id, "aggiorna") || *id == "copia" && genere != TipoDispositivo::LettoreOttico || *id == "modifica" {
            b.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        }
        let (icona, azione) = (format!("{}-{icona}", famiglia(genere)), format!("win.sup-{id}"));
        if *due {
            let p = gtk::ToggleButton::new();
            p.add_css_class("pulsante-grande");
            p.set_child(Some(&contenuto_pulsante(&icona, testo)));
            p.set_tooltip_text(Some(&tr(testo)));
            p.set_action_name(Some(&azione));
            b.append(&p);
        } else {
            b.append(&pulsante_grande(&icona, testo, Some(&azione)));
        }
    }
    b
}

impl Strumento {
    pub fn nuovo(finestra: &gtk::ApplicationWindow, cambiato: Rc<dyn Fn()>) -> Rc<Strumento> {
        let s = Rc::new_cyclic(|debole: &std::rc::Weak<Strumento>| {
            let con = |f: fn(&Rc<Strumento>)| -> Rc<dyn Fn()> {
                let d = debole.clone();
                Rc::new(move || {
                    if let Some(s) = d.upgrade() {
                        f(&s);
                    }
                })
            };
            let barre = gtk::Stack::new();
            barre.set_hhomogeneous(false);
            let quaderno = gtk::Notebook::new();
            let mut elenchi = Vec::new();
            for (g, t, i) in [(GENERI[0], "Disc_hi fissi", "disco"), (GENERI[1], "Dischi _ottici", "cd"), (GENERI[2], "Dischi _floppy", "floppy")] {
                barre.add_named(&barra(g), Some(famiglia(g)));
                let e = Rc::new(Elenco::nuovo(g));
                let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                h.append(&icone::immagine(i, 16));
                let l = gtk::Label::with_mnemonic(&tr(t));
                h.append(&l);
                quaderno.append_page(&e.radice, Some(&h));
                elenchi.push(e);
            }

            // ---- ricerca
            let ricerca = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            ricerca.add_css_class("ricerca-supporti");
            let cerca_uuid = gtk::DropDown::from_strings(&[&tr("Cerca per nome"), &tr("Cerca per UUID")]);
            let cerca = gtk::Entry::new();
            cerca.set_hexpand(true);
            proteggi_campo(&cerca);
            ricerca.append(&cerca_uuid);
            ricerca.append(&cerca);
            for (icona, testo, avanti) in [("cerca-precedente", "Precedente", false), ("cerca-successivo", "Successivo", true)] {
                let b = gtk::Button::new();
                b.add_css_class("flat");
                b.set_child(Some(&icone::immagine(icona, 16)));
                b.set_tooltip_text(Some(&tr(testo)));
                let d = debole.clone();
                b.connect_clicked(move |_| {
                    if let Some(s) = d.upgrade() {
                        s.trova(avanti, false);
                    }
                });
                ricerca.append(&b);
            }
            ricerca.set_visible(false);
            {
                let d = debole.clone();
                cerca.connect_changed(move |_| {
                    if let Some(s) = d.upgrade() {
                        s.trova(true, true);
                    }
                });
                let d = debole.clone();
                cerca.connect_activate(move |_| {
                    if let Some(s) = d.upgrade() {
                        s.trova(true, false);
                    }
                });
                let tasti = gtk::EventControllerKey::new();
                let d = debole.clone();
                tasti.connect_key_pressed(move |_, k, _, _| {
                    if let (gdk::Key::Escape, Some(s)) = (k, d.upgrade()) {
                        let _ = WidgetExt::activate_action(&s.finestra, "win.sup-cerca", None);
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                });
                cerca.add_controller(tasti);
            }

            let a = Attributi::nuovi(con(|s| s.da_applicare()));
            let sopra = gtk::Box::new(gtk::Orientation::Vertical, 0);
            quaderno.set_vexpand(true);
            sopra.append(&quaderno);
            sopra.append(&ricerca);
            let diviso = gtk::Paned::new(gtk::Orientation::Vertical);
            diviso.add_css_class("strumento-rete");
            diviso.set_vexpand(true);
            diviso.set_wide_handle(true);
            diviso.set_start_child(Some(&sopra));
            diviso.set_end_child(Some(&a.radice));
            diviso.set_resize_end_child(false);
            diviso.set_shrink_end_child(false);
            diviso.set_shrink_start_child(false);
            a.radice.set_visible(false);
            let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
            radice.append(&barre);
            radice.append(&diviso);

            let f = con(|s| s.mostra());
            a.ripristina.connect_clicked(move |_| f());
            let f = con(|s| s.applica());
            a.applica.connect_clicked(move |_| f());
            let f = con(|s| s.scegli_posto());
            a.sfoglia.connect_clicked(move |_| f());
            for e in &elenchi {
                let f = con(|s| s.mostra());
                e.lista.connect_row_selected(move |_, _| f());
                let d = debole.clone();
                e.lista.connect_row_activated(move |_, _| {
                    if let Some(s) = d.upgrade() {
                        s.apri_chiudi(None);
                    }
                });
                let tasti = gtk::EventControllerKey::new();
                let d = debole.clone();
                tasti.connect_key_pressed(move |_, k, _, _| {
                    let apri = match k {
                        gdk::Key::Right => true,
                        gdk::Key::Left => false,
                        _ => return glib::Propagation::Proceed,
                    };
                    if let Some(s) = d.upgrade() {
                        s.apri_chiudi(Some(apri));
                    }
                    glib::Propagation::Stop
                });
                e.lista.add_controller(tasti);
                let destro = gtk::GestureClick::new();
                destro.set_button(3);
                let (d, e2) = (debole.clone(), Rc::downgrade(e));
                destro.connect_pressed(move |g, _, x, y| {
                    let (Some(s), Some(e)) = (d.upgrade(), e2.upgrade()) else { return };
                    let Some(r) = e.lista.row_at_y(y as i32) else { return };
                    g.set_state(gtk::EventSequenceState::Claimed);
                    e.lista.select_row(Some(&r));
                    let radice: gtk::Widget = s.finestra.clone().upcast();
                    let (rx, ry) = e.lista.translate_coordinates(&radice, x, y).unwrap_or((x, y));
                    let pop = icone_menu::contestuale(&radice, rx, ry, &menu::contestuale_supporto(e.genere));
                    r.set_has_tooltip(false);
                    pop.connect_closed(move |_| r.set_has_tooltip(true));
                });
                e.lista.add_controller(destro);
                for (i, b) in e.intestazioni().into_iter().enumerate() {
                    let (d, e2) = (debole.clone(), Rc::downgrade(e));
                    b.connect_clicked(move |_| {
                        let (Some(s), Some(e)) = (d.upgrade(), e2.upgrade()) else { return };
                        let (prima, crescente) = e.ordine.get();
                        e.ordine.set((i, prima != i || !crescente));
                        s.ridisegna(None);
                    });
                }
            }
            let f = con(|s| s.scheda_cambiata());
            quaderno.connect_switch_page(move |_, _, _| {
                // la pagina attuale cambia solo dopo questo segnale
                let f = f.clone();
                glib::idle_add_local_once(move || f());
            });
            Strumento { radice, finestra: finestra.clone(), barre, quaderno, elenchi, ricerca, cerca, cerca_uuid, a, voci: RefCell::default(), riempiendo: Cell::new(false), aperto: Cell::new(false), cambiato }
        });
        s.installa_azioni();
        s
    }

    fn installa_azioni(self: &Rc<Self>) {
        let comandi: [(&str, fn(&Rc<Strumento>)); 9] = [
            ("aggiungi", |s| s.aggiungi()),
            ("crea", |s| s.crea()),
            ("modifica", |s| s.modifica()),
            ("copia", |s| s.copia()),
            ("sposta", |s| s.sposta()),
            ("rimuovi", |s| s.rimuovi()),
            ("rilascia", |s| s.rilascia()),
            ("cancella", |s| s.cancella()),
            ("aggiorna", |s| s.ricarica(None)),
        ];
        for (n, f) in comandi {
            let a = gio::SimpleAction::new(&format!("sup-{n}"), None);
            let d = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(s) = d.upgrade() {
                    f(&s);
                }
            });
            a.set_enabled(false);
            self.finestra.add_action(&a);
        }
        for n in ["cerca", "proprieta"] {
            let a = gio::SimpleAction::new_stateful(&format!("sup-{n}"), None, &false.to_variant());
            let d = Rc::downgrade(self);
            a.connect_change_state(move |a, v| {
                let (Some(v), Some(s)) = (v, d.upgrade()) else { return };
                a.set_state(v);
                let si = v.get().unwrap_or(false);
                if n == "cerca" {
                    s.ricerca.set_visible(si);
                    if si {
                        s.cerca.grab_focus();
                    } else {
                        s.elenco().lista.grab_focus();
                    }
                } else {
                    s.a.radice.set_visible(si);
                    s.mostra();
                }
            });
            a.set_enabled(false);
            self.finestra.add_action(&a);
        }
    }

    fn padre(&self) -> gtk::Window {
        self.finestra.clone().upcast()
    }

    fn elenco(&self) -> &Rc<Elenco> {
        &self.elenchi[self.quaderno.current_page().unwrap_or(0) as usize % 3]
    }

    fn genere(&self) -> TipoDispositivo {
        self.elenco().genere
    }

    fn scelta(&self) -> Option<Voce> {
        let p = self.elenco().scelto()?;
        self.voci.borrow().iter().find(|v| v.s.percorso == p).cloned()
    }

    /// Fuori dallo strumento le sue scorciatoie non devono agire.
    pub fn apri(self: &Rc<Self>, si: bool) {
        self.aperto.set(si);
        if si {
            self.ricarica(None);
        } else {
            self.azioni();
        }
    }

    /// Rilegge tutto dal disco; `scelto` viene selezionato.
    pub fn ricarica(self: &Rc<Self>, scelto: Option<&Path>) {
        if !self.aperto.get() {
            return;
        }
        let (mut g, m) = situazione();
        if media::completa(&mut g, &m) {
            if let Err(e) = g.salva() {
                eprintln!("bisarca: registro dei supporti: {e}");
            }
        }
        *self.voci.borrow_mut() = media::elenco(&g, &m);
        if let Some(i) = scelto.and_then(|p| self.voci.borrow().iter().find(|v| v.s.percorso == p).map(|v| v.genere)).and_then(|g| GENERI.iter().position(|x| *x == g)) {
            self.quaderno.set_current_page(Some(i as u32));
        }
        self.ridisegna(scelto);
    }

    fn ridisegna(self: &Rc<Self>, scelto: Option<&Path>) {
        let d = Rc::downgrade(self);
        let apri: Rc<dyn Fn(PathBuf)> = Rc::new(move |p| {
            let d = d.clone();
            // la riga cliccata sparisce ridisegnando: lo si fa a clic finito
            glib::idle_add_local_once(move || {
                if let Some(s) = d.upgrade() {
                    s.inverti(&p, None);
                }
            });
        });
        self.riempiendo.set(true);
        for e in &self.elenchi {
            let prima = e.scelto();
            e.riempi(&self.voci.borrow(), scelto.or(prima.as_deref()), &apri);
        }
        self.riempiendo.set(false);
        self.mostra();
    }

    fn inverti(self: &Rc<Self>, p: &Path, apri: Option<bool>) {
        let e = self.elenco().clone();
        if !self.voci.borrow().iter().any(|v| v.base.as_deref() == Some(p)) {
            return;
        }
        let c_era = e.aperti.borrow().contains(p);
        if apri.unwrap_or(!c_era) == c_era {
            return;
        }
        if c_era {
            e.aperti.borrow_mut().remove(p);
        } else {
            e.aperti.borrow_mut().insert(p.into());
        }
        // chiudendo una base la scelta passa a lei, o si riaprirebbe
        self.ridisegna(Some(p));
        if let Some(r) = e.lista.selected_row() {
            r.grab_focus();
        }
    }

    fn apri_chiudi(self: &Rc<Self>, apri: Option<bool>) {
        if let Some(p) = self.elenco().scelto() {
            self.inverti(&p, apri);
        }
    }

    fn scheda_cambiata(self: &Rc<Self>) {
        self.barre.set_visible_child_name(famiglia(self.genere()));
        self.mostra();
    }

    fn azioni(&self) {
        let (si, v) = (self.aperto.get(), self.scelta());
        let voci = self.voci.borrow();
        let p = v.as_ref().map(|v| media::puo(&voci, v)).unwrap_or_default();
        let guaste = voci.iter().any(|v| v.genere == self.genere() && v.effettiva.is_none());
        for (n, ok) in [
            ("aggiungi", true),
            ("crea", true),
            ("modifica", p.modifica),
            ("copia", p.copia),
            ("sposta", p.sposta),
            ("rimuovi", p.rimuovi),
            ("rilascia", p.rilascia),
            ("cancella", guaste && self.genere() != TipoDispositivo::DiscoFisso),
            ("cerca", true),
            ("proprieta", true),
            ("aggiorna", true),
        ] {
            if let Some(a) = self.finestra.lookup_action(&format!("sup-{n}")).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(si && ok);
            }
        }
    }

    /// Azioni e proprietà del supporto scelto.
    fn mostra(self: &Rc<Self>) {
        if self.riempiendo.get() {
            return;
        }
        self.azioni();
        if !self.a.radice.is_visible() {
            return;
        }
        self.riempiendo.set(true);
        self.a.scrivi(self.scelta().as_ref(), &self.voci.borrow());
        self.riempiendo.set(false);
        self.da_applicare();
    }

    // ---------------------------------------------------------- ricerca

    /// Passa al supporto che contiene il testo; `qui` guarda anche quello scelto.
    fn trova(self: &Rc<Self>, avanti: bool, qui: bool) {
        let t = self.cerca.text().trim().to_lowercase();
        self.cerca.remove_css_class("non-trovato");
        if t.is_empty() {
            return;
        }
        let e = self.elenco().clone();
        let per_uuid = self.cerca_uuid.selected() == 1;
        let voci = self.voci.borrow().clone();
        let uguale = |v: &Voce| if per_uuid { v.s.uuid.to_lowercase().contains(t.trim_matches(['{', '}'])) } else { nome(&v.s.percorso).to_lowercase().contains(&t) };
        // tutte le righe, anche quelle dentro le basi chiuse, nell'ordine dell'elenco
        let mut tutte: Vec<PathBuf> = Vec::new();
        fn sotto(p: &Path, voci: &[Voce], v: &mut Vec<PathBuf>) {
            if v.iter().any(|x| x == p) {
                return;
            }
            v.push(p.into());
            voci.iter().filter(|x| x.base.as_deref() == Some(p)).for_each(|x| sotto(&x.s.percorso, voci, v));
        }
        e.righe.borrow().iter().for_each(|p| sotto(p, &voci, &mut tutte));
        let n = tutte.len();
        let da = e.scelto().and_then(|p| tutte.iter().position(|x| *x == p)).unwrap_or(0);
        let passi = if qui { 0..n } else { 1..n + 1 };
        let trovato = passi.map(|k| if avanti { (da + k) % n } else { (da + 2 * n - k) % n }).find(|i| voci.iter().any(|v| v.s.percorso == tutte[*i] && uguale(v)));
        match trovato {
            Some(i) => self.ridisegna(Some(&tutte[i])),
            None => self.cerca.add_css_class("non-trovato"),
        }
    }

    // -------------------------------------------------------- proprietà

    fn da_applicare(self: &Rc<Self>) {
        if self.riempiendo.get() {
            return;
        }
        let si = self.scelta().is_some_and(|v| {
            let a = &self.a;
            a.tipo_scelto() != tipo_di(&v) || Path::new(&a.posto.text()) != v.s.percorso || a.testo() != v.s.descrizione || (a.dimensione.radice.is_sensitive() && a.dimensione.byte() != v.s.dimensione_virtuale)
        });
        self.a.ripristina.set_sensitive(si);
        self.a.applica.set_sensitive(si);
    }

    fn scegli_posto(self: &Rc<Self>) {
        let Some(v) = self.scelta() else { return };
        let s = self.clone();
        scegli(&self.padre(), "Scegli la nuova posizione del supporto", Path::new(&self.a.posto.text()), v.genere, move |p| s.a.posto.set_text(&con_estensione(&p, &v.s.percorso).to_string_lossy()));
    }

    fn applica(self: &Rc<Self>) {
        let Some(v) = self.scelta() else { return };
        let a = &self.a;
        let (tipo, descr, byte) = (a.tipo_scelto(), a.testo(), a.dimensione.byte());
        let posto = PathBuf::from(a.posto.text().as_str());
        let da = v.s.percorso.clone();
        let ingrandisci = a.dimensione.radice.is_sensitive() && byte != v.s.dimensione_virtuale;
        let cambia_tipo = tipo != tipo_di(&v);
        let s = self.clone();
        let esegui = move |chiavi: Chiavi| {
            let annulla = Arc::new(AtomicBool::new(false));
            let (an, da2, posto2) = (annulla.clone(), da.clone(), posto.clone());
            let lavoro = move |av: crate::istantanee::Avanzamento| {
                cambia(|g, m| {
                    g.supporti.iter_mut().filter(|x| x.percorso == da2).for_each(|x| x.descrizione = descr.clone());
                    if ingrandisci {
                        media::ridimensiona(g, m, &da2, byte, &chiavi, av, &an)?;
                    }
                    if cambia_tipo {
                        media::cambia_tipo(g, m, &da2, &tipo)?;
                    }
                    if posto2 != da2 {
                        media::sposta(g, m, &da2, &posto2, av)?;
                    }
                    Ok(())
                })
            };
            let padre = s.padre();
            lavora(&padre.clone(), &format!("{} «{}»...", tr("Modifica del supporto"), nome(&da)), Some(annulla), lavoro, move |r| {
                (s.cambiato)();
                s.ricarica(Some(if posto.exists() { &posto } else { &da }));
                if let Err(e) = r {
                    errore(&padre, &format!("{} «{}».\n\n{}", tr("Impossibile modificare il supporto"), nome(&da), tr(&e)));
                }
            });
        };
        if ingrandisci {
            con_password(&self.padre(), &v, esegui);
        } else {
            esegui(Chiavi::new());
        }
    }

    // ----------------------------------------------------------- comandi

    fn aggiungi(self: &Rc<Self>) {
        let (s, g) = (self.clone(), self.genere());
        let titolo = match g {
            TipoDispositivo::DiscoFisso => "Scegli un file di disco fisso virtuale",
            TipoDispositivo::LettoreOttico => "Scegli un file di disco ottico virtuale",
            TipoDispositivo::LettoreFloppy => "Scegli un file di disco floppy virtuale",
        };
        super::impostazioni::archiviazione::scegli_file(Some(&self.padre()), titolo, g, move |p| {
            match registra(&p, g) {
                Ok(()) => s.ricarica(Some(&p)),
                Err(e) => errore(&s.padre(), &e),
            }
        });
    }

    fn crea(self: &Rc<Self>) {
        let s = self.clone();
        crea(&self.padre(), self.genere(), move |p| s.ricarica(Some(&p)));
    }

    fn modifica(self: &Rc<Self>) {
        let Some(v) = self.scelta() else { return };
        let s = self.clone();
        super::generatore_iso::apri(&self.padre(), Some(&v), move |p| s.ricarica(Some(&p)));
    }

    fn copia(self: &Rc<Self>) {
        let Some(v) = self.scelta() else { return };
        let s = self.clone();
        if v.genere == TipoDispositivo::DiscoFisso {
            return procedura_disco(&self.padre(), Some(v), move |p| s.ricarica(Some(&p)));
        }
        let (da, dir) = (v.s.percorso.clone(), v.s.percorso.parent().unwrap_or(Path::new("/")).to_path_buf());
        let proposto = media::nome_libero(&dir, &format!("{}_{}", da.file_stem().unwrap_or_default().to_string_lossy(), tr("copia")), &da.extension().unwrap_or_default().to_string_lossy());
        let padre = self.padre();
        scegli(&padre.clone(), "Copia il supporto in", &proposto, v.genere, move |a| {
            let a = con_estensione(&a, &da);
            let annulla = Arc::new(AtomicBool::new(false));
            let (an, da2, a2) = (annulla.clone(), da.clone(), a.clone());
            let (s, padre2, genere) = (s.clone(), padre.clone(), v.genere);
            lavora(&padre, &format!("{} «{}»...", tr("Copia di"), nome(&da)), Some(annulla), move |av| media::copia_file(&da2, &a2, av, &an), move |r| {
                match r.and_then(|_| registra(&a, genere)) {
                    Ok(()) => s.ricarica(Some(&a)),
                    Err(e) => errore(&padre2, &format!("{}\n\n{}", tr("Impossibile copiare il supporto."), tr(&e))),
                }
            });
        });
    }

    fn sposta(self: &Rc<Self>) {
        let Some(v) = self.scelta() else { return };
        let (s, padre, da) = (self.clone(), self.padre(), v.s.percorso.clone());
        scegli(&self.padre(), "Scegli la nuova posizione del supporto", &v.s.percorso, v.genere, move |a| {
            let a = con_estensione(&a, &da);
            if a == da {
                return;
            }
            let (s, padre2, da2, a2, da3) = (s.clone(), padre.clone(), da.clone(), a.clone(), da.clone());
            lavora(&padre, &format!("{} «{}»...", tr("Spostamento di"), nome(&da)), None, move |av| cambia(|g, m| media::sposta(g, m, &da2, &a2, av)), move |r| {
                (s.cambiato)();
                s.ricarica(Some(if a.exists() { &a } else { &da3 }));
                if let Err(e) = r {
                    errore(&padre2, &format!("{} «{}».\n\n{}", tr("Impossibile spostare il supporto"), nome(&da3), tr(&e)));
                }
            });
        });
    }

    fn rimuovi(self: &Rc<Self>) {
        let Some(v) = self.scelta() else { return };
        let e = |p: &Path| glib::markup_escape_text(&p.to_string_lossy()).to_string();
        let p = v.s.percorso.clone();
        let che = match v.genere {
            TipoDispositivo::DiscoFisso => "disco fisso virtuale",
            TipoDispositivo::LettoreOttico => "disco ottico virtuale",
            TipoDispositivo::LettoreFloppy => "disco floppy virtuale",
        };
        let testo = format!("{} {} <b>{}</b> {}", tr("Sei sicuro di voler rimuovere il"), tr(che), e(&p), tr("dall'elenco dei supporti conosciuti?"));
        let (s, padre) = (self.clone(), self.padre());
        domanda(&self.padre(), &testo, "Rimuovi", None, move |_| {
            let via = {
                let (s, p) = (s.clone(), p.clone());
                move |file: bool| {
                    let r = cambia(|g, m| media::rimuovi(g, m, &p, file));
                    s.ricarica(None);
                    if let Err(e) = r {
                        errore(&s.padre(), &tr(&e));
                    }
                }
            };
            // un file che non c'è più non si può cancellare
            if v.effettiva.is_none() {
                return via(false);
            }
            // una macchina che non si legge potrebbe usarlo: meglio dirlo
            let illeggibili = Globale::carica().macchine_da_mostrare().iter().any(|(_, m)| m.stato == crate::vm::StatoVm::Inaccessibile);
            elimina_o_mantieni(&padre, &e(&p), tr(che), illeggibili, via);
        });
    }

    fn rilascia(self: &Rc<Self>) {
        let Some(v) = self.scelta() else { return };
        let e = |t: &str| glib::markup_escape_text(t).to_string();
        let chi: Vec<String> = v.usi.iter().filter(|u| u.adesso).map(|u| e(&u.nome)).collect();
        let testo = format!(
            "{} <b>{}</b>?\n\n{} <b>{}</b>.",
            tr("Sei sicuro di voler rilasciare il file di immagine del disco"),
            e(&v.s.percorso.to_string_lossy()),
            tr("Sarà sganciato dalle seguenti macchine virtuali:"),
            chi.join(", ")
        );
        let s = self.clone();
        domanda(&self.padre(), &testo, "Rilascia", None, move |_| {
            let r = media::rilascia(&situazione().1, &v.s.percorso);
            (s.cambiato)();
            s.ricarica(Some(&v.s.percorso));
            if let Err(e) = r {
                errore(&s.padre(), &tr(&e));
            }
        });
    }

    /// Toglie dall'elenco le immagini che non ci sono più, e dai lettori.
    fn cancella(self: &Rc<Self>) {
        let ottico = self.genere() == TipoDispositivo::LettoreOttico;
        let testo = tr(if ottico {
            "L'elenco dei dischi ottici sarà ripulito: le immagini non accessibili saranno rilasciate dalle macchine virtuali a cui sono collegate e tolte dall'elenco.\n\nVuoi procedere?"
        } else {
            "L'elenco dei dischi floppy sarà ripulito: le immagini non accessibili saranno rilasciate dalle macchine virtuali a cui sono collegate e tolte dall'elenco.\n\nVuoi procedere?"
        });
        let s = self.clone();
        domanda(&self.padre(), &testo, "Cancella", None, move |_| {
            let guaste: Vec<PathBuf> = s.voci.borrow().iter().filter(|v| v.genere == s.genere() && v.effettiva.is_none()).map(|v| v.s.percorso.clone()).collect();
            let mut errori = Vec::new();
            for p in guaste {
                let r = media::rilascia(&situazione().1, &p).and_then(|_| cambia(|g, m| media::rimuovi(g, m, &p, false)));
                if let Err(e) = r {
                    errori.push(format!("{}: {}", nome(&p), tr(&e)));
                }
            }
            (s.cambiato)();
            s.ricarica(None);
            if !errori.is_empty() {
                errore(&s.padre(), &errori.join("\n"));
            }
        });
    }
}

fn tipo_di(v: &Voce) -> String {
    match v.genere {
        TipoDispositivo::DiscoFisso => media::mostrato(&v.s.tipo).into(),
        TipoDispositivo::LettoreOttico => "Sola lettura".into(),
        TipoDispositivo::LettoreFloppy => media::WRITETHROUGH.into(),
    }
}

impl Attributi {
    fn nuovi(cambiato: Rc<dyn Fn()>) -> Attributi {
        let g = gtk::Grid::new();
        g.set_row_spacing(6);
        g.set_column_spacing(6);
        let voce = |t: &str, w: &gtk::Widget, r: i32| {
            let l = gtk::Label::with_mnemonic(&tr(t));
            l.set_mnemonic_widget(Some(w));
            l.set_xalign(1.0);
            l.set_valign(gtk::Align::Start);
            l.set_margin_top(4);
            g.attach(&l, 0, r, 1, 1);
        };
        let tipo = gtk::DropDown::from_strings(&[]);
        tipo.set_halign(gtk::Align::Start);
        tipo.set_size_request(178, -1);
        voce("_Tipo:", tipo.upcast_ref(), 0);
        g.attach(&tipo, 1, 0, 1, 1);
        let posto = gtk::Entry::new();
        posto.set_hexpand(true);
        posto.set_editable(false);
        proteggi_campo(&posto);
        let sfoglia = gtk::Button::new();
        sfoglia.add_css_class("flat");
        sfoglia.set_child(Some(&icone::immagine("cartella", 16)));
        sfoglia.set_tooltip_text(Some(&tr("Scegli la nuova posizione del supporto")));
        voce("_Posizione:", posto.upcast_ref(), 1);
        g.attach(&posto, 1, 1, 1, 1);
        g.attach(&sfoglia, 2, 1, 1, 1);
        let descrizione = gtk::TextView::new();
        descrizione.set_wrap_mode(gtk::WrapMode::WordChar);
        descrizione.set_accepts_tab(false);
        proteggi_campo(&descrizione);
        let sd = gtk::ScrolledWindow::new();
        sd.add_css_class("riquadro");
        sd.set_vexpand(true);
        sd.set_min_content_height(52);
        sd.set_child(Some(&descrizione));
        voce("_Descrizione:", descrizione.upcast_ref(), 2);
        g.attach(&sd, 1, 2, 2, 1);
        let dimensione = Dimensione::nuova(0, 0, cambiato.clone());
        voce("Dim_ensione:", dimensione.scala.upcast_ref(), 3);
        g.attach(&dimensione.radice, 1, 3, 2, 1);
        let (ripristina, _) = pulsante("annulla", "_Ripristina");
        ripristina.set_tooltip_text(Some(&tr("Ripristina le modifiche ai dettagli del disco attuale")));
        let (applica, _) = pulsante("ok", "_Applica");
        applica.set_tooltip_text(Some(&tr("Applica le modifiche ai dettagli del disco attuale")));
        let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        fondo.set_halign(gtk::Align::End);
        fondo.append(&ripristina);
        fondo.append(&applica);
        let corpo = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let informazioni = gtk::Grid::new();
        informazioni.set_row_spacing(3);
        informazioni.set_column_spacing(12);
        for w in [corpo.upcast_ref::<gtk::Widget>(), informazioni.upcast_ref()] {
            for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
                f(w, 10);
            }
        }
        corpo.append(&g);
        corpo.append(&fondo);
        let f = cambiato.clone();
        tipo.connect_selected_notify(move |_| f());
        let f = cambiato.clone();
        posto.connect_changed(move |_| f());
        descrizione.buffer().connect_changed(move |_| cambiato());
        let radice = schede(&[("_Attributi", corpo.upcast()), ("_Informazioni", informazioni.clone().upcast())]);
        Attributi { radice, griglia: g, tipo, posto, sfoglia, descrizione, dimensione, ripristina, applica, informazioni }
    }

    fn testo(&self) -> String {
        let b = self.descrizione.buffer();
        b.text(&b.start_iter(), &b.end_iter(), false).into()
    }

    fn tipo_scelto(&self) -> String {
        // la scritta è tradotta, il valore no
        let i = self.tipo.selected() as usize;
        let t = self.tipo.model().and_downcast::<gtk::StringList>().and_then(|m| m.string(i as u32)).unwrap_or_default();
        media::TIPI.iter().find(|x| tr(x) == t.as_str()).map(|x| x.to_string()).unwrap_or(t.into())
    }

    fn scrivi(&self, v: Option<&Voce>, voci: &[Voce]) {
        self.griglia.set_sensitive(v.is_some());
        let disco = v.is_some_and(|v| v.genere == TipoDispositivo::DiscoFisso);
        let figli = v.is_some_and(|v| voci.iter().any(|x| x.base.as_ref() == Some(&v.s.percorso)));
        let c_e = v.is_some_and(|v| v.effettiva.is_some());
        let attuale = v.map(tipo_di).unwrap_or_default();
        // gli altri tipi solo a chi li può prendere
        let tipi: Vec<String> = if disco && c_e && !figli && v.is_some_and(|v| v.base.is_none()) { media::TIPI.iter().map(|t| tr(t)).collect() } else { vec![tr(&attuale)] };
        let rif: Vec<&str> = tipi.iter().map(|s| s.as_str()).collect();
        self.tipo.set_model(Some(&gtk::StringList::new(&rif)));
        self.tipo.set_selected(tipi.iter().position(|t| *t == tr(&attuale)).unwrap_or(0) as u32);
        self.posto.set_text(&v.map(|v| v.s.percorso.to_string_lossy().into_owned()).unwrap_or_default());
        self.sfoglia.set_sensitive(c_e);
        self.descrizione.buffer().set_text(v.map(|v| v.s.descrizione.as_str()).unwrap_or_default());
        self.dimensione.imposta(v.map(|v| if disco { v.s.dimensione_virtuale } else { v.effettiva.unwrap_or(0) }).unwrap_or(0));
        self.dimensione.radice.set_sensitive(disco && c_e && !figli);

        while let Some(w) = self.informazioni.first_child() {
            self.informazioni.remove(&w);
        }
        let Some(v) = v else { return };
        let mut righe = vec![("Formato:", v.s.formato.clone(), false)];
        if disco {
            let d = if c_e { media::dettagli_archiviazione(v) } else { "Non accessibile".into() };
            righe.push(("Dettagli di archiviazione:", tr(&d), !c_e));
        } else {
            righe.push(("Dimensione:", v.effettiva.map(dimensione).unwrap_or_else(|| tr("Non accessibile")), !c_e));
        }
        righe.push(if v.usi.is_empty() { ("Collegato a:", tr("Non connesso"), true) } else { ("Collegato a:", media::collegato_a(&v.usi), false) });
        if disco {
            righe.push(if v.cifrato { ("Chiave di cifratura:", tr("Cifrato con la password della macchina"), false) } else { ("Chiave di cifratura:", tr("Non cifrato"), true) });
        }
        righe.push(("UUID:", format!("{{{}}}", v.s.uuid), false));
        for (i, (t, x, corsivo)) in (0..).zip(righe) {
            let l = etichetta(&tr(t));
            l.set_xalign(1.0);
            let e = etichetta(&x);
            e.set_xalign(0.0);
            e.set_selectable(true);
            // col fuoco GTK selezionerebbe tutto il testo
            e.set_focusable(false);
            e.set_wrap(true);
            if corsivo {
                e.add_css_class("corsivo");
            }
            self.informazioni.attach(&l, 0, i, 1, 1);
            self.informazioni.attach(&e, 1, i, 1, 1);
        }
    }
}

// ------------------------------------------------------------------ finestre

/// Mette un file nel registro, se è un supporto che si riesce a leggere.
fn registra(p: &Path, genere: TipoDispositivo) -> Result<(), String> {
    if genere == TipoDispositivo::DiscoFisso {
        // i formati che QEMU non conosce si aprirebbero come dischi grezzi
        let (dice, est) = (supporti::formato_qemu(p), supporti::formato_da_estensione(p));
        if dice == "raw" && est != "RAW" {
            return Err(format!("{} «{}»: {} {est}.", tr("Impossibile aprire il disco"), p.display(), tr("il file è rovinato o non è un disco")));
        }
    }
    cambia(|g, _| {
        media::aggiungi(g, p, Some(genere));
        Ok(())
    })
}

/// Chiede la password dei dischi cifrati, se serve.
fn con_password(padre: &gtk::Window, v: &Voce, poi: impl FnOnce(Chiavi) + 'static) {
    let cifrati: Vec<String> = supporti::strati(&v.s.percorso.to_string_lossy()).into_iter().filter(|s| crate::cifratura::cifrato(Path::new(s))).collect();
    super::password::chiedi(padre, &nome(&v.s.percorso), cifrati, poi);
}

/// Il nome scelto con l'estensione di `modello`, se chi lo ha scritto l'ha tralasciata.
fn con_estensione(p: &Path, modello: &Path) -> PathBuf {
    match (p.extension(), modello.extension()) {
        (a, Some(b)) if a != Some(b) => PathBuf::from(format!("{}.{}", p.display(), b.to_string_lossy())),
        _ => p.into(),
    }
}

thread_local! {
    static SCELTA: RefCell<Option<gtk::FileChooserNative>> = const { RefCell::new(None) };
}

/// Finestra di sistema per scegliere dove salvare.
pub fn scegli(padre: &gtk::Window, titolo: &str, proposto: &Path, genere: TipoDispositivo, fatto: impl Fn(PathBuf) + 'static) {
    let d = gtk::FileChooserNative::new(Some(&tr(titolo)), Some(padre), gtk::FileChooserAction::Save, Some(&tr("_Salva")), Some(&tr("_Annulla")));
    if let Some(dir) = proposto.parent().filter(|d| d.is_dir()) {
        let _ = d.set_current_folder(Some(&gio::File::for_path(dir)));
    }
    d.set_current_name(&nome(proposto));
    let filtro = gtk::FileFilter::new();
    filtro.set_name(Some(&tr(match genere {
        TipoDispositivo::DiscoFisso => "File di disco fisso virtuale",
        TipoDispositivo::LettoreOttico => "File di disco ottico virtuale",
        TipoDispositivo::LettoreFloppy => "File di disco floppy virtuale",
    })));
    let est: &[&str] = match genere {
        TipoDispositivo::DiscoFisso => &["qcow2", "vdi", "vhd", "vmdk", "img"],
        TipoDispositivo::LettoreOttico => &["iso"],
        TipoDispositivo::LettoreFloppy => &["img", "ima", "flp"],
    };
    est.iter().for_each(|e| filtro.add_pattern(&format!("*.{e}")));
    d.add_filter(&filtro);
    d.connect_response(move |d, r| {
        let p = d.file().and_then(|f| f.path()).filter(|_| r == gtk::ResponseType::Accept);
        SCELTA.with(|s| s.borrow_mut().take());
        if let Some(p) = p {
            fatto(p);
        }
    });
    d.show();
    SCELTA.with(|s| *s.borrow_mut() = Some(d));
}

/// «Vuoi eliminare l'unità di archiviazione…?»: Annulla, Mantieni, Elimina.
fn elimina_o_mantieni(padre: &gtk::Window, percorso: &str, che: String, illeggibili: bool, poi: impl FnOnce(bool) + 'static) {
    let d = gtk::MessageDialog::new(Some(padre), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, "");
    let mut t = format!(
        "{} {che} <b>{percorso}</b>?\n\n{}\n\n{}",
        tr("Vuoi eliminare l'unità di archiviazione del"),
        tr("Se selezioni <b>Elimina</b>, il file sarà eliminato in modo definitivo. Questa operazione <b>non può essere annullata</b>."),
        tr("Se selezioni <b>Mantieni</b>, il disco sarà rimosso solo dall'elenco dei dischi conosciuti, ma il file resterà e potrai aggiungerlo di nuovo all'elenco.")
    );
    if illeggibili {
        t.push_str(&format!("\n\n{}", tr("Attenzione: nell'elenco c'è una macchina inaccessibile, che potrebbe usare questo disco.")));
    }
    d.set_markup(&t);
    d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
    d.add_button(&tr("Mantieni"), gtk::ResponseType::No);
    d.add_button(&tr("Elimina"), gtk::ResponseType::Yes);
    d.set_default_response(gtk::ResponseType::No);
    let poi = Cell::new(Some(poi));
    d.connect_response(move |d, r| {
        // si prende prima: close() richiama questa stessa funzione
        let f = if matches!(r, gtk::ResponseType::Yes | gtk::ResponseType::No) { poi.take() } else { None };
        d.close();
        if let Some(f) = f {
            f(r == gtk::ResponseType::Yes);
        }
    });
    d.present();
    if let Some(b) = d.widget_for_response(gtk::ResponseType::No) {
        b.grab_focus();
    }
}

/// Crea un supporto nuovo del genere dato: `poi` riceve il suo percorso.
pub fn crea(padre: &gtk::Window, genere: TipoDispositivo, poi: impl Fn(PathBuf) + 'static) {
    match genere {
        TipoDispositivo::DiscoFisso => procedura_disco(padre, None, poi),
        TipoDispositivo::LettoreOttico => super::generatore_iso::apri(padre, None, poi),
        TipoDispositivo::LettoreFloppy => crea_floppy(padre, poi),
    }
}

/// Riga di pulsanti in fondo: Aiuto a sinistra, gli altri a destra.
pub fn fondo(d: &gtk::Window, argomento: &'static str, si: &str) -> (gtk::Box, gtk::Button, gtk::Button) {
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let (aiuto, _) = pulsante("aiuto", "_Aiuto");
    let (annulla, _) = pulsante("annulla", "A_nnulla");
    let (ok, _) = pulsante("ok", si);
    ok.add_css_class("predefinito");
    let vuoto = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    vuoto.set_hexpand(true);
    fondo.append(&aiuto);
    fondo.append(&vuoto);
    fondo.append(&annulla);
    fondo.append(&ok);
    let w = d.clone();
    aiuto.connect_clicked(move |_| super::finestra::apri_guida(&w, argomento));
    let w = d.clone();
    annulla.connect_clicked(move |_| w.close());
    (fondo, annulla, ok)
}

/// «Creazione disco floppy».
fn crea_floppy(padre: &gtk::Window, poi: impl Fn(PathBuf) + 'static) {
    let d = gtk::Window::builder().title(tr("Creazione disco floppy")).transient_for(padre).modal(true).resizable(false).build();
    d.add_css_class("bisarca");
    let g = gtk::Grid::new();
    g.set_row_spacing(8);
    g.set_column_spacing(6);
    let percorso = gtk::Entry::new();
    percorso.set_width_chars(40);
    percorso.set_text(&media::nome_libero(&Globale::carica().cartella_macchine, &tr("Nuovo floppy"), "img").to_string_lossy());
    let sfoglia = gtk::Button::new();
    sfoglia.add_css_class("flat");
    sfoglia.set_child(Some(&icone::immagine("cartella", 16)));
    let misura = gtk::DropDown::from_strings(&media::FLOPPY.map(|f| f.0));
    misura.set_selected(1);
    misura.set_halign(gtk::Align::Start);
    let fat = gtk::CheckButton::with_mnemonic(&tr("_Formatta il disco come FAT12"));
    fat.set_active(true);
    for (r, t, w) in [(0, "_Percorso file:", percorso.upcast_ref::<gtk::Widget>()), (1, "_Dimensione:", misura.upcast_ref())] {
        let l = gtk::Label::with_mnemonic(&tr(t));
        l.set_xalign(1.0);
        l.set_mnemonic_widget(Some(w));
        g.attach(&l, 0, r, 1, 1);
        g.attach(w, 1, r, 1, 1);
    }
    g.attach(&sfoglia, 2, 0, 1, 1);
    g.attach(&fat, 1, 2, 2, 1);
    let (fondo, _, ok) = fondo(&d, "supporti", "_Crea");
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        f(radice.upcast_ref(), 11);
    }
    radice.append(&g);
    radice.append(&fondo);
    d.set_child(Some(&radice));
    d.set_default_widget(Some(&ok));
    percorso.set_activates_default(true);
    chiudi_con_esc(&d);
    {
        let (d, percorso) = (d.clone(), percorso.clone());
        sfoglia.connect_clicked(move |_| {
            let c = percorso.clone();
            scegli(&d, "Scegli dove salvare il floppy", Path::new(&percorso.text()), TipoDispositivo::LettoreFloppy, move |p| c.set_text(&p.to_string_lossy()));
        });
    }
    let w = d.clone();
    ok.connect_clicked(move |_| {
        let p = PathBuf::from(percorso.text().trim());
        let p = if p.extension().is_none() { p.with_extension("img") } else { p };
        let kb = media::FLOPPY[misura.selected() as usize].1;
        let r = if p.is_absolute() { media::crea_floppy(&p, kb, fat.is_active()) } else { Err("Scrivi il percorso completo del file.".into()) };
        match r.and_then(|_| registra(&p, TipoDispositivo::LettoreFloppy)) {
            Ok(()) => {
                w.close();
                poi(p);
            }
            Err(e) => errore(&w, &format!("{}\n\n{}", tr("Impossibile creare il floppy."), tr(&e))),
        }
    });
    d.present();
}

fn riquadro(titolo: &str, g: &gtk::Grid) -> gtk::Box {
    g.set_column_spacing(10);
    g.set_row_spacing(6);
    super::impostazioni::campi::gruppo(titolo, g)
}

/// «Crea disco fisso virtuale» e «Copia disco fisso virtuale».
fn procedura_disco(padre: &gtk::Window, da: Option<Voce>, poi: impl Fn(PathBuf) + 'static) {
    let copia = da.is_some();
    let d = gtk::Window::builder()
        .title(tr(if copia { "Copia disco fisso virtuale" } else { "Crea disco fisso virtuale" }))
        .transient_for(padre)
        .modal(true)
        .default_width(680)
        .default_height(360)
        .build();
    d.add_css_class("bisarca");
    let etichette: Vec<&str> = FORMATI_DISCO.iter().map(|f| f.0).collect();
    let formato = gtk::DropDown::from_strings(&etichette);
    formato.set_hexpand(true);
    let virtuale = da.as_ref().map(|v| v.s.dimensione_virtuale).unwrap_or(2 << 30);
    let proposto = match &da {
        Some(v) => {
            let f = supporti::formato_qemu(&v.s.percorso);
            formato.set_selected(FORMATI_DISCO.iter().position(|x| x.1 == f).unwrap_or(0) as u32);
            let p = &v.s.percorso;
            let base = supporti::nome_mostrato(&p.to_string_lossy());
            let base = Path::new(&base).file_stem().unwrap_or_default().to_string_lossy().into_owned();
            media::nome_libero(p.parent().unwrap_or(Path::new("/")), &format!("{base}_{}", tr("copia")), FORMATI_DISCO[formato.selected() as usize].2)
        }
        None => media::nome_libero(&Globale::carica().cartella_macchine, &tr("Nuovo disco"), "qcow2"),
    };
    if da.as_ref().is_some_and(|v| v.cifrato) {
        formato.set_sensitive(false);
        formato.set_tooltip_text(Some(&tr("Il disco è cifrato: la sua copia può essere solo in formato QCOW2.")));
    }

    let g = gtk::Grid::new();
    let percorso = gtk::Entry::new();
    percorso.set_hexpand(true);
    percorso.set_text(&proposto.to_string_lossy());
    proteggi_campo(&percorso);
    let sfoglia = gtk::Button::new();
    sfoglia.add_css_class("flat");
    sfoglia.set_child(Some(&icone::immagine("cartella", 16)));
    sfoglia.set_tooltip_text(Some(&tr("Scegli dove salvare il file di disco")));
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    h.append(&percorso);
    h.append(&sfoglia);
    g.attach(&h, 0, 0, 2, 1);
    let misura = Dimensione::nuova(virtuale, if copia { virtuale } else { MINIMA }, Rc::new(|| ()));
    let l = gtk::Label::with_mnemonic(&tr("D_imensione disco"));
    l.set_valign(gtk::Align::Start);
    l.set_mnemonic_widget(Some(&misura.scala));
    g.attach(&l, 0, 1, 1, 1);
    misura.radice.set_hexpand(true);
    g.attach(&misura.radice, 1, 1, 1, 1);
    let sopra = riquadro("Posizione e dimensione del file di disco fisso", &g);

    let g = gtk::Grid::new();
    g.attach(&formato, 0, 0, 1, 1);
    let prealloca = gtk::CheckButton::with_mnemonic(&tr("Pre-a_llocazione a dimensione intera"));
    let dividi = gtk::CheckButton::with_mnemonic(&tr("Dividi il di_sco in parti da 2 GB"));
    g.attach(&prealloca, 1, 0, 1, 1);
    g.attach(&dividi, 1, 1, 1, 1);
    prealloca.set_sensitive(!da.as_ref().is_some_and(|v| v.cifrato));
    let sotto = riquadro("Tipo e formato del file di disco fisso", &g);

    let colonna = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        f(colonna.upcast_ref(), 10);
    }
    colonna.set_hexpand(true);
    colonna.append(&sopra);
    colonna.append(&sotto);
    let illustrazione = gtk::Picture::new();
    illustrazione.set_paintable(icone::texture("procedura-illustrazione", 290).as_ref());
    illustrazione.set_can_shrink(true);
    illustrazione.set_size_request(145, 290);
    let centro = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    centro.append(&illustrazione);
    centro.append(&colonna);
    centro.set_vexpand(true);
    let (fondo, _, fine) = fondo(&d, "supporti", "_Fine");
    fondo.add_css_class("fondo-procedura");
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    radice.append(&centro);
    radice.append(&fondo);
    d.set_child(Some(&radice));
    d.set_default_widget(Some(&fine));
    percorso.set_activates_default(true);
    chiudi_con_esc(&d);

    // il segno verde nel campo dice che il percorso va bene, come nell'originale
    let verifica: Rc<dyn Fn()> = {
        let (percorso, fine, formato, prealloca, dividi) = (percorso.clone(), fine.clone(), formato.clone(), prealloca.clone(), dividi.clone());
        Rc::new(move || {
            let p = PathBuf::from(percorso.text().trim());
            let e = if !p.is_absolute() || p.file_name().is_none() || percorso.text().ends_with('/') {
                Some("Scrivi il percorso completo del file.")
            } else if p.exists() {
                Some("Il file esiste già: scegli un altro nome.")
            } else {
                None
            };
            let i = icone::texture(if e.is_some() { "avviso" } else { "ok" }, 12);
            percorso.set_icon_from_paintable(gtk::EntryIconPosition::Secondary, i.as_ref());
            percorso.set_icon_tooltip_text(gtk::EntryIconPosition::Secondary, e.map(tr).as_deref());
            fine.set_sensitive(e.is_none());
            dividi.set_sensitive(FORMATI_DISCO[formato.selected() as usize].1 == "vmdk" && !prealloca.is_active());
        })
    };
    verifica();
    let f = verifica.clone();
    percorso.connect_changed(move |_| f());
    let f = verifica.clone();
    prealloca.connect_toggled(move |_| f());
    {
        let (percorso, f) = (percorso.clone(), verifica.clone());
        formato.connect_selected_notify(move |x| {
            // cambia solo un'estensione di disco: «ubuntu 24.04» non ne ha una
            let mut p = PathBuf::from(percorso.text().as_str());
            if p.extension().is_some_and(|e| FORMATI_DISCO.iter().any(|f| e == f.2)) {
                p.set_extension("");
            }
            percorso.set_text(&format!("{}.{}", p.display(), FORMATI_DISCO[x.selected() as usize].2));
            f();
        });
    }
    {
        let (d, percorso) = (d.clone(), percorso.clone());
        sfoglia.connect_clicked(move |_| {
            let c = percorso.clone();
            scegli(&d, "Scegli dove salvare il file di disco", Path::new(&percorso.text()), TipoDispositivo::DiscoFisso, move |p| c.set_text(&p.to_string_lossy()));
        });
    }
    let (w, poi, campo) = (d.clone(), Rc::new(poi), percorso.clone());
    fine.connect_clicked(move |_| {
        let f = FORMATI_DISCO[formato.selected() as usize];
        let mut p = PathBuf::from(percorso.text().trim());
        // senza estensione non si saprebbe più riconoscere il formato
        if p.extension().is_none_or(|e| e != f.2) {
            p = PathBuf::from(format!("{}.{}", p.display(), f.2));
        }
        let n = Nuovo { percorso: p.clone(), formato: f.1.into(), byte: misura.byte(), prealloca: prealloca.is_active(), dividi: dividi.is_active() && dividi.is_sensitive() };
        if let Some(l) = p.parent().and_then(crate::cifratura::spazio_libero).filter(|l| n.prealloca && *l < n.byte) {
            return errore(&w, &format!("{} {}, {} {}.", tr("Non c'è abbastanza spazio: servono"), dimensione(n.byte), tr("sono liberi"), dimensione(l)));
        }
        let (w2, poi, da2) = (w.clone(), poi.clone(), da.clone());
        let esegui = move |chiavi: Chiavi| {
            let annulla = Arc::new(AtomicBool::new(false));
            let an = annulla.clone();
            let testo = match &da2 {
                Some(v) => format!("{} «{}»...", tr("Copia di"), nome(&v.s.percorso)),
                None => format!("{} «{}»...", tr("Creazione di"), nome(&n.percorso)),
            };
            // solo una copia si può fermare: creare un disco è un comando solo
            let ferma = da2.is_some().then_some(annulla);
            let lavoro = move |av: crate::istantanee::Avanzamento| match &da2 {
                Some(v) => media::copia_disco(&situazione().1, &v.s.percorso, &n, &chiavi, av, &an),
                None => supporti::crea_disco(&n.percorso, &n.formato, n.byte, n.prealloca, n.dividi),
            };
            lavora(&w2.clone(), &testo, ferma, lavoro, move |r| match r.and_then(|_| registra(&p, TipoDispositivo::DiscoFisso)) {
                Ok(()) => {
                    w2.close();
                    poi(p);
                }
                Err(e) => errore(&w2, &format!("{}\n\n{}", tr(if copia { "Impossibile copiare il disco." } else { "Impossibile creare il disco." }), tr(&e))),
            });
        };
        match &da {
            Some(v) => con_password(&w, v, esegui),
            None => esegui(Chiavi::new()),
        }
    });
    d.present();
    campo.grab_focus();
    campo.set_position(-1);
}

/// Selettore dei supporti: sceglie un'immagine fra quelle conosciute, o ne
/// aggiunge e ne crea. `poi` riceve `None` per un lettore vuoto.
pub fn selettore(padre: &gtk::Window, macchina: &str, genere: TipoDispositivo, poi: impl Fn(Option<PathBuf>) + 'static) {
    let titolo = if genere == TipoDispositivo::LettoreFloppy { "Selettore dischi floppy" } else { "Selettore dischi ottici" };
    let d = gtk::Window::builder().title(format!("{macchina} - {}", tr(titolo))).transient_for(padre).modal(true).default_width(620).default_height(420).build();
    d.add_css_class("bisarca");
    let e = Rc::new(Elenco::nuovo(genere));
    let ricarica: Rc<dyn Fn(Option<PathBuf>)> = {
        let e = Rc::downgrade(&e);
        Rc::new(move |p| {
            let Some(e) = e.upgrade() else { return };
            let (g, m) = situazione();
            e.riempi(&media::elenco(&g, &m), p.as_deref().or(e.scelto().as_deref()), &(Rc::new(|_| ()) as Rc<dyn Fn(PathBuf)>));
        })
    };
    ricarica(None);
    let b = barra_pulsanti();
    let aggiungi = pulsante_grande(&format!("{}-aggiungi", famiglia(genere)), "Aggiungi", None);
    let nuovo = pulsante_grande(&format!("{}-crea", famiglia(genere)), "Crea", None);
    b.append(&aggiungi);
    b.append(&nuovo);
    let (fondo, annulla, ok) = fondo(&d, "supporti", "_Scegli");
    let (vuoto, _) = pulsante("rimuovi-collegamento", "_Lascia vuoto");
    vuoto.insert_before(&fondo, Some(&annulla));
    for f in [gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        f(fondo.upcast_ref(), 10);
    }
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    radice.append(&b);
    radice.append(&e.radice);
    radice.append(&fondo);
    d.set_child(Some(&radice));
    d.set_default_widget(Some(&ok));
    chiudi_con_esc(&d);
    {
        let (w, r) = (d.clone(), ricarica.clone());
        aggiungi.connect_clicked(move |_| {
            let (d2, r) = (w.clone(), r.clone());
            super::impostazioni::archiviazione::scegli_file(Some(&w), "Scegli un file di disco virtuale", genere, move |p| match registra(&p, genere) {
                Ok(()) => r(Some(p)),
                Err(e) => errore(&d2, &e),
            });
        });
        let d = d.downgrade();
        nuovo.connect_clicked(move |_| {
            if let Some(d) = d.upgrade() {
                let r = ricarica.clone();
                crea(&d, genere, move |p| r(Some(p)));
            }
        });
    }
    let poi = Rc::new(poi);
    {
        let (d, poi) = (d.clone(), poi.clone());
        vuoto.connect_clicked(move |_| {
            d.close();
            poi(None);
        });
        let ok = ok.clone();
        e.lista.connect_row_activated(move |_, _| ok.emit_clicked());
    }
    let (w, lista) = (d.clone(), e.lista.clone());
    ok.connect_clicked(move |_| {
        if let Some(p) = e.scelto() {
            w.close();
            poi(Some(p));
        }
    });
    d.present();
    if let Some(r) = lista.selected_row() {
        r.grab_focus();
    }
}
