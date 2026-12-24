// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Sezioni "Schermo", "Audio", "Rete" e "Porte seriali".

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;

use super::campi::*;
use crate::host;
use crate::ui::icone;
use crate::ui::util::tr;
use crate::vm::{genera_mac, Connessione, ControllerAudio, InoltroPorta, ModelloScheda, SchedaGrafica};

const AUTENTICAZIONE: [&str; 2] = ["Nessuna", "Password"];
const MODALITA_REG: [&str; 3] = ["Video/Audio", "Solo video", "Solo audio"];
const FOTOGRAMMI: [&str; 16] = [
    "640 x 480 (4:3)", "800 x 600 (4:3)", "1024 x 768 (4:3)", "1152 x 864 (4:3)", "1280 x 720 (16:9)",
    "1280 x 800 (16:10)", "1280 x 960 (4:3)", "1280 x 1024 (5:4)", "1366 x 768 (16:9)", "1440 x 900 (16:10)",
    "1600 x 900 (16:9)", "1680 x 1050 (16:10)", "1600 x 1200 (4:3)", "1920 x 1080 (16:9)", "1920 x 1200 (16:10)",
    "2560 x 1440 (16:9)",
];

fn dimensioni_da_voce(v: &str) -> (u32, u32) {
    let mut parti = v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
    let w = parti.next().and_then(|s| s.parse().ok()).unwrap_or(1024);
    let h = parti.next().and_then(|s| s.parse().ok()).unwrap_or(768);
    (w, h)
}

