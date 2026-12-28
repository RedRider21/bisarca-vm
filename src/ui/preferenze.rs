// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Finestra "Bisarca VM - Preferenze" (File → Preferenze, Ctrl+G), come in
//! VirtualBox 7.2: Generale, Input, Aggiornamento, Lingua, Schermo, Proxy, con
//! le stesse voci nascoste in modalità Base (verificato sul programma originale).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

use super::impostazioni::campi::*;
use super::impostazioni::{telaio, vai_a, Telaio};
use super::scorciatoie::{GESTORE, MACCHINA};
use crate::config::{self, Globale, Preferenze};
use crate::ui::util::tr;

type Stato = Rc<RefCell<Globale>>;

/// Frequenze del controllo degli aggiornamenti, come in VirtualBox.
const FREQUENZE: [(&str, u32); 10] = [
    ("1 giorno", 1),
    ("2 giorni", 2),
    ("3 giorni", 3),
    ("4 giorni", 4),
    ("5 giorni", 5),
    ("6 giorni", 6),
    ("1 settimana", 7),
    ("2 settimane", 14),
    ("3 settimane", 21),
    ("1 mese", 30),
];

/// Giorni di una frequenza scritta nella configurazione.
pub fn giorni(frequenza: &str) -> u32 {
    FREQUENZE.iter().find(|(n, _)| *n == frequenza).map_or(1, |(_, g)| *g)
}

const DIMENSIONI: [&str; 3] = ["Automatica", "Nessuna", "Consigliata"];

/// Lingue dell'interfaccia: (codice, nome). Le traduzioni arriveranno con i
/// file di lingua; oggi l'interfaccia è scritta in italiano.
const LINGUE: [(&str, &str); 1] = [("it", "Italiano (integrata)")];

// ------------------------------------------------------------ applicazione

thread_local! {
    /// DPI dei caratteri del sistema prima di ogni ridimensionamento.
    static DPI_ORIGINALE: Cell<i32> = const { Cell::new(0) };
}

/// Tasti effettivi di una voce della tabella del gestore.
fn tasti_gestore(p: &Preferenze, chiave: &str, predefiniti: &str) -> String {
    p.scorciatoie_gestore.iter().find(|(k, _)| k == chiave).map(|(_, t)| t.clone()).unwrap_or_else(|| predefiniti.to_string())
}

/// Tasti effettivi di una voce della tabella della macchina.
pub fn tasti_macchina(p: &Preferenze, chiave: &str, predefiniti: &str) -> String {
    p.scorciatoie_macchina.iter().find(|(k, _)| k == chiave).map(|(_, t)| t.clone()).unwrap_or_else(|| predefiniti.to_string())
}

/// Le scorciatoie del visualizzatore dei registri aperto dalla finestra della macchina.
pub fn applica_scorciatoie_registri(app: &gtk::Application, p: &Preferenze) {
    for (chiave, _, _, azione) in GESTORE.iter().filter(|v| v.3.starts_with("win.log-")) {
        // stessa voce nella tabella della macchina: solo «Aggiorna» ha un altro numero
        let qui = if *chiave == "Aggiorna#3" { "Aggiorna#2" } else { chiave };
        let pred = MACCHINA.iter().find(|(k, _, _)| *k == qui).map_or("", |v| v.2);
        let t = tasti_macchina(p, qui, pred);
        app.set_accels_for_action(azione, &[t.as_str()].into_iter().filter(|t| t.contains('<')).collect::<Vec<_>>());
    }
}

/// Assegna alle azioni le scorciatoie scelte (o quelle di VirtualBox).
pub fn applica_scorciatoie(app: &gtk::Application, p: &Preferenze) {
    for (chiave, _, predefiniti, azione) in GESTORE {
        if azione.is_empty() {
            continue;
        }
        let tasti = tasti_gestore(p, chiave, predefiniti);
        let mut elenco: Vec<&str> = Vec::new();
        if !tasti.is_empty() {
            elenco.push(tasti.as_str());
        }
        // F1 apre sempre la guida, come in ogni programma desktop.
        if *azione == "app.guida" && tasti != "F1" {
            elenco.push("F1");
        }
        app.set_accels_for_action(azione, &elenco);
    }
}

/// Ridimensionamento dei caratteri del gestore (percentuale).
pub fn applica_caratteri(percento: u32) {
    let Some(s) = gtk::Settings::default() else { return };
    let base = DPI_ORIGINALE.with(|d| {
        if d.get() <= 0 {
            let attuale = s.gtk_xft_dpi();
            d.set(if attuale > 0 { attuale } else { 96 * 1024 });
        }
        d.get()
    });
    let nuovo = (base as i64 * percento.clamp(40, 200) as i64 / 100) as i32;
    if s.gtk_xft_dpi() != nuovo {
        s.set_gtk_xft_dpi(nuovo);
    }
}

/// All'avvio: scorciatoie e caratteri dalle preferenze salvate.
pub fn applica_all_avvio(app: &gtk::Application) {
    let g = Globale::carica();
    applica_scorciatoie(app, &g.preferenze);
    if g.preferenze.caratteri != 100 {
        applica_caratteri(g.preferenze.caratteri);
    }
}

