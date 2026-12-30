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
use super::{icone, icone_menu, preferenze, scorciatoie};
use crate::config::{self, Globale};
use crate::esecuzione;
use crate::schermo_dbus::Collegamento;
use crate::trascina;
use super::appunti::Appunti;
use super::avvisi;
use crate::avvisi::nascosto;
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
    ("canc", "Inserisci Ctrl-Alt-Del#1"),
    ("backspace", "Inserisci Ctrl-Alt-Backspace#1"),
];

struct Finestra {
    app: gtk::Application,
    finestra: gtk::ApplicationWindow,
    percorso: PathBuf,
    vm: RefCell<Vm>,
    qmp: PathBuf,
    schermo: Schermo,
    /// Una per schermo della macchina; la prima è nella finestra principale.
    viste: RefCell<Vec<Rc<Vista>>>,
    minibarra: gtk::Revealer,
    /// Promemoria nell'angolo in alto a destra.
    promemoria: gtk::Box,
    /// Integrazione del mouse già annunciata.
    integrazione: Cell<Option<bool>>,
    gestore_file: RefCell<Option<(gtk::Window, Rc<super::gestore_file::GestoreFile>)>>,
    registri: RefCell<glib::WeakRef<gtk::Window>>,
    sessione: RefCell<glib::WeakRef<gtk::Window>>,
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
    adegua: Cell<bool>,
    /// Dimensione massima dello schermo ospite (Preferenze → Schermo).
    massimo: Option<(u32, u32)>,
    acquisizione: bool,
    finita: Cell<bool>,
    /// Ultima modifica vista del file della macchina.
    file_visto: Cell<Option<std::time::SystemTime>>,
    /// … e di quello che QEMU ha adesso (cartelle di passaggio).
    accesa_vista: Cell<Option<std::time::SystemTime>>,
    /// Istantanea a cui tornare appena la macchina è spenta, con le password.
    da_ripristinare: RefCell<Option<(String, crate::cifratura::Chiavi)>>,
}

/// Uno schermo della macchina e la finestra che lo mostra.
struct Vista {
    finestra: gtk::Window,
    schermo: Schermo,
    scorri: gtk::ScrolledWindow,
    /// Numero dello schermo di QEMU.
    console: Cell<u32>,
    /// Dimensione chiesta per ultima alla macchina.
    chiesta: Cell<(i32, i32)>,
    /// Cambi di dimensione in attesa: conta solo l'ultimo.
    turno: Cell<u32>,
}

impl Vista {
    fn nuova(finestra: &gtk::Window, schermo: &Schermo) -> Rc<Vista> {
        let scorri = gtk::ScrolledWindow::builder().hexpand(true).vexpand(true).overlay_scrolling(false).build();
        // senza questo la vista salta ogni volta che lo schermo riprende la tastiera
        let area = gtk::Viewport::builder().scroll_to_focus(false).child(schermo).build();
        scorri.set_child(Some(&area));
        Rc::new(Vista { finestra: finestra.clone(), schermo: schermo.clone(), scorri, console: Cell::new(0), chiesta: Cell::new((0, 0)), turno: Cell::new(0) })
    }
}

/// Risoluzioni proposte in Visualizza → Schermo virtuale, come VirtualBox.
const RISOLUZIONI: [(i32, i32); 11] =
    [(640, 480), (800, 600), (1024, 768), (1152, 864), (1280, 720), (1280, 800), (1366, 768), (1440, 900), (1600, 900), (1680, 1050), (1920, 1080)];

