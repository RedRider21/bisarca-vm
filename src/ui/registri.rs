// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Scheda Registri: il visualizzatore dei registri di VirtualBox 7.2, dentro il
//! gestore oppure sganciato in una finestra sua. Che cosa sono i registri e la
//! ricerca nel testo: `crate::registri`.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib, pango};

use super::finestra::{barra_pulsanti, contenuto_pulsante, pulsante_grande};
use super::util::{proteggi_campo, tr};
use super::{icone, icone_menu, istantanee};
use crate::config::{AspettoRegistri, Globale};
use crate::registri;

/// I pannelli in basso: azione, nome, icona.
pub const PANNELLI: [(&str, &str, &str); 4] = [
    ("log-trova", "Trova", "registro-trova"),
    ("log-filtro", "Filtro", "registro-filtro"),
    ("log-segnalibri", "Segnalibri", "registro-segnalibri"),
    ("log-preferenze", "Preferenze", "registro-preferenze"),
];
/// Quante corrispondenze si colorano al massimo.
const COLORATE: usize = 5000;

/// Una macchina di cui si guardano i registri: cartella `Logs` e nome.
pub type Macchina = (PathBuf, String);

#[derive(Default)]
struct Stato {
    macchine: Vec<Macchina>,
    file: Vec<PathBuf>,
    aperto: Option<PathBuf>,
    /// Testo intero del registro aperto, anche col filtro.
    testo: String,
    /// Righe mostrate (indici nel testo intero).
    righe: Vec<usize>,
    trovati: Vec<(i32, i32)>,
    attuale: Option<usize>,
    termini: Vec<String>,
    segnalibri: HashMap<PathBuf, BTreeSet<usize>>,
    /// Riga (mostrata) sotto il mouse.
    mouse: Option<i32>,
    aspetto: AspettoRegistri,
}

impl Stato {
    fn segnati(&self) -> Vec<usize> {
        self.aperto.as_ref().and_then(|p| self.segnalibri.get(p)).map(|s| s.iter().copied().collect()).unwrap_or_default()
    }
}

pub struct Registri {
    pub radice: gtk::Box,
    pub azioni: Vec<gio::SimpleAction>,
    striscia: gtk::Box,
    pagine: gtk::Stack,
    vuoto: gtk::Label,
    testo: gtk::TextView,
    stile: gtk::CssProvider,
    numeri: gtk::DrawingArea,
    pannello: gtk::Box,
    schede: Vec<gtk::ToggleButton>,
    pannelli: gtk::Stack,
    pub sgancia: gtk::Button,
    cerca: gtk::Entry,
    conta: gtk::Label,
    maiuscole: gtk::CheckButton,
    parola: gtk::CheckButton,
    evidenzia: gtk::CheckButton,
    tutti: gtk::CheckButton,
    termine: gtk::ComboBoxText,
    termini: gtk::Box,
    mostrate: gtk::Label,
    segnalibri: gtk::ComboBoxText,
    attivo: Cell<bool>,
    fermo: Cell<bool>,
    stato: RefCell<Stato>,
}

fn piccolo(icona: &str, aiuto: &str) -> gtk::Button {
    let b = gtk::Button::new();
    b.set_child(Some(&icone::immagine(icona, 18)));
    b.set_tooltip_text(Some(&tr(aiuto)));
    b.add_css_class("flat");
    b.set_valign(gtk::Align::Center);
    b
}

/// I pulsanti grandi del visualizzatore, per la barra del gestore o della sua finestra.
pub fn pulsanti() -> Vec<gtk::Widget> {
    let separatore = || gtk::Separator::new(gtk::Orientation::Vertical).upcast::<gtk::Widget>();
    let mut v = vec![pulsante_grande("registro-salva", "Salva", Some("win.log-salva")).upcast(), separatore()];
    for (azione, nome, icona) in PANNELLI {
        let b = gtk::ToggleButton::new();
        b.add_css_class("pulsante-grande");
        b.set_child(Some(&contenuto_pulsante(icona, nome)));
        b.set_tooltip_text(Some(&tr(nome)));
        b.set_action_name(Some(&format!("win.{azione}")));
        v.push(b.upcast());
    }
    v.push(separatore());
    v.push(pulsante_grande("registro-aggiorna", "Aggiorna", Some("win.log-aggiorna")).upcast());
    v.push(pulsante_grande("registro-ricarica", "Ricarica", Some("win.log-ricarica")).upcast());
    v
}

fn casella(testo: &str, attiva: bool) -> gtk::CheckButton {
    let c = gtk::CheckButton::with_mnemonic(&tr(testo));
    c.set_active(attiva);
    c.set_halign(gtk::Align::Start);
    c
}

fn riga() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 6)
}

impl Registri {
    pub fn nuovo() -> Rc<Self> {
        let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
        radice.add_css_class("registri");
        let striscia = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        striscia.add_css_class("linguette");
        let scorri = gtk::ScrolledWindow::builder().child(&striscia).hscrollbar_policy(gtk::PolicyType::External).vscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).build();
        radice.append(&scorri);