// ------------------------------------------------------------ nomi dei tasti

/// Nome leggibile del tasto Host (VirtualBox: "Ctrl destro").
pub fn nome_tasto_host(nome: &str) -> String {
    match nome {
        "Control_R" => tr("Ctrl destro"),
        "Control_L" => tr("Ctrl sinistro"),
        "Alt_R" => tr("Alt destro"),
        "Alt_L" => tr("Alt sinistro"),
        "ISO_Level3_Shift" => tr("Alt Gr"),
        "Shift_R" => tr("Maiusc destro"),
        "Shift_L" => tr("Maiusc sinistro"),
        "Super_L" => tr("Win sinistro"),
        "Super_R" => tr("Win destro"),
        "Meta_L" | "Meta_R" => tr("Meta"),
        "" => tr("Nessuno"),
        altro => nome_tasto(altro),
    }
}

/// Nome di un singolo tasto come lo scrive VirtualBox ("Canc", "Ins", "↖").
fn nome_tasto(nome: &str) -> String {
    match nome {
        "Delete" => "Canc".into(),
        "Insert" => "Ins".into(),
        "Home" => "↖".into(),
        "BackSpace" => "Backspace".into(),
        altro => match gdk::Key::from_name(altro) {
            Some(k) => {
                let l = gtk::accelerator_get_label(k, gdk::ModifierType::empty());
                if l.is_empty() { altro.to_string() } else { l.to_string() }
            }
            None => altro.to_string(),
        },
    }
}

/// Testo mostrato nella colonna Scorciatoia.
fn etichetta_tasti(tasti: &str, con_host: bool) -> String {
    if tasti.is_empty() {
        return String::new();
    }
    if tasti.contains('<') {
        return match gtk::accelerator_parse(tasti) {
            Some((k, m)) => gtk::accelerator_get_label(k, m).to_string(),
            None => tasti.to_string(),
        };
    }
    if con_host { format!("Host+{}", nome_tasto(tasti)) } else { nome_tasto(tasti) }
}

fn e_modificatore(k: gdk::Key) -> bool {
    matches!(
        k,
        gdk::Key::Control_L
            | gdk::Key::Control_R
            | gdk::Key::Shift_L
            | gdk::Key::Shift_R
            | gdk::Key::Alt_L
            | gdk::Key::Alt_R
            | gdk::Key::Super_L
            | gdk::Key::Super_R
            | gdk::Key::Meta_L
            | gdk::Key::Meta_R
            | gdk::Key::ISO_Level3_Shift
            | gdk::Key::Caps_Lock
    )
}

// ------------------------------------------------------------ tabella scorciatoie

/// Una tabella "Nome | Scorciatoia" con il campo filtro sopra, come in
/// VirtualBox. Doppio clic o Invio su una riga = premere la nuova combinazione;
/// Esc annulla, Backspace o Canc la cancellano.
struct Tabella {
    corpo: gtk::Box,
}

#[derive(Clone, Copy, PartialEq)]
enum Tipo {
    Gestore,
    Macchina,
}

