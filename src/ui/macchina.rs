// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! La finestra di una macchina accesa, come quella di VirtualBox 7.2: menu,
//! schermo, barra di stato con gli indicatori e tasto Host. È un processo a
//! parte (`bisarca --finestra <file.bvm>`), uno per macchina.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use serde_json::json;

use super::schermo::Schermo;
use super::util::tr;
use super::{icone, preferenze, scorciatoie};
use crate::config::{self, Globale};
use crate::esecuzione;
use crate::schermo_dbus::Collegamento;
use crate::vm::{StatoVm, TipoDispositivo, Vm};

/// Voci dei menu con una scorciatoia: (azione, voce della tabella in Preferenze → Input).
const AZIONI: &[(&str, &str)] = &[
    ("chiudi", "Chiudi...#1"),
    ("impostazioni", "Impostazioni...#1"),
    ("istantanea", "Crea istantanea...#1"),
    ("sessione", "Informazioni di sessione...#1"),
    ("pausa", "Pausa#1"),
    ("reset", "Reset#1"),
    ("spegni", "Spegni#1"),
    ("schermo-intero", "Modalità schermo intero#1"),
    ("trasparente", "Modalità trasparente#1"),
    ("scala", "Modalità scalata#1"),
    ("adatta", "Adatta la dimensione della finestra#1"),
    ("cattura", "Cattura schermata...#1"),
    ("canc", "Inserisci Ctrl-Alt-Canc#1"),
    ("backspace", "Inserisci Ctrl-Alt-Backspace#1"),
];

struct Finestra {
    app: gtk::Application,
    finestra: gtk::ApplicationWindow,
    percorso: PathBuf,
    vm: RefCell<Vm>,
    qmp: PathBuf,
    schermo: Schermo,
    scorri: gtk::ScrolledWindow,
    menu: gtk::PopoverMenuBar,
    stato: gtk::Box,
    freccia: gtk::Image,
    collegamento: RefCell<Option<Rc<Collegamento>>>,
    /// Tasto Host premuto, e se nel frattempo è stato premuto altro.
    host: Cell<Option<bool>>,
    tasto_host: String,
    scorciatoie: Vec<(String, String)>,
    /// Tastiera data alla macchina (anche le combinazioni del sistema).
    presa: Cell<bool>,
    in_pausa: Cell<bool>,
    /// Dimensione dello schermo chiesta per ultima alla macchina.
    chiesta: Cell<(i32, i32)>,
    adegua: Cell<bool>,
    /// Cambi di dimensione in attesa: conta solo l'ultimo.
    turno: Cell<u32>,
    finita: Cell<bool>,
}

/// `bisarca --finestra <file.bvm>`.
pub fn esegui(percorso: &str) -> glib::ExitCode {
    let percorso = PathBuf::from(percorso);
    let vm = match config::carica_vm(&percorso) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{}: {e}", percorso.display());
            return glib::ExitCode::FAILURE;
        }
    };
    // una sola finestra per macchina: chiederla di nuovo la porta davanti
    let id = format!("{}.m{}", crate::ID_APP, vm.uuid.replace('-', ""));
    let app = gtk::Application::builder().application_id(id).build();
    // il mouse relativo si trattiene solo con X11 (o XWayland)
    gdk::set_allowed_backends("x11,*");
    app.connect_startup(|app| {
        super::carica_stile();
        super::finestra::installa_azioni_app(app);
        // qui i tasti sono della macchina: valgono solo quelli dopo Host
        for a in app.list_action_descriptions() {
            app.set_accels_for_action(&a, &[]);
        }
    });
    app.connect_activate(move |app| {
        if let Some(w) = app.windows().first() {
            return w.present();
        }
        Finestra::apri(app, percorso.clone(), vm.clone());
    });
    app.run_with_args::<&str>(&[])
}

/// Esegue un comando QMP senza fermare la finestra.
async fn qmp(sock: &Path, comando: &'static str, argomenti: serde_json::Value) -> Result<serde_json::Value, String> {
    let s = sock.to_path_buf();
    gio::spawn_blocking(move || esecuzione::comando(&s, comando, argomenti)).await.unwrap_or_else(|_| Err("errore interno".into()))
}

fn voce(m: &gio::Menu, testo: &str, azione: &str, tasto: Option<&str>) {
    let v = gio::MenuItem::new(Some(&tr(testo)), Some(azione));
    if let Some(t) = tasto.filter(|t| !t.is_empty()) {
        v.set_attribute_value("accel", Some(&t.to_variant()));
    }
    m.append_item(&v);
}

