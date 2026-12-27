// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! «Utilizzo delle risorse» di una macchina (scheda del gestore e finestra
//! «Informazioni di sessione») e strumento Risorse con tutte le macchine, come
//! VirtualBox 7.2. Le misure le prende `crate::risorse`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::finestra::{barra_pulsanti, contenuto_pulsante, pulsante_grande};
use super::util::{dimensione, etichetta, tr};
use super::{icone_menu, istantanee};
use crate::config::{AspettoRisorse, Globale};
use crate::risorse::{Computer, Conta, Flusso, Lettore, LettoreComputer, Punto};

/// Secondi mostrati nei grafici.
const SECONDI: usize = 120;
const GRIGIO: gdk::RGBA = gdk::RGBA::new(0.5, 0.5, 0.5, 1.0);

/// Una macchina da guardare.
#[derive(Clone, Debug, PartialEq)]
pub struct Macchina {
    pub uuid: String,
    pub nome: String,
    pub cpu: u32,
    pub accesa: bool,
}

// ---------------------------------------------------------------- misure

struct Seguita {
    lettore: Arc<Mutex<Lettore>>,
    in_corso: Rc<Cell<bool>>,
}

/// Prende le misure delle macchine accese una volta al secondo, fuori dal
/// thread grafico, e tiene gli ultimi due minuti.
#[derive(Default)]
pub struct Misure {
    seguite: RefCell<HashMap<String, Seguita>>,
    storia: RefCell<HashMap<String, VecDeque<Punto>>>,
    ultima: Cell<Option<Instant>>,
}

impl Misure {
    /// Un giro di letture; `poi` è chiamata a ogni macchina letta.
    pub fn batti(self: &Rc<Self>, accese: &[Macchina], poi: &Rc<dyn Fn()>) {
        let ora = Instant::now();
        if self.ultima.replace(Some(ora)).is_some_and(|u| ora - u > Duration::from_secs(4)) {
            // nessuno guardava: un grafico con un buco in mezzo ingannerebbe
            self.seguite.borrow_mut().clear();
            self.storia.borrow_mut().clear();
        }
        let vive = |u: &String| accese.iter().any(|m| m.uuid == *u);
        self.seguite.borrow_mut().retain(|u, s| vive(u) && (s.in_corso.get() || s.lettore.lock().unwrap().valido()));
        self.storia.borrow_mut().retain(|u, _| vive(u));
        for m in accese {
            let (lettore, in_corso) = {
                let mut seguite = self.seguite.borrow_mut();
                if !seguite.contains_key(&m.uuid) {
                    let Some(l) = Lettore::nuovo(&m.uuid, m.cpu) else { continue };
                    self.storia.borrow_mut().remove(&m.uuid);
                    seguite.insert(m.uuid.clone(), Seguita { lettore: Arc::new(Mutex::new(l)), in_corso: Rc::default() });
                }
                let s = &seguite[&m.uuid];
                (Arc::clone(&s.lettore), s.in_corso.clone())
            };
            if in_corso.replace(true) {
                continue;
            }
            let (io, uuid, poi) = (self.clone(), m.uuid.clone(), poi.clone());
            glib::spawn_future_local(async move {
                let p = gio::spawn_blocking(move || lettore.lock().unwrap().leggi()).await;
                in_corso.set(false);
                let Ok(p) = p else { return };
                if io.seguite.borrow().contains_key(&uuid) {
                    let mut storia = io.storia.borrow_mut();
                    let v = storia.entry(uuid).or_default();
                    v.push_back(p);
                    if v.len() > SECONDI + 1 {
                        v.pop_front();
                    }
                }
                poi();
            });
        }
    }

    fn di(&self, uuid: &str) -> Vec<Punto> {
        self.storia.borrow().get(uuid).map(|v| v.iter().copied().collect()).unwrap_or_default()
    }

    fn ultimo(&self, uuid: &str) -> Option<Punto> {
        self.storia.borrow().get(uuid)?.back().copied()
    }

    /// «Ripristina»: il grafico scelto ricomincia da capo.
    fn azzera(&self, uuid: &str, quale: Quale) {
        for p in self.storia.borrow_mut().get_mut(uuid).into_iter().flatten() {
            match quale {
                Quale::Cpu => p.cpu = None,
                Quale::Ram => p.ram = None,
                Quale::Rete => p.rete = None,
                Quale::Disco => p.disco = None,
            }
        }
    }
}

// ---------------------------------------------------------------- grafici

#[derive(Clone, Copy, Debug, PartialEq)]
enum Quale {
    Cpu,
    Ram,
    Rete,
    Disco,
}

const GRAFICI: [(Quale, &str); 4] = [(Quale::Cpu, "Carico CPU"), (Quale::Ram, "Utilizzo RAM"), (Quale::Rete, "Velocità di rete"), (Quale::Disco, "IO disco")];

impl Quale {
    /// I due valori del grafico (per la RAM solo il primo).
    fn valori(self, p: &Punto) -> Option<(f64, f64)> {
        let f = |f: Flusso| (f.entrata.al_secondo, f.uscita.al_secondo);
        match self {
            Quale::Cpu => p.cpu,
            Quale::Ram => p.ram.map(|(t, l)| ((t - l) as f64, 0.0)),
            Quale::Rete => p.rete.map(f),
            Quale::Disco => p.disco.map(f),
        }
    }

    /// Fondo scala.
    fn massimo(self, v: &[Punto]) -> f64 {
        match self {
            Quale::Cpu => 100.0,
            Quale::Ram => v.iter().rev().find_map(|p| p.ram).map_or(1.0, |r| r.0 as f64),
            _ => tondo(v.iter().filter_map(|p| self.valori(p)).fold(0.0, |m, (a, b)| m.max(a).max(b))),
        }
    }

    fn scrivi(self, v: f64) -> String {
        if self == Quale::Cpu { format!("{v:.0}%") } else { dimensione(v as u64) }
    }

    fn a_torta(self) -> bool {
        matches!(self, Quale::Cpu | Quale::Ram)
    }