fn tabella(stato: &Stato, tipo: Tipo, aggiorna_avvisi: Rc<dyn Fn()>) -> Tabella {
    let corpo = gtk::Box::new(gtk::Orientation::Vertical, 0);
    corpo.set_margin_start(10);
    corpo.set_margin_end(10);
    corpo.set_margin_top(10);
    corpo.set_margin_bottom(10);
    let filtro = gtk::Entry::new();
    filtro.set_margin_bottom(2);
    corpo.append(&filtro);

    let intestazione = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    intestazione.add_css_class("intestazione-tabella");
    let hn = gtk::Label::new(Some(&format!("{}  ▾", tr("Nome"))));
    hn.set_hexpand(true);
    let hs = gtk::Label::new(Some(&tr("Scorciatoia")));
    hs.set_size_request(200, -1);
    intestazione.append(&hn);
    intestazione.append(&hs);
    corpo.append(&intestazione);

    let lista = gtk::ListBox::new();
    lista.add_css_class("tabella-scorciatoie");
    lista.set_selection_mode(gtk::SelectionMode::Single);
    // come in VirtualBox: un clic seleziona, il doppio clic modifica
    lista.set_activate_on_single_click(false);
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_hscrollbar_policy(gtk::PolicyType::Never);
    scorri.set_min_content_height(168);
    scorri.set_child(Some(&lista));
    scorri.add_css_class("riquadro");
    corpo.append(&scorri);

    // (chiave, nome, predefiniti, con_host, etichetta del tasto)
    let mut righe: Vec<(String, String, String, bool, gtk::Label)> = Vec::new();
    let mut voci: Vec<(String, String, String, bool)> = Vec::new();
    if tipo == Tipo::Macchina {
        voci.push(("host".into(), tr("Combinazione tasto Host"), "Control_R".into(), false));
        for (k, n, t) in MACCHINA {
            voci.push((k.to_string(), tr(n), t.to_string(), !t.contains('<')));
        }
    } else {
        for (k, n, t, _) in GESTORE {
            voci.push((k.to_string(), tr(n), t.to_string(), false));
        }
    }
    for (chiave, nome, predefiniti, con_host) in voci {
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let ln = gtk::Label::new(Some(&nome));
        ln.set_xalign(0.0);
        ln.set_hexpand(true);
        ln.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let lt = gtk::Label::new(None);
        lt.set_xalign(0.0);
        lt.set_size_request(200, -1);
        lt.add_css_class("cella-scorciatoia");
        h.append(&ln);
        h.append(&lt);
        let r = gtk::ListBoxRow::new();
        r.set_child(Some(&h));
        lista.append(&r);
        righe.push((chiave, nome, predefiniti, con_host, lt));
    }
    let righe = Rc::new(righe);

    let tasti_di = {
        let stato = stato.clone();
        move |chiave: &str, predefiniti: &str| -> String {
            let g = stato.borrow();
            if chiave == "host" {
                return g.preferenze.tasto_host.clone();
            }
            match tipo {
                Tipo::Gestore => tasti_gestore(&g.preferenze, chiave, predefiniti),
                Tipo::Macchina => tasti_macchina(&g.preferenze, chiave, predefiniti),
            }
        }
    };
    let ridisegna: Rc<dyn Fn()> = {
        let (righe, tasti_di) = (righe.clone(), tasti_di.clone());
        Rc::new(move || {
            for (chiave, _, pred, host, l) in righe.iter() {
                let t = tasti_di(chiave, pred);
                l.set_text(&if chiave == "host" { nome_tasto_host(&t) } else { etichetta_tasti(&t, *host) });
                l.remove_css_class("in-modifica");
            }
        })
    };
    ridisegna();

    // filtro per nome o scorciatoia
    {
        let (righe, lista) = (righe.clone(), lista.clone());
        filtro.connect_changed(move |e| {
            let q = e.text().to_lowercase();
            for (i, (_, nome, _, _, l)) in righe.iter().enumerate() {
                let vis = q.is_empty() || nome.to_lowercase().contains(&q) || l.text().to_lowercase().contains(&q);
                if let Some(r) = lista.row_at_index(i as i32) {
                    r.set_visible(vis);
                }
            }
        });
    }

    // modifica di una riga
    let in_modifica: Rc<Cell<Option<usize>>> = Rc::new(Cell::new(None));
    {
        let (righe, im) = (righe.clone(), in_modifica.clone());
        lista.connect_row_activated(move |_, r| {
            let i = r.index() as usize;
            if let Some((_, _, _, _, lt)) = righe.get(i) {
                lt.set_text(&tr("Premi i tasti..."));
                lt.add_css_class("in-modifica");
                im.set(Some(i));
            }
        });
    }
    {
        let tasti = gtk::EventControllerKey::new();
        tasti.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (righe, im, stato, ridisegna, avvisi) = (righe.clone(), in_modifica.clone(), stato.clone(), ridisegna.clone(), aggiorna_avvisi.clone());
        tasti.connect_key_pressed(move |_, k, _, m| {
            let Some(i) = im.get() else { return glib::Propagation::Proceed };
            let (chiave, _, pred, host, _) = &righe[i];
            let m = m & (gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK);
            let nuovo: Option<String> = if chiave == "host" {
                // il tasto Host è di solito un modificatore (Ctrl destro)
                if k == gdk::Key::Escape { None } else { k.name().map(|n| n.to_string()) }
            } else if e_modificatore(k) {
                return glib::Propagation::Stop; // aspetta il tasto vero
            } else if k == gdk::Key::Escape && m.is_empty() {
                None
            } else if (k == gdk::Key::BackSpace || k == gdk::Key::Delete) && m.is_empty() && !*host {
                Some(String::new())
            } else if *host && m.is_empty() {
                k.to_upper().name().map(|n| n.to_string())
            } else {
                Some(gtk::accelerator_name(k.to_lower(), m).to_string())
            };
            im.set(None);
            if let Some(t) = nuovo {
                let mut g = stato.borrow_mut();
                let p = &mut g.preferenze;
                if chiave == "host" {
                    p.tasto_host = t;
                } else {
                    let v = if tipo == Tipo::Gestore { &mut p.scorciatoie_gestore } else { &mut p.scorciatoie_macchina };
                    v.retain(|(c, _)| c != chiave);
                    if t != *pred {
                        v.push((chiave.clone(), t));
                    }
                }
            }
            ridisegna();
            avvisi();
            glib::Propagation::Stop
        });
        lista.add_controller(tasti);
    }
    Tabella { corpo }
}

/// Dove agisce una voce del gestore: lo strumento Rete e la scheda Istantanee
/// hanno scorciatoie loro, che altrove non fanno niente ("" = dappertutto).
fn posto(azione: &str) -> &str {
    ["win.rete-", "win.ist-", "win.log-", "win.att-", "win.sup-", "win.est-"].into_iter().find(|p| azione.starts_with(p)).unwrap_or("")
}