impl Finestra {
    fn apri(app: &gtk::Application, percorso: PathBuf, vm: Vm) {
        let p = Globale::carica().preferenze;
        let scorciatoie = AZIONI
            .iter()
            .map(|(a, chiave)| {
                let predefinito = scorciatoie::MACCHINA.iter().find(|(k, _, _)| k == chiave).map(|(_, _, t)| *t).unwrap_or("");
                (a.to_string(), preferenze::tasti_macchina(&p, chiave, predefinito))
            })
            .collect();

        let finestra = gtk::ApplicationWindow::builder().application(app).title(&vm.nome).build();
        finestra.add_css_class("bisarca");
        finestra.add_css_class("finestra-macchina");
        let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let menu = gtk::PopoverMenuBar::from_model(Some(&gio::Menu::new()));
        menu.add_css_class("barra-menu");
        radice.append(&menu);
        let schermo = Schermo::nuovo();
        let scorri = gtk::ScrolledWindow::builder().hexpand(true).vexpand(true).overlay_scrolling(false).build();
        scorri.set_child(Some(&schermo));
        radice.append(&scorri);
        let stato = gtk::Box::new(gtk::Orientation::Horizontal, 3);
        stato.add_css_class("barra-stato-macchina");
        radice.append(&stato);
        finestra.set_child(Some(&radice));

        let f = Rc::new(Finestra {
            app: app.clone(),
            finestra,
            qmp: esecuzione::cartella_run(&vm.uuid).join("qmp.sock"),
            percorso,
            schermo,
            scorri,
            menu,
            stato,
            freccia: icone::immagine("stato-tastiera", 16),
            collegamento: RefCell::new(None),
            host: Cell::new(None),
            tasto_host: p.tasto_host.clone(),
            scorciatoie,
            presa: Cell::new(false),
            in_pausa: Cell::new(false),
            chiesta: Cell::new((0, 0)),
            adegua: Cell::new(true),
            turno: Cell::new(0),
            finita: Cell::new(false),
            vm: RefCell::new(vm),
        });
        f.azioni();
        f.costruisci_menu();
        f.costruisci_stato();
        f.tastiera(p.acquisizione_tastiera);
        f.dimensioni();
        {
            let g = Rc::downgrade(&f);
            f.schermo.alla_cattura(move || {
                if let Some(g) = g.upgrade() {
                    if g.schermo.mouse_catturato() {
                        g.prendi_tastiera(true);
                    }
                    g.costruisci_stato();
                }
            });
            // la finestra perde o ritrova la selezione senza che cambi il fuoco interno
            let (g, auto) = (Rc::downgrade(&f), p.acquisizione_tastiera);
            f.finestra.connect_is_active_notify(move |w| {
                if let Some(g) = g.upgrade() {
                    if !w.is_active() {
                        g.host.set(None);
                        g.prendi_tastiera(false);
                        g.schermo.lascia_tutto();
                    } else if auto && g.schermo.has_focus() {
                        g.prendi_tastiera(true);
                    }
                }
            });
        }
        f.aggiorna_titolo();
        let (int, menu_v, stato_v) = {
            let v = f.vm.borrow();
            (v.interfaccia.aspetto.clone(), v.interfaccia.barra_menu, v.interfaccia.barra_stato)
        };
        f.menu.set_visible(menu_v);
        f.stato.set_visible(stato_v);
        f.finestra.set_default_size(720 + 2, 400 + 60);
        {
            let g = f.clone();
            f.finestra.connect_close_request(move |_| {
                if g.finita.get() {
                    return glib::Propagation::Proceed;
                }
                g.chiedi_chiusura();
                glib::Propagation::Stop
            });
        }
        f.finestra.present();
        f.schermo.grab_focus();
        if int == "Schermo intero" {
            f.finestra.fullscreen();
        } else if int == "Scalata" {
            f.imposta_scala(true);
        }
        let g = f.clone();
        glib::spawn_future_local(async move { g.collega().await });
        let g = f.clone();
        glib::timeout_add_local(std::time::Duration::from_secs(1), move || {
            if g.finita.get() {
                return glib::ControlFlow::Break;
            }
            let g = g.clone();
            glib::spawn_future_local(async move {
                let s = g.qmp.clone();
                let stato = gio::spawn_blocking(move || esecuzione::stato(&s)).await.ok().flatten();
                if let Some(st) = stato {
                    let pausa = st == "paused";
                    if g.in_pausa.replace(pausa) != pausa {
                        g.aggiorna_titolo();
                    }
                }
            });
            glib::ControlFlow::Continue
        });
    }

    fn qemu_vivo(&self) -> bool {
        let pid = std::fs::read_to_string(self.qmp.with_file_name("pid")).unwrap_or_default();
        !pid.trim().is_empty() && Path::new("/proc").join(pid.trim()).exists()
    }

    /// Si collega appena QEMU è pronto (con i dischi cifrati ci mette qualche secondo).
    async fn collega(self: Rc<Self>) {
        let c = loop {
            let errore = match Collegamento::nuovo(&self.qmp).await {
                Ok(c) => break c,
                Err(e) => e,
            };
            if !self.qemu_vivo() {
                eprintln!("la macchina non è in esecuzione: {errore}");
                return self.finisci();
            }
            glib::timeout_future(std::time::Duration::from_millis(100)).await;
        };
        {
            let g = Rc::downgrade(&self);
            c.alla_chiusura(move || {
                let Some(g) = g.upgrade() else { return };
                glib::spawn_future_local(async move {
                    // QEMU ha chiuso il canale: di solito sta uscendo
                    for _ in 0..20 {
                        if !g.qemu_vivo() {
                            return g.finisci();
                        }
                        glib::timeout_future(std::time::Duration::from_millis(100)).await;
                    }
                    if !g.finita.get() {
                        eprintln!("canale dello schermo chiuso con la macchina accesa: mi ricollego");
                        g.collega().await;
                    }
                });
            });
        }
        let schermi = c.schermi().await;
        *self.collegamento.borrow_mut() = Some(c.clone());
        match schermi.first() {
            Some(n) => {
                if let Err(e) = self.schermo.collega(c, *n).await {
                    self.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile mostrare lo schermo della macchina.")));
                }
            }
            None => eprintln!("nessuno schermo grafico"),
        }
        self.costruisci_stato();
    }

    fn finisci(&self) {
        if !self.finita.replace(true) {
            self.scrivi_stato_finale();
            self.finestra.destroy();
            self.app.quit();
        }
    }

    /// Lo stato finale lo scrive il gestore; se è chiuso tocca a noi, o alla
    /// prossima apertura la macchina risulterebbe «Interrotta».
    fn scrivi_stato_finale(&self) {
        let gestore = self.app.dbus_connection().is_some_and(|c| {
            c.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", Some(&(crate::ID_APP,).to_variant()), None, gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE)
                .ok()
                .and_then(|r| r.child_value(0).get::<bool>())
                .unwrap_or(false)
        });
        if gestore {
            return;
        }
        if let Ok(mut vm) = config::carica_vm(&self.percorso) {
            vm.stato = if esecuzione::file_stato(&self.percorso).exists() { StatoVm::Salvata } else { StatoVm::Spenta };
            if let Err(e) = config::salva_vm(&vm, &self.percorso) {
                eprintln!("{e}");
            }
        }
    }