    /// Righe di testo accanto al grafico: testo e serie di cui prende il colore (0 = nero).
    fn righe(self, p: Option<&Punto>) -> Vec<(String, u8)> {
        let riga = |t: &str, v: Option<String>, c: u8| (format!("{}: {}", tr(t), v.as_deref().unwrap_or("--")), c);
        match self {
            Quale::Cpu => {
                let c = p.and_then(|p| p.cpu);
                vec![riga("Carico del guest", c.map(|c| format!("{:.0}%", c.0)), 1), riga("Carico VMM", c.map(|c| format!("{:.0}%", c.1)), 2)]
            }
            Quale::Ram => {
                let r = p.and_then(|p| p.ram);
                vec![riga("Totali", r.map(|r| dimensione(r.0)), 0), riga("Liberi", r.map(|r| dimensione(r.1)), 2), riga("Usato", r.map(|r| dimensione(r.0 - r.1)), 1)]
            }
            Quale::Rete | Quale::Disco => {
                let (f, nomi) = if self == Quale::Rete {
                    (p.and_then(|p| p.rete), ["Velocità di scaricamento", "Totale scaricato", "Velocità di invio", "Totale inviato"])
                } else {
                    (p.and_then(|p| p.disco), ["Velocità di scrittura", "Totale scritti", "Velocità di lettura", "Totale letti"])
                };
                let v = |c: fn(&Flusso) -> Conta| f.as_ref().map(c);
                let (e, u) = (v(|f| f.entrata), v(|f| f.uscita));
                vec![
                    riga(nomi[0], e.map(|c| velocita(c.al_secondo)), 1),
                    riga(nomi[1], e.map(|c| dimensione(c.totale)), 1),
                    riga(nomi[2], u.map(|c| velocita(c.al_secondo)), 2),
                    riga(nomi[3], u.map(|c| dimensione(c.totale)), 2),
                ]
            }
        }
    }
}

fn velocita(v: f64) -> String {
    format!("{}/s", dimensione(v as u64))
}

/// Fondo scala «tondo»: la prima potenza di 2 che contiene il valore, almeno 1 KB.
fn tondo(v: f64) -> f64 {
    let mut m = 1024.0;
    while m < v {
        m *= 2.0;
    }
    m
}

fn colore(t: &str) -> gdk::RGBA {
    gdk::RGBA::parse(t).unwrap_or(gdk::RGBA::BLACK)
}

fn usa(c: &gtk::cairo::Context, k: &gdk::RGBA, opaco: f64) {
    c.set_source_rgba(k.red().into(), k.green().into(), k.blue().into(), opaco);
}