pub fn schermo(m: &Modello) -> Sezione {
    let mut esperto: Vec<gtk::Widget> = Vec::new();
    let s = m.borrow().schermo.clone();

    // --- Schermo ---
    let g = griglia();
    let (vram, adj) = cursore(0.0, 256.0, s.memoria_video_mb as f64, "MB", "0 MB", "256 MB", Some(Soglie { verde_fino: 256.0, arancio_fino: 256.0 }));
    riga(&g, 0, "_Memoria video", &vram);
    {
        let m = m.clone();
        adj.connect_value_changed(move |a| m.borrow_mut().schermo.memoria_video_mb = a.value() as u32);
    }
    let (mon, adj) = cursore(1.0, 8.0, s.monitor as f64, "", "1", "8", None);
    let lmon = riga(&g, 1, "Numero di m_onitor virtuali", &mon);
    esperto.extend([mon.clone().upcast(), lmon.upcast()]);
    {
        let m = m.clone();
        adj.connect_value_changed(move |a| m.borrow_mut().schermo.monitor = a.value() as u32);
    }
    let (scala, adj) = cursore(100.0, 200.0, s.fattore_scala as f64, "%", "100%", "200%", None);
    riga(&g, 2, "_Fattore di scala", &scala);
    {
        let m = m.clone();
        adj.connect_value_changed(move |a| m.borrow_mut().schermo.fattore_scala = a.value() as u32);
    }
    let voci: Vec<&str> = SchedaGrafica::TUTTE.iter().map(|s| s.etichetta()).collect();
    let scheda = tendina(&voci, SchedaGrafica::TUTTE.iter().position(|x| *x == s.scheda));
    riga(&g, 3, "Scheda _grafica", &scheda);
    riga_titolo(&g, 4, "Funzionalità");
    let acc3d = casella("Abilita _accelerazione 3D", s.accelerazione_3d);
    g.attach(&acc3d, 1, 4, 1, 1);
    let aggiorna_3d = {
        let acc3d = acc3d.clone();
        move |sch: SchedaGrafica| {
            // In QEMU il 3D passa da VirtIO GPU (virgl), solo su Linux.
            let ok = sch == SchedaGrafica::VirtioGpu && cfg!(target_os = "linux");
            acc3d.set_sensitive(ok);
            if !ok {
                acc3d.set_active(false);
            }
        }
    };
    aggiorna_3d(s.scheda);
    {
        let m = m.clone();
        scheda.connect_selected_notify(move |d| {
            let sch = SchedaGrafica::TUTTE[d.selected() as usize];
            m.borrow_mut().schermo.scheda = sch;
            aggiorna_3d(sch);
        });
    }
    {
        let m = m.clone();
        acc3d.connect_toggled(move |c| m.borrow_mut().schermo.accelerazione_3d = c.is_active());
    }
    g.attach(&nota("L'accelerazione 3D richiede la scheda VirtIO GPU (virgl, solo Linux)."), 1, 5, 1, 1);
    let pag_schermo = pagina(&g);

    // --- Schermo remoto (server VNC di QEMU) ---
    let g = griglia();
    let abil = casella("_Abilita server", s.desktop_remoto);
    g.attach(&abil, 0, 0, 2, 1);
    let porta = campo_testo(&s.porta_remota);
    let l1 = riga(&g, 1, "_Porta del server", &porta);
    let aut = tendina_valore(&AUTENTICAZIONE, &s.autenticazione_remota);
    let l2 = riga(&g, 2, "Metodo di au_tenticazione", &aut);
    let pw = gtk::PasswordEntry::new();
    pw.set_show_peek_icon(true);
    pw.set_text(&s.password_remota);
    // il protocollo VNC usa solo i primi 8 caratteri
    if let Some(t) = pw.delegate().and_downcast::<gtk::Text>() {
        t.set_max_length(8);
    }
    let lp = riga(&g, 3, "Pass_word (al massimo 8 caratteri)", &pw);
    let timeout = campo_testo(&s.timeout_autenticazione);
    let l3 = riga(&g, 4, "_Timeout di autenticazione", &timeout);
    let l4 = riga_titolo(&g, 5, "Funzionalità");
    let multiple = casella("Consenti connessioni _multiple", s.connessioni_multiple);
    g.attach(&multiple, 1, 5, 1, 1);
    g.attach(&nota("Il server usa il protocollo VNC: ci si collega con qualsiasi client VNC."), 1, 6, 1, 1);
    let dip: Vec<gtk::Widget> = vec![
        porta.clone().upcast(), aut.clone().upcast(), timeout.clone().upcast(), multiple.clone().upcast(),
        l1.upcast(), l2.upcast(), l3.upcast(), l4.upcast(),
    ];
    let attiva = move |on: bool| dip.iter().for_each(|w| w.set_sensitive(on));
    attiva(s.desktop_remoto);
    // la password serve solo con il metodo «Password»
    let password_attiva = {
        let (pw, lp, abil, aut) = (pw.clone(), lp.clone(), abil.clone(), aut.clone());
        move || {
            let on = abil.is_active() && valore_tendina(&AUTENTICAZIONE, &aut) != "Nessuna";
            pw.set_sensitive(on);
            lp.set_sensitive(on);
        }
    };
    password_attiva();
    {
        let p = password_attiva.clone();
        abil.connect_toggled(move |_| p());
    }
    aut.connect_selected_notify(move |_| password_attiva());
    {
        let m = m.clone();
        pw.connect_changed(move |e| m.borrow_mut().schermo.password_remota = e.text().to_string());
    }
    {
        let m = m.clone();
        abil.connect_toggled(move |c| {
            m.borrow_mut().schermo.desktop_remoto = c.is_active();
            attiva(c.is_active());
        });
    }
    {
        let m = m.clone();
        porta.connect_changed(move |e| m.borrow_mut().schermo.porta_remota = e.text().to_string());
    }
    {
        let m = m.clone();
        aut.connect_selected_notify(move |d| m.borrow_mut().schermo.autenticazione_remota = valore_tendina(&AUTENTICAZIONE, d));
    }
    {
        let m = m.clone();
        timeout.connect_changed(move |e| m.borrow_mut().schermo.timeout_autenticazione = e.text().to_string());
    }
    {
        let m = m.clone();
        multiple.connect_toggled(move |c| m.borrow_mut().schermo.connessioni_multiple = c.is_active());
    }
    let pag_remoto = pagina(&g);
    esperto.push(pag_remoto.clone());

    // --- Registrazione ---
    let g = griglia();
    let reg = casella("_Abilita registrazione", s.registrazione);
    g.attach(&reg, 0, 0, 2, 1);
    let modo = tendina_valore(&MODALITA_REG, &s.modalita_registrazione);
    let r1 = riga(&g, 1, "_Modalità registrazione", &modo);
    let percorso = campo_testo(&s.percorso_registrazione);
    percorso.set_placeholder_text(Some(&tr("Nella cartella della macchina")));
    let r2 = riga(&g, 2, "_Percorso file", &percorso);
    let voce_dim = format!("{} x {}", s.dimensioni_fotogramma.0, s.dimensioni_fotogramma.1);
    let dim = tendina(&FOTOGRAMMI, FOTOGRAMMI.iter().position(|v| v.starts_with(&voce_dim)).or(Some(2)));
    let r3 = riga(&g, 3, "_Dimensioni del fotogramma", &dim);
    let (fps, adj_fps) = cursore(1.0, 30.0, s.fotogrammi_al_secondo as f64, "fps", "1 fps", "30 fps", None);
    let r4 = riga(&g, 4, "_Velocità fotogrammi", &fps);
    let (qv, adj_qv) = cursore(32.0, 2048.0, s.qualita_video_kbps as f64, "kbps", "bassa", "alta", None);
    let r5 = riga(&g, 5, "_Qualità video", &qv);
    let (qa, adj_qa) = cursore(1.0, 3.0, s.qualita_audio as f64, "", "bassa", "alta", None);
    let r6 = riga(&g, 6, "Qualità _audio", &qa);
    let dip: Vec<gtk::Widget> = vec![
        modo.clone().upcast(), percorso.clone().upcast(), dim.clone().upcast(), fps.upcast(), qv.upcast(), qa.upcast(),
        r1.upcast(), r2.upcast(), r3.upcast(), r4.upcast(), r5.upcast(), r6.upcast(),
    ];
    let attiva = move |on: bool| dip.iter().for_each(|w| w.set_sensitive(on));
    attiva(s.registrazione);
    {
        let m = m.clone();
        reg.connect_toggled(move |c| {
            m.borrow_mut().schermo.registrazione = c.is_active();
            attiva(c.is_active());
        });
    }
    {
        let m = m.clone();
        modo.connect_selected_notify(move |d| m.borrow_mut().schermo.modalita_registrazione = valore_tendina(&MODALITA_REG, d));
    }
    {
        let m = m.clone();
        percorso.connect_changed(move |e| m.borrow_mut().schermo.percorso_registrazione = e.text().to_string());
    }
    {
        let m = m.clone();
        dim.connect_selected_notify(move |d| {
            m.borrow_mut().schermo.dimensioni_fotogramma = dimensioni_da_voce(FOTOGRAMMI[d.selected() as usize]);
        });
    }
    for (adj, campo) in [(adj_fps, 0u8), (adj_qv, 1), (adj_qa, 2)] {
        let m = m.clone();
        adj.connect_value_changed(move |a| {
            let v = a.value() as u32;
            let mut vm = m.borrow_mut();
            match campo {
                0 => vm.schermo.fotogrammi_al_secondo = v,
                1 => vm.schermo.qualita_video_kbps = v,
                _ => vm.schermo.qualita_audio = v,
            }
        });
    }
    let pag_reg = pagina(&g);
    esperto.push(pag_reg.clone());

    let n = schede(&[("_Schermo", pag_schermo), ("Schermo _remoto", pag_remoto), ("Re_gistrazione", pag_reg)]);
    Sezione { id: "schermo", titolo: "Schermo", icona: "sez-schermo", corpo: gruppo("Schermo", &n).upcast(), esperto, solo_esperto: false }
}