        // --- testo coi numeri di riga e i due pulsanti tondi ---
        let testo = gtk::TextView::builder().editable(false).cursor_visible(false).monospace(true).left_margin(4).build();
        testo.buffer().create_tag(Some("trovato"), &[("background", &"#ffe680")]);
        let stile = gtk::CssProvider::new();
        #[allow(deprecated)]
        testo.style_context().add_provider(&stile, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        let numeri = gtk::DrawingArea::new();
        numeri.add_css_class("numeri-riga");
        testo.set_gutter(gtk::TextWindowType::Left, Some(&numeri));
        let s = gtk::ScrolledWindow::builder().child(&testo).vexpand(true).has_frame(true).build();
        s.set_overlay_scrolling(false);
        let sopra = gtk::Overlay::new();
        sopra.set_child(Some(&s));
        let mut tondi = Vec::new();
        for (icona, aiuto, dove) in [("vai-fine", "Vai alla fine", gtk::Align::Start), ("vai-inizio", "Vai all'inizio", gtk::Align::End)] {
            let b = gtk::Button::new();
            b.set_child(Some(&icone::immagine(icona, 32)));
            b.set_tooltip_text(Some(&tr(aiuto)));
            b.add_css_class("tondo");
            b.set_halign(gtk::Align::End);
            b.set_valign(dove);
            b.set_focusable(false);
            sopra.add_overlay(&b);
            tondi.push(b);
        }
        let vuoto = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).margin_start(24).margin_end(24).vexpand(true).build();
        let pagine = gtk::Stack::new();
        pagine.set_vhomogeneous(false);
        pagine.add_named(&vuoto, Some("vuoto"));
        pagine.add_named(&sopra, Some("testo"));
        radice.append(&pagine);

        // --- pannelli in basso ---
        let pannello = gtk::Box::new(gtk::Orientation::Vertical, 0);
        pannello.set_visible(false);
        let linguette = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        linguette.add_css_class("linguette");
        let pannelli = gtk::Stack::new();
        pannelli.add_css_class("pannello-registri");
        let mut schede: Vec<gtk::ToggleButton> = Vec::new();
        for (_, nome, _) in PANNELLI {
            let b = gtk::ToggleButton::with_label(&tr(nome));
            b.set_group(schede.first());
            linguette.append(&b);
            schede.push(b);
        }

        let cerca = gtk::Entry::new();
        proteggi_campo(&cerca);
        let conta = gtk::Label::builder().halign(gtk::Align::End).margin_end(8).can_target(false).build();
        conta.add_css_class("conta-cerca");
        let campo = gtk::Overlay::new();
        campo.set_child(Some(&cerca));
        campo.add_overlay(&conta);
        campo.set_hexpand(true);
        let precedente = piccolo("cerca-precedente", "Vai alla corrispondenza precedente");
        let successivo = piccolo("cerca-successivo", "Vai alla corrispondenza successiva");
        let maiuscole = casella("Distingui le m_aiuscole", false);
        let parola = casella("Verifica la parola esa_tta", false);
        let evidenzia = casella("_Evidenzia tutto", true);
        let trova = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let r = riga();
        r.append(&campo);
        r.append(&precedente);
        r.append(&successivo);
        trova.append(&r);
        [&maiuscole, &parola, &evidenzia].into_iter().for_each(|c| trova.append(c));

        let o = gtk::CheckButton::with_label(&tr("Or"));
        let tutti = gtk::CheckButton::with_label(&tr("And"));
        tutti.set_group(Some(&o));
        o.set_active(true);
        o.set_tooltip_text(Some(&tr("Le righe che contengono almeno uno dei termini")));
        tutti.set_tooltip_text(Some(&tr("Le righe che contengono tutti i termini")));
        let modo = riga();
        modo.add_css_class("riquadro-modo");
        modo.set_halign(gtk::Align::Start);
        modo.append(&o);
        modo.append(&tutti);
        let termine = gtk::ComboBoxText::with_entry();
        termine.set_hexpand(true);
        let aggiungi = piccolo("filtro-aggiungi", "Aggiungi il termine al filtro");
        let r1 = riga();
        r1.append(&termine);
        r1.append(&aggiungi);
        let termini = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let scorri_termini = gtk::ScrolledWindow::builder().child(&termini).vscrollbar_policy(gtk::PolicyType::Never).hexpand(true).has_frame(true).build();
        let togli = piccolo("filtro-togli", "Togli tutti i termini");
        let r2 = riga();
        r2.append(&scorri_termini);
        r2.append(&togli);
        let mostrate = gtk::Label::builder().xalign(0.0).build();
        let filtro = gtk::Box::new(gtk::Orientation::Vertical, 6);
        filtro.append(&modo);
        filtro.append(&r1);
        filtro.append(&r2);
        filtro.append(&mostrate);

        let segnalibri = gtk::ComboBoxText::new();
        segnalibri.set_hexpand(true);
        for c in segnalibri.cells() {
            c.set_property("ellipsize", pango::EllipsizeMode::End);
        }
        let segni = riga();
        segni.set_valign(gtk::Align::Start);
        segni.append(&segnalibri);
        let bottoni_segni = [
            piccolo("segnalibro-vai", "Vai al segnalibro scelto"),
            piccolo("cerca-precedente", "Vai al segnalibro precedente"),
            piccolo("cerca-successivo", "Vai al segnalibro successivo"),
            piccolo("segnalibro-via", "Elimina il segnalibro scelto"),
            piccolo("segnalibri-via", "Elimina tutti i segnalibri"),
        ];
        bottoni_segni.iter().for_each(|b| segni.append(b));