fn markup(k: &gdk::RGBA) -> String {
    let n = |x: f32| (x * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", n(k.red()), n(k.green()), n(k.blue()))
}

/// Ciambella: parti (frazione, colore) da mezzogiorno in senso orario.
fn ciambella(c: &gtk::cairo::Context, x: f64, y: f64, raggio: f64, parti: &[(f64, gdk::RGBA)]) {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let mut da = -FRAC_PI_2;
    for (quanto, k) in parti {
        let a = da + quanto.clamp(0.0, 1.0) * TAU;
        if a - da > 1e-4 {
            c.new_path();
            c.arc(x, y, raggio, da, a);
            c.arc_negative(x, y, raggio * 0.48, a, da);
            c.close_path();
            usa(c, k, 1.0);
            let _ = c.fill();
        }
        da = a;
    }
}

fn scritta(c: &gtk::cairo::Context, t: &str, x: f64, y: f64, allinea: f64) {
    let l = c.text_extents(t).map(|e| e.x_advance()).unwrap_or(0.0);
    c.move_to(x - l * allinea, y);
    let _ = c.show_text(t);
}

struct Grafico {
    quale: Quale,
    radice: gtk::Box,
    testo: gtk::Label,
    area: gtk::DrawingArea,
    torta: Cell<bool>,
    ad_area: Cell<bool>,
    mouse: Cell<Option<f64>>,
}

/// Bordi del riquadro dentro l'area da disegno.
const DESTRA: f64 = 68.0;
const SOTTO: f64 = 18.0;
const SOPRA: f64 = 6.0;

impl Grafico {
    fn nuovo(quale: Quale) -> Rc<Grafico> {
        let radice = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        radice.add_css_class("grafico-risorse");
        let testo = gtk::Label::builder().xalign(0.0).width_request(205).build();
        let area = gtk::DrawingArea::builder().hexpand(true).content_height(112).content_width(190).build();
        radice.append(&testo);
        radice.append(&area);
        Rc::new(Grafico { quale, radice, testo, area, torta: Cell::new(true), ad_area: Cell::new(true), mouse: Cell::new(None) })
    }

    fn scrivi(&self, nome: &str, p: Option<&Punto>, colori: &[gdk::RGBA; 2]) {
        let vivo = p.is_some_and(|p| self.quale.valori(p).is_some());
        let mut t = format!("<b>{}</b>", glib::markup_escape_text(&tr(nome)));
        for (riga, serie) in self.quale.righe(p) {
            let riga = glib::markup_escape_text(&riga);
            t += &match serie {
                _ if !vivo => format!("\n{riga}"),
                0 => format!("\n{riga}"),
                n => format!("\n<span foreground=\"{}\">{riga}</span>", markup(&colori[usize::from(n) - 1])),
            };
        }
        self.testo.set_markup(&t);
        if vivo { self.testo.remove_css_class("dim-label") } else { self.testo.add_css_class("dim-label") }
        self.area.queue_draw();
    }

    fn disegna(&self, c: &gtk::cairo::Context, larga: f64, alta: f64, v: &[Punto], colori: &[gdk::RGBA; 2], perche: Option<&str>) {
        let (l, h) = (larga - DESTRA, alta - SOTTO - SOPRA);
        let x = |fa: f64| l - fa * l / SECONDI as f64;
        let vivo = v.iter().any(|p| self.quale.valori(p).is_some());
        // griglia
        c.set_line_width(1.0);
        c.set_source_rgb(0.8, 0.8, 0.8);
        for i in 1..6 {
            let a = (f64::from(i) * l / 6.0).round() + 0.5;
            c.move_to(a, SOPRA);
            c.line_to(a, SOPRA + h);
        }
        for i in 1..4 {
            let b = (SOPRA + f64::from(i) * h / 4.0).round() + 0.5;
            c.move_to(0.0, b);
            c.line_to(l, b);
        }
        let _ = c.stroke();
        c.select_font_face("Sans", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Normal);
        c.set_font_size(11.0);
        usa(c, &GRIGIO, 1.0);
        scritta(c, &format!("{SECONDI} s"), 0.0, alta - 4.0, 0.0);
        for s in [100, 80, 60, 40, 20, 0] {
            // grafico stretto: «100» finirebbe sopra «120 s»
            if s == 100 && l < 300.0 {
                continue;
            }
            scritta(c, &s.to_string(), x(f64::from(s)), alta - 4.0, 0.5);
        }
        // dati: il più recente a destra
        let massimo = self.quale.massimo(v);
        let y = |n: f64| SOPRA + h - (n / massimo).clamp(0.0, 1.0) * h;
        let area = self.quale.a_torta() && self.ad_area.get();
        let punti: Vec<(f64, (f64, f64))> = v.iter().rev().enumerate().filter_map(|(fa, p)| Some((x(fa as f64), self.quale.valori(p)?))).collect();
        // tratti continui: dove manca una lettura la linea si interrompe
        let passo = l / SECONDI as f64 * 1.5;
        for pezzo in punti.chunk_by(|a, b| a.0 - b.0 < passo) {
            for serie in [0, 1] {
                if serie == 1 && self.quale == Quale::Ram {
                    continue;
                }
                // CPU: l'ospite sta sopra a QEMU, insieme fanno il totale
                let valore = |p: (f64, f64)| match (serie, self.quale) {
                    (0, Quale::Cpu) => p.0 + p.1,
                    (0, _) => p.0,
                    _ => p.1,
                };
                let base = |p: (f64, f64)| if serie == 0 && self.quale == Quale::Cpu { p.1 } else { 0.0 };
                c.new_path();
                for (a, p) in pezzo {
                    c.line_to(*a, y(valore(*p)));
                }
                if area {
                    for (a, p) in pezzo.iter().rev() {
                        c.line_to(*a, y(base(*p)));
                    }
                    c.close_path();
                    usa(c, &colori[serie], 0.6);
                    let _ = c.fill();
                } else {
                    usa(c, &colori[serie], 1.0);
                    c.set_line_width(2.0);
                    let _ = c.stroke();
                }
            }
        }
        c.set_line_width(1.0);
        c.set_source_rgb(0.5, 0.5, 0.5);
        c.rectangle(0.5, SOPRA + 0.5, l - 1.0, h - 1.0);
        let _ = c.stroke();
        if vivo {
            usa(c, &GRIGIO, 1.0);
            scritta(c, &self.quale.scrivi(massimo), l + 4.0, SOPRA + 9.0, 0.0);
            scritta(c, &self.quale.scrivi(massimo / 2.0), l + 4.0, SOPRA + h / 2.0 + 4.0, 0.0);
            if let Some(p) = v.iter().rev().find_map(|p| self.quale.valori(p)).filter(|_| self.quale.a_torta() && self.torta.get()) {
                let raggio = h / 2.0 - 2.0;
                ciambella(c, raggio + 3.0, SOPRA + h / 2.0, raggio, &[(p.1 / massimo, colori[1]), (p.0 / massimo, colori[0])]);
            }
        } else if let Some(t) = perche {
            c.set_font_size(10.0);
            c.set_source_rgb(0.3, 0.3, 0.3);
            for (i, r) in tr(t).split('\n').enumerate() {
                scritta(c, r, 6.0, SOPRA + 14.0 + 13.0 * i as f64, 0.0);
            }
        }
        // valori sotto il mouse
        if let Some(m) = self.mouse.get().filter(|m| *m < l && vivo) {
            let fa = ((l - m) * SECONDI as f64 / l).round() as usize;
            if let Some(p) = v.len().checked_sub(fa + 1).and_then(|i| self.quale.valori(&v[i])) {
                let a = x(fa as f64).round() + 0.5;
                c.set_source_rgb(0.2, 0.2, 0.2);
                c.move_to(a, SOPRA);
                c.line_to(a, SOPRA + h);
                let _ = c.stroke();
                let scrivi = |n: f64| if matches!(self.quale, Quale::Rete | Quale::Disco) { velocita(n) } else { self.quale.scrivi(n) };
                let t = if self.quale == Quale::Ram { scrivi(p.0) } else { format!("{} / {}", scrivi(p.0), scrivi(p.1)) };
                let lunga = c.text_extents(&t).map(|e| e.x_advance()).unwrap_or(0.0) + 8.0;
                let da = (a + 4.0).min(l - lunga).max(0.0);
                c.set_source_rgba(1.0, 1.0, 1.0, 0.85);
                c.rectangle(da, SOPRA + 2.0, lunga, 16.0);
                let _ = c.fill();
                c.set_source_rgb(0.1, 0.1, 0.1);
                scritta(c, &t, da + 4.0, SOPRA + 14.0, 0.0);
            }
        }
    }
}

// ---------------------------------------------------------------- scheda

struct Pagina {
    macchina: Macchina,
    grafici: Vec<Rc<Grafico>>,
}

/// La scheda «Utilizzo delle risorse»: una pagina per ogni macchina scelta.
pub struct Scheda {
    pub radice: gtk::Box,
    pub azioni: Vec<gio::SimpleAction>,
    quaderno: gtk::Notebook,
    pannello: gtk::Box,
    misure: Rc<Misure>,
    pagine: RefCell<Vec<Pagina>>,
    /// Pagina e grafico del menu aperto col tasto destro.
    scelto: Cell<(usize, usize)>,
    colori: Rc<Cell<[gdk::RGBA; 2]>>,
    attiva: Cell<bool>,
}

/// Nomi delle azioni, nell'ordine di `Scheda::azioni`.
const AZIONI: [&str; 6] = ["att-esporta", "att-risorse", "att-preferenze", "att-azzera", "att-torta", "att-area"];

/// I pulsanti grandi della scheda nella barra del gestore.
pub fn pulsanti() -> Vec<gtk::Widget> {
    let p = gtk::ToggleButton::new();
    p.add_css_class("pulsante-grande");
    p.set_child(Some(&contenuto_pulsante("risorse-preferenze", "Preferenze")));
    p.set_tooltip_text(Some(&tr("Preferenze")));
    p.set_action_name(Some("win.att-preferenze"));
    vec![
        pulsante_grande("risorse-esporta", "Esporta", Some("win.att-esporta")).upcast(),
        pulsante_grande("tool-risorse", "Risorse", Some("win.att-risorse")).upcast(),
        p.upcast(),
    ]
}

impl Scheda {
    pub fn nuova(misure: Rc<Misure>) -> Rc<Scheda> {
        let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
        radice.add_css_class("risorse");
        let quaderno = gtk::Notebook::new();
        quaderno.set_tab_pos(gtk::PositionType::Right);
        quaderno.set_vexpand(true);
        quaderno.set_scrollable(true);
        quaderno.set_show_border(false);
        radice.append(&quaderno);

        // --- preferenze: i colori delle due serie ---
        let pannello = gtk::Box::new(gtk::Orientation::Vertical, 0);
        pannello.set_visible(false);
        let linguette = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        linguette.add_css_class("linguette");
        let l = gtk::ToggleButton::with_label(&tr("Preferenze"));
        l.set_active(true);
        l.set_can_target(false);
        l.set_focusable(false);
        linguette.append(&l);
        pannello.append(&linguette);
        let dentro = gtk::Box::new(gtk::Orientation::Vertical, 6);
        dentro.add_css_class("pannello-registri");
        let aspetto = Globale::carica().risorse;
        let colori = Rc::new(Cell::new([colore(&aspetto.colore1), colore(&aspetto.colore2)]));
        let mut scelte = Vec::new();
        for (i, nome) in ["Colore serie di dati 1", "Colore serie di dati 2"].into_iter().enumerate() {
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            h.append(&etichetta(&tr(nome)));
            let b = gtk::ColorButton::with_rgba(&colori.get()[i]);
            b.set_title(&tr(nome));
            h.append(&b);
            dentro.append(&h);
            scelte.push(b);
        }
        let predefiniti = gtk::Button::with_label(&tr("Ripristina predefiniti"));
        predefiniti.set_halign(gtk::Align::Start);
        dentro.append(&predefiniti);
        pannello.append(&dentro);
        radice.append(&pannello);

        let spunta = |n: &str, v: bool| gio::SimpleAction::new_stateful(n, None, &v.to_variant());
        let azioni: Vec<gio::SimpleAction> =
            AZIONI.iter().enumerate().map(|(i, n)| if matches!(i, 2 | 4 | 5) { spunta(n, i != 2) } else { gio::SimpleAction::new(n, None) }).collect();
        let g = Rc::new(Scheda { radice, azioni, quaderno, pannello, misure, pagine: RefCell::default(), scelto: Cell::default(), colori, attiva: Cell::new(false) });

        for (i, b) in scelte.iter().enumerate() {
            let d = Rc::downgrade(&g);
            b.connect_color_set(move |b| {
                if let Some(g) = d.upgrade() {
                    let mut c = g.colori.get();
                    c[i] = b.rgba();
                    g.cambia_colori(c);
                }
            });
        }
        let d = Rc::downgrade(&g);
        predefiniti.connect_clicked(move |_| {
            if let Some(g) = d.upgrade() {
                let a = AspettoRisorse::default();
                let c = [colore(&a.colore1), colore(&a.colore2)];
                scelte.iter().zip(&c).for_each(|(b, c)| b.set_rgba(c));
                g.cambia_colori(c);
            }
        });
        let con = |f: fn(&Rc<Scheda>)| {
            let d = Rc::downgrade(&g);
            move || {
                if let Some(g) = d.upgrade() {
                    f(&g);
                }
            }
        };
        let f = con(|g| g.esporta());
        g.azioni[0].connect_activate(move |_, _| f());
        let f = con(|g| {
            if let Some((uuid, q, _)) = g.grafico_scelto() {
                g.misure.azzera(&uuid, q.quale);
                g.aggiorna();
            }
        });
        g.azioni[3].connect_activate(move |_, _| f());
        for i in [2, 4, 5] {
            let d = Rc::downgrade(&g);
            g.azioni[i].connect_change_state(move |a, v| {
                let (Some(g), Some(si)) = (d.upgrade(), v.and_then(|v| v.get::<bool>())) else { return };
                a.set_state(&si.to_variant());
                match (i, g.grafico_scelto()) {
                    (2, _) => g.pannello.set_visible(si),
                    (4, Some((_, q, _))) => q.torta.set(si),
                    (_, Some((_, q, _))) => q.ad_area.set(si),
                    _ => {}
                }
                g.aggiorna();
            });
        }
        g.attiva(false);
        g
    }

    /// L'azione «Risorse» che porta allo strumento la collega il gestore.
    pub fn azione_risorse(&self) -> &gio::SimpleAction {
        &self.azioni[1]
    }

    pub fn attiva(&self, si: bool) {
        self.attiva.set(si);
        let accesa = self.pagine.borrow().iter().any(|p| p.macchina.accesa);
        for (i, a) in self.azioni.iter().enumerate() {
            a.set_enabled(si && (i != 0 || accesa));
        }
    }

    pub fn imposta(self: &Rc<Self>, macchine: Vec<Macchina>) {
        let stesse = self.pagine.borrow().iter().map(|p| &p.macchina).eq(macchine.iter());
        if !stesse {
            let corrente = self.quaderno.current_page();
            let uuid = corrente.and_then(|i| self.pagine.borrow().get(i as usize).map(|p| p.macchina.uuid.clone()));
            while self.quaderno.n_pages() > 0 {
                self.quaderno.remove_page(Some(0));
            }
            let pagine: Vec<Pagina> = macchine.into_iter().enumerate().map(|(i, m)| self.pagina(i, m)).collect();
            self.quaderno.set_show_tabs(pagine.len() > 1);
            let scelta = pagine.iter().position(|p| Some(&p.macchina.uuid) == uuid.as_ref());
            *self.pagine.borrow_mut() = pagine;
            self.quaderno.set_current_page(scelta.map(|i| i as u32).or(Some(0)));
        }
        self.aggiorna();
    }

    fn pagina(self: &Rc<Self>, i: usize, macchina: Macchina) -> Pagina {
        let v = gtk::Box::new(gtk::Orientation::Vertical, 8);
        v.add_css_class("pagina-risorse");
        let mut grafici = Vec::new();
        for (k, (quale, _)) in GRAFICI.iter().enumerate() {
            let q = Grafico::nuovo(*quale);
            let (misure, uuid, colori, accesa, d) = (self.misure.clone(), macchina.uuid.clone(), self.colori.clone(), macchina.accesa, Rc::downgrade(&q));
            q.area.set_draw_func(move |_, c, l, a| {
                let Some(q) = d.upgrade() else { return };
                let perche = match q.quale {
                    Quale::Ram => Some("In attesa dei dati della macchina.\nIn Windows serve il driver balloon (virtio-win)."),
                    Quale::Rete => Some("Con questo QEMU la misura richiede\nqemu-guest-agent nella macchina."),
                    _ => None,
                };
                q.disegna(c, l.into(), a.into(), &misure.di(&uuid), &colori.get(), perche.filter(|_| accesa));
            });
            let m = gtk::EventControllerMotion::new();
            let d = Rc::downgrade(&q);
            m.connect_motion(move |_, x, _| {
                if let Some(q) = d.upgrade() {
                    q.mouse.set(Some(x));
                    q.area.queue_draw();
                }
            });
            let d = Rc::downgrade(&q);
            m.connect_leave(move |_| {
                if let Some(q) = d.upgrade() {
                    q.mouse.set(None);
                    q.area.queue_draw();
                }
            });
            q.area.add_controller(m);
            let destro = gtk::GestureClick::new();
            destro.set_button(3);
            let d = Rc::downgrade(self);
            destro.connect_pressed(move |gesto, _, x, y| {
                let (Some(g), Some(w)) = (d.upgrade(), gesto.widget()) else { return };
                gesto.set_state(gtk::EventSequenceState::Claimed);
                g.menu(i, k, &w, x, y);
            });
            q.radice.add_controller(destro);
            v.append(&q.radice);
            grafici.push(q);
        }
        let s = gtk::ScrolledWindow::builder().child(&v).has_frame(true).build();
        let l = gtk::Label::new(Some(&macchina.nome));
        self.quaderno.append_page(&s, Some(&l));
        Pagina { macchina, grafici }
    }

    fn grafico_scelto(&self) -> Option<(String, Rc<Grafico>, String)> {
        let (i, k) = self.scelto.get();
        let p = self.pagine.borrow();
        let p = p.get(i)?;
        Some((p.macchina.uuid.clone(), p.grafici.get(k)?.clone(), p.macchina.nome.clone()))
    }

    fn menu(&self, i: usize, k: usize, w: &gtk::Widget, x: f64, y: f64) {
        self.scelto.set((i, k));
        let Some((_, q, _)) = self.grafico_scelto() else { return };
        self.azioni[4].set_state(&q.torta.get().to_variant());
        self.azioni[5].set_state(&q.ad_area.get().to_variant());
        let Some(radice) = w.root() else { return };
        let radice: gtk::Widget = radice.upcast();
        let (rx, ry) = w.translate_coordinates(&radice, x, y).unwrap_or((x, y));
        icone_menu::contestuale(&radice, rx, ry, &super::menu::contestuale_grafico(q.quale.a_torta()));
    }

    /// Riscrive testi e grafici con le ultime misure.
    pub fn aggiorna(&self) {
        let colori = self.colori.get();
        for p in self.pagine.borrow().iter() {
            let ultimo = self.misure.ultimo(&p.macchina.uuid);
            for (q, (_, nome)) in p.grafici.iter().zip(GRAFICI) {
                q.scrivi(nome, ultimo.as_ref(), &colori);
            }
        }
    }

    fn cambia_colori(&self, c: [gdk::RGBA; 2]) {
        self.colori.set(c);
        self.aggiorna();
        cambia_aspetto(|a| {
            a.colore1 = markup(&c[0]);
            a.colore2 = markup(&c[1]);
        });
    }

    /// «Esporta…»: le misure della macchina mostrata in un file di testo.
    fn esporta(self: &Rc<Self>) {
        let Some(padre) = self.radice.root().and_downcast::<gtk::Window>() else { return };
        let Some(m) = self.quaderno.current_page().and_then(|i| self.pagine.borrow().get(i as usize).map(|p| p.macchina.clone())) else { return };
        let testo = in_testo(&m.nome, &self.misure.di(&m.uuid));
        let ora = glib::DateTime::now_local().and_then(|d| d.format("%Y-%m-%d-%H-%M-%S")).map(|d| d.to_string()).unwrap_or_default();
        let d = gtk::FileChooserNative::new(Some(&tr("Esporta i dati dei grafici")), Some(&padre), gtk::FileChooserAction::Save, Some(&tr("_Salva")), Some(&tr("_Annulla")));
        d.set_current_name(&format!("{}-{ora}.txt", m.nome.replace('/', "-")));
        let _ = d.set_current_folder(Some(&gio::File::for_path(glib::home_dir())));
        let tieni = Rc::new(RefCell::new(None));
        let t2 = tieni.clone();
        d.connect_response(move |d, r| {
            if let Some(dove) = d.file().and_then(|f| f.path()).filter(|_| r == gtk::ResponseType::Accept) {
                if let Err(e) = std::fs::write(&dove, &testo) {
                    istantanee::errore(&padre, &format!("{}\n\n{}: {e}", tr("Impossibile salvare i dati."), dove.display()));
                }
            }
            t2.borrow_mut().take();
        });
        d.show();
        *tieni.borrow_mut() = Some(d);
    }
}

/// Tabella separata da tabulazioni, che un foglio di calcolo apre così com'è.
fn in_testo(nome: &str, v: &[Punto]) -> String {
    let titoli = ["Secondi fa", "CPU guest %", "CPU VMM %", "RAM totale", "RAM usata", "Rete scaricati/s", "Rete scaricati", "Rete inviati/s", "Rete inviati", "Disco scritti/s", "Disco scritti", "Disco letti/s", "Disco letti", "Uscite VM/s", "Uscite VM"];
    let mut t = format!("# {}: {nome}\n# {}\n{}\n", tr("Macchina virtuale"), tr("Memoria, rete e disco in byte"), titoli.map(tr).join("\t"));
    let conta = |c: Option<Conta>| c.map_or(["".into(), "".into()], |c| [format!("{:.0}", c.al_secondo), c.totale.to_string()]);
    for (i, p) in v.iter().enumerate() {
        let mut r = vec![(v.len() - 1 - i).to_string()];
        r.extend(p.cpu.map_or(["".into(), "".into()], |c| [format!("{:.1}", c.0), format!("{:.1}", c.1)]));
        r.extend(p.ram.map_or(["".into(), "".into()], |m| [m.0.to_string(), (m.0 - m.1).to_string()]));
        for c in [p.rete.map(|f| f.entrata), p.rete.map(|f| f.uscita), p.disco.map(|f| f.entrata), p.disco.map(|f| f.uscita), p.uscite] {
            r.extend(conta(c));
        }
        t += &(r.join("\t") + "\n");
    }
    t
}

fn cambia_aspetto(f: impl FnOnce(&mut AspettoRisorse)) {
    let mut g = Globale::carica();
    let prima = g.risorse.clone();
    f(&mut g.risorse);
    if g.risorse != prima {
        if let Err(e) = g.salva() {
            eprintln!("bisarca: preferenze delle risorse: {e}");
        }
    }
}

// ---------------------------------------------------------------- strumento

/// Colonne della tabella: chiave (nelle preferenze e nelle azioni) e titolo.
pub const COLONNE: [(&str, &str); 14] = [
    ("nome", "Nome MV"),
    ("guest", "CPU Guest"),
    ("vmm", "CPU VMM"),
    ("ram", "RAM Utilizzata/Totale"),
    ("ram-percento", "RAM %"),
    ("invio", "Velocità di invio della rete"),
    ("scaricamento", "Velocità di scaricamento della rete"),
    ("inviati", "Invio totale di rete"),
    ("scaricati", "Scaricamento totale di rete"),
    ("lettura", "Velocità lettura disco"),
    ("scrittura", "Velocità scrittura disco"),
    ("letti", "Totale lettura disco"),
    ("scritti", "Totale scrittura disco"),
    ("uscite", "Uscite VM"),
];

/// Testo e valore (per l'ordine) di ogni colonna.
fn celle(nome: &str, accesa: bool, p: Option<&Punto>) -> Vec<(String, f64)> {
    let nd = || (if accesa { "N/D".to_string() } else { String::new() }, -1.0);
    let testo = |v: Option<f64>, f: fn(f64) -> String| v.map_or_else(nd, |v| (f(v), v));
    let cento = |v: f64| format!("{v:.0}%");
    let byte = |v: f64| dimensione(v as u64);
    let (cpu, ram) = (p.and_then(|p| p.cpu), p.and_then(|p| p.ram));
    let (rete, disco) = (p.and_then(|p| p.rete), p.and_then(|p| p.disco));
    let usata = ram.map(|(t, l)| (t - l, t));
    vec![
        (nome.to_string(), 0.0),
        testo(cpu.map(|c| c.0), cento),
        testo(cpu.map(|c| c.1), cento),
        usata.map_or_else(nd, |(u, t)| (format!("{}/{}", dimensione(u), dimensione(t)), u as f64)),
        testo(usata.map(|(u, t)| 100.0 * u as f64 / t.max(1) as f64), cento),
        testo(rete.map(|r| r.uscita.al_secondo), velocita),
        testo(rete.map(|r| r.entrata.al_secondo), velocita),
        testo(rete.map(|r| r.uscita.totale as f64), byte),
        testo(rete.map(|r| r.entrata.totale as f64), byte),
        testo(disco.map(|r| r.uscita.al_secondo), velocita),
        testo(disco.map(|r| r.entrata.al_secondo), velocita),
        testo(disco.map(|r| r.uscita.totale as f64), byte),
        testo(disco.map(|r| r.entrata.totale as f64), byte),
        testo(p.and_then(|p| p.uscite).map(|c| c.totale as f64), |v| format!("{v:.0}")),
    ]
}

struct Riquadro {
    testo: gtk::Label,
    area: gtk::DrawingArea,
}

type Mostra = Box<dyn Fn(&str)>;

/// Strumento Risorse: il computer in alto e la tabella delle macchine.
pub struct Strumento {
    pub radice: gtk::Box,
    pub azioni: Vec<gio::SimpleAction>,
    misure: Rc<Misure>,
    riquadri: Vec<Riquadro>,
    computer: Rc<Cell<Computer>>,
    lettore: Arc<Mutex<LettoreComputer>>,
    in_corso: Cell<bool>,
    lista: gtk::ListBox,
    frecce: Vec<gtk::Label>,
    gruppi: Vec<gtk::SizeGroup>,
    testate: Vec<gtk::Button>,
    /// Uuid delle righe, nell'ordine mostrato, con le loro celle.
    righe: RefCell<Vec<(String, Vec<gtk::Label>)>>,
    macchine: RefCell<Vec<Macchina>>,
    ordine: Cell<(usize, bool)>,
    aspetto: RefCell<AspettoRisorse>,
    mostra: Mostra,
}

impl Strumento {
    /// `mostra`: porta alla scheda della macchina con quell'uuid.
    pub fn nuovo(misure: Rc<Misure>, mostra: Mostra) -> Rc<Strumento> {
        let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
        radice.add_css_class("risorse");
        let barra = barra_pulsanti();
        let colonne = gtk::MenuButton::new();
        colonne.set_has_frame(false);
        colonne.add_css_class("pulsante-grande");
        colonne.set_child(Some(&contenuto_pulsante("risorse-colonne", "Colonne")));
        colonne.set_tooltip_text(Some(&tr("Colonne")));
        colonne.set_menu_model(Some(&super::menu::colonne_risorse()));
        barra.append(&colonne);
        barra.append(&pulsante_grande("risorse-vai", "Utilizzo delle risorse", Some("win.ris-scheda")));
        radice.append(&barra);

        // --- il computer ---
        let testa = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        testa.add_css_class("computer-risorse");
        let computer: Rc<Cell<Computer>> = Rc::default();
        let mut riquadri = Vec::new();
        for i in 0..3 {
            if i > 0 {
                testa.append(&gtk::Separator::new(gtk::Orientation::Vertical));
            }
            let testo = gtk::Label::builder().xalign(0.0).build();
            let area = gtk::DrawingArea::builder().content_width(94).content_height(94).build();
            let c2 = computer.clone();
            area.set_draw_func(move |_, c, l, a| disegna_computer(c, l.into(), a.into(), i, &c2.get()));
            testa.append(&testo);
            testa.append(&area);
            riquadri.push(Riquadro { testo, area });
        }
        radice.append(&testa);

        // --- tabella: intestazioni e righe con le stesse larghezze ---
        let aspetto = Globale::carica().risorse;
        let tabella = gtk::Box::new(gtk::Orientation::Vertical, 0);
        tabella.add_css_class("tabella-risorse");
        let intestazioni = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let (mut frecce, mut gruppi, mut testate) = (Vec::new(), Vec::new(), Vec::new());
        for (_, titolo) in COLONNE {
            let b = gtk::Button::new();
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let l = gtk::Label::builder().label(tr(titolo)).hexpand(true).build();
            let f = gtk::Label::builder().width_chars(2).build();
            h.append(&l);
            h.append(&f);
            b.set_child(Some(&h));
            let g = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
            g.add_widget(&b);
            intestazioni.append(&b);
            frecce.push(f);
            gruppi.push(g);
            testate.push(b);
        }
        tabella.append(&intestazioni);
        let lista = gtk::ListBox::new();
        lista.set_activate_on_single_click(false);
        lista.set_vexpand(true);
        tabella.append(&lista);
        let scorri = gtk::ScrolledWindow::builder().child(&tabella).vexpand(true).has_frame(true).build();
        // scegliere una riga, più larga della finestra, la farebbe scorrere in fondo a destra
        if let Some(v) = scorri.child().and_downcast::<gtk::Viewport>() {
            v.set_scroll_to_focus(false);
        }
        radice.append(&scorri);

        let mut azioni = vec![gio::SimpleAction::new("ris-scheda", None), gio::SimpleAction::new_stateful("ris-tutte", None, &aspetto.tutte.to_variant())];
        for (k, _) in COLONNE {
            let a = gio::SimpleAction::new_stateful(&format!("ris-col-{k}"), None, &(!aspetto.colonne_nascoste.iter().any(|n| n == k)).to_variant());
            // il nome si vede sempre
            a.set_enabled(k != "nome");
            azioni.push(a);
        }
        azioni[0].set_enabled(false);

        let g = Rc::new(Strumento {
            radice, azioni, misure, riquadri, computer, lettore: Arc::default(), in_corso: Cell::new(false), lista, frecce, gruppi, testate,
            righe: RefCell::default(),
            macchine: RefCell::default(),
            ordine: Cell::new((0, true)),
            aspetto: RefCell::new(aspetto),
            mostra,
        });
        let d = Rc::downgrade(&g);
        g.azioni[0].connect_activate(move |_, _| {
            if let Some(g) = d.upgrade() {
                g.vai();
            }
        });
        for a in &g.azioni[1..] {
            let d = Rc::downgrade(&g);
            a.connect_change_state(move |a, v| {
                let (Some(g), Some(si)) = (d.upgrade(), v.and_then(|v| v.get::<bool>())) else { return };
                a.set_state(&si.to_variant());
                {
                    let mut s = g.aspetto.borrow_mut();
                    match a.name().strip_prefix("ris-col-") {
                        Some(k) => {
                            s.colonne_nascoste.retain(|n| n != k);
                            if !si {
                                s.colonne_nascoste.push(k.into());
                            }
                        }
                        None => s.tutte = si,
                    }
                }
                let s = g.aspetto.borrow().clone();
                cambia_aspetto(|x| {
                    x.tutte = s.tutte;
                    x.colonne_nascoste = s.colonne_nascoste;
                });
                g.ricostruisci();
            });
        }
        for (i, b) in g.testate.iter().enumerate() {
            let d = Rc::downgrade(&g);
            b.connect_clicked(move |_| {
                if let Some(g) = d.upgrade() {
                    let (c, su) = g.ordine.get();
                    g.ordine.set((i, if c == i { !su } else { true }));
                    g.ricostruisci();
                }
            });
        }
        let d = Rc::downgrade(&g);
        g.lista.connect_row_selected(move |_, _| {
            if let Some(g) = d.upgrade() {
                g.attiva_scheda();
            }
        });
        let d = Rc::downgrade(&g);
        g.lista.connect_row_activated(move |_, _| {
            if let Some(g) = d.upgrade() {
                g.vai();
            }
        });
        let destro = gtk::GestureClick::new();
        destro.set_button(3);
        let d = Rc::downgrade(&g);
        destro.connect_pressed(move |gesto, _, x, y| {
            let Some(g) = d.upgrade() else { return };
            gesto.set_state(gtk::EventSequenceState::Claimed);
            if let Some(r) = g.lista.row_at_y(y as i32) {
                g.lista.select_row(Some(&r));
            }
            let Some(radice) = g.lista.root() else { return };
            let radice: gtk::Widget = radice.upcast();
            let (rx, ry) = g.lista.translate_coordinates(&radice, x, y).unwrap_or((x, y));
            icone_menu::contestuale(&radice, rx, ry, &super::menu::contestuale_risorse());
        });
        g.lista.add_controller(destro);
        g.ricostruisci();
        g.scrivi_computer();
        g
    }

    /// Uuid della riga scelta.
    fn scelta(&self) -> Option<String> {
        let i = self.lista.selected_row()?.index() as usize;
        self.righe.borrow().get(i).map(|(u, _)| u.clone())
    }

    /// «Utilizzo delle risorse» vale per una macchina accesa.
    fn attiva_scheda(&self) {
        let u = self.scelta();
        self.azioni[0].set_enabled(self.macchine.borrow().iter().any(|m| m.accesa && Some(&m.uuid) == u.as_ref()));
    }

    fn vai(&self) {
        if let Some(u) = self.scelta().filter(|_| self.azioni[0].is_enabled()) {
            (self.mostra)(&u);
        }
    }

    pub fn imposta(&self, macchine: Vec<Macchina>) {
        if *self.macchine.borrow() != macchine {
            *self.macchine.borrow_mut() = macchine;
            self.ricostruisci();
        }
    }

    /// Un giro di lettura del computer.
    pub fn batti(self: &Rc<Self>, cartella: PathBuf) {
        if self.in_corso.replace(true) {
            return;
        }
        let (g, l) = (self.clone(), Arc::clone(&self.lettore));
        glib::spawn_future_local(async move {
            let c = gio::spawn_blocking(move || l.lock().unwrap().leggi(&cartella)).await;
            g.in_corso.set(false);
            if let Ok(c) = c {
                g.computer.set(c);
                g.scrivi_computer();
            }
        });
    }

    fn scrivi_computer(&self) {
        let c = self.computer.get();
        let righe = |titolo: &str, a: String, b: String, tot: String| {
            format!(
                "<b>{}</b>\n<span foreground=\"{}\">{}</span>\n<span foreground=\"{}\">{}</span>\n{}",
                glib::markup_escape_text(&tr(titolo)), markup(&ROSSO), a, markup(&BLU), b, tot
            )
        };
        let testi = [
            righe("Carico CPU dell'host", format!("{}: {:.0}%", tr("Utente"), c.utente), format!("Kernel: {:.0}%", c.kernel), format!("{}: {:.0}%", tr("Totali"), c.utente + c.kernel)),
            memoria("Utilizzo della RAM dell'host", c.ram, &righe),
            memoria("File system dell'host", c.disco, &righe),
        ];
        for (r, t) in self.riquadri.iter().zip(testi) {
            r.testo.set_markup(&t);
            r.area.queue_draw();
        }
    }

    /// Le macchine da mostrare, nell'ordine scelto.
    fn ordinate(&self) -> Vec<(Macchina, Vec<(String, f64)>)> {
        let tutte = self.aspetto.borrow().tutte;
        let mut v: Vec<_> = self
            .macchine
            .borrow()
            .iter()
            .filter(|m| tutte || m.accesa)
            .map(|m| (m.clone(), celle(&m.nome, m.accesa, self.misure.ultimo(&m.uuid).as_ref())))
            .collect();
        let (c, su) = self.ordine.get();
        v.sort_by(|a, b| {
            let o = if c == 0 { a.0.nome.to_lowercase().cmp(&b.0.nome.to_lowercase()) } else { a.1[c].1.total_cmp(&b.1[c].1) };
            if su { o } else { o.reverse() }
        });
        v
    }

    fn ricostruisci(&self) {
        let scelta = self.scelta();
        let nascoste = self.aspetto.borrow().colonne_nascoste.clone();
        let si_vede: Vec<bool> = COLONNE.iter().map(|(k, _)| !nascoste.iter().any(|n| n == k)).collect();
        let (c, su) = self.ordine.get();
        for (i, (b, f)) in self.testate.iter().zip(&self.frecce).enumerate() {
            b.set_visible(si_vede[i]);
            f.set_text(if i != c { "" } else if su { "▾" } else { "▴" });
        }
        for (_, celle) in self.righe.borrow().iter() {
            celle.iter().zip(&self.gruppi).for_each(|(l, g)| g.remove_widget(l));
        }
        self.righe.borrow_mut().clear();
        while let Some(r) = self.lista.first_child() {
            self.lista.remove(&r);
        }
        let mut righe = Vec::new();
        for (m, celle) in self.ordinate() {
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let etichette: Vec<gtk::Label> = celle
                .iter()
                .zip(&self.gruppi)
                .enumerate()
                .map(|(i, ((t, _), g))| {
                    let l = gtk::Label::builder().label(t).xalign(0.0).visible(si_vede[i]).build();
                    l.add_css_class("cella");
                    g.add_widget(&l);
                    h.append(&l);
                    l
                })
                .collect();
            let r = gtk::ListBoxRow::new();
            r.set_child(Some(&h));
            self.lista.append(&r);
            righe.push((m.uuid, etichette));
        }
        let i = righe.iter().position(|(u, _)| Some(u) == scelta.as_ref());
        *self.righe.borrow_mut() = righe;
        self.lista.select_row(i.and_then(|i| self.lista.row_at_index(i as i32)).as_ref());
    }

    /// Nuove misure: si riscrivono le celle; si ricostruisce solo se cambia l'ordine.
    pub fn aggiorna(&self) {
        let v = self.ordinate();
        if self.righe.borrow().len() != v.len() {
            return self.ricostruisci();
        }
        // le righe restano le stesse anche se cambia l'ordine: rifarle ogni
        // secondo farebbe perdere i doppi clic; la selezione segue la macchina
        let scelta = self.scelta();
        for ((uuid, etichette), (m, celle)) in self.righe.borrow_mut().iter_mut().zip(&v) {
            uuid.clone_from(&m.uuid);
            etichette.iter().zip(celle).for_each(|(l, (t, _))| l.set_text(t));
        }
        if let Some(i) = v.iter().position(|(m, _)| Some(&m.uuid) == scelta.as_ref()) {
            self.lista.select_row(self.lista.row_at_index(i as i32).as_ref());
        }
        self.attiva_scheda();
    }
}

const ROSSO: gdk::RGBA = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
const BLU: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 1.0, 1.0);