/// Driver audio dell'host disponibili sul sistema operativo in uso
/// (corrispondono ai backend `-audiodev` di QEMU).
pub fn driver_audio() -> Vec<&'static str> {
    if cfg!(windows) {
        vec!["Predefinito", "Windows DirectSound", "Audio Null"]
    } else {
        vec!["Predefinito", "PulseAudio", "PipeWire", "ALSA", "OSS", "Audio Null"]
    }
}

pub fn audio(m: &Modello) -> Sezione {
    let a = m.borrow().audio.clone();
    let g = griglia();
    let abil = casella("Abilita _audio", a.abilitato);
    g.attach(&abil, 0, 0, 2, 1);
    let driver = driver_audio();
    let drv = tendina_valore(&driver, &a.driver);
    let l1 = riga(&g, 1, "_Driver audio host", &drv);
    let voci: Vec<&str> = ControllerAudio::TUTTI.iter().map(|c| c.etichetta()).collect();
    let ctl = tendina(&voci, ControllerAudio::TUTTI.iter().position(|c| *c == a.controller));
    let l2 = riga(&g, 2, "_Controller audio", &ctl);
    let l3 = riga_titolo(&g, 3, "Funzionalità");
    let usc = casella("Abilita _uscita audio", a.uscita);
    g.attach(&usc, 1, 3, 1, 1);
    let ing = casella("Abilita _ingresso audio", a.ingresso);
    g.attach(&ing, 1, 4, 1, 1);
    let dip: Vec<gtk::Widget> =
        vec![drv.clone().upcast(), ctl.clone().upcast(), usc.clone().upcast(), ing.clone().upcast(), l1.upcast(), l2.upcast(), l3.upcast()];
    let attiva = move |on: bool| dip.iter().for_each(|w| w.set_sensitive(on));
    attiva(a.abilitato);
    {
        let m = m.clone();
        abil.connect_toggled(move |c| {
            m.borrow_mut().audio.abilitato = c.is_active();
            attiva(c.is_active());
        });
    }
    {
        let m = m.clone();
        drv.connect_selected_notify(move |d| m.borrow_mut().audio.driver = valore_tendina(&driver_audio(), d));
    }
    {
        let m = m.clone();
        ctl.connect_selected_notify(move |d| m.borrow_mut().audio.controller = ControllerAudio::TUTTI[d.selected() as usize]);
    }
    {
        let m = m.clone();
        usc.connect_toggled(move |c| m.borrow_mut().audio.uscita = c.is_active());
    }
    {
        let m = m.clone();
        ing.connect_toggled(move |c| m.borrow_mut().audio.ingresso = c.is_active());
    }
    Sezione { id: "audio", titolo: "Audio", icona: "sez-audio", corpo: gruppo("Audio", &g).upcast(), esperto: vec![], solo_esperto: false }
}