const DIREZIONI: [&str; 4] = ["Disabilitato", "Da host a guest", "Da guest a host", "Bidirezionale"];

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
    crate::identita();
    let app = gtk::Application::builder().application_id(id).build();
    // il mouse relativo si trattiene solo con X11 (o XWayland)
    gdk::set_allowed_backends("x11,*");
    super::icona_finestre(&app);
    app.connect_startup(|app| {
        std::thread::spawn(trascina::pulisci);
        super::carica_stile();
        super::finestra::installa_azioni_app(app);
        // qui i tasti sono della macchina: valgono solo quelli dopo Host
        for a in app.list_action_descriptions() {
            app.set_accels_for_action(&a, &[]);
        }
    });
    app.connect_activate(move |app| {
        if let Some(w) = app.windows().first() {
            return crate::puntatore_x11::porta_davanti(w);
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
    let v = icone_menu::voce(&tr(testo), azione);
    if let Some(t) = tasto.filter(|t| !t.is_empty()) {
        // GTK conosce il tasto solo scritto così
        let t = if t.eq_ignore_ascii_case("backspace") { "BackSpace" } else { t };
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
        schermo.imposta_fattore(vm.schermo.fattore_scala);
        let vista = Vista::nuova(finestra.upcast_ref(), &schermo);
        radice.append(&vista.scorri);
        let stato = gtk::Box::new(gtk::Orientation::Horizontal, 3);
        stato.add_css_class("barra-stato-macchina");
        radice.append(&stato);
        let sopra = gtk::Overlay::new();
        sopra.set_child(Some(&radice));
        let minibarra = gtk::Revealer::builder().transition_type(gtk::RevealerTransitionType::SlideUp).halign(gtk::Align::Center).visible(false).build();
        minibarra.set_valign(if vm.interfaccia.mini_barra_in_alto { gtk::Align::Start } else { gtk::Align::End });
        sopra.add_overlay(&minibarra);
        let promemoria = gtk::Box::new(gtk::Orientation::Vertical, 8);
        promemoria.set_halign(gtk::Align::End);
        promemoria.set_valign(gtk::Align::Start);
        promemoria.set_margin_top(36);
        promemoria.set_margin_end(10);
        promemoria.set_visible(false);
        sopra.add_overlay(&promemoria);
        finestra.set_child(Some(&sopra));

        let f = Rc::new(Finestra {
            app: app.clone(),
            finestra,
            qmp: esecuzione::cartella_run(&vm.uuid).join("qmp.sock"),
            percorso,
            schermo,
            viste: RefCell::new(vec![vista.clone()]),
            minibarra,
            promemoria,
            integrazione: Cell::new(None),
            gestore_file: RefCell::new(None),
            registri: Default::default(),
            sessione: Default::default(),
            menu,
            stato,
            freccia: icone::immagine("stato-tastiera", 16),
            collegamento: RefCell::new(None),
            host: Cell::new(None),
            tasto_host: p.tasto_host.clone(),
            scorciatoie,
            presa: Cell::new(false),
            in_pausa: Cell::new(false),
            adegua: Cell::new(true),
            massimo: (p.dimensione_massima == "Consigliata").then_some((p.larghezza_massima, p.altezza_massima)),
            acquisizione: p.acquisizione_tastiera,
            finita: Cell::new(false),
            file_visto: Cell::new(None),
            accesa_vista: Cell::new(None),
            da_ripristinare: RefCell::default(),
            vm: RefCell::new(vm),
        });
        f.azioni();
        f.costruisci_menu();
        f.costruisci_stato();
        f.costruisci_minibarra();
        f.comandi_vista(&vista);
        f.schermo_intero();
        if p.disabilita_salvaschermo {
            app.inhibit(Some(&f.finestra), gtk::ApplicationInhibitFlags::IDLE, Some("Bisarca VM"));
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
        if f.acquisizione {
            avvisi::promemoria(&f.promemoria, "remindAboutAutoCapture", "Acquisizione automatica della tastiera", &format!(
                "{} {}",
                tr("Hai attivato l'<b>acquisizione automatica della tastiera</b>: ogni volta che attivi la finestra della macchina, tutti i tasti (anche quelli di sistema come Alt+Tab) vanno alla macchina e non agli altri programmi."),
                f.come_liberare()
            ));
        }
        if int == "Schermo intero" {
            f.finestra.fullscreen();
        } else if int == "Scalata" {
            f.imposta_scala(true);
        }
        let g = f.clone();
        Appunti::avvia(f.qmp.with_file_name("appunti.sock"), &f.finestra.clipboard(), &f.vm.borrow().appunti_condivisi);
        f.aiutante_windows();
        glib::spawn_future_local(async move { g.collega().await });
        let g = f.clone();
        // per misurare la fluidità
        let (misura, ultimi) = (std::env::var_os("BISARCA_FOTOGRAMMI").is_some(), Cell::new(0u32));
        glib::timeout_add_local(std::time::Duration::from_secs(1), move || {
            if g.finita.get() {
                return glib::ControlFlow::Break;
            }
            if misura {
                let n = g.schermo.fotogrammi();
                eprintln!("fotogrammi al secondo: {}", n.wrapping_sub(ultimi.replace(n)));
            }
            g.segui_il_file();
            if g.vm.borrow().schermo.accelerazione_3d {
                super::anteprima::dalla_finestra(&g.vm.borrow().uuid, g.schermo.texture());
            }
            let g = g.clone();
            glib::spawn_future_local(async move {
                let s = g.qmp.clone();
                let stato = gio::spawn_blocking(move || esecuzione::stato(&s)).await.ok().flatten();
                if let Some(st) = stato {
                    let pausa = st == "paused";
                    if g.in_pausa.replace(pausa) != pausa {
                        avvisi::togli(&g.promemoria, "remindAboutPausedVMInput");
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
                        // la registrazione appena partita ha preso il canale un momento
                        if crate::registrazione::appena_partita(&g.qmp) && g.qemu_vivo() {
                            break;
                        }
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
        if schermi.is_empty() {
            eprintln!("nessuno schermo grafico");
        }
        for (i, n) in schermi.into_iter().enumerate() {
            let vista = self.viste.borrow().get(i).cloned();
            let vista = vista.unwrap_or_else(|| self.nuova_vista(i));
            vista.console.set(n);
            // in Windows serve la modifica di Bisarca a QEMU, altrimenti le dita fanno da mouse
            let windows = self.vm.borrow().tipo().famiglia == "Microsoft Windows";
            vista.schermo.imposta_multitocco((!windows || crate::motore::multitocco_windows()) && crate::qemu::multitocco(&self.vm.borrow()) && crate::motore::versione_qemu() >= (8, 0));
            if let Err(e) = vista.schermo.collega(c.clone(), n).await {
                self.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile mostrare lo schermo della macchina.")));
            }
            if i > 0 {
                self.abilita_schermo(i, true);
            }
        }
        c.pronto();
        if self.viste.borrow().len() > 1 {
            self.costruisci_menu();
            self.finestra.present();
        }
        self.costruisci_stato();
    }

    fn crea_istantanea(self: &Rc<Self>) {
        let Ok(vm) = config::carica_vm(&self.percorso) else { return };
        self.prendi_tastiera(false);
        let g = self.clone();
        super::istantanee::chiedi_nome(self.finestra.upcast_ref(), &vm.clone(), move |padre, nome, descr| {
            let g2 = g.clone();
            super::istantanee::crea(padre, g.percorso.clone(), vm, nome, descr, move |_| g2.segui_il_file());
        });
    }

    /// Spenta la macchina: aspetta che il suo stato sia scritto, poi la riporta
    /// all'istantanea e solo allora chiude.
    fn ripristina_e_finisci(self: Rc<Self>, uuid: String, chiavi: crate::cifratura::Chiavi) {
        self.scrivi_stato_finale();
        let percorso = self.percorso.clone();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                let inizio = std::time::Instant::now();
                while config::carica_vm(&percorso).is_ok_and(|v| matches!(v.stato, StatoVm::InEsecuzione | StatoVm::InPausa)) && inizio.elapsed() < std::time::Duration::from_secs(10) {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                crate::istantanee::ripristina(&percorso, &uuid, &chiavi)
            })
            .await
            .unwrap_or_else(|_| Err("errore interno".into()));
            let Err(e) = r else { return self.chiudi_tutto() };
            let d = gtk::MessageDialog::new(Some(&self.finestra), gtk::DialogFlags::MODAL, gtk::MessageType::Error, gtk::ButtonsType::Ok, &format!("{}\n\n{e}", tr("Impossibile ripristinare l'istantanea.")));
            d.connect_response(move |d, _| {
                d.close();
                self.chiudi_tutto();
            });
            d.present();
        });
    }

    fn finisci(self: &Rc<Self>) {
        if !self.finita.replace(true) {
            if let Some((u, chiavi)) = self.da_ripristinare.take() {
                return self.clone().ripristina_e_finisci(u, chiavi);
            }
            self.scrivi_stato_finale();
            self.chiudi_tutto();
        }
    }

    fn chiudi_tutto(&self) {
        if let Some((w, _)) = self.gestore_file.take() {
            w.destroy();
        }
        for v in self.viste.borrow().iter().rev() {
            v.finestra.destroy();
        }
        self.app.quit();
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
        let viste = self.viste.borrow();
        for (i, v) in viste.iter().enumerate() {
            let n = if viste.len() > 1 { format!(" : {}", i + 1) } else { String::new() };
            v.finestra.set_title(Some(&format!("{} [{stato}] - Bisarca VM{n}", self.vm.borrow().nome)));
            v.schermo.set_opacity(if self.in_pausa.get() { 0.6 } else { 1.0 });
        }
        if let Some(a) = self.azione("pausa") {
            a.set_state(&self.in_pausa.get().to_variant());
        }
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
        semplice("gestore-file", true, Box::new(|g| g.apri_gestore_file()));
        semplice("impostazioni", true, Box::new(|g| g.apri_impostazioni(None)));
        let di = gio::SimpleAction::new("impostazioni-di", Some(glib::VariantTy::STRING));
        let g = Rc::downgrade(self);
        di.connect_activate(move |_, p| {
            if let (Some(g), Some(s)) = (g.upgrade(), p.and_then(|v| v.get::<String>())) {
                g.apri_impostazioni(Some(&s));
            }
        });
        self.finestra.add_action(&di);
        semplice("istantanea", true, Box::new(|g| g.crea_istantanea()));
        semplice("trasparente", false, Box::new(|_| ()));
        semplice("log", true, Box::new(|g| g.mostra_registri()));
        semplice("sessione", true, Box::new(|g| g.informazioni()));
        semplice("reset", true, Box::new(|g| {
            let testo = tr("Vuoi davvero reimpostare la macchina virtuale?\n\nLe applicazioni aperte e i dati non salvati della macchina andranno persi.");
            let g2 = g.clone();
            avvisi::conferma(&g.finestra, "confirmResetMachine", &testo, "Annulla", "Reset", move |si| if si { g2.comando("system_reset") });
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
        spunta("schermo-intero", false, Box::new(|g, v| {
            if !v {
                return g.finestra.unfullscreen();
            }
            let testo = format!(
                "{}\n\n{}",
                tr("La finestra della macchina virtuale passerà ora <b>a schermo intero</b>."),
                tr("La barra dei menu sarà nascosta.")
            );
            g.cambia_modo("schermo-intero", "confirmGoingFullscreen", &testo, |g| g.finestra.fullscreen());
        }));
        spunta("scala", false, Box::new(|g, v| {
            if !v {
                return g.imposta_scala(false);
            }
            let testo = tr("La finestra della macchina virtuale passerà ora alla modalità <b>scalata</b>: lo schermo della macchina si ingrandisce o si riduce con la finestra.");
            g.cambia_modo("scala", "confirmGoingScale", &testo, |g| g.imposta_scala(true));
        }));
        let (reg, rem) = (self.vm.borrow().schermo.registrazione, self.vm.borrow().schermo.desktop_remoto);
        spunta("registra", reg, Box::new(|g, v| g.cambia_subito(|vm| vm.schermo.registrazione = v)));
        let audio = self.vm.borrow().audio.clone();
        spunta("audio-uscita", audio.uscita, Box::new(|g, v| g.cambia_subito(|vm| vm.audio.uscita = v)));
        spunta("audio-ingresso", audio.ingresso, Box::new(|g, v| g.cambia_subito(|vm| vm.audio.ingresso = v)));
        spunta("schermo-remoto", rem, Box::new(|g, v| g.cambia_subito(|vm| vm.schermo.desktop_remoto = v)));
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

        let risoluzione = gio::SimpleAction::new("risoluzione", Some(glib::VariantTy::new("(iii)").unwrap()));
        let g = Rc::downgrade(self);
        risoluzione.connect_activate(move |_, p| {
            if let (Some(g), Some((i, l, a))) = (g.upgrade(), p.and_then(|v| v.get::<(i32, i32, i32)>())) {
                let vista = g.viste.borrow().get(i as usize).cloned();
                if let Some(v) = vista {
                    g.chiedi(&v, l, a);
                    // la finestra seguirà la nuova risoluzione
                    v.chiesta.set((0, 0));
                }
            }
        });
        self.finestra.add_action(&risoluzione);

        let attuale = self.vm.borrow().schermo.fattore_scala as i32;
        let fattore = gio::SimpleAction::new_stateful("fattore", Some(glib::VariantTy::INT32), &attuale.to_variant());
        let g = Rc::downgrade(self);
        fattore.connect_activate(move |a, p| {
            if let (Some(g), Some(n)) = (g.upgrade(), p.and_then(|v| v.get::<i32>())) {
                a.set_state(&n.to_variant());
                g.modifica(|vm| vm.schermo.fattore_scala = n as u32);
                let viste = g.viste.borrow().clone();
                for v in viste {
                    v.schermo.imposta_fattore(n as u32);
                    let g = g.clone();
                    glib::idle_add_local_once(move || g.adatta_vista(&v));
                }
            }
        });
        self.finestra.add_action(&fattore);

        for nome in ["trascinamento", "appunti"] {
            let attuale = if nome == "appunti" { self.vm.borrow().appunti_condivisi.clone() } else { self.vm.borrow().trascinamento.clone() };
            let a = gio::SimpleAction::new_stateful(nome, Some(glib::VariantTy::STRING), &attuale.to_variant());
            let g = Rc::downgrade(self);
            a.connect_activate(move |a, p| {
                if let (Some(g), Some(n)) = (g.upgrade(), p.and_then(|v| v.get::<String>())) {
                    a.set_state(&n.to_variant());
                    if nome == "appunti" {
                        g.modifica(|vm| vm.appunti_condivisi = n.clone());
                        Appunti::cambia_direzione(&n);
                    } else {
                        g.modifica(|vm| vm.trascinamento = n.clone());
                    }
                }
            });
            self.finestra.add_action(&a);
        }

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
        let s = gio::Menu::new();
        voce(&s, "Cattura schermata...", "win.cattura", self.tasto_di("cattura"));
        let r = gio::Menu::new();
        sezione(&r, &[("Impostazioni di registrazione...", "impostazioni-di::schermo")]);
        sezione(&r, &[("Avvia registrazione", "registra")]);
        icone_menu::aggiungi_sottomenu(&s, "Registrazione", &tr("Registrazione"), &r);
        voce(&s, "Schermo remoto", "win.schermo-remoto", None);
        m.append_section(None, &s);
        let s = gio::Menu::new();
        for (nome, testo, azione) in [("Barra dei menu", "Mostra barra dei menu", "mostra-menu"), ("Barra di stato", "Mostra barra di stato", "mostra-stato")] {
            let b = gio::Menu::new();
            sezione(&b, &[(testo, azione)]);
            icone_menu::aggiungi_sottomenu(&s, nome, &tr(nome), &b);
        }
        m.append_section(None, &s);
        let s = gio::Menu::new();
        for i in 0..self.viste.borrow().len() {
            let b = gio::Menu::new();
            if i > 0 {
                sezione(&b, &[("Abilita", &format!("abilita-{i}"))]);
            }
            let q = gio::Menu::new();
            for (l, a) in RISOLUZIONI {
                let v = icone_menu::voce_con_valore(&format!("{} {l}x{a}", tr("Ridimensiona a")), "win.risoluzione", &(i as i32, l, a).to_variant());
                q.append_item(&v);
            }
            b.append_section(None, &q);
            let q = gio::Menu::new();
            for f in [100, 125, 150, 175, 200] {
                let v = icone_menu::voce_con_valore(&format!("{} {f}%", tr("Scala al")), "win.fattore", &f.to_variant());
                q.append_item(&v);
            }
            b.append_section(None, &q);
            icone_menu::aggiungi_sottomenu(&s, "Schermo virtuale", &format!("{} {}", tr("Schermo virtuale"), i + 1), &b);
        }
        m.append_section(None, &s);
        aggiungi("Visualizza", &m);

        let m = gio::Menu::new();
        let t = gio::Menu::new();
        sezione(&t, &[("Inserisci Ctrl-Alt-Canc", "canc"), ("Inserisci Ctrl-Alt-Backspace", "backspace"), ("Inserisci Stamp", "stamp"), ("Inserisci Alt-Stamp", "alt-stamp")]);
        let s = gio::Menu::new();
        icone_menu::aggiungi_sottomenu(&s, "Tastiera", &tr("Tastiera"), &t);
        m.append_section(None, &s);
        aggiungi("Inserimento", &m);

        let m = gio::Menu::new();
        let s = gio::Menu::new();
        let t = gio::Menu::new();
        sezione(&t, &[("Impostazioni dischi fissi...", "impostazioni-di::archiviazione")]);
        icone_menu::aggiungi_sottomenu(&s, "Dischi fissi", &tr("Dischi fissi"), &t);
        let mut ottici = Vec::new();
        for (ci, c) in vm.archiviazione.iter().enumerate() {
            for d in c.dispositivi.iter().filter(|d| d.tipo == TipoDispositivo::LettoreOttico) {
                ottici.push((crate::qemu::nome_unita(ci, d), format!("{} {}", c.nome, c.nome_posizione(d.porta, d.dispositivo)), d.supporto.clone().unwrap_or_default()));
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
                    icone_menu::aggiungi_sottomenu(&o, "Lettori ottici", &nome.replace('_', "__"), &u);
                }
            }
            icone_menu::aggiungi_sottomenu(&s, "Lettori ottici", &tr("Lettori ottici"), &o);
        }
        if vm.audio.abilitato {
            let t = gio::Menu::new();
            sezione(&t, &[("Uscita audio", "audio-uscita"), ("Ingresso audio", "audio-ingresso")]);
            icone_menu::aggiungi_sottomenu(&s, "Audio", &tr("Audio"), &t);
        }
        let r = gio::Menu::new();
        sezione(&r, &[("Impostazioni di rete...", "impostazioni-di::rete")]);
        let schede = gio::Menu::new();
        for (i, n) in vm.rete.iter().enumerate().filter(|(_, n)| n.abilitata) {
            let testo = format!("{} {}", tr(if n.cavo_collegato { "Scollega scheda di rete" } else { "Collega scheda di rete" }), i + 1);
            let v = icone_menu::voce_con_valore(&testo, "win.cavo", &(i as i32).to_variant());
            schede.append_item(&v);
        }
        r.append_section(None, &schede);
        icone_menu::aggiungi_sottomenu(&s, "Rete", &tr("Rete"), &r);
        for (nome, testo, azione) in [
            ("USB", "Impostazioni USB...", "impostazioni-di::usb"),
            ("Cartelle condivise", "Impostazioni cartelle condivise...", "impostazioni-di::cartelle"),
        ] {
            let t = gio::Menu::new();
            sezione(&t, &[(testo, azione)]);
            icone_menu::aggiungi_sottomenu(&s, nome, &tr(nome), &t);
        }
        m.append_section(None, &s);
        let s = gio::Menu::new();
        for (testo, azione) in [("Appunti condivisi", "win.appunti"), ("Trascinamento e rilascio", "win.trascinamento")] {
            let t = gio::Menu::new();
            for n in DIREZIONI {
                let v = icone_menu::voce_con_valore(&tr(n), azione, &n.to_variant());
                t.append_item(&v);
            }
            icone_menu::aggiungi_sottomenu(&s, testo, &tr(testo), &t);
        }
        m.append_section(None, &s);
        aggiungi("Dispositivi", &m);

        let m = gio::Menu::new();
        sezione(&m, &[
            ("Contenuto...", "app.guida"),
            ("Documentazione in linea...", "app.documentazione"),
            ("Sito web di Bisarca VM...", "app.sito"),
            ("Tracciamento bug di Bisarca VM...", "app.bug"),
            ("Discussioni su Bisarca VM...", "app.discussioni"),
        ]);
        sezione(&m, &[("Informazioni su Bisarca VM...", "app.informazioni")]);
        aggiungi("Aiuto", &m);

        self.menu.set_menu_model(Some(&barra));
        icone_menu::vesti(&self.menu);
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
            let v = icone_menu::voce_con_valore(testo, "win.ottico", &(id, file).to_variant());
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
            let (s, u, f) = (g.qmp.clone(), unita.clone(), file.clone());
            let r = gio::spawn_blocking(move || crate::caldo::cambia_supporto(&s, &u, Some(&f))).await.unwrap_or_else(|_| Err("errore interno".into()));
            if let Err(e) = r {
                return g.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile cambiare il disco del lettore.")));
            }
            let nuovo = (!file.is_empty()).then_some(file);
            g.modifica(|vm| {
                for (c, ctl) in vm.archiviazione.iter_mut().enumerate() {
                    for x in ctl.dispositivi.iter_mut().filter(|x| crate::qemu::nome_unita(c, x) == unita) {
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

    /// Cambia la macchina, il file e subito anche QEMU.
    fn cambia_subito(self: &Rc<Self>, f: impl Fn(&mut Vm)) {
        let prima = self.vm.borrow().clone();
        self.modifica(f);
        let dopo = self.vm.borrow().clone();
        let cartelle = crate::caldo::cartelle(&dopo);
        super::impostazioni::applica_subito(Some(self.finestra.clone().upcast()), prima, dopo, cartelle, self.percorso.clone());
    }

    fn apri_impostazioni(self: &Rc<Self>, sezione: Option<&str>) {
        let vm = match config::carica_vm(&self.percorso) {
            Ok(vm) => vm,
            Err(e) => return self.messaggio(gtk::MessageType::Error, &e.to_string()),
        };
        self.prendi_tastiera(false);
        let g = self.clone();
        super::impostazioni::apri(self.finestra.upcast_ref(), self.percorso.clone(), vm, crate::caldo::Accesso::Accesa, Globale::carica(), sezione, Rc::new(move || g.segui_il_file()));
    }

    /// Impostazioni cambiate dal gestore o dalla finestra delle Impostazioni:
    /// menu, barre, appunti e scala le seguono subito.
    fn segui_il_file(self: &Rc<Self>) {
        let mut vista = self.accesa_vista.get();
        let cartelle = crate::caldo::file_cambiato(&crate::caldo::file_accesa(&self.vm.borrow().uuid), &mut vista);
        self.accesa_vista.set(vista);
        if cartelle {
            self.costruisci_stato();
        }
        let mut visto = self.file_visto.get();
        let cambiato = crate::caldo::file_cambiato(&self.percorso, &mut visto);
        self.file_visto.set(visto);
        if !cambiato {
            return;
        }
        let Ok(nuova) = config::carica_vm(&self.percorso) else { return };
        if crate::caldo::stesse_impostazioni(&nuova, &self.vm.borrow()) {
            return;
        }
        let prima = self.vm.replace(nuova.clone());
        let stato = |n: &str, v: glib::Variant| {
            if let Some(a) = self.azione(n) {
                a.set_state(&v);
            }
        };
        if prima.appunti_condivisi != nuova.appunti_condivisi {
            stato("appunti", nuova.appunti_condivisi.to_variant());
            Appunti::cambia_direzione(&nuova.appunti_condivisi);
        }
        stato("trascinamento", nuova.trascinamento.to_variant());
        stato("audio-uscita", nuova.audio.uscita.to_variant());
        stato("audio-ingresso", nuova.audio.ingresso.to_variant());
        stato("registra", nuova.schermo.registrazione.to_variant());
        stato("schermo-remoto", nuova.schermo.desktop_remoto.to_variant());
        if prima.schermo.fattore_scala != nuova.schermo.fattore_scala {
            stato("fattore", (nuova.schermo.fattore_scala as i32).to_variant());
            for v in self.viste.borrow().clone() {
                v.schermo.imposta_fattore(nuova.schermo.fattore_scala);
                let g = self.clone();
                glib::idle_add_local_once(move || g.adatta_vista(&v));
            }
        }
        let i = &nuova.interfaccia;
        if prima.interfaccia.barra_menu != i.barra_menu {
            stato("mostra-menu", i.barra_menu.to_variant());
            self.menu.set_visible(i.barra_menu);
        }
        if prima.interfaccia.barra_stato != i.barra_stato {
            stato("mostra-stato", i.barra_stato.to_variant());
            self.stato.set_visible(i.barra_stato);
        }
        self.minibarra.set_valign(if i.mini_barra_in_alto { gtk::Align::Start } else { gtk::Align::End });
        self.aggiorna_titolo();
        self.costruisci_menu();
        self.costruisci_stato();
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
        let cartelle: Vec<String> = crate::caldo::cartelle(&vm).iter().map(|c| format!("{}: {}", c.nome, c.percorso)).collect();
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
            for v in self.viste.borrow().iter() {
                if let Some(t) = v.finestra.surface().and_downcast::<gdk::Toplevel>() {
                    if si && v.finestra.is_active() {
                        t.inhibit_system_shortcuts(None::<&gdk::Event>);
                    } else if !si {
                        t.restore_system_shortcuts();
                    }
                }
                if !si {
                    v.schermo.cattura_mouse(false);
                    v.schermo.lascia_tutto();
                }
            }
            self.freccia.set_opacity(if si { 1.0 } else { 0.35 });
        }
    }

    /// «Puoi premere il tasto Host (Ctrl destro) …», per avvisi e conferme.
    fn come_liberare(&self) -> String {
        format!(
            "{} <b>{}</b> {}",
            tr("Premi il tasto Host, cioè"),
            glib::markup_escape_text(&preferenze::nome_tasto_host(&self.tasto_host)),
            tr("in qualsiasi momento per <b>liberare</b> tastiera e mouse e riportarli al normale funzionamento.")
        )
    }

    /// Dà tastiera e mouse alla macchina, dopo averlo spiegato.
    fn chiedi_cattura(self: &Rc<Self>, schermo: &Schermo) {
        if nascosto("confirmInputCapture") {
            self.prendi_tastiera(true);
            schermo.cattura_mouse(true);
            return;
        }
        let testo = format!(
            "{}\n\n{}",
            tr("Hai <b>fatto clic con il mouse</b> nello schermo della macchina virtuale o premuto il <b>tasto Host</b>. La macchina <b>acquisirà</b> la tastiera e, se il suo sistema non supporta l'integrazione del mouse, anche il puntatore: gli altri programmi del computer non li riceveranno."),
            self.come_liberare()
        );
        let (g, schermo) = (self.clone(), schermo.clone());
        avvisi::conferma(&self.finestra, "confirmInputCapture", &testo, "Annulla", "Cattura", move |si| {
            if !si {
                return;
            }
            // solo quando la finestra è di nuovo attiva, altrimenti la presa si perde subito
            glib::spawn_future_local(async move {
                for _ in 0..40 {
                    glib::timeout_future(std::time::Duration::from_millis(50)).await;
                    if schermo.root().and_downcast::<gtk::Window>().is_some_and(|w| w.is_active()) {
                        schermo.grab_focus();
                        g.prendi_tastiera(true);
                        schermo.cattura_mouse(true);
                        return;
                    }
                }
            });
        });
    }

    fn avvisa_pausa(&self) {
        let testo = tr("La macchina virtuale è <b>in pausa</b> e non riceve tastiera e mouse. Per riprendere il lavoro togli la spunta a <b>Macchina → Pausa</b>.");
        avvisi::promemoria(&self.promemoria, "remindAboutPausedVMInput", "Macchina in pausa", &testo);
    }

    /// Il sistema della macchina ha cominciato o smesso di usare il puntatore del PC.
    fn annuncia_integrazione(&self, si: bool) {
        // il primo valore è solo lo stato di partenza
        if self.integrazione.replace(Some(si)).unwrap_or(false) != si {
            let testo = if si {
                "La macchina segnala che il suo sistema supporta l'<b>integrazione del puntatore del mouse</b>: non serve <i>acquisire</i> il mouse per usarlo, tutto quello che fai con il puntatore sopra lo schermo della macchina arriva direttamente al suo sistema. Se il mouse era acquisito, viene liberato da solo."
            } else {
                "La macchina segnala che il suo sistema non supporta l'<b>integrazione del mouse</b> nella modalità video attuale. Per usare il mouse devi acquisirlo, facendo clic nello schermo della macchina o premendo il tasto Host."
            };
            avvisi::promemoria(&self.promemoria, "remindAboutMouseIntegration", "Integrazione del mouse", &tr(testo));
        }
    }

    /// Schermo intero e modalità scalata: conferma con il modo per tornare indietro.
    fn cambia_modo(self: &Rc<Self>, azione: &str, avviso: &'static str, testo: &str, poi: impl FnOnce(&Rc<Finestra>) + 'static) {
        // la spunta arriva solo se il cambio avviene
        if let Some(a) = self.azione(azione) {
            a.set_state(&false.to_variant());
        }
        let host = preferenze::nome_tasto_host(&self.tasto_host);
        let come = match self.tasto_di(azione).filter(|t| !t.is_empty()) {
            Some(t) => format!(
                "{} <b>Host+{}</b>. {} <b>{}</b>.",
                tr("Puoi tornare alla finestra normale in qualunque momento premendo"),
                glib::markup_escape_text(t),
                tr("Il tasto Host è attualmente"),
                glib::markup_escape_text(&host)
            ),
            None => tr("Puoi tornare alla finestra normale con la stessa voce del menu Visualizza o con la barretta a schermo intero."),
        };
        let g = self.clone();
        avvisi::conferma(&self.finestra, avviso, &format!("{testo}\n\n{come}"), "Annulla", "Commuta", move |si| if si { poi(&g) });
    }

    /// Tastiera, mouse e dimensioni di uno schermo e della sua finestra.
    fn comandi_vista(self: &Rc<Self>, vista: &Rc<Vista>) {
        let t = gtk::EventControllerKey::new();
        t.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (g, schermo) = (Rc::downgrade(self), vista.schermo.clone());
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
            if g.in_pausa.get() {
                g.avvisa_pausa();
                return glib::Propagation::Stop;
            }
            schermo.premi(codice);
            glib::Propagation::Stop
        });
        let (g, schermo) = (Rc::downgrade(self), vista.schermo.clone());
        t.connect_key_released(move |_, val, codice, _| {
            let Some(g) = g.upgrade() else { return };
            if val.name().as_deref() == Some(g.tasto_host.as_str()) {
                // da solo: dà o toglie tastiera e mouse alla macchina
                if g.host.take() == Some(false) {
                    if g.presa.get() {
                        g.prendi_tastiera(false);
                        schermo.cattura_mouse(false);
                    } else {
                        g.chiedi_cattura(&schermo);
                    }
                }
                return;
            }
            schermo.rilascia(codice);
        });
        vista.finestra.add_controller(t);

        let fuoco = gtk::EventControllerFocus::new();
        let g = Rc::downgrade(self);
        fuoco.connect_enter(move |_| {
            if let Some(g) = g.upgrade().filter(|g| g.acquisizione) {
                g.prendi_tastiera(true);
            }
        });
        let g = Rc::downgrade(self);
        fuoco.connect_leave(move |_| {
            if let Some(g) = g.upgrade() {
                g.host.set(None);
                g.prendi_tastiera(false);
            }
        });
        vista.schermo.add_controller(fuoco);
        // la finestra perde o ritrova la selezione senza che cambi il fuoco interno
        let (g, schermo) = (Rc::downgrade(self), vista.schermo.clone());
        vista.finestra.connect_is_active_notify(move |w| {
            let Some(g) = g.upgrade() else { return };
            if !w.is_active() {
                g.host.set(None);
                g.prendi_tastiera(false);
                schermo.lascia_tutto();
            } else if g.acquisizione && schermo.has_focus() {
                g.prendi_tastiera(true);
            }
        });
        let (g, schermo) = (Rc::downgrade(self), vista.schermo.clone());
        vista.schermo.alla_cattura(move || {
            if let Some(g) = g.upgrade() {
                g.annuncia_integrazione(schermo.mouse_assoluto());
                if schermo.mouse_catturato() {
                    g.prendi_tastiera(true);
                }
                g.costruisci_stato();
            }
        });

        let (g, schermo) = (Rc::downgrade(self), vista.schermo.clone());
        vista.schermo.al_clic(move || {
            let Some(g) = g.upgrade() else { return true };
            if g.in_pausa.get() {
                g.avvisa_pausa();
                return false;
            }
            if schermo.da_catturare() {
                g.chiedi_cattura(&schermo);
                return false;
            }
            true
        });

        self.trascinamento(vista);

        let (g, v) = (Rc::downgrade(self), Rc::downgrade(vista));
        vista.schermo.al_cambio(move |l, a| {
            let (Some(g), Some(v)) = (g.upgrade(), v.upgrade()) else { return };
            g.disponi_schermi();
            // la macchina ha cambiato risoluzione da sola: la finestra la segue
            if v.chiesta.get() != (l, a) {
                let (g2, v2) = (g.clone(), v.clone());
                glib::idle_add_local_once(move || g.adatta_vista(&v));
                // riprendendo uno stato la dimensione cambia mentre la finestra si
                // sta ancora aprendo, e la seconda misura andrebbe persa
                glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || g2.adatta_vista(&v2));
            }
        });
        // finestra ridimensionata a mano: si chiede alla macchina di adeguarsi
        for p in ["default-width", "default-height", "maximized", "fullscreened"] {
            let (g, v) = (Rc::downgrade(self), Rc::downgrade(vista));
            vista.finestra.connect_notify_local(Some(p), move |_, _| {
                if let (Some(g), Some(v)) = (g.upgrade(), v.upgrade()) {
                    g.chiedi_dimensione(&v);
                }
            });
        }
    }

    // ------------------------------------------------------------ trascinamento di file

    fn direzione(&self, verso: &str) -> bool {
        let t = &self.vm.borrow().trascinamento;
        t == verso || t == "Bidirezionale"
    }

    /// In Windows il trascinamento passa da un aiutante nella sessione dell'utente:
    /// lo si tiene acceso, così è pronto quando serve.
    fn aiutante_windows(self: &Rc<Self>) {
        if self.vm.borrow().tipo().famiglia != "Microsoft Windows" {
            return;
        }
        let (g, qga) = (Rc::downgrade(self), self.qmp.with_file_name("qga.sock"));
        glib::spawn_future_local(async move {
            loop {
                glib::timeout_future_seconds(10).await;
                let Some(vivo) = g.upgrade().map(|g| g.direzione("Da host a guest") || g.direzione("Da guest a host")) else { return };
                if vivo {
                    let q = qga.clone();
                    // senza agente o senza un utente collegato si riprova più avanti
                    let _ = gio::spawn_blocking(move || trascina::prepara_windows(&q)).await;
                }
            }
        });
    }

    fn trascinamento(self: &Rc<Self>, vista: &Rc<Vista>) {
        let arrivo = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let g = Rc::downgrade(self);
        arrivo.connect_accept(move |_, d| g.upgrade().is_some_and(|g| g.direzione("Da host a guest")) && {
            let f = d.formats();
            f.contains_type(gdk::FileList::static_type()) || f.contain_mime_type("text/uri-list")
        });
        // il puntatore della macchina segue: i file cadono sulla finestra che ha sotto
        let s = vista.schermo.downgrade();
        arrivo.connect_motion(move |_, x, y| {
            if let Some(s) = s.upgrade() {
                s.mosso(x, y);
            }
            gdk::DragAction::COPY
        });
        let (g, s) = (Rc::downgrade(self), vista.schermo.downgrade());
        arrivo.connect_drop(move |_, v, x, y| {
            let (Some(g), Some(s), Ok(f)) = (g.upgrade(), s.upgrade(), v.get::<gdk::FileList>()) else { return false };
            let file: Vec<PathBuf> = f.files().iter().filter_map(|f| f.path()).collect();
            if file.is_empty() {
                return false;
            }
            s.mosso(x, y);
            g.invia_file(file);
            true
        });
        vista.schermo.add_controller(arrivo);

        let (g, s) = (Rc::downgrade(self), vista.schermo.downgrade());
        vista.schermo.all_uscita(move || {
            if let (Some(g), Some(s)) = (g.upgrade().filter(|g| g.direzione("Da guest a host")), s.upgrade()) {
                g.trascina_fuori(s);
            }
        });
    }

    fn invia_file(self: &Rc<Self>, file: Vec<PathBuf>) {
        let (g, qga) = (self.clone(), self.qmp.with_file_name("qga.sock"));
        let av = std::sync::Arc::new(trascina::Avanzamento::default());
        let attesa = finestra_avanzamento(Some(self.finestra.upcast_ref()), "Copia dei file nella macchina virtuale", &av);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || trascina::invia(&qga, &file, &av)).await.unwrap_or_else(|_| Err("errore interno".into()));
            attesa.destroy();
            match r {
                Ok(None) => {}
                Ok(Some(c)) => g.messaggio(gtk::MessageType::Info, &format!("{}\n\n{c}", tr("La finestra sotto il mouse non accetta file: li trovi nella macchina in"))),
                Err(e) if e == "annullato" => {}
                Err(e) => g.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile copiare i file nella macchina virtuale."))),
            }
        });
    }

    /// Il mouse è uscito col tasto premuto: se nella macchina si trascinano
    /// file, il trascinamento continua sul computer.
    fn trascina_fuori(self: &Rc<Self>, schermo: Schermo) {
        let (g, qga) = (self.clone(), self.qmp.with_file_name("qga.sock"));
        glib::spawn_future_local(async move {
            let q = qga.clone();
            // senza agente non è un errore: può essere una selezione qualunque
            let voci = gio::spawn_blocking(move || trascina::trascinati(&q)).await.ok().and_then(|r| r.ok()).unwrap_or_default();
            if voci.is_empty() || !schermo.trascina() {
                return;
            }
            let Some(superficie) = schermo.native().map(|n| n.surface()).and_then(|s| s.into()) else { return };
            let superficie: gdk::Surface = superficie;
            let Some(mouse) = superficie.display().default_seat().and_then(|s| s.pointer()) else { return };
            // nella macchina finisce qui: Esc annulla il suo trascinamento
            schermo.combinazione(&[1]);
            schermo.lascia_tutto();
            let c = super::uscita_file::Contenuto::nuovo(qga, voci, g.finestra.upcast_ref());
            let Some(d) = gdk::Drag::begin(&superficie, &mouse, &c, gdk::DragAction::COPY, 0.0, 0.0) else { return };
            if let Some(t) = icone::texture("tab-file", 32) {
                gtk::DragIcon::set_from_paintable(&d, &t, 0, 0);
            }
            let vivo = RefCell::new(Some(d.clone()));
            d.connect_dnd_finished(move |_| {
                vivo.take();
            });
            d.connect_cancel(|_, _| ());
        });
    }

    // ------------------------------------------------------------ più schermi

    /// Finestra per lo schermo `i` (dal secondo in poi).
    fn nuova_vista(self: &Rc<Self>, i: usize) -> Rc<Vista> {
        let w = gtk::Window::builder().application(&self.app).default_width(1024).default_height(768).build();
        w.add_css_class("bisarca");
        w.add_css_class("finestra-macchina");
        let schermo = Schermo::nuovo();
        schermo.imposta_fattore(self.vm.borrow().schermo.fattore_scala);
        let vista = Vista::nuova(&w, &schermo);
        w.set_child(Some(&vista.scorri));
        self.viste.borrow_mut().push(vista.clone());
        self.comandi_vista(&vista);
        let g = Rc::downgrade(self);
        w.connect_close_request(move |_| {
            // come VirtualBox: chiudere uno schermo è chiudere la macchina
            match g.upgrade().filter(|g| !g.finita.get()) {
                Some(g) => {
                    g.finestra.present();
                    g.chiedi_chiusura();
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            }
        });
        let a = gio::SimpleAction::new_stateful(&format!("abilita-{i}"), None, &false.to_variant());
        let g = Rc::downgrade(self);
        a.connect_activate(move |a, _| {
            let si = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
            if let Some(g) = g.upgrade() {
                g.abilita_schermo(i, si);
            }
        });
        self.finestra.add_action(&a);
        self.aggiorna_titolo();
        vista
    }

    /// Accende o spegne uno schermo aggiuntivo, come staccare un monitor.
    fn abilita_schermo(self: &Rc<Self>, i: usize, si: bool) {
        let Some(v) = self.viste.borrow().get(i).cloned() else { return };
        v.finestra.set_visible(si);
        if si {
            let (l, a) = v.schermo.dimensione_macchina();
            let (l, a) = if l > 0 { (l, a) } else { (1024, 768) };
            self.chiedi(&v, l, a);
        } else {
            v.chiesta.set((0, 0));
            v.schermo.chiedi(0, 0, 0);
        }
        if let Some(a) = self.azione(&format!("abilita-{i}")) {
            a.set_state(&si.to_variant());
        }
    }

    /// Gli schermi stanno uno accanto all'altro: la tavoletta deve sapere dove.
    fn disponi_schermi(&self) {
        let viste = self.viste.borrow();
        let accesi: Vec<_> = viste.iter().map(|v| (v, v.schermo.dimensione_macchina())).filter(|(v, (l, _))| *l > 0 && v.finestra.is_visible()).collect();
        let (tl, ta) = accesi.iter().fold((0, 0), |(tl, ta), (_, (l, a))| (tl + l, ta.max(*a)));
        let mut x = 0;
        for (v, (l, _)) in &accesi {
            v.schermo.imposta_parte((accesi.len() > 1).then_some((x, tl, ta)));
            x += l;
        }
    }

    /// Chiede alla macchina una risoluzione per uno schermo.
    fn chiedi(&self, vista: &Rc<Vista>, l: i32, a: i32) {
        vista.chiesta.set((l, a));
        let x = self.viste.borrow().iter().take_while(|v| !Rc::ptr_eq(v, vista)).map(|v| v.schermo.dimensione_macchina().0).sum();
        vista.schermo.chiedi(x, l as u32, a as u32);
    }

    // ------------------------------------------------------------ schermo intero

    fn schermo_intero(self: &Rc<Self>) {
        let g = Rc::downgrade(self);
        self.finestra.connect_fullscreened_notify(move |w| {
            let Some(g) = g.upgrade() else { return };
            let pieno = w.is_fullscreen();
            let i = g.vm.borrow().interfaccia.clone();
            g.menu.set_visible(!pieno && i.barra_menu);
            g.stato.set_visible(!pieno && i.barra_stato);
            g.minibarra.set_visible(pieno && i.mini_barra_schermo_intero);
            g.minibarra.set_reveal_child(false);
            if let Some(a) = g.azione("schermo-intero") {
                a.set_state(&pieno.to_variant());
            }
            // gli altri schermi vanno sugli altri monitor del PC, se ci sono
            let monitor = gtk::prelude::WidgetExt::display(w).monitors();
            for (n, v) in g.viste.borrow().iter().enumerate() {
                v.schermo.imposta_sfondo_nero(pieno);
                if n > 0 {
                    match monitor.item(n as u32).and_downcast::<gdk::Monitor>() {
                        Some(m) if pieno => v.finestra.fullscreen_on_monitor(&m),
                        _ => v.finestra.unfullscreen(),
                    }
                }
            }
        });
        // la minibarra compare portando il mouse sul bordo
        let moto = gtk::EventControllerMotion::new();
        moto.set_propagation_phase(gtk::PropagationPhase::Capture);
        let g = Rc::downgrade(self);
        moto.connect_motion(move |_, _, y| {
            let Some(g) = g.upgrade().filter(|g| g.minibarra.is_visible() && !g.schermo.mouse_catturato()) else { return };
            let alto = g.vm.borrow().interfaccia.mini_barra_in_alto;
            let distanza = if alto { y } else { g.finestra.height() as f64 - y };
            let aperta = g.minibarra.reveals_child();
            g.minibarra.set_reveal_child(distanza < if aperta { 48.0 } else { 3.0 });
        });
        self.finestra.add_controller(moto);
    }

    /// Barretta a schermo intero: nome, riduci, esci, chiudi.
    fn costruisci_minibarra(self: &Rc<Self>) {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        b.add_css_class("minibarra");
        let nome = gtk::Label::new(Some(&self.vm.borrow().nome));
        nome.set_margin_start(8);
        nome.set_margin_end(8);
        b.append(&nome);
        let pulsante = |icona: &str, testo: &str, f: Box<dyn Fn(&Rc<Finestra>)>| {
            let p = gtk::Button::from_icon_name(icona);
            p.set_has_frame(false);
            p.set_focusable(false);
            p.set_tooltip_text(Some(&tr(testo)));
            let g = Rc::downgrade(self);
            p.connect_clicked(move |_| {
                if let Some(g) = g.upgrade() {
                    f(&g);
                }
            });
            b.append(&p);
        };
        pulsante("window-minimize-symbolic", "Riduci a icona", Box::new(|g| g.finestra.minimize()));
        pulsante("view-restore-symbolic", "Esci dallo schermo intero", Box::new(|g| g.finestra.unfullscreen()));
        pulsante("window-close-symbolic", "Chiudi macchina virtuale", Box::new(|g| g.chiedi_chiusura()));
        self.minibarra.set_child(Some(&b));
    }

    fn scorciatoia(self: &Rc<Self>, val: gdk::Key) {
        let nome = val.to_upper().name().map(|n| n.to_string()).unwrap_or_default();
        // Host+Canc e Host+Backspace come VirtualBox; Host+Home apre il menu
        if let Some((a, _)) = self.scorciatoie.iter().find(|(_, t)| !t.is_empty() && t.eq_ignore_ascii_case(&nome)) {
            let _ = WidgetExt::activate_action(&self.finestra, &format!("win.{a}"), None);
        }
    }

    // ------------------------------------------------------------ dimensioni

    /// Dopo mezzo secondo di quiete dice alla macchina la dimensione del riquadro.
    fn chiedi_dimensione(self: &Rc<Self>, vista: &Rc<Vista>) {
        let t = vista.turno.get().wrapping_add(1);
        vista.turno.set(t);
        let (g, v) = (self.clone(), vista.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
            if v.turno.get() != t || !g.adegua.get() || g.scala_attiva() || g.finita.get() || !v.finestra.is_visible() {
                return;
            }
            let k = v.schermo.ingrandimento();
            let mut d = ((v.scorri.width() as f64 / k) as i32, (v.scorri.height() as f64 / k) as i32);
            if let Some((l, a)) = g.massimo {
                d = (d.0.min(l as i32), d.1.min(a as i32));
            }
            if d.0 < 64 || d.1 < 64 || d == v.schermo.dimensione_macchina() || d == v.chiesta.get() {
                return;
            }
            g.chiedi(&v, d.0, d.1);
        });
    }

    fn scala_attiva(&self) -> bool {
        self.azione("scala").and_then(|a| a.state()).and_then(|s| s.get()).unwrap_or(false)
    }

    fn imposta_scala(&self, si: bool) {
        for v in self.viste.borrow().iter() {
            v.schermo.imposta_scala(si);
        }
        if let Some(a) = self.azione("scala") {
            a.set_state(&si.to_variant());
        }
    }

    fn adatta_finestra(&self) {
        let viste = self.viste.borrow().clone();
        viste.iter().for_each(|v| self.adatta_vista(v));
    }

    /// Finestra grande quanto lo schermo della macchina, nei limiti del monitor.
    fn adatta_vista(&self, v: &Rc<Vista>) {
        let (l, a) = v.schermo.dimensione_macchina();
        let w = &v.finestra;
        if l == 0 || w.is_maximized() || w.is_fullscreen() || self.scala_attiva() {
            return;
        }
        let k = v.schermo.ingrandimento();
        let (l, a) = ((l as f64 * k) as i32, (a as f64 * k) as i32);
        let fuori_a = if v.scorri.height() > 0 { w.height() - v.scorri.height() } else { 60 };
        let fuori_l = if v.scorri.width() > 0 { w.width() - v.scorri.width() } else { 0 };
        let massimo = w
            .surface()
            .and_then(|s| s.display().monitor_at_surface(&s))
            .map(|m| m.geometry())
            .map(|g| (g.width(), g.height() - 80))
            .unwrap_or((i32::MAX, i32::MAX));
        w.set_default_size((l + fuori_l).min(massimo.0), (a + fuori_a).min(massimo.1));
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
        // come VirtualBox: compare solo se c'è un'istantanea a cui tornare
        let corrente = config::carica_vm(&self.percorso).ok().and_then(|vm| {
            let i = vm.istantanee.as_ref()?.trova(vm.istantanea_corrente.as_deref()?)?.clone();
            Some((vm, i))
        });
        let ripristina = corrente.map(|(vm, i)| {
            let c = gtk::CheckButton::with_mnemonic(&format!("{} '{}'", tr("_Ripristina l'istantanea corrente"), i.nome.replace('_', "__")));
            c.set_margin_start(28);
            c.set_sensitive(false);
            v.append(&c);
            let c2 = c.clone();
            spegni.connect_toggled(move |s| c2.set_sensitive(s.is_active()));
            (c, vm, i)
        });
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
                    match ripristina.as_ref().filter(|(c, _, _)| c.is_active()) {
                        Some((_, vm, i)) => {
                            // la password si chiede prima: dopo la finestra si chiude
                            let da_aprire = i.macchina.as_deref().map(crate::istantanee::da_aprire).unwrap_or_default();
                            let (g2, u) = (g.clone(), i.uuid.clone());
                            super::password::chiedi(g.finestra.upcast_ref(), &vm.nome, da_aprire, move |chiavi| {
                                *g2.da_ripristinare.borrow_mut() = Some((u, chiavi));
                                g2.spegni();
                            });
                        }
                        None => g.spegni(),
                    }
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
        b.set_orientation(gtk::Orientation::Vertical);
        b.append(&gtk::Label::new(Some(&tr("Salvataggio dello stato della macchina in corso..."))));
        let barra = gtk::ProgressBar::new();
        barra.set_show_text(true);
        barra.set_width_request(360);
        b.append(&barra);
        attesa.set_child(Some(&b));
        attesa.present();
        // il gestore lo legge quando la macchina finisce: è salvata, non spenta
        let segno = self.qmp.with_file_name("salvataggio");
        let _ = std::fs::write(&segno, "");
        let (sock, file, g) = (self.qmp.clone(), esecuzione::file_stato(&self.percorso), self.clone());
        let (vm, percorso) = (self.vm.borrow().clone(), self.percorso.clone());
        let fatto = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        {
            let (fatto, barra) = (fatto.clone(), barra.downgrade());
            glib::timeout_add_local(std::time::Duration::from_millis(200), move || match barra.upgrade() {
                Some(b) => {
                    b.set_fraction(fatto.load(std::sync::atomic::Ordering::Relaxed) as f64 / 100.0);
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            });
        }
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                super::anteprima::fotografa(&vm, &sock, &percorso);
                esecuzione::salva_stato_con(&sock, &file, &fatto)
            }).await.unwrap_or_else(|_| Err("errore interno".into()));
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

    /// «Mostra log...»: il visualizzatore sui registri di questa macchina.
    fn mostra_registri(self: &Rc<Self>) {
        if let Some(w) = self.registri.borrow().upgrade().filter(|w| w.is_visible()) {
            return w.present();
        }
        if let Some(app) = self.finestra.application() {
            super::preferenze::applica_scorciatoie_registri(&app, &config::Globale::carica().preferenze);
        }
        let Some(cartella) = esecuzione::file_registro(&self.percorso).parent().map(Path::to_path_buf) else { return };
        let w = super::registri::finestra(self.finestra.upcast_ref(), vec![(cartella, self.vm.borrow().nome.clone())], None, None);
        self.registri.replace(w.downgrade());
    }

    fn apri_gestore_file(self: &Rc<Self>) {
        if let Some((w, _)) = &*self.gestore_file.borrow() {
            return w.present();
        }
        let vm = self.vm.borrow();
        let titolo = format!("{} - {}", vm.nome, tr("Gestore file"));
        let f = super::gestore_file::finestra(self.finestra.upcast_ref(), &titolo, &vm.uuid, &self.qmp.with_file_name("qga.sock"));
        *self.gestore_file.borrow_mut() = Some(f);
    }

    fn informazioni(self: &Rc<Self>) {
        if let Some(w) = self.sessione.borrow().upgrade().filter(|w| w.is_visible()) {
            return w.present();
        }
        let (l, a) = self.schermo.dimensione_macchina();
        let g = self.clone();
        glib::spawn_future_local(async move {
            let cpu = qmp(&g.qmp, "query-cpus-fast", json!({})).await.ok().and_then(|v| v.as_array().map(|a| a.len())).unwrap_or(0);
            let ver = qmp(&g.qmp, "query-version", json!({})).await.ok().and_then(|v| Some(format!("{}.{}.{}", v["qemu"]["major"], v["qemu"]["minor"], v["qemu"]["micro"]))).unwrap_or_default();
            let vm = g.vm.borrow().clone();
            let dati = [
                ("Nome", vm.nome.clone()),
                ("Risoluzione", format!("{l}x{a}")),
                ("Processori", cpu.to_string()),
                ("Memoria di base", format!("{} MB", vm.sistema.memoria_mb)),
                ("Scheda grafica", vm.schermo.scheda.etichetta().to_string()),
                ("Motore", format!("QEMU {ver}")),
            ]
            .map(|(n, v)| (tr(n), v));
            let m = super::risorse::Macchina { uuid: vm.uuid.clone(), nome: vm.nome.clone(), cpu: vm.sistema.cpu, accesa: true };
            let w = super::risorse::finestra_sessione(g.finestra.upcast_ref(), m, &dati);
            g.sessione.replace(w.downgrade());
        });
    }
}

/// Finestrella con l'avanzamento di una copia e «Annulla».
pub fn finestra_avanzamento(padre: Option<&gtk::Window>, titolo: &str, av: &std::sync::Arc<trascina::Avanzamento>) -> gtk::Window {
    use std::sync::atomic::Ordering;
    let w = gtk::Window::builder().title(tr(titolo)).resizable(false).deletable(false).build();
    w.set_transient_for(padre);
    w.add_css_class("bisarca");
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.set_margin_top(16);
    b.set_margin_bottom(16);
    b.set_margin_start(16);
    b.set_margin_end(16);
    let barra = gtk::ProgressBar::new();
    barra.set_show_text(true);
    barra.set_width_request(360);
    b.append(&barra);
    let annulla = gtk::Button::with_mnemonic(&tr("A_nnulla"));
    annulla.set_halign(gtk::Align::End);
    b.append(&annulla);
    w.set_child(Some(&b));
    let a = av.clone();
    annulla.connect_clicked(move |p| {
        a.ferma.store(true, Ordering::Relaxed);
        p.set_sensitive(false);
    });
    let (a, debole) = (av.clone(), w.downgrade());
    glib::timeout_add_local(std::time::Duration::from_millis(150), move || {
        let Some(w) = debole.upgrade().filter(|w| w.application().is_some() || w.is_visible()) else { return glib::ControlFlow::Break };
        let (f, t) = (a.fatti.load(Ordering::Relaxed), a.totale.load(Ordering::Relaxed));
        if t > 0 {
            barra.set_fraction((f as f64 / t as f64).min(1.0));
            barra.set_text(Some(&format!("{} / {}", super::util::dimensione(f), super::util::dimensione(t))));
        }
        let _ = w;
        glib::ControlFlow::Continue
    });
    w.present();
    w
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
                l.set_text(&format!("Host+{}", l.text().replace('\u{232b}', "Backspace").replace('\u{2326}', "Canc").replace("Delete", "Canc")));
            }
        }
        scrivi_host(&c);
        f = c.next_sibling();
    }
}

#[cfg(test)]
mod test {
    /// Una chiave sbagliata lascia il comando senza scorciatoia (era successo a Host+Canc).
    #[test]
    fn scorciatoie_esistenti() {
        for (a, chiave) in super::AZIONI {
            assert!(crate::ui::scorciatoie::MACCHINA.iter().any(|(k, _, _)| k == chiave), "{a}: {chiave}");
        }
    }
}