fn memoria(titolo: &str, (tot, liberi): (u64, u64), righe: &dyn Fn(&str, String, String, String) -> String) -> String {
    let r = |t: &str, v: u64| format!("{}: {}", tr(t), dimensione(v));
    righe(titolo, r("Usato", tot.saturating_sub(liberi)), r("Liberi", liberi), r("Totali", tot))
}

fn disegna_computer(c: &gtk::cairo::Context, larga: f64, alta: f64, quale: usize, h: &Computer) {
    let (x, y, raggio) = (larga / 2.0, alta / 2.0, larga.min(alta) / 2.0 - 1.0);
    let usato = |(t, l): (u64, u64)| if t == 0 { 0.0 } else { (t - l.min(t)) as f64 / t as f64 };
    let (parti, righe) = match quale {
        0 => {
            c.set_source_rgb(0.8, 0.8, 0.8);
            c.set_line_width(1.0);
            for r in [raggio, raggio * 0.6] {
                c.new_path();
                c.arc(x, y, r, 0.0, std::f64::consts::TAU);
                let _ = c.stroke();
            }
            ([(h.utente / 100.0, ROSSO), (h.kernel / 100.0, BLU)], [h.mhz.to_string(), "MHz".into()])
        }
        n => {
            let u = usato(if n == 1 { h.ram } else { h.disco });
            ([(u, ROSSO), (if u > 0.0 { 1.0 - u } else { 0.0 }, BLU)], [format!("{:.0}%", u * 100.0), tr("Usato")])
        }
    };
    ciambella(c, x, y, raggio, &parti);
    c.new_path();
    c.arc(x, y, raggio * 0.6, 0.0, std::f64::consts::TAU);
    c.set_source_rgb(0.98, 0.976, 0.973);
    let _ = c.fill();
    c.select_font_face("Sans", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Normal);
    c.set_font_size(12.0);
    c.set_source_rgb(0.1, 0.1, 0.1);
    scritta(c, &righe[0], x, y - 3.0, 0.5);
    scritta(c, &righe[1], x, y + 13.0, 0.5);
}