const PROMISCUA: [&str; 3] = ["Nega", "Permetti MV", "Permetti tutto"];

/// Nomi proposti nella casella "Nome" a seconda del tipo di connessione.
fn nomi_per(c: Connessione) -> Vec<String> {
    match c {
        Connessione::Bridge => host::interfacce_rete(),
        Connessione::ReteInterna => vec!["intnet".into()],
        Connessione::SoloHost => vec!["bisarca0".into()],
        Connessione::ReteNat => vec!["NatNetwork".into()],
        Connessione::Generico => vec!["socket".into(), "vde".into()],
        _ => vec![],
    }
}

fn scheda_rete(m: &Modello, i: usize, finestra: Rc<RefCell<Option<gtk::Window>>>) -> gtk::Widget {
    let s = m.borrow().rete[i].clone();
    let g = griglia();
    let abil = casella("Abilita scheda di _rete", s.abilitata);
    g.attach(&abil, 0, 0, 2, 1);
    let voci: Vec<&str> = Connessione::TUTTE.iter().map(|c| c.etichetta()).collect();
    let conn = tendina(&voci, Connessione::TUTTE.iter().position(|c| *c == s.connessione));
    let l1 = riga(&g, 1, "Connessa _a", &conn);
    let nome = gtk::ComboBoxText::with_entry();
    let l2 = riga(&g, 2, "_Nome", &nome);
    let riempi_nomi = {
        let nome = nome.clone();
        move |c: Connessione, attuale: &str| {
            nome.remove_all();
            for n in nomi_per(c) {
                nome.append_text(&n);
            }
            if let Some(e) = nome.child().and_then(|c| c.downcast::<gtk::Entry>().ok()) {
                e.set_text(attuale);
            }
        }
    };
    riempi_nomi(s.connessione, &s.nome);

    let mod_voci: Vec<&str> = ModelloScheda::TUTTI.iter().map(|x| x.etichetta()).collect();
    let modello = tendina(&mod_voci, ModelloScheda::TUTTI.iter().position(|x| *x == s.modello));
    let l3 = riga(&g, 3, "_Tipo di scheda", &modello);
    let prom = tendina_valore(&PROMISCUA, &s.modalita_promiscua);
    let l4 = riga(&g, 4, "_Modalità promiscua", &prom);

    let mac = campo_testo(&s.mac);
    mac.set_max_length(12);
    let rigenera = gtk::Button::new();
    rigenera.set_child(Some(&icone::immagine("rigenera", 16)));
    rigenera.set_tooltip_text(Some(&tr("Genera un nuovo indirizzo MAC casuale")));
    rigenera.add_css_class("flat");
    let hmac = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    mac.set_hexpand(true);
    hmac.append(&mac);
    hmac.append(&rigenera);
    let l5 = riga(&g, 5, "Indirizzo _MAC", &hmac);
    let l6 = riga_titolo(&g, 6, "Proprietà generali");
    let cavo = casella("_Cavo virtuale collegato", s.cavo_collegato);
    g.attach(&cavo, 1, 6, 1, 1);
    let inoltro = gtk::Button::with_mnemonic(&tr("_Inoltro delle porte"));
    inoltro.set_halign(gtk::Align::Start);
    g.attach(&inoltro, 1, 7, 1, 1);

    let tutti: Vec<gtk::Widget> = vec![
        conn.clone().upcast(), nome.clone().upcast(), modello.clone().upcast(), prom.clone().upcast(),
        hmac.clone().upcast(), cavo.clone().upcast(), inoltro.clone().upcast(),
        l1.upcast(), l2.clone().upcast(), l3.upcast(), l4.clone().upcast(), l5.upcast(), l6.upcast(),
    ];
    let aggiorna = {
        let (nome, prom, inoltro, l2, l4) = (nome.clone(), prom.clone(), inoltro.clone(), l2.clone(), l4.clone());
        move |on: bool, c: Connessione| {
            tutti.iter().for_each(|w| w.set_sensitive(on));
            let con_nome = on && !matches!(c, Connessione::Nat | Connessione::NonConnessa);
            nome.set_sensitive(con_nome);
            l2.set_sensitive(con_nome);
            let promiscua = on && matches!(c, Connessione::Bridge | Connessione::ReteInterna | Connessione::SoloHost | Connessione::ReteNat);
            prom.set_sensitive(promiscua);
            l4.set_sensitive(promiscua);
            inoltro.set_sensitive(on && c == Connessione::Nat);
        }
    };
    let aggiorna = Rc::new(aggiorna);
    aggiorna(s.abilitata, s.connessione);

    {
        let (m, conn, ag) = (m.clone(), conn.clone(), aggiorna.clone());
        abil.connect_toggled(move |c| {
            m.borrow_mut().rete[i].abilitata = c.is_active();
            ag(c.is_active(), Connessione::TUTTE[conn.selected() as usize]);
        });
    }
    {
        let (m, abil, ag) = (m.clone(), abil.clone(), aggiorna.clone());
        conn.connect_selected_notify(move |d| {
            let c = Connessione::TUTTE[d.selected() as usize];
            let primo = nomi_per(c).into_iter().next().unwrap_or_default();
            {
                let mut vm = m.borrow_mut();
                vm.rete[i].connessione = c;
                vm.rete[i].nome = primo.clone();
            }
            riempi_nomi(c, &primo);
            ag(abil.is_active(), c);
        });
    }
    {
        let m = m.clone();
        nome.connect_changed(move |cb| {
            if let Some(t) = cb.active_text().or_else(|| cb.child().and_then(|c| c.downcast::<gtk::Entry>().ok()).map(|e| e.text())) {
                m.borrow_mut().rete[i].nome = t.to_string();
            }
        });
    }
    {
        let m = m.clone();
        modello.connect_selected_notify(move |d| m.borrow_mut().rete[i].modello = ModelloScheda::TUTTI[d.selected() as usize]);
    }
    {
        let m = m.clone();
        prom.connect_selected_notify(move |d| m.borrow_mut().rete[i].modalita_promiscua = valore_tendina(&PROMISCUA, d));
    }
    {
        let m = m.clone();
        mac.connect_changed(move |e| {
            let t: String = e.text().chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_uppercase();
            m.borrow_mut().rete[i].mac = t;
        });
    }
    {
        let mac = mac.clone();
        rigenera.connect_clicked(move |_| mac.set_text(&genera_mac()));
    }
    {
        let m = m.clone();
        cavo.connect_toggled(move |c| m.borrow_mut().rete[i].cavo_collegato = c.is_active());
    }
    {
        let m = m.clone();
        inoltro.connect_clicked(move |_| finestra_inoltro(&m, i, finestra.borrow().as_ref()));
    }
    pagina(&g)
}