    fn messaggio(&self, tipo: gtk::MessageType, testo: &str) {
        let d = gtk::MessageDialog::new(Some(&self.finestra), gtk::DialogFlags::MODAL, tipo, gtk::ButtonsType::Ok, testo);
        d.connect_response(|d, _| d.close());
        d.present();
    }

    fn aggiorna_titolo(&self) {
        let stato = if self.in_pausa.get() { tr("In pausa") } else { tr("In esecuzione") };
        self.finestra.set_title(Some(&format!("{} [{stato}] - Bisarca VM", self.vm.borrow().nome)));
        if let Some(a) = self.azione("pausa") {
            a.set_state(&self.in_pausa.get().to_variant());
        }
        self.schermo.set_opacity(if self.in_pausa.get() { 0.6 } else { 1.0 });
    }

    // ------------------------------------------------------------ azioni

    fn azione(&self, nome: &str) -> Option<gio::SimpleAction> {
        self.finestra.lookup_action(nome).and_then(|a| a.downcast().ok())
    }

    fn azioni(self: &Rc<Self>) {
        let semplice = |nome: &str, attiva: bool, f: Box<dyn Fn(&Rc<Finestra>)>| {
            let a = gio::SimpleAction::new(nome, None);
            a.set_enabled(attiva);
            let g = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(g) = g.upgrade() {
                    f(&g);
                }
            });
            self.finestra.add_action(&a);
        };
        semplice("chiudi", true, Box::new(|g| g.chiedi_chiusura()));
        // arrivano con i punti 13, 15, 3 e 17 dell'elenco
        for nome in ["impostazioni", "istantanea", "gestore-file", "log", "trasparente"] {
            semplice(nome, false, Box::new(|_| ()));
        }
        semplice("sessione", true, Box::new(|g| g.informazioni()));
        semplice("reset", true, Box::new(|g| {
            g.conferma("Vuoi davvero reimpostare la macchina virtuale?\n\nLe applicazioni aperte e i dati non salvati della macchina andranno persi.", "Reset", "system_reset")
        }));
        semplice("spegni", true, Box::new(|g| g.comando("system_powerdown")));
        semplice("adatta", true, Box::new(|g| g.adatta_finestra()));
        semplice("cattura", true, Box::new(|g| g.cattura()));
        semplice("canc", true, Box::new(|g| g.schermo.combinazione(&[29, 56, 111])));
        semplice("backspace", true, Box::new(|g| g.schermo.combinazione(&[29, 56, 14])));
        semplice("stamp", true, Box::new(|g| g.schermo.combinazione(&[99])));
        semplice("alt-stamp", true, Box::new(|g| g.schermo.combinazione(&[56, 99])));
        semplice("preferenze", true, Box::new(|g| preferenze::apri(&g.app, Some(g.finestra.upcast_ref()), None, Rc::new(|| ()))));

        let spunta = |nome: &str, valore: bool, f: Box<dyn Fn(&Rc<Finestra>, bool)>| {
            let a = gio::SimpleAction::new_stateful(nome, None, &valore.to_variant());
            let g = Rc::downgrade(self);
            a.connect_activate(move |a, _| {
                let v = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
                if let Some(g) = g.upgrade() {
                    a.set_state(&v.to_variant());
                    f(&g, v);
                }
            });
            self.finestra.add_action(&a);
        };
        spunta("pausa", false, Box::new(|g, v| g.comando(if v { "stop" } else { "cont" })));
        spunta("schermo-intero", false, Box::new(|g, v| if v { g.finestra.fullscreen() } else { g.finestra.unfullscreen() }));
        spunta("scala", false, Box::new(|g, v| g.imposta_scala(v)));
        spunta("adegua", true, Box::new(|g, v| g.adegua.set(v)));
        let (m, s) = (self.vm.borrow().interfaccia.barra_menu, self.vm.borrow().interfaccia.barra_stato);
        spunta("mostra-menu", m, Box::new(|g, v| {
            g.menu.set_visible(v);
            g.vm.borrow_mut().interfaccia.barra_menu = v;
            g.salva_interfaccia();
        }));
        spunta("mostra-stato", s, Box::new(|g, v| {
            g.stato.set_visible(v);
            g.vm.borrow_mut().interfaccia.barra_stato = v;
            g.salva_interfaccia();
        }));

        let ottico = gio::SimpleAction::new("ottico", Some(glib::VariantTy::new("(ss)").unwrap()));
        let g = Rc::downgrade(self);
        ottico.connect_activate(move |_, p| {
            if let (Some(g), Some((unita, file))) = (g.upgrade(), p.and_then(|v| v.get::<(String, String)>())) {
                g.cambia_ottico(unita, file);
            }
        });
        self.finestra.add_action(&ottico);

        let cavo = gio::SimpleAction::new("cavo", Some(glib::VariantTy::INT32));
        let g = Rc::downgrade(self);
        cavo.connect_activate(move |_, p| {
            if let (Some(g), Some(i)) = (g.upgrade(), p.and_then(|v| v.get::<i32>())) {
                g.cambia_cavo(i as usize);
            }
        });
        self.finestra.add_action(&cavo);
    }

    fn comando(self: &Rc<Self>, c: &'static str) {
        let g = self.clone();
        glib::spawn_future_local(async move {
            if let Err(e) = qmp(&g.qmp, c, json!({})).await {
                if !g.finita.get() && c != "quit" {
                    g.messaggio(gtk::MessageType::Error, &e);
                }
            }
        });
    }

    fn conferma(self: &Rc<Self>, domanda: &str, pulsante: &str, comando: &'static str) {
        let d = gtk::MessageDialog::new(Some(&self.finestra), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, &tr(domanda));
        d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
        d.add_button(&tr(pulsante), gtk::ResponseType::Accept);
        let g = self.clone();
        d.connect_response(move |d, r| {
            d.close();
            if r == gtk::ResponseType::Accept {
                g.comando(comando);
            }
        });
        d.present();
    }

    /// Menu e barra di stato visibili si ricordano nella macchina.
    fn salva_interfaccia(&self) {
        if let Ok(mut vm) = config::carica_vm(&self.percorso) {
            vm.interfaccia = self.vm.borrow().interfaccia.clone();
            if let Err(e) = config::salva_vm(&vm, &self.percorso) {
                eprintln!("{e}");
            }
        }
    }

    // ------------------------------------------------------------ menu

    fn tasto_di(&self, azione: &str) -> Option<&str> {
        self.scorciatoie.iter().find(|(a, _)| a == azione).map(|(_, t)| t.as_str())
    }

    fn costruisci_menu(self: &Rc<Self>) {
        let vm = self.vm.borrow();
        let sezione = |m: &gio::Menu, voci: &[(&str, &str)]| {
            let s = gio::Menu::new();
            for (t, a) in voci {
                let azione = if a.starts_with("app.") { a.to_string() } else { format!("win.{a}") };
                voce(&s, t, &azione, self.tasto_di(a));
            }
            m.append_section(None, &s);
        };
        let barra = gio::Menu::new();
        let visibile = |nome: &str| vm.interfaccia.menu.iter().find(|(n, _)| n == nome).is_none_or(|(_, v)| *v);
        let aggiungi = |nome: &str, m: &gio::Menu| {
            if visibile(nome) {
                barra.append_submenu(Some(&tr(nome)), m);
            }
        };

        let m = gio::Menu::new();
        sezione(&m, &[("Preferenze...", "preferenze")]);
        sezione(&m, &[("Ripristina tutti gli avvisi", "app.ripristina-avvisi")]);
        sezione(&m, &[("Chiudi...", "chiudi")]);
        aggiungi("File", &m);

        let m = gio::Menu::new();
        sezione(&m, &[("Impostazioni...", "impostazioni")]);
        sezione(&m, &[("Crea istantanea...", "istantanea"), ("Informazioni di sessione...", "sessione"), ("Gestore file...", "gestore-file"), ("Mostra log...", "log")]);
        sezione(&m, &[("Pausa", "pausa"), ("Reset", "reset"), ("Spegni", "spegni")]);
        aggiungi("Macchina", &m);

        let m = gio::Menu::new();
        sezione(&m, &[("Modalità schermo intero", "schermo-intero"), ("Modalità trasparente", "trasparente"), ("Modalità scalata", "scala")]);
        sezione(&m, &[("Adatta la dimensione della finestra", "adatta"), ("Ridimensiona automaticamente lo schermo del Guest", "adegua")]);
        sezione(&m, &[("Cattura schermata...", "cattura")]);
        let s = gio::Menu::new();
        for (nome, testo, azione) in [("Barra dei menu", "Mostra barra dei menu", "mostra-menu"), ("Barra di stato", "Mostra barra di stato", "mostra-stato")] {
            let b = gio::Menu::new();
            sezione(&b, &[(testo, azione)]);
            s.append_submenu(Some(&tr(nome)), &b);
        }
        m.append_section(None, &s);
        aggiungi("Visualizza", &m);

        let m = gio::Menu::new();
        let t = gio::Menu::new();
        sezione(&t, &[("Inserisci Ctrl-Alt-Canc", "canc"), ("Inserisci Ctrl-Alt-Backspace", "backspace"), ("Inserisci Stamp", "stamp"), ("Inserisci Alt-Stamp", "alt-stamp")]);
        let s = gio::Menu::new();
        s.append_submenu(Some(&tr("Tastiera")), &t);
        m.append_section(None, &s);
        aggiungi("Inserimento", &m);

        let m = gio::Menu::new();
        let s = gio::Menu::new();
        let mut ottici = Vec::new();
        for (ci, c) in vm.archiviazione.iter().enumerate() {
            for (di, d) in c.dispositivi.iter().enumerate().filter(|(_, d)| d.tipo == TipoDispositivo::LettoreOttico) {
                ottici.push((format!("d{ci}_{di}"), format!("{} {}", c.nome, c.nome_posizione(d.porta, d.dispositivo)), d.supporto.clone().unwrap_or_default()));
            }
        }
        if !ottici.is_empty() {
            let o = gio::Menu::new();
            for (id, nome, attuale) in &ottici {
                let u = gio::Menu::new();
                self.voci_ottico(&u, id, attuale);
                if ottici.len() == 1 {
                    o.append_section(None, &u);
                } else {
                    o.append_submenu(Some(&nome.replace('_', "__")), &u);
                }
            }
            s.append_submenu(Some(&tr("Lettori ottici")), &o);
        }
        let r = gio::Menu::new();
        for (i, n) in vm.rete.iter().enumerate().filter(|(_, n)| n.abilitata) {
            let testo = format!("{} {}", tr(if n.cavo_collegato { "Scollega scheda di rete" } else { "Collega scheda di rete" }), i + 1);
            let v = gio::MenuItem::new(Some(&testo), None);
            v.set_action_and_target_value(Some("win.cavo"), Some(&(i as i32).to_variant()));
            r.append_item(&v);
        }
        if r.n_items() > 0 {
            s.append_submenu(Some(&tr("Rete")), &r);
        }
        m.append_section(None, &s);
        if s.n_items() > 0 {
            aggiungi("Dispositivi", &m);
        }

        let m = gio::Menu::new();
        sezione(&m, &[
            ("Contenuto...", "app.guida"),
            ("Documentazione in linea...", "app.documentazione"),
            ("Sito web di Bisarca VM...", "app.sito"),
            ("Tracciamento bug di Bisarca VM...", "app.segnalazioni"),
            ("Discussioni su Bisarca VM...", "app.discussioni"),
        ]);
        sezione(&m, &[("Informazioni su Bisarca VM...", "app.informazioni")]);
        aggiungi("Aiuto", &m);

        self.menu.set_menu_model(Some(&barra));
        // GTK scrive solo il tasto: VirtualBox mostra «Host+F»
        let g = self.clone();
        glib::idle_add_local_once(move || {
            scrivi_host(g.menu.upcast_ref());
            // chiuso un menu la tastiera torna alla macchina
            for p in tendine(&g.menu) {
                let g = Rc::downgrade(&g);
                p.connect_closed(move |_| {
                    let g = g.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(g) = g.upgrade().filter(|g| !g.menu_aperto()) {
                            g.schermo.grab_focus();
                        }
                    });
                });
            }
        });
    }

    fn menu_aperto(&self) -> bool {
        tendine(&self.menu).iter().any(|p| p.is_visible())
    }

    fn voci_ottico(&self, m: &gio::Menu, id: &str, attuale: &str) {
        let metti = |m: &gio::Menu, testo: &str, file: &str| {
            let v = gio::MenuItem::new(Some(testo), None);
            v.set_action_and_target_value(Some("win.ottico"), Some(&(id, file).to_variant()));
            m.append_item(&v);
        };
        let s = gio::Menu::new();
        metti(&s, &tr("Scegli un file di disco..."), "?");
        m.append_section(None, &s);
        let s = gio::Menu::new();
        for x in Globale::carica().supporti.iter().filter(|x| x.formato == "ISO" && x.percorso.exists()).take(12) {
            let p = x.percorso.to_string_lossy();
            let nome = x.percorso.file_name().unwrap_or_default().to_string_lossy().replace('_', "__");
            metti(&s, &if *p == *attuale { format!("✓ {nome}") } else { nome }, &p);
        }
        if s.n_items() > 0 {
            m.append_section(None, &s);
        }
        if !attuale.is_empty() {
            let s = gio::Menu::new();
            metti(&s, &tr("Rimuovi disco dall'unità virtuale"), "");
            m.append_section(None, &s);
        }
    }

    /// Cambia o toglie (file vuoto) il disco di un lettore, a macchina accesa.
    fn cambia_ottico(self: &Rc<Self>, unita: String, file: String) {
        if file == "?" {
            let g = self.clone();
            super::impostazioni::archiviazione::scegli_file(Some(self.finestra.upcast_ref()), "Scegli un file di disco ottico virtuale", TipoDispositivo::LettoreOttico, move |p| {
                g.cambia_ottico(unita.clone(), p.to_string_lossy().into_owned());
            });
            return;
        }
        let g = self.clone();
        glib::spawn_future_local(async move {
            let r = if file.is_empty() {
                qmp(&g.qmp, "eject", json!({ "device": unita, "force": true })).await
            } else {
                qmp(&g.qmp, "blockdev-change-medium", json!({ "device": unita, "filename": file, "format": "raw", "force": true })).await
            };
            if let Err(e) = r {
                return g.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile cambiare il disco del lettore.")));
            }
            let nuovo = (!file.is_empty()).then_some(file);
            g.modifica(|vm| {
                if let Some((c, d)) = unita[1..].split_once('_').and_then(|(c, d)| Some((c.parse::<usize>().ok()?, d.parse::<usize>().ok()?))) {
                    if let Some(x) = vm.archiviazione.get_mut(c).and_then(|c| c.dispositivi.get_mut(d)) {
                        x.supporto = nuovo.clone();
                    }
                }
            });
        });
    }

    fn cambia_cavo(self: &Rc<Self>, i: usize) {
        self.modifica(|vm| {
            if let Some(n) = vm.rete.get_mut(i) {
                n.cavo_collegato = !n.cavo_collegato;
            }
        });
        let su = self.vm.borrow().rete.get(i).is_some_and(|n| n.cavo_collegato);
        let g = self.clone();
        glib::spawn_future_local(async move {
            if let Err(e) = qmp(&g.qmp, "set_link", json!({ "name": format!("nic{i}"), "up": su })).await {
                g.messaggio(gtk::MessageType::Error, &e);
            }
        });
    }

    /// Cambia la macchina qui e nel file, poi rifà menu e indicatori.
    fn modifica(self: &Rc<Self>, f: impl Fn(&mut Vm)) {
        f(&mut self.vm.borrow_mut());
        match config::carica_vm(&self.percorso) {
            Ok(mut vm) => {
                f(&mut vm);
                if let Err(e) = config::salva_vm(&vm, &self.percorso) {
                    self.messaggio(gtk::MessageType::Error, &e.to_string());
                }
            }
            Err(e) => self.messaggio(gtk::MessageType::Error, &e.to_string()),
        }
        self.costruisci_menu();
        self.costruisci_stato();
    }

    // ------------------------------------------------------------ barra di stato

    fn costruisci_stato(self: &Rc<Self>) {
        super::util::svuota(&self.stato);
        let vuoto = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        vuoto.set_hexpand(true);
        self.stato.append(&vuoto);
        let vm = self.vm.borrow();
        let supporti = |t: TipoDispositivo| -> Option<Vec<String>> {
            let v: Vec<String> = vm
                .archiviazione
                .iter()
                .flat_map(|c| c.dispositivi.iter().filter(|d| d.tipo == t).map(move |d| (c, d)))
                .map(|(c, d)| {
                    let file = d.supporto.as_deref().map(|s| Path::new(s).file_name().unwrap_or_default().to_string_lossy().into_owned()).unwrap_or_else(|| tr("Vuoto"));
                    format!("{}: {file}", c.nome_posizione(d.porta, d.dispositivo))
                })
                .collect();
            (!v.is_empty()).then_some(v)
        };
        let reti: Vec<String> = vm
            .rete
            .iter()
            .enumerate()
            .filter(|(_, n)| n.abilitata)
            .map(|(i, n)| format!("{} {}: {}, {}", tr("Scheda"), i + 1, tr(n.connessione.etichetta()), tr(if n.cavo_collegato { "cavo connesso" } else { "cavo scollegato" })))
            .collect();
        let cartelle: Vec<String> = vm.cartelle_condivise.iter().map(|c| format!("{}: {}", c.nome, c.percorso)).collect();
        let (l, a) = self.schermo.dimensione_macchina();
        let acceso = |si: bool| tr(if si { "attivo" } else { "disattivato" });
        // (indicatore, icona, acceso, descrizione); None = non si mostra
        let voci: Vec<(&str, &str, bool, Option<String>)> = vec![
            ("Dischi fissi", "disco", true, supporti(TipoDispositivo::DiscoFisso).map(|v| v.join("\n"))),
            ("Dischi ottici", "cd", vm.archiviazione.iter().flat_map(|c| &c.dispositivi).any(|d| d.tipo == TipoDispositivo::LettoreOttico && d.supporto.is_some()), supporti(TipoDispositivo::LettoreOttico).map(|v| v.join("\n"))),
            ("Dischi floppy", "floppy", vm.archiviazione.iter().flat_map(|c| &c.dispositivi).any(|d| d.tipo == TipoDispositivo::LettoreFloppy && d.supporto.is_some()), supporti(TipoDispositivo::LettoreFloppy).map(|v| v.join("\n"))),
            ("Audio", "sez-audio", vm.audio.abilitato, Some(format!("Audio: {}", acceso(vm.audio.abilitato)))),
            ("Rete", "sez-rete", !reti.is_empty(), Some(if reti.is_empty() { format!("{}: {}", tr("Rete"), acceso(false)) } else { reti.join("\n") })),
            ("USB", "sez-usb", vm.usb.abilitato, vm.usb.abilitato.then(|| "USB".to_string())),
            ("Cartelle condivise", "sez-cartelle", !cartelle.is_empty(), Some(if cartelle.is_empty() { tr("Nessuna cartella condivisa") } else { cartelle.join("\n") })),
            ("Schermo", "sez-schermo", true, Some(format!("{}: {l}x{a}\n{}: {}", tr("Risoluzione"), tr("Scheda grafica"), vm.schermo.scheda.etichetta()))),
            ("Registrazione", "stato-registrazione", vm.schermo.registrazione, Some(format!("{}: {}", tr("Registrazione"), acceso(vm.schermo.registrazione)))),
            ("Funzionalità", "sez-sistema", true, Some(format!("{}: {}\n{}: {} MB", tr("Processori"), vm.sistema.cpu, tr("Memoria di base"), vm.sistema.memoria_mb))),
            ("Mouse", "stato-mouse", self.schermo.mouse_assoluto(), Some(tr(if self.schermo.mouse_assoluto() { "Integrazione mouse attiva" } else { "Mouse relativo: premi il tasto Host per liberarlo" }))),
        ];
        let mostrato = |n: &str| vm.interfaccia.indicatori.iter().find(|(k, _)| k == n).is_none_or(|(_, v)| *v);
        for (nome, icona, on, testo) in voci {
            let Some(testo) = testo.filter(|_| mostrato(nome)) else { continue };
            let i = icone::immagine(icona, 16);
            i.set_opacity(if on { 1.0 } else { 0.35 });
            i.set_tooltip_text(Some(&testo));
            self.stato.append(&i);
        }
        if mostrato("Tastiera") {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 3);
            if let Some(p) = self.freccia.parent().and_downcast::<gtk::Box>() {
                p.remove(&self.freccia);
            }
            b.append(&self.freccia);
            b.append(&gtk::Label::new(Some(&preferenze::nome_tasto_host(&self.tasto_host))));
            b.set_tooltip_text(Some(&tr("Tasto Host: premilo da solo per dare o togliere la tastiera alla macchina, oppure insieme a un altro tasto per i comandi dei menu.")));
            self.stato.append(&b);
        }
        self.freccia.set_opacity(if self.presa.get() { 1.0 } else { 0.35 });
    }

    // ------------------------------------------------------------ tastiera

    fn prendi_tastiera(&self, si: bool) {
        if self.presa.replace(si) != si {
            if let Some(t) = self.finestra.surface().and_downcast::<gdk::Toplevel>() {
                if si {
                    t.inhibit_system_shortcuts(None::<&gdk::Event>);
                } else {
                    t.restore_system_shortcuts();
                }
            }
            if !si {
                self.schermo.cattura_mouse(false);
                self.schermo.lascia_tutto();
            }
            self.freccia.set_opacity(if si { 1.0 } else { 0.35 });
        }
    }

    fn tastiera(self: &Rc<Self>, automatica: bool) {
        let t = gtk::EventControllerKey::new();
        t.set_propagation_phase(gtk::PropagationPhase::Capture);
        let g = Rc::downgrade(self);
        t.connect_key_pressed(move |_, val, codice, _| {
            let Some(g) = g.upgrade() else { return glib::Propagation::Proceed };
            if g.menu_aperto() {
                return glib::Propagation::Proceed;
            }
            if val.name().as_deref() == Some(g.tasto_host.as_str()) {
                if g.host.get().is_none() {
                    g.host.set(Some(false));
                }
                return glib::Propagation::Stop;
            }
            if g.host.get().is_some() {
                g.host.set(Some(true));
                g.scorciatoia(val);
                return glib::Propagation::Stop;
            }
            g.schermo.premi(codice);
            glib::Propagation::Stop
        });
        let g = Rc::downgrade(self);
        t.connect_key_released(move |_, val, codice, _| {
            let Some(g) = g.upgrade() else { return };
            if val.name().as_deref() == Some(g.tasto_host.as_str()) {
                // da solo: dà o toglie la tastiera alla macchina
                if g.host.take() == Some(false) {
                    // col mouse libero ma la tastiera già data, prende anche il mouse
                    let si = !g.presa.get();
                    g.prendi_tastiera(si);
                    g.schermo.cattura_mouse(si);
                }
                return;
            }
            g.schermo.rilascia(codice);
        });
        self.finestra.add_controller(t);

        let fuoco = gtk::EventControllerFocus::new();
        let g = Rc::downgrade(self);
        fuoco.connect_enter(move |_| {
            if let Some(g) = g.upgrade().filter(|_| automatica) {
                g.prendi_tastiera(true);
            }
        });
        let g = Rc::downgrade(self);
        fuoco.connect_leave(move |_| {
            if let Some(g) = g.upgrade() {
                g.host.set(None);
                g.prendi_tastiera(false);
                g.schermo.lascia_tutto();
            }
        });
        self.schermo.add_controller(fuoco);
    }

    fn scorciatoia(self: &Rc<Self>, val: gdk::Key) {
        let nome = val.to_upper().name().map(|n| n.to_string()).unwrap_or_default();
        // Host+Canc e Host+Backspace come VirtualBox; Host+Home apre il menu
        if let Some((a, _)) = self.scorciatoie.iter().find(|(_, t)| !t.is_empty() && t.eq_ignore_ascii_case(&nome)) {
            let _ = WidgetExt::activate_action(&self.finestra, &format!("win.{a}"), None);
        }
    }

    // ------------------------------------------------------------ dimensioni

    fn dimensioni(self: &Rc<Self>) {
        let g = Rc::downgrade(self);
        self.schermo.al_cambio(move |l, a| {
            if let Some(g) = g.upgrade() {
                // la macchina ha cambiato risoluzione da sola: la finestra la segue
                if g.chiesta.get() != (l, a) {
                    glib::idle_add_local_once(move || g.adatta_finestra());
                }
                let _ = (l, a);
            }
        });
        // finestra ridimensionata a mano: si chiede alla macchina di adeguarsi
        for p in ["default-width", "default-height", "maximized", "fullscreened"] {
            let g = Rc::downgrade(self);
            self.finestra.connect_notify_local(Some(p), move |_, _| {
                if let Some(g) = g.upgrade() {
                    g.chiedi_dimensione();
                }
            });
        }
        let g = Rc::downgrade(self);
        self.finestra.connect_fullscreened_notify(move |w| {
            if let Some(g) = g.upgrade() {
                let pieno = w.is_fullscreen();
                let i = g.vm.borrow().interfaccia.clone();
                g.menu.set_visible(!pieno && i.barra_menu);
                g.stato.set_visible(!pieno && i.barra_stato);
                g.schermo.imposta_sfondo_nero(pieno);
                if let Some(a) = g.azione("schermo-intero") {
                    a.set_state(&pieno.to_variant());
                }
            }
        });
    }

    /// Dopo mezzo secondo di quiete dice alla macchina la dimensione del riquadro.
    fn chiedi_dimensione(self: &Rc<Self>) {
        let t = self.turno.get().wrapping_add(1);
        self.turno.set(t);
        let g = self.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
            if g.turno.get() != t || !g.adegua.get() || g.scala_attiva() || g.finita.get() {
                return;
            }
            let d = (g.scorri.width(), g.scorri.height());
            if d.0 < 64 || d.1 < 64 || d == g.schermo.dimensione_macchina() || d == g.chiesta.get() {
                return;
            }
            g.chiesta.set(d);
            g.schermo.chiedi(d.0 as u32, d.1 as u32);
        });
    }

    fn scala_attiva(&self) -> bool {
        self.azione("scala").and_then(|a| a.state()).and_then(|s| s.get()).unwrap_or(false)
    }

    fn imposta_scala(&self, si: bool) {
        self.schermo.imposta_scala(si);
        if let Some(a) = self.azione("scala") {
            a.set_state(&si.to_variant());
        }
    }

    /// Finestra grande quanto lo schermo della macchina, nei limiti del monitor.
    fn adatta_finestra(&self) {
        let (l, a) = self.schermo.dimensione_macchina();
        if l == 0 || self.finestra.is_maximized() || self.finestra.is_fullscreen() || self.scala_attiva() {
            return;
        }
        let fuori_a = if self.scorri.height() > 0 { self.finestra.height() - self.scorri.height() } else { 60 };
        let fuori_l = if self.scorri.width() > 0 { self.finestra.width() - self.scorri.width() } else { 0 };
        let massimo = self
            .finestra
            .surface()
            .and_then(|s| s.display().monitor_at_surface(&s))
            .map(|m| m.geometry())
            .map(|g| (g.width(), g.height() - 80))
            .unwrap_or((i32::MAX, i32::MAX));
        self.finestra.set_default_size((l + fuori_l).min(massimo.0), (a + fuori_a).min(massimo.1));
    }

    // ------------------------------------------------------------ finestre di dialogo

    /// «Chiudi macchina virtuale»: le tre scelte di VirtualBox.
    fn chiedi_chiusura(self: &Rc<Self>) {
        let d = gtk::Window::builder().title(tr("Chiudi macchina virtuale")).transient_for(&self.finestra).modal(true).resizable(false).build();
        d.add_css_class("bisarca");
        let v = gtk::Box::new(gtk::Orientation::Vertical, 8);
        for m in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
            m(v.upcast_ref(), 14);
        }
        let testa = gtk::Label::new(Some(&tr("Vuoi:")));
        testa.set_xalign(0.0);
        v.append(&testa);
        let scelta = |icona: &str, testo: &str, gruppo: Option<&gtk::CheckButton>| {
            // CheckButton con un contenuto proprio c'è solo da GTK 4.8
            let c = gtk::CheckButton::new();
            c.set_group(gruppo);
            let l = gtk::Label::with_mnemonic(&tr(testo));
            l.set_mnemonic_widget(Some(&c));
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            b.append(&c);
            b.append(&icone::immagine(icona, 24));
            b.append(&l);
            let clic = gtk::GestureClick::new();
            let c2 = c.clone();
            clic.connect_released(move |_, _, _, _| c2.set_active(true));
            b.add_controller(clic);
            v.append(&b);
            c
        };
        let salva = scelta("stato-salvata", "_Salvare lo stato della macchina", None);
        let arresta = scelta("scarta", "_Inviare il segnale di arresto", Some(&salva));
        let spegni = scelta("stato-spenta", "S_pegnere la macchina", Some(&salva));
        // VirtualBox ricorda l'ultima scelta: qui si parte dalla più prudente
        salva.set_active(true);
        let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        fondo.set_halign(gtk::Align::End);
        let annulla = gtk::Button::with_mnemonic(&tr("A_nnulla"));
        let ok = gtk::Button::with_mnemonic(&tr("_OK"));
        ok.add_css_class("predefinito");
        fondo.append(&annulla);
        fondo.append(&ok);
        v.append(&fondo);
        d.set_child(Some(&v));
        d.set_default_widget(Some(&ok));
        {
            let d = d.clone();
            annulla.connect_clicked(move |_| d.close());
        }
        {
            let esc = gtk::EventControllerKey::new();
            let d2 = d.clone();
            esc.connect_key_pressed(move |_, k, _, _| {
                if k == gdk::Key::Escape {
                    d2.close();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            d.add_controller(esc);
        }
        {
            let (d, g) = (d.clone(), self.clone());
            ok.connect_clicked(move |_| {
                d.close();
                if salva.is_active() {
                    g.salva_stato();
                } else if arresta.is_active() {
                    g.comando("system_powerdown");
                } else if spegni.is_active() {
                    g.spegni();
                }
            });
        }
        d.present();
        ok.grab_focus();
    }

    /// Stacca la spina; se dopo 10 secondi QEMU è ancora vivo lo termina.
    fn spegni(self: &Rc<Self>) {
        self.comando("quit");
        let pid = std::fs::read_to_string(self.qmp.with_file_name("pid")).unwrap_or_default();
        let g = self.clone();
        glib::timeout_add_local_once(std::time::Duration::from_secs(10), move || {
            if let (false, Ok(p)) = (g.finita.get(), pid.trim().parse::<i32>()) {
                unsafe { libc::kill(p, libc::SIGKILL) };
            }
        });
    }

    fn salva_stato(self: &Rc<Self>) {
        let attesa = gtk::Window::builder().title(tr("Salvataggio dello stato")).transient_for(&self.finestra).modal(true).resizable(false).deletable(false).build();
        attesa.add_css_class("bisarca");
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        b.set_margin_top(16);
        b.set_margin_bottom(16);
        b.set_margin_start(16);
        b.set_margin_end(16);
        let giro = gtk::Spinner::new();
        giro.start();
        b.append(&giro);
        b.append(&gtk::Label::new(Some(&tr("Salvataggio dello stato della macchina in corso..."))));
        attesa.set_child(Some(&b));
        attesa.present();
        // il gestore lo legge quando la macchina finisce: è salvata, non spenta
        let segno = self.qmp.with_file_name("salvataggio");
        let _ = std::fs::write(&segno, "");
        let (sock, file, g) = (self.qmp.clone(), esecuzione::file_stato(&self.percorso), self.clone());
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || esecuzione::salva_stato(&sock, &file)).await.unwrap_or_else(|_| Err("errore interno".into()));
            attesa.destroy();
            if let Err(e) = r {
                let _ = std::fs::remove_file(segno);
                g.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile salvare lo stato della macchina.")));
            }
        });
    }

    fn cattura(self: &Rc<Self>) {
        let Some(t) = self.schermo.texture() else { return };
        let adesso = glib::DateTime::now_local().and_then(|d| d.format("%Y-%m-%d_%H-%M-%S")).map(|s| s.to_string()).unwrap_or_default();
        let fc = gtk::FileChooserNative::new(Some(&tr("Cattura schermata")), Some(&self.finestra), gtk::FileChooserAction::Save, Some(&tr("_Salva")), Some(&tr("_Annulla")));
        fc.set_current_name(&format!("{}_{adesso}.png", self.vm.borrow().nome.replace('/', "_")));
        let g = self.clone();
        let tieni = RefCell::new(Some(fc.clone()));
        fc.connect_response(move |fc, r| {
            if let (gtk::ResponseType::Accept, Some(p)) = (r, fc.file().and_then(|f| f.path())) {
                if t.save_to_png(&p).is_err() {
                    g.messaggio(gtk::MessageType::Error, &format!("{} {}", tr("Impossibile salvare"), p.display()));
                }
            }
            tieni.take();
        });
        fc.show();
    }

    fn informazioni(self: &Rc<Self>) {
        let (l, a) = self.schermo.dimensione_macchina();
        let g = self.clone();
        glib::spawn_future_local(async move {
            let cpu = qmp(&g.qmp, "query-cpus-fast", json!({})).await.ok().and_then(|v| v.as_array().map(|a| a.len())).unwrap_or(0);
            let ver = qmp(&g.qmp, "query-version", json!({})).await.ok().and_then(|v| Some(format!("{}.{}.{}", v["qemu"]["major"], v["qemu"]["minor"], v["qemu"]["micro"]))).unwrap_or_default();
            let vm = g.vm.borrow().clone();
            let testo = format!(
                "{}: {}\n{}: {l}x{a}\n{}: {cpu}\n{}: {} MB\n{}: {}\n{}: QEMU {ver}",
                tr("Nome"), vm.nome, tr("Risoluzione"), tr("Processori"), tr("Memoria di base"), vm.sistema.memoria_mb, tr("Scheda grafica"), vm.schermo.scheda.etichetta(), tr("Motore")
            );
            g.messaggio(gtk::MessageType::Info, &testo);
        });
    }
}

/// Le tendine della barra dei menu, una per voce.
fn tendine(barra: &gtk::PopoverMenuBar) -> Vec<gtk::Popover> {
    let mut v = Vec::new();
    let mut voce = barra.first_child();
    while let Some(w) = voce {
        let mut f = w.first_child();
        while let Some(c) = f {
            f = c.next_sibling();
            v.extend(c.downcast::<gtk::Popover>().ok());
        }
        voce = w.next_sibling();
    }
    v
}

/// «F» → «Host+F» nelle etichette dei tasti dei menu.
fn scrivi_host(w: &gtk::Widget) {
    let mut f = w.first_child();
    while let Some(c) = f {
        if c.css_name() == "accelerator" {
            if let Some(l) = c.downcast_ref::<gtk::Label>().filter(|l| !l.text().starts_with("Host+")) {
                l.set_text(&format!("Host+{}", l.text()));
            }
        }
        scrivi_host(&c);
        f = c.next_sibling();
    }
}