        let aspetto = Globale::carica().registri;
        let con_numeri = casella("Mostra _numeri di riga", aspetto.numeri);
        let a_capo = casella("Interruzione _righe", aspetto.a_capo);
        let misura = gtk::SpinButton::with_range(6.0, 44.0, 1.0);
        misura.set_value(aspetto.dimensione.into());
        let carattere = piccolo("carattere", "Scegli il carattere...");
        let predefinite = piccolo("rigenera", "Riporta le preferenze ai valori iniziali");
        let r3 = riga();
        r3.append(&misura);
        r3.append(&gtk::Label::new(Some(&tr("Dimensione carattere"))));
        r3.append(&carattere);
        let preferenze = gtk::Box::new(gtk::Orientation::Vertical, 6);
        preferenze.append(&con_numeri);
        preferenze.append(&a_capo);
        let r4 = riga();
        r3.set_hexpand(true);
        r4.append(&r3);
        r4.append(&predefinite);
        preferenze.append(&r4);

        for (w, (id, _, _)) in [trova.upcast_ref::<gtk::Widget>(), filtro.upcast_ref(), segni.upcast_ref(), preferenze.upcast_ref()].into_iter().zip(PANNELLI) {
            pannelli.add_named(w, Some(id));
        }
        pannello.append(&linguette);
        pannello.append(&pannelli);
        radice.append(&pannello);
        let sgancia = istantanee::pulsante("finestra-sgancia", "Sgancia").0;
        sgancia.set_halign(gtk::Align::End);
        sgancia.add_css_class("sgancia");
        radice.append(&sgancia);

        let azione = |n: &str| gio::SimpleAction::new(n, None);
        let mut azioni: Vec<gio::SimpleAction> = ["log-salva", "log-aggiorna", "log-ricarica", "log-copia", "log-seleziona", "log-segnalibro"].map(azione).into();
        azioni.extend(PANNELLI.map(|(n, _, _)| gio::SimpleAction::new_stateful(n, None, &false.to_variant())));
        azioni.iter().for_each(|a| a.set_enabled(false));

        let g = Rc::new(Registri {
            radice, azioni, striscia, pagine, vuoto, testo, stile, numeri, pannello, schede, pannelli, sgancia, cerca, conta, maiuscole, parola, evidenzia, tutti,
            termine, termini, mostrate, segnalibri,
            attivo: Cell::new(false),
            fermo: Cell::new(false),
            stato: RefCell::new(Stato { aspetto, ..Default::default() }),
        });