/// Finestra "Regole di inoltro delle porte" per la scheda NAT `i`.
fn finestra_inoltro(m: &Modello, i: usize, padre: Option<&gtk::Window>) {
    let d = gtk::Window::builder().title(tr("Regole di inoltro delle porte")).modal(true).default_width(760).default_height(320).build();
    d.add_css_class("bisarca");
    if let Some(p) = padre {
        d.set_transient_for(Some(p));
    }
    let regole: Rc<RefCell<Vec<InoltroPorta>>> = Rc::new(RefCell::new(m.borrow().rete[i].inoltro_porte.clone()));
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 6);
    radice.set_margin_top(8);
    radice.set_margin_bottom(8);
    radice.set_margin_start(8);
    radice.set_margin_end(8);
    let corpo = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let griglia_regole = gtk::Grid::new();
    griglia_regole.set_column_spacing(4);
    griglia_regole.set_row_spacing(3);
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_child(Some(&griglia_regole));
    scorri.set_hexpand(true);
    scorri.set_vexpand(true);
    scorri.add_css_class("riquadro");
    corpo.append(&scorri);
    let pulsanti = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let aggiungi = gtk::Button::new();
    aggiungi.set_child(Some(&icone::immagine("apri", 16)));
    aggiungi.set_tooltip_text(Some(&tr("Aggiungi una nuova regola di inoltro delle porte")));
    let rimuovi = gtk::Button::new();
    rimuovi.set_child(Some(&icone::immagine("elimina", 16)));
    rimuovi.set_tooltip_text(Some(&tr("Rimuovi l'ultima regola")));
    for b in [&aggiungi, &rimuovi] {
        b.add_css_class("flat");
        pulsanti.append(b);
    }
    corpo.append(&pulsanti);
    radice.append(&corpo);

    let ridisegna: Rc<dyn Fn()> = {
        let (griglia_regole, regole) = (griglia_regole.clone(), regole.clone());
        Rc::new(move || {
            while let Some(f) = griglia_regole.first_child() {
                griglia_regole.remove(&f);
            }
            for (c, t) in ["Nome", "Protocollo", "IP host", "Porta host", "IP guest", "Porta guest"].iter().enumerate() {
                let l = gtk::Label::new(Some(&tr(t)));
                l.add_css_class("intestazione-colonna");
                l.set_xalign(0.0);
                griglia_regole.attach(&l, c as i32, 0, 1, 1);
            }
            let n = regole.borrow().len();
            for r in 0..n {
                let reg = regole.borrow()[r].clone();
                let campi = [reg.nome.clone(), String::new(), reg.ip_host.clone(), reg.porta_host.to_string(), reg.ip_ospite.clone(), reg.porta_ospite.to_string()];
                for (c, val) in campi.iter().enumerate() {
                    if c == 1 {
                        let p = tendina_valore(&["TCP", "UDP"], &reg.protocollo);
                        let regole = regole.clone();
                        p.connect_selected_notify(move |d| regole.borrow_mut()[r].protocollo = valore_tendina(&["TCP", "UDP"], d));
                        griglia_regole.attach(&p, 1, r as i32 + 1, 1, 1);
                        continue;
                    }
                    let e = campo_testo(val);
                    e.set_width_chars(if c == 0 { 14 } else { 10 });
                    let regole = regole.clone();
                    e.connect_changed(move |e| {
                        let t = e.text().to_string();
                        let mut v = regole.borrow_mut();
                        let x = &mut v[r];
                        match c {
                            0 => x.nome = t,
                            2 => x.ip_host = t,
                            3 => x.porta_host = t.parse().unwrap_or(0),
                            4 => x.ip_ospite = t,
                            _ => x.porta_ospite = t.parse().unwrap_or(0),
                        }
                    });
                    griglia_regole.attach(&e, c as i32, r as i32 + 1, 1, 1);
                }
            }
        })
    };
    ridisegna();
    {
        let (regole, rd) = (regole.clone(), ridisegna.clone());
        aggiungi.connect_clicked(move |_| {
            let n = regole.borrow().len() + 1;
            regole.borrow_mut().push(InoltroPorta {
                nome: format!("Regola {n}"),
                protocollo: "TCP".into(),
                ip_host: String::new(),
                porta_host: 0,
                ip_ospite: String::new(),
                porta_ospite: 0,
            });
            rd();
        });
    }
    {
        let (regole, rd) = (regole.clone(), ridisegna.clone());
        rimuovi.connect_clicked(move |_| {
            regole.borrow_mut().pop();
            rd();
        });
    }
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.set_halign(gtk::Align::End);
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
        let (d, m) = (d.clone(), m.clone());
        ok.connect_clicked(move |_| {
            m.borrow_mut().rete[i].inoltro_porte = regole.borrow().iter().filter(|r| r.porta_host > 0 && r.porta_ospite > 0).cloned().collect();
            d.close();
        });
    }
    d.present();
}