/// Scorciatoie uguali assegnate a più voci (solo fra quelle che agiscono
/// davvero nello stesso posto): restituisce la descrizione del primo conflitto.
fn conflitti(p: &Preferenze) -> Option<String> {
    let mut visti: Vec<(String, &str, &str)> = Vec::new();
    for (chiave, nome, pred, azione) in GESTORE {
        if azione.is_empty() {
            continue;
        }
        let t = tasti_gestore(p, chiave, pred);
        if t.is_empty() {
            continue;
        }
        let posto = posto(azione);
        if let Some((_, altro, _)) = visti.iter().find(|(v, _, q)| *v == t && (*q == posto || q.is_empty() || posto.is_empty())) {
            return Some(format!("{}: «{}» {} «{}»", tr("Gestore di Bisarca VM"), tr(altro), tr("e"), tr(nome)));
        }
        visti.push((t, nome, posto));
    }
    let mut visti: Vec<(String, &str)> = Vec::new();
    for (chiave, nome, pred) in MACCHINA {
        let t = tasti_macchina(p, chiave, pred);
        if t.is_empty() {
            continue;
        }
        if let Some((_, altro)) = visti.iter().find(|(v, _)| *v == t) {
            return Some(format!("{}: «{}» {} «{}»", tr("Macchina virtuale"), tr(altro), tr("e"), tr(nome)));
        }
        visti.push((t, nome));
    }
    None
}

// ------------------------------------------------------------ sezioni

fn generale(stato: &Stato, padre: Rc<RefCell<Option<gtk::Window>>>) -> Sezione {
    let g = griglia();
    let (cartella, libreria) = {
        let s = stato.borrow();
        (s.cartella_macchine.to_string_lossy().to_string(), s.preferenze.libreria_autenticazione.clone())
    };
    let st = stato.clone();
    let c = tendina_percorso(
        &cartella,
        true,
        config::cartella_macchine_predefinita().to_string_lossy().to_string(),
        padre.clone(),
        Rc::new(move |v| st.borrow_mut().cartella_macchine = PathBuf::from(v)),
    );
    riga(&g, 0, "Cartella predefinita della _macchina", &c);
    let st = stato.clone();
    let l = tendina_percorso(&libreria, false, "Predefinita".into(), padre, Rc::new(move |v| st.borrow_mut().preferenze.libreria_autenticazione = v));
    let el = riga(&g, 1, "Libre_ria di autenticazione VRDP", &l);
    l.set_tooltip_text(Some(&tr("Con QEMU il desktop remoto è VNC: «Predefinita» usa la password VNC impostata nella sezione Schermo di ogni macchina.")));
    Sezione {
        id: "generale",
        titolo: "Generale",
        icona: "sez-generale",
        corpo: gruppo("Generale", &g).upcast(),
        esperto: vec![el.upcast(), l.upcast()],
        solo_esperto: false,
    }
}

fn input(stato: &Stato, avvisi: Rc<dyn Fn()>) -> Sezione {
    let corpo = gtk::Box::new(gtk::Orientation::Vertical, 6);
    corpo.set_margin_start(10);
    corpo.set_margin_end(10);
    corpo.set_margin_bottom(8);
    let gestore = tabella(stato, Tipo::Gestore, avvisi.clone());
    let macchina = tabella(stato, Tipo::Macchina, avvisi);
    let n = schede(&[("Gestore di _Bisarca VM", gestore.corpo.upcast()), ("_Macchina virtuale", macchina.corpo.upcast())]);
    corpo.append(&n);
    let g = griglia();
    g.set_margin_start(0);
    riga_titolo(&g, 0, "Funzionalità");
    let acq = casella("Acquisizione _automatica della tastiera", stato.borrow().preferenze.acquisizione_tastiera);
    g.attach(&acq, 1, 0, 1, 1);
    let st = stato.clone();
    acq.connect_toggled(move |c| st.borrow_mut().preferenze.acquisizione_tastiera = c.is_active());
    corpo.append(&g);
    Sezione { id: "input", titolo: "Input", icona: "pref-input", corpo: gruppo("Input", &corpo).upcast(), esperto: vec![], solo_esperto: true }
}