        // --- collegamenti ---
        let con = |f: fn(&Rc<Self>)| {
            let d = Rc::downgrade(&g);
            move || {
                if let Some(g) = d.upgrade() {
                    f(&g);
                }
            }
        };
        let comandi: [fn(&Rc<Self>); 6] = [
            |g| g.salva(),
            |g| g.rileggi(),
            |g| g.ricarica(),
            |g| g.testo.buffer().copy_clipboard(&g.testo.clipboard()),
            |g| {
                let b = g.testo.buffer();
                b.select_range(&b.start_iter(), &b.end_iter());
            },
            |g| {
                let n = g.testo.buffer().iter_at_mark(&g.testo.buffer().get_insert()).line();
                g.segna(n);
            },
        ];
        for (a, f) in g.azioni.iter().zip(comandi) {
            let f = con(f);
            a.connect_activate(move |_, _| f());
        }
        for (i, a) in g.azioni[6..].iter().enumerate() {
            let d = Rc::downgrade(&g);
            a.connect_change_state(move |_, v| {
                if let (Some(g), Some(v)) = (d.upgrade(), v) {
                    g.mostra_pannello(v.get().unwrap_or(false).then_some(i));
                }
            });
            let d = Rc::downgrade(&g);
            g.schede[i].connect_toggled(move |b| {
                if let Some(g) = d.upgrade().filter(|g| b.is_active() && !g.fermo.get()) {
                    g.mostra_pannello(Some(i));
                }
            });
        }
        for (b, fine) in tondi.iter().zip([true, false]) {
            let t = g.testo.downgrade();
            b.connect_clicked(move |_| {
                if let Some(a) = t.upgrade().and_then(|t| t.vadjustment()) {
                    a.set_value(if fine { a.upper() - a.page_size() } else { 0.0 });
                }
            });
        }
        // cerca
        let f = con(|g| g.trova(true));
        g.cerca.connect_changed(move |_| f());
        for c in [&g.maiuscole, &g.parola, &g.evidenzia] {
            let f = con(|g| g.trova(true));
            c.connect_toggled(move |_| f());
        }
        let f = con(|g| g.salta(1));
        g.cerca.connect_activate(move |_| f());
        let f = con(|g| g.salta(1));
        successivo.connect_clicked(move |_| f());
        let f = con(|g| g.salta(-1));
        precedente.connect_clicked(move |_| f());
        // filtro
        let f = con(|g| g.aggiungi_termine());
        aggiungi.connect_clicked(move |_| f());
        if let Some(e) = g.termine.child().and_downcast::<gtk::Entry>() {
            proteggi_campo(&e);
            let f = con(|g| g.aggiungi_termine());
            e.connect_activate(move |_| f());
        }
        let f = con(|g| {
            g.stato.borrow_mut().termini.clear();
            g.filtro_cambiato();
        });
        togli.connect_clicked(move |_| f());
        let f = con(|g| g.riempi());
        g.tutti.connect_toggled(move |_| f());
        // segnalibri
        let azioni_segni: [fn(&Rc<Self>); 5] = [
            |g| g.vai_al_segnalibro(0),
            |g| g.vai_al_segnalibro(-1),
            |g| g.vai_al_segnalibro(1),
            |g| {
                let scelto = g.segnalibri.active().and_then(|i| g.stato.borrow().segnati().get(i as usize).copied());
                if let Some(r) = scelto {
                    g.cambia_segnalibri(|s| {
                        s.remove(&r);
                    });
                }
            },
            |g| g.cambia_segnalibri(|s| s.clear()),
        ];
        for (b, f) in bottoni_segni.iter().zip(azioni_segni) {
            let f = con(f);
            b.connect_clicked(move |_| f());
        }
        // preferenze
        {
            let d = Rc::downgrade(&g);
            con_numeri.connect_toggled(move |c| {
                if let Some(g) = d.upgrade() {
                    g.cambia_aspetto(|a| a.numeri = c.is_active());
                }
            });
            let d = Rc::downgrade(&g);
            a_capo.connect_toggled(move |c| {
                if let Some(g) = d.upgrade() {
                    g.cambia_aspetto(|a| a.a_capo = c.is_active());
                }
            });
            let d = Rc::downgrade(&g);
            misura.connect_value_changed(move |s| {
                if let Some(g) = d.upgrade() {
                    g.cambia_aspetto(|a| a.dimensione = s.value() as u32);
                }
            });
            let d = Rc::downgrade(&g);
            let (n, c, m) = (con_numeri.clone(), a_capo.clone(), misura.clone());
            predefinite.connect_clicked(move |_| {
                if let Some(g) = d.upgrade() {
                    let p = AspettoRegistri::default();
                    n.set_active(p.numeri);
                    c.set_active(p.a_capo);
                    m.set_value(p.dimensione.into());
                    g.cambia_aspetto(|a| *a = p);
                }
            });
            let d = Rc::downgrade(&g);
            carattere.connect_clicked(move |_| {
                if let Some(g) = d.upgrade() {
                    g.scegli_carattere(&misura);
                }
            });
        }
        // numeri di riga
        let d = Rc::downgrade(&g);
        g.numeri.set_draw_func(move |w, c, l, a| {
            if let Some(g) = d.upgrade() {
                g.disegna_numeri(w, c, l, a);
            }
        });
        // il testo si prende i clic anche qui: il doppio clic sui numeri va letto prima di lui
        let doppio = gtk::GestureClick::new();
        doppio.set_propagation_phase(gtk::PropagationPhase::Capture);
        let d = Rc::downgrade(&g);
        doppio.connect_pressed(move |gesto, volte, x, y| {
            let Some(g) = d.upgrade().filter(|g| g.numeri.is_visible() && x < f64::from(g.numeri.width())) else { return };
            gesto.set_state(gtk::EventSequenceState::Claimed);
            if volte == 2 {
                g.segna(g.riga_a(y));
            }
        });
        g.testo.add_controller(doppio);
        for w in [g.numeri.upcast_ref::<gtk::Widget>(), g.testo.upcast_ref()] {
            let m = gtk::EventControllerMotion::new();
            let d = Rc::downgrade(&g);
            m.connect_motion(move |_, _, y| {
                if let Some(g) = d.upgrade() {
                    g.sotto_il_mouse(Some(g.riga_a(y)));
                }
            });
            let d = Rc::downgrade(&g);
            m.connect_leave(move |_| {
                if let Some(g) = d.upgrade() {
                    g.sotto_il_mouse(None);
                }
            });
            w.add_controller(m);
        }
        // scorrendo o cambiando misura i numeri si ridisegnano
        let segui = {
            let n = g.numeri.downgrade();
            move |a: &gtk::Adjustment| {
                for segnale in ["value-changed", "changed"] {
                    let n = n.clone();
                    a.connect_local(segnale, false, move |_| {
                        if let Some(n) = n.upgrade() {
                            n.queue_draw();
                        }
                        None
                    });
                }
            }
        };
        g.testo.vadjustment().iter().for_each(&segui);
        g.testo.connect_vadjustment_notify(move |t| t.vadjustment().iter().for_each(&segui));
        // il menu del tasto destro è il nostro, non quello di GTK
        let destro = gtk::GestureClick::new();
        destro.set_button(3);
        destro.set_propagation_phase(gtk::PropagationPhase::Capture);
        let d = Rc::downgrade(&g);
        destro.connect_pressed(move |gesto, _, x, y| {
            let Some(g) = d.upgrade() else { return };
            gesto.set_state(gtk::EventSequenceState::Claimed);
            g.menu_del_testo(x, y);
        });
        g.testo.add_controller(destro);
        let d = Rc::downgrade(&g);
        g.testo.buffer().connect_has_selection_notify(move |b| {
            if let Some(g) = d.upgrade() {
                g.azioni[3].set_enabled(g.attivo.get() && b.has_selection());
            }
        });
        g.applica_aspetto();
        g.termini_cambiati();
        g
    }

    /// Le azioni valgono solo quando il visualizzatore è davanti.
    pub fn attiva(&self, si: bool) {
        self.attivo.set(si);
        let aperto = si && self.stato.borrow().aperto.is_some();
        for a in &self.azioni {
            a.set_enabled(match a.name().as_str() {
                "log-ricarica" => si && !self.stato.borrow().macchine.is_empty(),
                "log-copia" => aperto && self.testo.buffer().has_selection(),
                _ => aperto,
            });
        }
    }

    /// Le macchine scelte: rilegge solo se sono cambiate loro o i loro file.
    pub fn imposta(self: &Rc<Self>, macchine: Vec<Macchina>) {
        let stesse = self.stato.borrow().macchine == macchine;
        let file: Vec<PathBuf> = macchine.iter().flat_map(|(d, _)| registri::elenco(d)).collect();
        if stesse && self.stato.borrow().file == file {
            return;
        }
        let prima = {
            let mut s = self.stato.borrow_mut();
            s.macchine = macchine;
            s.file = file;
            s.aperto.clone().filter(|p| stesse && s.file.contains(p))
        };
        self.ricostruisci(prima);
    }

    pub fn macchine(&self) -> Vec<Macchina> {
        self.stato.borrow().macchine.clone()
    }

    pub fn aperto(&self) -> Option<PathBuf> {
        self.stato.borrow().aperto.clone()
    }

    /// Linguette: per ogni macchina il nome e i suoi registri.
    fn ricostruisci(self: &Rc<Self>, apri: Option<PathBuf>) {
        while let Some(w) = self.striscia.first_child() {
            self.striscia.remove(&w);
        }
        let (macchine, file) = {
            let s = self.stato.borrow();
            (s.macchine.clone(), s.file.clone())
        };
        let apri = apri.or_else(|| file.first().cloned());
        let mut primo: Option<gtk::ToggleButton> = None;
        for (cartella, nome) in &macchine {
            let suoi: Vec<&PathBuf> = file.iter().filter(|p| p.parent() == Some(cartella)).collect();
            if suoi.is_empty() {
                continue;
            }
            let l = gtk::Label::new(Some(nome));
            l.add_css_class("nome-macchina");
            self.striscia.append(&l);
            for p in suoi {
                let b = gtk::ToggleButton::with_label(&p.file_name().unwrap_or_default().to_string_lossy());
                b.set_group(primo.as_ref());
                b.set_active(apri.as_ref() == Some(p));
                let (d, p) = (Rc::downgrade(self), p.clone());
                b.connect_toggled(move |b| {
                    if let Some(g) = d.upgrade().filter(|_| b.is_active()) {
                        g.apri(Some(p.clone()), false);
                    }
                });
                self.striscia.append(&b);
                primo.get_or_insert(b);
            }
        }
        self.striscia.set_visible(primo.is_some());
        if apri.is_none() {
            let cartelle: Vec<String> = macchine.iter().map(|(d, _)| format!("<b>{}</b>", glib::markup_escape_text(&d.to_string_lossy()))).collect();
            self.vuoto.set_markup(&if cartelle.is_empty() {
                String::new()
            } else {
                format!("{}\n\n{}", tr("Nessun registro trovato: la macchina non è mai stata avviata.\nPremi <b>Ricarica</b> per leggere di nuovo la cartella:"), cartelle.join("\n"))
            });
        }
        self.apri(apri, false);
    }

    fn apri(self: &Rc<Self>, p: Option<PathBuf>, resta: bool) {
        let testo = match &p {
            Some(p) => registri::leggi(p).unwrap_or_else(|e| format!("{}: {e}", p.display())),
            None => String::new(),
        };
        self.pagine.set_visible_child_name(if p.is_some() { "testo" } else { "vuoto" });
        let posto = self.testo.vadjustment().map_or(0.0, |a| a.value());
        {
            let mut s = self.stato.borrow_mut();
            s.aperto = p;
            s.testo = testo;
        }
        self.riempi();
        self.segnalibri_cambiati();
        self.attiva(self.attivo.get());
        let t = self.testo.clone();
        // le altezze delle righe si sanno solo dopo
        glib::idle_add_local_once(move || {
            if let Some(a) = t.vadjustment() {
                a.set_value(if resta { posto } else { 0.0 });
            }
        });
    }

    /// «Aggiorna»: rilegge il registro che si sta guardando.
    fn rileggi(self: &Rc<Self>) {
        let p = self.aperto();
        self.apri(p, true);
    }

    /// «Ricarica»: rilegge la cartella dei registri.
    fn ricarica(self: &Rc<Self>) {
        let prima = {
            let mut s = self.stato.borrow_mut();
            s.file = s.macchine.iter().flat_map(|(d, _)| registri::elenco(d)).collect();
            s.aperto.clone().filter(|p| s.file.contains(p))
        };
        self.ricostruisci(prima);
    }

    /// Mette nel riquadro le righe che passano il filtro.
    fn riempi(self: &Rc<Self>) {
        let (testo, mostrate, totale) = {
            let mut s = self.stato.borrow_mut();
            s.righe = registri::filtra(&s.testo, &s.termini, self.tutti.is_active());
            s.mouse = None;
            let tutte: Vec<&str> = s.testo.split('\n').collect();
            let testo = if s.righe.len() == tutte.len() { s.testo.clone() } else { s.righe.iter().map(|i| tutte[*i]).collect::<Vec<_>>().join("\n") };
            (testo, s.righe.len(), tutte.len())
        };
        self.testo.buffer().set_text(&testo);
        self.mostrate.set_text(&format!("{} {mostrate}/{totale}", tr("Visualizzazione di")));
        self.larghezza_numeri();
        self.trova(false);
    }

    // ------------------------------------------------------------ numeri di riga

    fn riga_a(&self, y: f64) -> i32 {
        let (_, by) = self.testo.window_to_buffer_coords(gtk::TextWindowType::Widget, 0, y as i32);
        self.testo.line_at_y(by).0.line()
    }

    fn sotto_il_mouse(&self, n: Option<i32>) {
        if self.stato.borrow().mouse != n {
            self.stato.borrow_mut().mouse = n;
            self.numeri.queue_draw();
        }
    }

    fn larghezza_numeri(&self) {
        let s = self.stato.borrow();
        let ultima = s.righe.last().map_or(1, |n| n + 1);
        let l = self.testo.create_pango_layout(Some(&"0".repeat(ultima.to_string().len())));
        self.numeri.set_content_width(l.pixel_size().0 + 4);
        self.numeri.set_visible(s.aspetto.numeri);
        self.numeri.queue_draw();
    }

    fn disegna_numeri(&self, w: &gtk::DrawingArea, c: &gtk::cairo::Context, larga: i32, alta: i32) {
        let s = self.stato.borrow();
        let segnati = s.segnati();
        let b = self.testo.buffer();
        let fine = self.testo.window_to_buffer_coords(gtk::TextWindowType::Widget, 0, alta).1;
        let l = self.testo.create_pango_layout(None);
        for n in self.riga_a(0.0)..b.line_count() {
            let Some(i) = b.iter_at_line(n) else { break };
            let (y, h) = self.testo.line_yrange(&i);
            if y > fine {
                break;
            }
            let y = f64::from(self.testo.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y).1);
            let vera = s.righe.get(n as usize).copied().unwrap_or(n as usize);
            let cornice = |c: &gtk::cairo::Context| c.rectangle(0.5, y + 0.5, f64::from(larga) - 1.0, f64::from(h) - 1.0);
            if segnati.contains(&vera) {
                c.set_source_rgb(0.79, 0.9, 0.42);
                cornice(c);
                let _ = c.fill();
            }
            if s.mouse == Some(n) {
                c.set_source_rgb(0.85, 0.1, 0.1);
                c.set_line_width(1.0);
                cornice(c);
                let _ = c.stroke();
            }
            l.set_text(&(vera + 1).to_string());
            #[allow(deprecated)]
            gtk::render_layout(&w.style_context(), c, f64::from(larga - l.pixel_size().0 - 2), y, &l);
        }
    }

    fn menu_del_testo(&self, x: f64, y: f64) {
        // il segnalibro del menu va sulla riga cliccata
        let b = self.testo.buffer();
        if !b.has_selection() {
            if let Some(i) = b.iter_at_line(self.riga_a(y)) {
                b.place_cursor(&i);
            }
        }
        let Some(radice) = self.testo.root() else { return };
        let radice: gtk::Widget = radice.upcast();
        let (rx, ry) = self.testo.translate_coordinates(&radice, x, y).unwrap_or((x, y));
        icone_menu::contestuale(&radice, rx, ry, &super::menu::contestuale_registro());
    }

    // ------------------------------------------------------------ pannelli

    pub fn mostra_pannello(&self, quale: Option<usize>) {
        self.fermo.set(true);
        for (i, a) in self.azioni[6..].iter().enumerate() {
            a.set_state(&(quale == Some(i)).to_variant());
        }
        self.pannello.set_visible(quale.is_some());
        if let Some(i) = quale {
            self.schede[i].set_active(true);
            self.pannelli.set_visible_child_name(PANNELLI[i].0);
            match i {
                0 => drop(self.cerca.grab_focus()),
                1 => drop(self.termine.child().map(|e| e.grab_focus())),
                _ => {}
            }
        } else {
            self.testo.grab_focus();
        }
        self.fermo.set(false);
    }

    /// Rifà la ricerca; `sposta` porta alla prima corrispondenza.
    fn trova(&self, sposta: bool) {
        let b = self.testo.buffer();
        let (da, a) = b.bounds();
        b.remove_tag_by_name("trovato", &da, &a);
        let cerca = self.cerca.text();
        let v = if cerca.is_empty() { Vec::new() } else { registri::trova(&b.text(&da, &a, true), &cerca, self.maiuscole.is_active(), self.parola.is_active()) };
        if self.evidenzia.is_active() {
            for (i, f) in v.iter().take(COLORATE) {
                b.apply_tag_by_name("trovato", &b.iter_at_offset(*i), &b.iter_at_offset(*f));
            }
        }
        let trovati = !v.is_empty();
        {
            let mut s = self.stato.borrow_mut();
            s.trovati = v;
            s.attuale = None;
        }
        if sposta && trovati {
            self.salta(1);
        } else {
            if sposta {
                b.place_cursor(&b.start_iter());
                if let Some(a) = self.testo.hadjustment() {
                    a.set_value(0.0);
                }
            }
            self.scrivi_conta();
        }
    }

    fn scrivi_conta(&self) {
        let s = self.stato.borrow();
        self.conta.set_text(&if self.cerca.text().is_empty() { String::new() } else { format!("{}/{}", s.attuale.map_or(0, |i| i + 1), s.trovati.len()) });
    }

    /// Alla corrispondenza seguente o precedente, girando in tondo.
    fn salta(&self, di: isize) {
        let punto = {
            let mut s = self.stato.borrow_mut();
            let n = s.trovati.len() as isize;
            if n == 0 {
                return;
            }
            let i = match s.attuale {
                Some(i) => (i as isize + di).rem_euclid(n),
                None if di < 0 => n - 1,
                None => 0,
            } as usize;
            s.attuale = Some(i);
            s.trovati[i]
        };
        self.scrivi_conta();
        let b = self.testo.buffer();
        b.select_range(&b.iter_at_offset(punto.0), &b.iter_at_offset(punto.1));
        self.testo.scroll_to_mark(&b.get_insert(), 0.1, false, 0.0, 0.0);
    }

    fn aggiungi_termine(self: &Rc<Self>) {
        let Some(e) = self.termine.child().and_downcast::<gtk::Entry>() else { return };
        let t = e.text().trim().to_string();
        e.set_text("");
        if t.is_empty() || self.stato.borrow().termini.contains(&t) {
            return;
        }
        // l'elenco a discesa ricorda i termini già usati
        self.termine.remove_all();
        self.stato.borrow_mut().termini.push(t);
        self.stato.borrow().termini.iter().for_each(|t| self.termine.append_text(t));
        self.filtro_cambiato();
    }

    fn filtro_cambiato(self: &Rc<Self>) {
        self.termini_cambiati();
        self.riempi();
    }

    fn termini_cambiati(self: &Rc<Self>) {
        while let Some(w) = self.termini.first_child() {
            self.termini.remove(&w);
        }
        for t in &self.stato.borrow().termini {
            let b = gtk::Button::with_label(&format!("{t}  ✕"));
            b.add_css_class("flat");
            b.set_tooltip_text(Some(&tr("Togli questo termine")));
            let (d, t) = (Rc::downgrade(self), t.clone());
            b.connect_clicked(move |_| {
                if let Some(g) = d.upgrade() {
                    g.stato.borrow_mut().termini.retain(|x| *x != t);
                    g.filtro_cambiato();
                }
            });
            self.termini.append(&b);
        }
    }

    /// Mette o toglie il segnalibro alla riga mostrata `n`.
    fn segna(self: &Rc<Self>, n: i32) {
        let Some(r) = self.stato.borrow().righe.get(n as usize).copied() else { return };
        self.cambia_segnalibri(|s| {
            if !s.remove(&r) {
                s.insert(r);
            }
        });
        if let Some(i) = self.stato.borrow().segnati().iter().position(|x| *x == r) {
            self.segnalibri.set_active(Some(i as u32));
        }
    }

    fn cambia_segnalibri(&self, f: impl FnOnce(&mut BTreeSet<usize>)) {
        {
            let mut s = self.stato.borrow_mut();
            let Some(p) = s.aperto.clone() else { return };
            f(s.segnalibri.entry(p).or_default());
        }
        self.segnalibri_cambiati();
    }

    fn segnalibri_cambiati(&self) {
        let s = self.stato.borrow();
        let prima = self.segnalibri.active().unwrap_or(0);
        self.segnalibri.remove_all();
        let segnati = s.segnati();
        let righe: Vec<&str> = if segnati.is_empty() { Vec::new() } else { s.testo.split('\n').collect() };
        for (i, r) in segnati.iter().enumerate() {
            let testo: String = righe.get(*r).unwrap_or(&"").chars().take(80).collect();
            self.segnalibri.append_text(&format!("{} {i} {} {}: {testo}", tr("Segnalibro"), tr("alla riga"), r + 1));
        }
        self.segnalibri.set_active((!segnati.is_empty()).then(|| prima.min(segnati.len() as u32 - 1)));
        self.segnalibri.set_sensitive(!segnati.is_empty());
        self.numeri.queue_draw();
    }

    fn vai_al_segnalibro(&self, di: i32) {
        let riga = {
            let s = self.stato.borrow();
            let segnati = s.segnati();
            let Some(i) = self.segnalibri.active() else { return };
            let i = (i as i32 + di).rem_euclid(segnati.len() as i32) as usize;
            self.segnalibri.set_active(Some(i as u32));
            // col filtro la riga può mancare: si va alla più vicina che la segue
            s.righe.partition_point(|r| *r < segnati[i]).min(s.righe.len().saturating_sub(1))
        };
        let b = self.testo.buffer();
        if let Some(i) = b.iter_at_line(riga as i32) {
            b.place_cursor(&i);
            self.testo.scroll_to_mark(&b.get_insert(), 0.0, true, 0.0, 0.5);
        }
    }

    // ------------------------------------------------------------ aspetto e salvataggio

    fn cambia_aspetto(&self, f: impl FnOnce(&mut AspettoRegistri)) {
        let nuovo = {
            let mut s = self.stato.borrow_mut();
            f(&mut s.aspetto);
            s.aspetto.clone()
        };
        self.applica_aspetto();
        let mut g = Globale::carica();
        if g.registri != nuovo {
            g.registri = nuovo;
            if let Err(e) = g.salva() {
                eprintln!("bisarca: preferenze dei registri: {e}");
            }
        }
    }

    fn applica_aspetto(&self) {
        let a = self.stato.borrow().aspetto.clone();
        self.testo.set_wrap_mode(if a.a_capo { gtk::WrapMode::WordChar } else { gtk::WrapMode::None });
        let famiglia = if a.carattere.is_empty() { "monospace".into() } else { format!("\"{}\", monospace", a.carattere.replace(['"', '\\'], "")) };
        self.stile.load_from_data(&format!("textview {{ font-family: {famiglia}; font-size: {}pt; }}", a.dimensione));
        self.larghezza_numeri();
    }

    fn scegli_carattere(self: &Rc<Self>, misura: &gtk::SpinButton) {
        let padre = self.radice.root().and_downcast::<gtk::Window>();
        let d = gtk::FontChooserDialog::new(Some(&tr("Scegli il carattere")), padre.as_ref());
        d.set_modal(true);
        let a = self.stato.borrow().aspetto.clone();
        d.set_font(&format!("{} {}", if a.carattere.is_empty() { "Monospace" } else { &a.carattere }, a.dimensione));
        let (g, misura) = (self.clone(), misura.clone());
        d.connect_response(move |d, r| {
            if let Some(f) = d.font_desc().filter(|_| r == gtk::ResponseType::Ok) {
                let famiglia = f.family().map(|f| f.to_string()).unwrap_or_default();
                g.cambia_aspetto(|a| a.carattere = famiglia);
                misura.set_value(f64::from(f.size()) / f64::from(pango::SCALE));
            }
            d.destroy();
        });
        d.show();
    }

    fn salva(self: &Rc<Self>) {
        let Some(p) = self.aperto() else { return };
        let Some(padre) = self.radice.root().and_downcast::<gtk::Window>() else { return };
        let macchina = self.stato.borrow().macchine.iter().find(|(d, _)| p.parent() == Some(d)).map(|(_, n)| n.replace('/', "-")).unwrap_or_default();
        let ora = glib::DateTime::now_local().and_then(|d| d.format("%Y-%m-%d-%H-%M-%S")).map(|d| d.to_string()).unwrap_or_default();
        let d = gtk::FileChooserNative::new(Some(&tr("Salva il registro")), Some(&padre), gtk::FileChooserAction::Save, Some(&tr("_Salva")), Some(&tr("_Annulla")));
        let nome = p.file_name().unwrap_or_default().to_string_lossy().split('.').next().unwrap_or_default().to_string();
        d.set_current_name(&format!("{macchina}-{nome}-{ora}.log"));
        let _ = d.set_current_folder(Some(&gio::File::for_path(glib::home_dir())));
        let g = self.clone();
        // il dialogo di sistema vive finché non risponde
        let tieni = Rc::new(RefCell::new(None));
        let t2 = tieni.clone();
        d.connect_response(move |d, r| {
            if let Some(dove) = d.file().and_then(|f| f.path()).filter(|_| r == gtk::ResponseType::Accept) {
                if let Err(e) = g.salva_in(&p, &dove) {
                    istantanee::errore(&padre, &format!("{}\n\n{}: {e}", tr("Impossibile salvare il registro."), dove.display()));
                }
            }
            t2.borrow_mut().take();
        });
        d.show();
        *tieni.borrow_mut() = Some(d);
    }

    /// Gli eventi si salvano in chiaro come si leggono; gli altri registri interi come sono.
    fn salva_in(&self, p: &Path, dove: &Path) -> std::io::Result<()> {
        if p == dove {
            return Ok(());
        }
        if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(registri::EVENTI)) {
            std::fs::write(dove, &self.stato.borrow().testo)
        } else {
            std::fs::copy(p, dove).map(|_| ())
        }
    }
}