// ---------------------------------------------------------------- sessione

/// «Informazioni di sessione» dalla finestra della macchina: dati e grafici.
pub fn finestra_sessione(padre: &gtk::Window, macchina: Macchina, dati: &[(String, String)]) -> gtk::Window {
    let w = gtk::Window::builder().title(format!("{} - {}", macchina.nome, tr("Informazioni di sessione"))).default_width(820).default_height(600).build();
    w.set_application(padre.application().as_ref());
    w.add_css_class("bisarca");
    let quaderno = gtk::Notebook::new();
    quaderno.set_vexpand(true);
    let griglia = gtk::Grid::builder().row_spacing(6).column_spacing(24).margin_top(12).margin_start(12).build();
    for (i, (nome, valore)) in dati.iter().enumerate() {
        griglia.attach(&etichetta(&format!("{nome}:")), 0, i as i32, 1, 1);
        let v = etichetta(valore);
        v.set_selectable(true);
        v.set_focusable(false);
        griglia.attach(&v, 1, i as i32, 1, 1);
    }
    let misure: Rc<Misure> = Rc::default();
    let scheda = Scheda::nuova(misure.clone());
    let gruppo = gio::SimpleActionGroup::new();
    scheda.azioni.iter().for_each(|a| gruppo.add_action(a));
    w.insert_action_group("win", Some(&gruppo));
    let pagina = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let barra = barra_pulsanti();
    // qui lo strumento Risorse non c'è
    for (i, b) in pulsanti().iter().enumerate() {
        if i != 1 {
            barra.append(b);
        }
    }
    pagina.append(&barra);
    pagina.append(&scheda.radice);
    quaderno.append_page(&griglia, Some(&gtk::Label::new(Some(&tr("Informazioni di esecuzione")))));
    quaderno.append_page(&pagina, Some(&gtk::Label::new(Some(&tr("Utilizzo delle risorse")))));
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    radice.append(&quaderno);
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.add_css_class("fondo-registri");
    let chiudi = istantanee::pulsante("annulla", "Chiudi").0;
    chiudi.set_hexpand(true);
    chiudi.set_halign(gtk::Align::End);
    let d = w.downgrade();
    chiudi.connect_clicked(move |_| {
        if let Some(w) = d.upgrade() {
            w.close();
        }
    });
    fondo.append(&chiudi);
    radice.append(&fondo);
    w.set_child(Some(&radice));
    istantanee::chiudi_con_esc(&w);
    scheda.imposta(vec![macchina.clone()]);
    scheda.attiva(true);
    let d = w.downgrade();
    let s = scheda.clone();
    let poi: Rc<dyn Fn()> = Rc::new(move || s.aggiorna());
    misure.batti(std::slice::from_ref(&macchina), &poi);
    glib::timeout_add_local(Duration::from_secs(1), move || {
        if d.upgrade().is_none_or(|w| !w.is_visible()) {
            return glib::ControlFlow::Break;
        }
        misure.batti(std::slice::from_ref(&macchina), &poi);
        glib::ControlFlow::Continue
    });
    w.present();
    w
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn scala_e_testi() {
        assert_eq!(tondo(0.0), 1024.0);
        assert_eq!(tondo(3000.0), 4096.0);
        assert_eq!(velocita(2048.0), "2,00 KB/s");
        assert_eq!(markup(&colore("#ff00ff")), "#ff00ff");
        let p = Punto { cpu: Some((40.4, 5.0)), ram: Some((1000, 250)), ..Default::default() };
        let c = celle("a", true, Some(&p));
        assert_eq!(c.len(), COLONNE.len());
        assert_eq!((c[1].0.as_str(), c[4].0.as_str(), c[5].0.as_str()), ("40%", "75%", "N/D"));
        assert_eq!(celle("a", false, None)[1].0, "");
        let t = in_testo("a", &[p, p]);
        let righe: Vec<&str> = t.lines().collect();
        assert_eq!(righe.len(), 5);
        assert!(righe[3].starts_with("1\t40.4\t5.0\t1000\t750\t\t"));
        assert!(righe[2..].iter().all(|r| r.split('\t').count() == 15));
        assert_eq!(Quale::Ram.valori(&p), Some((750.0, 0.0)));
    }
}