fn aggiornamento(stato: &Stato) -> Sezione {
    let p = stato.borrow().preferenze.clone();
    let corpo = gtk::Box::new(gtk::Orientation::Vertical, 8);
    corpo.set_margin_start(10);
    corpo.set_margin_end(10);
    corpo.set_margin_top(6);
    corpo.set_margin_bottom(8);
    let r0 = casella("Ver_sioni finali stabili", p.canale_aggiornamenti == 0);
    let r1 = casella("Tutti i nuovi ril_asci", p.canale_aggiornamenti == 1);
    let r2 = casella("Tutte le versioni finali e _preliminari", p.canale_aggiornamenti == 2);
    r1.set_group(Some(&r0));
    r2.set_group(Some(&r0));
    for (i, r) in [&r0, &r1, &r2].into_iter().enumerate() {
        corpo.append(r);
        let st = stato.clone();
        r.connect_toggled(move |b| {
            if b.is_active() {
                st.borrow_mut().preferenze.canale_aggiornamenti = i as u8;
            }
        });
    }
    let controlla = casella("_Controlla aggiornamenti", p.controlla_aggiornamenti);
    corpo.append(&controlla);
    let g = griglia();
    g.set_margin_start(26);
    g.set_margin_top(0);
    let voci: Vec<&str> = FREQUENZE.iter().map(|(n, _)| *n).collect();
    let freq = tendina_valore(&voci, &p.frequenza_aggiornamenti);
    let lf = riga(&g, 0, "Una volta _per", &freq);
    freq.set_hexpand(false);
    let lp = etichetta_campo("Prossimo controllo", None::<&gtk::Label>);
    let prossimo = gtk::Label::new(None);
    prossimo.set_xalign(0.0);
    g.attach(&lp, 0, 1, 1, 1);
    g.attach(&prossimo, 1, 1, 1, 1);
    corpo.append(&g);
    let aggiorna = {
        let (st, freq, prossimo, g) = (stato.clone(), freq.clone(), prossimo.clone(), g.clone());
        Rc::new(move || {
            let (p, ultimo) = (st.borrow().preferenze.clone(), st.borrow().ultimo_controllo);
            g.set_sensitive(p.controlla_aggiornamenti);
            let giorni = FREQUENZE.get(freq.selected() as usize).map(|f| f.1).unwrap_or(1);
            let testo = if p.controlla_aggiornamenti {
                let quando = crate::aggiornamenti::prossimo(ultimo, giorni, crate::aggiornamenti::adesso());
                glib::DateTime::from_unix_local(quando)
                    .and_then(|d| d.format("%d/%m/%Y"))
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            } else {
                tr("Mai")
            };
            prossimo.set_text(&testo);
        })
    };
    aggiorna();
    {
        let (st, a) = (stato.clone(), aggiorna.clone());
        controlla.connect_toggled(move |c| {
            st.borrow_mut().preferenze.controlla_aggiornamenti = c.is_active();
            a();
        });
    }
    {
        let (st, a) = (stato.clone(), aggiorna.clone());
        freq.connect_selected_notify(move |d| {
            st.borrow_mut().preferenze.frequenza_aggiornamenti = valore_tendina(&voci, d);
            a();
        });
    }
    Sezione {
        id: "aggiornamento",
        titolo: "Aggiornamento",
        icona: "pref-aggiornamento",
        corpo: gruppo("Aggiornamento", &corpo).upcast(),
        esperto: vec![g.upcast(), lf.upcast()],
        solo_esperto: false,
    }
}

fn lingua(stato: &Stato) -> Sezione {
    let corpo = gtk::Box::new(gtk::Orientation::Vertical, 6);
    corpo.set_margin_start(10);
    corpo.set_margin_end(10);
    corpo.set_margin_bottom(8);
    let lista = gtk::ListBox::new();
    lista.add_css_class("elenco-lingue");
    lista.set_tooltip_text(Some(&tr("Lingue disponibili per l'interfaccia utente. La lingua effettiva è indicata in grassetto. Seleziona Predefinita per ripristinare la lingua di sistema.")));
    let mut codici = vec![String::new()];
    let pred = gtk::Label::new(Some(&tr("Predefinita")));
    pred.set_xalign(0.0);
    pred.add_css_class("corsivo");
    lista.append(&pred);
    for (c, n) in LINGUE {
        let l = gtk::Label::new(Some(n));
        l.set_xalign(0.0);
        // oggi l'unica lingua effettiva è l'italiano
        l.add_css_class("grassetto");
        lista.append(&l);
        codici.push(c.to_string());
    }
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_hscrollbar_policy(gtk::PolicyType::Never);
    scorri.set_min_content_height(150);
    scorri.set_child(Some(&lista));
    scorri.add_css_class("riquadro");
    corpo.append(&scorri);
    let info = gtk::Label::new(None);
    info.set_xalign(0.0);
    info.set_use_markup(true);
    corpo.append(&info);
    let attuale = stato.borrow().preferenze.lingua.clone();
    let i = codici.iter().position(|c| *c == attuale).unwrap_or(0);
    {
        let (st, info, codici) = (stato.clone(), info.clone(), codici.clone());
        lista.connect_row_selected(move |_, r| {
            let Some(r) = r else { return };
            let i = r.index() as usize;
            st.borrow_mut().preferenze.lingua = codici.get(i).cloned().unwrap_or_default();
            let (nome, autori) = match i {
                0 => (tr("Predefinita"), String::from("—")),
                n => (LINGUE[n - 1].1.to_string(), String::from("RedRider21")),
            };
            info.set_markup(&format!(
                "<b>{}:</b> {}\n<b>{}:</b> {}",
                tr("Lingua"),
                glib::markup_escape_text(&nome),
                tr("Autori"),
                glib::markup_escape_text(&autori)
            ));
        });
    }
    lista.select_row(lista.row_at_index(i as i32).as_ref());
    Sezione { id: "lingua", titolo: "Lingua", icona: "pref-lingua", corpo: gruppo("Lingua", &corpo).upcast(), esperto: vec![], solo_esperto: false }
}