/// «Visualizzatore dei registri» in una finestra sua. `incorpora` riporta la
/// vista nel gestore (dalla finestra della macchina non c'è).
pub fn finestra(padre: &gtk::Window, macchine: Vec<Macchina>, aperto: Option<PathBuf>, incorpora: Option<Box<dyn Fn()>>) -> gtk::Window {
    let w = gtk::Window::builder().title(tr("Visualizzatore dei registri")).default_width(1070).default_height(630).build();
    w.set_application(padre.application().as_ref());
    w.add_css_class("bisarca");
    let g = Registri::nuovo();
    let gruppo = gio::SimpleActionGroup::new();
    g.azioni.iter().for_each(|a| gruppo.add_action(a));
    w.insert_action_group("win", Some(&gruppo));
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let modello = gio::Menu::new();
    modello.append_submenu(Some(&tr("_Log")), &super::menu::registro());
    let menu = gtk::PopoverMenuBar::from_model(Some(&modello));
    icone_menu::vesti(&menu);
    radice.append(&menu);
    let barra = barra_pulsanti();
    pulsanti().iter().for_each(|b| barra.append(b));
    radice.append(&barra);
    g.sgancia.set_visible(false);
    radice.append(&g.radice);
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.add_css_class("fondo-registri");
    let aiuto = istantanee::pulsante("aiuto", "Aiuto").0;
    let d = w.downgrade();
    aiuto.connect_clicked(move |_| {
        if let Some(w) = d.upgrade() {
            super::finestra::apri_guida(&w, "registri");
        }
    });
    aiuto.set_hexpand(true);
    aiuto.set_halign(gtk::Align::Start);
    fondo.append(&aiuto);
    if let Some(f) = incorpora {
        let b = istantanee::pulsante("finestra-incorpora", "Incorpora").0;
        let d = w.downgrade();
        b.connect_clicked(move |_| {
            if let Some(w) = d.upgrade() {
                w.close();
            }
            f();
        });
        fondo.append(&b);
    }
    let chiudi = istantanee::pulsante("annulla", "Chiudi").0;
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
    g.imposta(macchine);
    if aperto.is_some() {
        g.ricostruisci(aperto.filter(|p| g.stato.borrow().file.contains(p)));
    }
    g.attiva(true);
    // la vista vive quanto la finestra
    let tieni = RefCell::new(Some(g));
    w.connect_unrealize(move |_| drop(tieni.borrow_mut().take()));
    w.present();
    w
}