pub fn rete(m: &Modello, finestra: Rc<RefCell<Option<gtk::Window>>>) -> Sezione {
    let pagine: Vec<(String, gtk::Widget)> =
        (0..4).map(|i| (format!("Scheda _{}", i + 1), scheda_rete(m, i, finestra.clone()))).collect();
    let rif: Vec<(&str, gtk::Widget)> = pagine.iter().map(|(t, w)| (t.as_str(), w.clone())).collect();
    let n = schede(&rif);
    Sezione { id: "rete", titolo: "Rete", icona: "sez-rete", corpo: gruppo("Rete", &n).upcast(), esperto: vec![], solo_esperto: false }
}

const NUMERI_COM: [&str; 5] = ["COM1", "COM2", "COM3", "COM4", "Definita dall'utente"];
const MODALITA_PORTA: [&str; 5] = ["Non connessa", "Pipe host", "Dispositivo host", "File raw", "TCP"];

fn porta_seriale(m: &Modello, i: usize) -> gtk::Widget {
    let p = m.borrow().porte_seriali[i].clone();
    let g = griglia();
    let abil = casella("Abilita _porta seriale", p.abilitata);
    g.attach(&abil, 0, 0, 2, 1);
    let num = tendina_valore(&NUMERI_COM, &p.numero);
    let l1 = riga(&g, 1, "_Numero di porta", &num);
    let irq = campo_testo(&p.irq);
    let l2 = riga(&g, 2, "_IRQ", &irq);
    let io = campo_testo(&p.porta_io);
    let l3 = riga(&g, 3, "Porta I/_O", &io);
    let modo = tendina_valore(&MODALITA_PORTA, &p.modalita);
    let l4 = riga(&g, 4, "_Modalità porta", &modo);
    let esistente = casella("_Connetti alla pipe/socket esistente", p.connetti_esistente);
    g.attach(&esistente, 1, 5, 1, 1);
    let percorso = campo_testo(&p.percorso);
    let l5 = riga(&g, 6, "Percorso/_Indirizzo", &percorso);
    let tutti: Vec<gtk::Widget> = vec![
        num.clone().upcast(), irq.clone().upcast(), io.clone().upcast(), modo.clone().upcast(),
        esistente.clone().upcast(), percorso.clone().upcast(),
        l1.upcast(), l2.upcast(), l3.upcast(), l4.upcast(), l5.clone().upcast(),
    ];
    let aggiorna = Rc::new({
        let (esistente, percorso, l5) = (esistente.clone(), percorso.clone(), l5.clone());
        move |on: bool, modo: &str| {
            tutti.iter().for_each(|w| w.set_sensitive(on));
            let con_percorso = on && modo != "Non connessa";
            percorso.set_sensitive(con_percorso);
            l5.set_sensitive(con_percorso);
            esistente.set_sensitive(on && (modo == "Pipe host" || modo == "TCP"));
        }
    });
    aggiorna(p.abilitata, &p.modalita);
    {
        let (m, modo, ag) = (m.clone(), modo.clone(), aggiorna.clone());
        abil.connect_toggled(move |c| {
            m.borrow_mut().porte_seriali[i].abilitata = c.is_active();
            ag(c.is_active(), &valore_tendina(&MODALITA_PORTA, &modo));
        });
    }
    {
        let (m, irq, io) = (m.clone(), irq.clone(), io.clone());
        num.connect_selected_notify(move |d| {
            let n = d.selected() + 1;
            m.borrow_mut().porte_seriali[i].numero = valore_tendina(&NUMERI_COM, d);
            if n <= 4 {
                let std = crate::vm::PortaSeriale::com(n);
                irq.set_text(&std.irq);
                io.set_text(&std.porta_io);
            }
        });
    }
    {
        let m = m.clone();
        irq.connect_changed(move |e| m.borrow_mut().porte_seriali[i].irq = e.text().to_string());
    }
    {
        let m = m.clone();
        io.connect_changed(move |e| m.borrow_mut().porte_seriali[i].porta_io = e.text().to_string());
    }
    {
        let (m, abil, ag) = (m.clone(), abil.clone(), aggiorna.clone());
        modo.connect_selected_notify(move |d| {
            let v = valore_tendina(&MODALITA_PORTA, d);
            m.borrow_mut().porte_seriali[i].modalita = v.clone();
            ag(abil.is_active(), &v);
        });
    }
    {
        let m = m.clone();
        esistente.connect_toggled(move |c| m.borrow_mut().porte_seriali[i].connetti_esistente = c.is_active());
    }
    {
        let m = m.clone();
        percorso.connect_changed(move |e| m.borrow_mut().porte_seriali[i].percorso = e.text().to_string());
    }
    pagina(&g)
}

pub fn porte_seriali(m: &Modello) -> Sezione {
    let pagine: Vec<(String, gtk::Widget)> = (0..4).map(|i| (format!("Porta _{}", i + 1), porta_seriale(m, i))).collect();
    let rif: Vec<(&str, gtk::Widget)> = pagine.iter().map(|(t, w)| (t.as_str(), w.clone())).collect();
    let n = schede(&rif);
    Sezione { id: "seriali", titolo: "Porte seriali", icona: "sez-seriali", corpo: gruppo("Porte seriali", &n).upcast(), esperto: vec![], solo_esperto: true }
}

#[cfg(test)]
mod test {
    #[test]
    fn dimensioni() {
        assert_eq!(super::dimensioni_da_voce("1920 x 1080 (16:9)"), (1920, 1080));
    }
}