fn schermo(stato: &Stato) -> Sezione {
    let p = stato.borrow().preferenze.clone();
    let g = griglia();
    let mut esperto: Vec<gtk::Widget> = Vec::new();
    let dim = tendina_valore(&DIMENSIONI, &p.dimensione_massima);
    esperto.push(riga(&g, 0, "_Dimensione massima dello schermo del guest", &dim).upcast());
    esperto.push(dim.clone().upcast());
    let larg = gtk::SpinButton::with_range(640.0, 16384.0, 1.0);
    larg.set_value(p.larghezza_massima as f64);
    esperto.push(riga(&g, 1, "_Larghezza", &larg).upcast());
    esperto.push(larg.clone().upcast());
    let alt = gtk::SpinButton::with_range(480.0, 16384.0, 1.0);
    alt.set_value(p.altezza_massima as f64);
    esperto.push(riga(&g, 2, "_Altezza", &alt).upcast());
    esperto.push(alt.clone().upcast());
    let attiva_dim = {
        let (larg, alt) = (larg.clone(), alt.clone());
        move |d: &gtk::DropDown| {
            let consigliata = d.selected() == 2;
            larg.set_sensitive(consigliata);
            alt.set_sensitive(consigliata);
        }
    };
    attiva_dim(&dim);
    {
        let st = stato.clone();
        dim.connect_selected_notify(move |d| {
            st.borrow_mut().preferenze.dimensione_massima = valore_tendina(&DIMENSIONI, d);
            attiva_dim(d);
        });
    }
    {
        let st = stato.clone();
        larg.connect_value_changed(move |s| st.borrow_mut().preferenze.larghezza_massima = s.value() as u32);
        let st = stato.clone();
        alt.connect_value_changed(move |s| st.borrow_mut().preferenze.altezza_massima = s.value() as u32);
    }

    // Fattore di scala: monitor + cursore 100-200%
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let monitor = tendina(&["Tutti i monitor", "Monitor 1"], Some(0));
    monitor.set_sensitive(false);
    monitor.set_valign(gtk::Align::Start);
    h.append(&monitor);
    let (scala, adj_scala) = cursore(100.0, 200.0, p.fattore_scala as f64, "%", "100%", "200%", None);
    h.append(&scala);
    riga(&g, 3, "_Fattore di scala", &h);
    {
        let st = stato.clone();
        adj_scala.connect_value_changed(move |a| st.borrow_mut().preferenze.fattore_scala = a.value().round() as u32);
    }
    let (car, adj_car) = cursore(40.0, 200.0, p.caratteri as f64, "%", "40%", "200%", None);
    adj_car.set_step_increment(10.0);
    riga(&g, 4, "_Ridimensionamento caratteri", &car);
    {
        let st = stato.clone();
        adj_car.connect_value_changed(move |a| st.borrow_mut().preferenze.caratteri = a.value().round() as u32);
    }
    let lf = riga_titolo(&g, 5, "Funzionalità");
    let alza = casella("Al_za la finestra sotto il puntatore del mouse", p.alza_finestra_sotto_mouse);
    let salva = casella("Disabilita il sal_vaschermo dell'host", p.disabilita_salvaschermo);
    g.attach(&alza, 1, 5, 1, 1);
    g.attach(&salva, 1, 6, 1, 1);
    {
        let st = stato.clone();
        alza.connect_toggled(move |c| st.borrow_mut().preferenze.alza_finestra_sotto_mouse = c.is_active());
        let st = stato.clone();
        salva.connect_toggled(move |c| st.borrow_mut().preferenze.disabilita_salvaschermo = c.is_active());
    }
    esperto.extend([lf.upcast(), alza.upcast(), salva.upcast()]);
    Sezione { id: "schermo", titolo: "Schermo", icona: "sez-schermo", corpo: gruppo("Schermo", &g).upcast(), esperto, solo_esperto: false }
}

fn proxy(stato: &Stato) -> Sezione {
    let p = stato.borrow().preferenze.clone();
    let corpo = gtk::Box::new(gtk::Orientation::Vertical, 8);
    corpo.set_margin_start(10);
    corpo.set_margin_end(10);
    corpo.set_margin_top(6);
    corpo.set_margin_bottom(8);
    let r0 = casella("_Rileva automaticamente le impostazioni del proxy dell'host", p.proxy == 0);
    let r1 = casella("Connessione _diretta a Internet", p.proxy == 1);
    let r2 = casella("Configurazione proxy _manuale", p.proxy == 2);
    r1.set_group(Some(&r0));
    r2.set_group(Some(&r0));
    let g = griglia();
    g.set_margin_start(26);
    g.set_margin_top(0);
    let url = campo_testo(&p.proxy_url);
    riga(&g, 0, "_URL", &url);
    g.set_sensitive(p.proxy == 2);
    for (i, r) in [&r0, &r1, &r2].into_iter().enumerate() {
        corpo.append(r);
        let (st, g) = (stato.clone(), g.clone());
        r.connect_toggled(move |b| {
            if b.is_active() {
                st.borrow_mut().preferenze.proxy = i as u8;
                g.set_sensitive(i == 2);
            }
        });
    }
    corpo.append(&g);
    {
        let st = stato.clone();
        url.connect_changed(move |e| st.borrow_mut().preferenze.proxy_url = e.text().trim().to_string());
    }
    Sezione { id: "proxy", titolo: "Proxy", icona: "pref-proxy", corpo: gruppo("Proxy", &corpo).upcast(), esperto: vec![], solo_esperto: true }
}

/// Errori che impediscono l'OK (come "Rilevate impostazioni non valide").
fn verifica(g: &Globale) -> Option<String> {
    if g.cartella_macchine.as_os_str().is_empty() {
        return Some(tr("La cartella predefinita della macchina non può essere vuota."));
    }
    if let Some(c) = conflitti(&g.preferenze) {
        return Some(format!("{} {c}", tr("Stessa scorciatoia per due voci:")));
    }
    if g.preferenze.proxy == 2 && g.preferenze.proxy_url.trim().is_empty() {
        return Some(tr("Manca l'URL del proxy manuale."));
    }
    None
}

// ------------------------------------------------------------ finestra

thread_local! {
    static APERTA: RefCell<Option<glib::WeakRef<gtk::Window>>> = const { RefCell::new(None) };
}

/// Apre le Preferenze (una sola finestra alla volta). `salvato` viene
/// chiamata dopo un OK andato a buon fine.
pub fn apri(app: &gtk::Application, padre: Option<&gtk::Window>, sezione: Option<&str>, salvato: Rc<dyn Fn()>) {
    if let Some(f) = APERTA.with(|a| a.borrow().as_ref().and_then(|w| w.upgrade())) {
        f.present();
        return;
    }
    let stato: Stato = Rc::new(RefCell::new(Globale::carica()));
    let finestra = gtk::Window::builder()
        .title(format!("Bisarca VM - {}", tr("Preferenze")))
        .modal(true)
        .default_width(904)
        .default_height(497)
        .build();
    if let Some(p) = padre {
        finestra.set_transient_for(Some(p));
    }
    finestra.add_css_class("bisarca");
    APERTA.with(|a| *a.borrow_mut() = Some(finestra.downgrade()));
    // chiusa, non va ripresentata: resta in memoria ma non risponde più
    finestra.connect_unrealize(|_| APERTA.with(|a| *a.borrow_mut() = None));
    let rif: Rc<RefCell<Option<gtk::Window>>> = Rc::new(RefCell::new(Some(finestra.clone())));

    // gli avvisi si aggiornano dopo ogni scorciatoia cambiata e ogni mezzo secondo
    let ritardato: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let avvisi: Rc<dyn Fn()> = {
        let r = ritardato.clone();
        Rc::new(move || {
            if let Some(f) = r.borrow().clone() {
                f();
            }
        })
    };
    let sezioni = vec![
        generale(&stato, rif.clone()),
        input(&stato, avvisi),
        aggiornamento(&stato),
        lingua(&stato),
        schermo(&stato),
        proxy(&stato),
    ];
    let Telaio { ok, annulla, aiuto, icona_avviso, testo_avviso, nav, id_sezioni } = telaio(&finestra, &sezioni);

    {
        let (st, ok, icona, testo) = (stato.clone(), ok.clone(), icona_avviso.clone(), testo_avviso.clone());
        let f: Rc<dyn Fn()> = Rc::new(move || {
            let errore = verifica(&st.borrow());
            ok.set_sensitive(errore.is_none());
            icona.set_visible(errore.is_some());
            testo.set_visible(errore.is_some());
            if let Some(e) = errore {
                testo.set_text(&format!("{}: {e}", tr("Rilevate impostazioni non valide")));
                testo.set_tooltip_text(Some(&e));
            }
        });
        f();
        *ritardato.borrow_mut() = Some(f.clone());
        let w = finestra.downgrade();
        glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
            if w.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            f();
            glib::ControlFlow::Continue
        });
    }
    {
        let f = finestra.clone();
        annulla.connect_clicked(move |_| f.close());
    }
    {
        let f = finestra.clone();
        aiuto.connect_clicked(move |_| crate::ui::finestra::apri_guida(&f, "preferenze"));
    }
    let foto = |g: &Globale| (g.cartella_macchine.clone(), g.preferenze.clone());
    let (st, prima) = (stato.clone(), foto(&stato.borrow()));
    let salvata = super::avvisi::conferma_chiusura(&finestra, move || foto(&st.borrow()) != prima);
    {
        let (f, st, app) = (finestra.clone(), stato.clone(), app.clone());
        ok.connect_clicked(move |_| {
            let scelte = st.borrow().clone();
            // si rilegge dal disco: altre finestre possono aver salvato nel frattempo
            let mut g = Globale::carica();
            g.cartella_macchine = scelte.cartella_macchine.clone();
            g.preferenze = scelte.preferenze.clone();
            match g.salva() {
                Ok(()) => {
                    applica_scorciatoie(&app, &g.preferenze);
                    applica_caratteri(g.preferenze.caratteri);
                    salvata.set(true);
                    f.close();
                    salvato();
                }
                Err(e) => {
                    let d = gtk::MessageDialog::new(
                        Some(&f),
                        gtk::DialogFlags::MODAL,
                        gtk::MessageType::Error,
                        gtk::ButtonsType::Ok,
                        &format!("{}\n\n{e}", tr("Impossibile salvare le preferenze.")),
                    );
                    d.connect_response(|d, _| d.close());
                    d.present();
                }
            }
        });
    }
    finestra.present();
    if let Some(id) = sezione {
        vai_a(&finestra, &nav, &id_sezioni, id);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn scorciatoie_predefinite_senza_conflitti() {
        assert_eq!(conflitti(&Preferenze::default()), None);
        // le chiavi devono essere uniche, altrimenti le scelte si confondono
        for chiavi in [GESTORE.iter().map(|v| v.0).collect::<Vec<_>>(), MACCHINA.iter().map(|v| v.0).collect()] {
            let mut ordinate = chiavi.clone();
            ordinate.sort();
            ordinate.dedup();
            assert_eq!(ordinate.len(), chiavi.len());
        }
        // tasti in formato GTK: modificatori fra <> e poi un solo tasto minuscolo
        for (_, nome, tasti, _) in GESTORE {
            if !tasti.is_empty() {
                let mut resto: &str = tasti;
                for m in ["<Control>", "<Shift>", "<Alt>"] {
                    resto = resto.strip_prefix(m).unwrap_or(resto);
                }
                assert!(!resto.contains('<') && resto.len() == 1 && resto == resto.to_lowercase(), "{nome}: {tasti}");
            }
        }
    }

    #[test]
    fn azioni_collegate_presenti_nei_menu() {
        let menu = include_str!("menu.rs");
        let finestra = include_str!("finestra.rs");
        for (_, nome, _, azione) in GESTORE {
            if azione.is_empty() {
                continue;
            }
            let base = azione.split("::").next().unwrap();
            let breve = base.split('.').nth(1).unwrap();
            assert!(menu.contains(azione) || finestra.contains(&format!("\"{breve}\"")), "{nome}: {azione}");
        }
    }

    /// Una voce con un'azione che non esiste resta grigia senza che nessuno lo dica.
    #[test]
    fn azioni_dell_applicazione_nei_menu() {
        let finestra = include_str!("finestra.rs");
        for menu in [include_str!("menu.rs"), include_str!("macchina.rs")] {
            for pezzo in menu.split("\"app.").skip(1) {
                let nome = pezzo.split(['"', ':']).next().unwrap();
                assert!(finestra.contains(&format!("\"{nome}\"")), "app.{nome}");
            }
        }
    }

    #[test]
    fn azioni_del_gestore_con_i_tasti_dei_menu_di_virtualbox() {
        // nei menu del gestore di VirtualBox 7.2 nessuna voce usa Maiusc: le
        // scorciatoie con Maiusc sono degli strumenti Supporti, Rete e Cloud e della scheda Istantanee
        for (chiave, _, tasti, azione) in GESTORE {
            if !azione.is_empty() && posto(azione).is_empty() {
                assert!(!tasti.contains("<Shift>"), "{chiave} → {azione}: {tasti}");
            }
        }
        let tasto = |a: &str| GESTORE.iter().find(|g| g.3 == a).map(|g| g.2).unwrap();
        assert_eq!(tasto("win.rimuovi"), "");
        assert_eq!(tasto("win.sposta"), "");
        assert_eq!(tasto("win.clona"), "<Control>o");
        assert_eq!(tasto("win.cerca"), "<Control>f");
    }

    #[test]
    fn aggiunta_di_una_scelta_rileva_il_conflitto() {
        let mut p = Preferenze::default();
        p.scorciatoie_gestore.push(("Aggiorna#1".into(), "<Control>n".into()));
        assert!(conflitti(&p).is_some());
        p.scorciatoie_gestore[0].1 = "<Control>r".into();
        assert_eq!(conflitti(&p), None);
    }

    #[test]
    fn argomenti_della_guida() {
        let guida = include_str!("../../docs/guida.html");
        let sorgenti = [include_str!("clona.rs"), include_str!("importa.rs"), include_str!("nuova_vm.rs"), include_str!("impostazioni/mod.rs"), include_str!("preferenze.rs")];
        assert!(guida.contains("<h2 id=\"istantanee\"")); // ui/istantanee.rs
        assert!(guida.contains("<h2 id=\"registri\"")); // ui/registri.rs
        assert!(guida.contains("<h2 id=\"risorse\"")); // ui/risorse.rs
        assert!(guida.contains("<h2 id=\"estensioni\"")); // ui/strumento_estensioni.rs
        assert!(guida.contains("<h2 id=\"supporti\"")); // ui/strumento_supporti.rs, ui/generatore_iso.rs
        for s in sorgenti {
            let dopo = s.split("apri_guida(&f, \"").nth(1).expect("finestra senza Aiuto");
            let argomento = dopo.split('"').next().unwrap();
            assert!(guida.contains(&format!("<h2 id=\"{argomento}\"")), "{argomento} manca nella guida");
        }
    }
}
