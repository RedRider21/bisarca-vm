// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Finestra «Importa applicazione virtuale» (File → Importa, Ctrl+I), come in
//! VirtualBox 7.2. In modalità Esperto una pagina con le sezioni Origine e
//! Impostazioni, in modalità Base due pagine con Indietro e Avanti. La tabella
//! mostra le macchine contenute: doppio clic, Invio o F2 cambiano un valore.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use gtk::prelude::*;
use gtk::{gio, glib};

use super::icone;
use super::impostazioni::campi::{casella, etichetta_campo, griglia, scelta_so, tendina, tendina_percorso};
use super::nuova_vm::pagina;
use super::util::tr;
use crate::clonazione::{CriterioMac, CRITERI_MAC};
use crate::config::Globale;
use crate::ovf::{self, Applicazione, Opzioni};
use crate::vm::{ControllerAudio, ModelloScheda, TipoBus, TipoDispositivo};

/// Quali righe facoltative ha una macchina, com'era all'apertura.
#[derive(Default, Clone)]
struct Presenti {
    ottico: bool,
    /// Spunta della riga DVD: senza, i lettori ottici non si importano.
    tieni_ottico: bool,
    usb: bool,
    audio: bool,
    schede: Vec<usize>,
}

/// Come si cambia un valore.
enum Modo {
    Fisso,
    Testo,
    TestoLungo,
    /// Famiglia, distribuzione e versione del sistema.
    Sistema,
    Numero(f64, f64, f64),
    Elenco(Vec<String>, usize),
}

/// Riceve il testo scritto, o il posto scelto nell'elenco.
type Applica = Rc<dyn Fn(&Rc<Procedura>, String, usize)>;

struct Procedura {
    finestra: gtk::Window,
    file: gtk::Entry,
    /// Il file già letto.
    letto: RefCell<String>,
    app: RefCell<Option<Applicazione>>,
    presenti: RefCell<Vec<Presenti>>,
    /// Nomi scelti per i dischi: (macchina, disco, nome).
    nomi: RefCell<Vec<(usize, usize, String)>>,
    tabella: gtk::ListBox,
    scorri: gtk::ScrolledWindow,
    editori: RefCell<Vec<Option<Rc<dyn Fn()>>>>,
    mac: gtk::DropDown,
    qcow2: gtk::CheckButton,
    extra: gtk::CheckButton,
    istantanee: gtk::CheckButton,
    avvisi: gtk::Label,
    riquadro_avvisi: gtk::Box,
    firma: gtk::Label,
    corpo: gtk::Widget,
    /// Esperto: le due sezioni.
    sezioni: Option<[gtk::Expander; 2]>,
    /// Base: le due pagine.
    pila: Option<gtk::Stack>,
    indietro: gtk::Button,
    avanti: gtk::Button,
    fine: gtk::Button,
    stato: gtk::Label,
    barra: gtk::ProgressBar,
    in_corso: Cell<bool>,
    ferma: Arc<AtomicBool>,
    importate: Rc<dyn Fn(String)>,
}

/// Apre la procedura, con `file` già scelto se viene dalla riga di comando.
/// `importate` riceve l'UUID dell'ultima macchina creata.
pub fn apri(padre: &gtk::Window, file: Option<PathBuf>, importate: Rc<dyn Fn(String)>) {
    let base = !super::modalita::esperto();
    let glob = Globale::carica();
    let finestra = gtk::Window::builder()
        .title(tr("Importa applicazione virtuale"))
        .transient_for(padre)
        .modal(true)
        .default_width(800)
        .default_height(if base { 560 } else { 500 })
        .build();
    finestra.add_css_class("bisarca");
    finestra.add_css_class("procedura");
    let rif = Rc::new(RefCell::new(Some(finestra.clone())));

    // ---------- Origine ----------
    let g1 = gtk::Grid::new();
    g1.set_column_spacing(6);
    g1.set_row_spacing(8);
    let spiega = |t: &str| {
        let l = gtk::Label::new(Some(&tr(t)));
        l.set_xalign(0.0);
        l.set_wrap(true);
        l.set_width_chars(60);
        l.set_max_width_chars(80);
        l
    };
    // le macchine del VirtualBox di questo computer, se ce ne sono
    let trovate = crate::vbox_file::registrate();
    let origini: &[&str] = if trovate.is_empty() { &["File system locale"] } else { &["File system locale", "VirtualBox su questo computer"] };
    let origine = tendina(origini, Some(0));
    origine.set_hexpand(true);
    origine.set_halign(gtk::Align::Fill);
    g1.attach(&etichetta_campo("Ori_gine", Some(&origine)), 0, 0, 1, 1);
    g1.attach(&origine, 1, 0, 2, 1);
    if base {
        g1.attach(&spiega("Scegli un file da cui importare l'applicazione virtuale. Bisarca VM importa i file in Open Virtualization Format (OVF e OVA), come quelli di VirtualBox e VMware, e le macchine di VirtualBox (.vbox), che restano come sono. Per continuare, seleziona il file da importare di seguito."), 0, 1, 3, 1);
    }
    let file_campo = gtk::Entry::new();
    file_campo.set_hexpand(true);
    file_campo.set_activates_default(false);
    let sfoglia = gtk::Button::new();
    sfoglia.set_child(Some(&icone::immagine("cartella", 16)));
    sfoglia.add_css_class("flat");
    sfoglia.set_tooltip_text(Some(&tr("Scegli il file di un'applicazione virtuale da importare...")));
    let etichetta_file = etichetta_campo("_File", Some(&file_campo));
    g1.attach(&etichetta_file, 0, 2, 1, 1);
    g1.attach(&file_campo, 1, 2, 1, 1);
    g1.attach(&sfoglia, 2, 2, 1, 1);
    let nomi: Vec<&str> = trovate.iter().map(|t| t.0.as_str()).collect();
    let macchina = gtk::DropDown::from_strings(&nomi);
    macchina.set_hexpand(true);
    let etichetta_macchina = etichetta_campo("_Macchina", Some(&macchina));
    g1.attach(&etichetta_macchina, 0, 3, 1, 1);
    g1.attach(&macchina, 1, 3, 2, 1);
    macchina.set_visible(false);
    etichetta_macchina.set_visible(false);
    {
        let scegli = {
            let (file_campo, origine, trovate) = (file_campo.clone(), origine.clone(), trovate.clone());
            move |m: &gtk::DropDown| {
                if let Some(t) = trovate.get(m.selected() as usize).filter(|_| origine.selected() == 1) {
                    file_campo.set_text(&t.1.to_string_lossy());
                }
            }
        };
        macchina.connect_selected_notify(scegli.clone());
        let (f, sf, ef) = (file_campo.clone(), sfoglia.clone(), etichetta_file.clone());
        let (m, em) = (macchina.clone(), etichetta_macchina.clone());
        origine.connect_selected_notify(move |o| {
            let sue = o.selected() == 1;
            f.set_visible(!sue);
            sf.set_visible(!sue);
            ef.set_visible(!sue);
            m.set_visible(sue);
            em.set_visible(sue);
            if sue { scegli(&m) } else { f.set_text("") }
        });
    }

    // ---------- Impostazioni ----------
    let tabella = gtk::ListBox::new();
    tabella.set_activate_on_single_click(false);
    let scorri = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).min_content_height(170).child(&tabella).build();
    scorri.add_css_class("tabella-importa");
    let g2 = gtk::Grid::new();
    g2.set_column_spacing(6);
    g2.set_row_spacing(6);
    let proc: Rc<RefCell<std::rc::Weak<Procedura>>> = Rc::new(RefCell::new(std::rc::Weak::new()));
    let predefinita = glob.cartella_macchine.to_string_lossy().into_owned();
    let cartella = {
        let proc = proc.clone();
        tendina_percorso(&predefinita, true, predefinita.clone(), rif, Rc::new(move |v| {
            if let Some(p) = proc.borrow().upgrade() {
                if let Some(a) = p.app.borrow_mut().as_mut() {
                    a.macchine.iter_mut().for_each(|m| m.cartella = PathBuf::from(&v));
                }
                p.ridisegna();
            }
        }))
    };
    g2.attach(&etichetta_campo("Cartella di base delle _macchine", Some(&cartella)), 0, 0, 1, 1);
    g2.attach(&cartella, 1, 0, 1, 1);
    let mac = tendina(&CRITERI_MAC, Some(1));
    mac.set_hexpand(true);
    mac.set_halign(gtk::Align::Fill);
    g2.attach(&etichetta_campo("Criterio in_dirizzi MAC", Some(&mac)), 0, 1, 1, 1);
    g2.attach(&mac, 1, 1, 1, 1);
    let qcow2 = casella("Importa _dischi fissi come QCOW2", true);
    qcow2.set_tooltip_text(Some(&tr("QCOW2 è il formato di QEMU, quello che Bisarca VM usa per i dischi nuovi. Senza questa spunta i dischi restano nel formato di partenza (VMDK, VDI...).")));
    let extra = casella("Importa dati _aggiuntivi", false);
    extra.set_tooltip_text(Some(&tr("Riprende anche le impostazioni della finestra della macchina salvate da VirtualBox (schermo intero, barre, scala).")));
    g2.attach(&etichetta_campo("Opzioni aggiuntive", None::<&gtk::Widget>), 0, 2, 1, 1);
    g2.attach(&qcow2, 1, 2, 1, 1);
    g2.attach(&extra, 1, 3, 1, 1);
    let istantanee = casella("Importa le _istantanee", true);
    istantanee.set_tooltip_text(Some(&tr("Riprende l'albero delle istantanee con i loro dischi. Senza questa spunta si importa solo la macchina com'è adesso, con ogni disco in un file solo.")));
    istantanee.set_visible(false);
    g2.attach(&istantanee, 1, 4, 1, 1);
    let avvisi = gtk::Label::new(None);
    avvisi.set_xalign(0.0);
    avvisi.set_yalign(0.0);
    avvisi.set_valign(gtk::Align::Start);
    avvisi.set_wrap(true);
    avvisi.set_selectable(true);
    avvisi.set_can_focus(false);
    let riquadro_avvisi = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let i = icone::immagine("avviso", 16);
    i.set_valign(gtk::Align::Start);
    riquadro_avvisi.append(&i);
    let sa = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(70).hexpand(true).child(&avvisi).build();
    riquadro_avvisi.append(&sa);
    riquadro_avvisi.set_visible(false);
    let firma = gtk::Label::new(None);
    firma.set_xalign(0.0);
    firma.set_visible(base);
    let c2 = gtk::Box::new(gtk::Orientation::Vertical, 6);
    c2.append(&scorri);
    c2.append(&g2);
    c2.append(&riquadro_avvisi);
    c2.append(&firma);
    c2.set_vexpand(true);

    // ---------- pagine o sezioni ----------
    let mut sezioni = None;
    let mut pila = None;
    let corpo: gtk::Widget = if base {
        let s = gtk::Stack::new();
        s.add_named(&pagina("Applicazione virtuale da importare", "Scegli la fonte da cui importare l'applicazione virtuale.", &g1), Some("origine"));
        s.add_named(&pagina("Impostazioni applicazione virtuale", "Queste sono le macchine virtuali contenute nell'applicazione virtuale con le impostazioni proposte per l'importazione in Bisarca VM. Puoi cambiare molte delle proprietà mostrate facendo un doppio clic sugli elementi e disabilitarne altre utilizzando le caselle di selezione che seguono.", &c2), Some("impostazioni"));
        pila = Some(s.clone());
        s.upcast()
    } else {
        let colonna = gtk::Box::new(gtk::Orientation::Vertical, 6);
        colonna.set_margin_start(10);
        colonna.set_margin_end(12);
        colonna.set_margin_top(12);
        colonna.set_margin_bottom(8);
        let sezione = |titolo: &str, contenuto: &gtk::Widget| {
            let e = gtk::Expander::new(Some(&tr(titolo)));
            e.add_css_class("sezione-procedura");
            let c = gtk::Box::new(gtk::Orientation::Vertical, 0);
            c.add_css_class("corpo-sezione-procedura");
            c.append(contenuto);
            e.set_child(Some(&c));
            colonna.append(&e);
            e
        };
        let e = [sezione("Origine", g1.upcast_ref()), sezione("Impostazioni", c2.upcast_ref())];
        e[0].set_expanded(true);
        // come VirtualBox: aperta una, si chiude l'altra
        for i in 0..2 {
            let altra = e[1 - i].clone();
            e[i].connect_expanded_notify(move |x| {
                if altra.is_expanded() == x.is_expanded() {
                    altra.set_expanded(!x.is_expanded());
                }
            });
        }
        sezioni = Some(e);
        colonna.upcast()
    };
    corpo.set_hexpand(true);
    corpo.set_vexpand(true);
    let illustrazione = gtk::Picture::new();
    illustrazione.set_paintable(icone::texture("importa-illustrazione", 500).as_ref());
    illustrazione.set_can_shrink(true);
    illustrazione.set_size_request(145, 440);
    illustrazione.set_valign(gtk::Align::Fill);
    let centro = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    centro.append(&illustrazione);
    centro.append(&corpo);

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
    let indietro = gtk::Button::with_mnemonic(&tr("_Indietro"));
    let avanti = gtk::Button::with_mnemonic(&tr("A_vanti"));
    let fine = gtk::Button::with_mnemonic(&tr("_Fine"));
    fine.add_css_class("predefinito");
    let annulla = gtk::Button::with_mnemonic(&tr("A_nnulla"));
    for b in [&indietro, &avanti, &fine, &annulla] {
        fondo.append(b);
    }
    indietro.set_visible(base);
    avanti.set_visible(base);
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    radice.append(&centro);
    radice.append(&fondo);
    finestra.set_child(Some(&radice));

    let p = Rc::new(Procedura {
        finestra: finestra.clone(),
        file: file_campo,
        letto: RefCell::new(String::new()),
        app: RefCell::new(None),
        presenti: RefCell::new(Vec::new()),
        nomi: RefCell::new(Vec::new()),
        tabella,
        scorri,
        editori: RefCell::new(Vec::new()),
        mac,
        qcow2,
        extra,
        istantanee,
        avvisi,
        riquadro_avvisi,
        firma,
        corpo,
        sezioni,
        pila,
        indietro,
        avanti,
        fine,
        stato,
        barra,
        in_corso: Cell::new(false),
        ferma: Arc::new(AtomicBool::new(false)),
        importate,
    });
    *proc.borrow_mut() = Rc::downgrade(&p);
    p.vai(false);

    // ---------- comandi ----------
    {
        let f = finestra.clone();
        aiuto.connect_clicked(move |_| crate::ui::finestra::apri_guida(&f, "importa"));
    }
    {
        let f = finestra.clone();
        annulla.connect_clicked(move |_| f.close());
    }
    {
        let p = p.clone();
        sfoglia.connect_clicked(move |_| p.scegli_file());
    }
    {
        let p2 = Rc::downgrade(&p);
        p.file.connect_changed(move |_| {
            if let Some(p) = p2.upgrade() {
                p.aggiorna_pulsanti();
            }
        });
        let p2 = Rc::downgrade(&p);
        p.file.connect_activate(move |_| {
            if let Some(p) = p2.upgrade() {
                p.leggi();
            }
        });
    }
    if let Some(s) = &p.sezioni {
        // aprire Impostazioni con un file nuovo lo legge
        let p2 = Rc::downgrade(&p);
        s[1].connect_expanded_notify(move |e| {
            if let Some(p) = p2.upgrade().filter(|p| e.is_expanded() && p.da_leggere()) {
                p.leggi();
            }
        });
    }
    {
        let p2 = Rc::downgrade(&p);
        p.avanti.connect_clicked(move |_| {
            if let Some(p) = p2.upgrade() {
                p.leggi();
            }
        });
        let p2 = Rc::downgrade(&p);
        p.indietro.connect_clicked(move |_| {
            if let Some(p) = p2.upgrade() {
                p.vai(false);
            }
        });
        let p2 = Rc::downgrade(&p);
        p.fine.connect_clicked(move |_| {
            let Some(p) = p2.upgrade() else { return };
            if p.da_leggere() {
                // prima si mostra che cosa si sta per importare
                p.leggi();
            } else {
                p.chiedi_licenze(0);
            }
        });
        let p2 = Rc::downgrade(&p);
        p.tabella.connect_row_activated(move |_, r| {
            if let Some(p) = p2.upgrade() {
                p.modifica(r.index() as usize);
            }
        });
    }
    {
        let tasti = gtk::EventControllerKey::new();
        let p2 = Rc::downgrade(&p);
        tasti.connect_key_pressed(move |_, k, _, _| {
            let Some(p) = p2.upgrade() else { return glib::Propagation::Proceed };
            match k {
                gtk::gdk::Key::F2 => {
                    if let Some(r) = p.tabella.selected_row() {
                        p.modifica(r.index() as usize);
                    }
                    glib::Propagation::Stop
                }
                gtk::gdk::Key::Escape => {
                    p.finestra.close();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        finestra.add_controller(tasti);
    }
    // la procedura vive quanto la finestra; chiusa a metà, si annulla
    finestra.connect_close_request({
        let p = p.clone();
        move |_| {
            if p.in_corso.get() {
                p.ferma.store(true, Ordering::Relaxed);
                p.stato.set_text(&tr("Annullamento..."));
                return glib::Propagation::Stop;
            }
            p.editori.borrow_mut().clear();
            glib::Propagation::Proceed
        }
    });
    finestra.present();
    p.file.grab_focus();
    if let Some(f) = file {
        p.file.set_text(&f.to_string_lossy());
        p.leggi();
    }
}

impl Procedura {
    fn da_leggere(&self) -> bool {
        self.app.borrow().is_none() || *self.letto.borrow() != self.file.text().trim()
    }

    fn pagina_impostazioni(&self) -> bool {
        self.pila.as_ref().is_some_and(|s| s.visible_child_name().as_deref() == Some("impostazioni"))
    }

    fn aggiorna_pulsanti(&self) {
        let c_e = !self.file.text().trim().is_empty() && !self.in_corso.get();
        let seconda = self.pagina_impostazioni();
        self.fine.set_visible(self.pila.is_none() || seconda);
        self.avanti.set_visible(self.pila.is_some() && !seconda);
        self.avanti.set_sensitive(c_e);
        self.indietro.set_sensitive(seconda && !self.in_corso.get());
        self.fine.set_sensitive(c_e);
        self.finestra.set_default_widget(Some(if self.fine.is_visible() { &self.fine } else { &self.avanti }));
    }

    /// Va alle impostazioni (o torna all'origine).
    fn vai(&self, impostazioni: bool) {
        if let Some(s) = &self.pila {
            s.set_visible_child_name(if impostazioni { "impostazioni" } else { "origine" });
        }
        if let Some(e) = &self.sezioni {
            e[impostazioni as usize].set_expanded(true);
        }
        self.aggiorna_pulsanti();
    }

    fn scegli_file(self: &Rc<Self>) {
        thread_local! {
            static SCELTA: RefCell<Option<gtk::FileChooserNative>> = const { RefCell::new(None) };
        }
        let d = gtk::FileChooserNative::new(Some(&tr("Seleziona un file da cui importare l'applicazione virtuale")), Some(&self.finestra), gtk::FileChooserAction::Open, Some(&tr("_Apri")), Some(&tr("_Annulla")));
        for (nome, schemi) in [("Applicazioni e macchine virtuali (*.ova, *.ovf, *.vbox)", &["*.ova", "*.ovf", "*.vbox", "*.OVA", "*.OVF"][..]), ("Open Virtualization Format (*.ova, *.ovf)", &["*.ova", "*.ovf", "*.OVA", "*.OVF"][..]), ("Macchine di VirtualBox (*.vbox)", &["*.vbox"][..]), ("Tutti i file", &["*"][..])] {
            let f = gtk::FileFilter::new();
            f.set_name(Some(&tr(nome)));
            schemi.iter().for_each(|s| f.add_pattern(s));
            d.add_filter(&f);
        }
        let p = self.clone();
        d.connect_response(move |d, r| {
            if let Some(f) = d.file().and_then(|f| f.path()).filter(|_| r == gtk::ResponseType::Accept) {
                p.file.set_text(&f.to_string_lossy());
                p.leggi();
            }
            SCELTA.with(|s| s.borrow_mut().take());
        });
        d.show();
        SCELTA.with(|s| *s.borrow_mut() = Some(d));
    }

    /// Legge il file scelto e passa alle impostazioni.
    fn leggi(self: &Rc<Self>) {
        let testo = self.file.text().trim().to_string();
        if testo.is_empty() {
            return self.vai(false);
        }
        if !self.da_leggere() {
            return self.vai(true);
        }
        match ovf::leggi(std::path::Path::new(&testo), &Globale::carica()) {
            Ok(a) => {
                *self.letto.borrow_mut() = testo;
                *self.presenti.borrow_mut() = a
                    .macchine
                    .iter()
                    .map(|m| {
                        let ottico = m.vm.archiviazione.iter().flat_map(|c| &c.dispositivi).any(|d| d.tipo == TipoDispositivo::LettoreOttico);
                        let schede = (0..m.vm.rete.len()).filter(|i| m.vm.rete[*i].abilitata).collect();
                        Presenti { ottico, tieni_ottico: ottico, usb: m.vm.usb.abilitato, audio: m.vm.audio.abilitato, schede }
                    })
                    .collect();
                self.nomi.borrow_mut().clear();
                self.avvisi.set_text(&a.avvisi.join("\n"));
                self.riquadro_avvisi.set_visible(!a.avvisi.is_empty());
                self.firma.set_text(&tr(if a.firmata {
                    "L'applicazione virtuale è firmata, ma Bisarca VM non verifica la firma: controlla solo che i file siano integri."
                } else {
                    "L'applicazione virtuale non è firmata"
                }));
                self.firma.set_visible((self.pila.is_some() || a.firmata) && !a.virtualbox);
                self.istantanee.set_visible(a.ha_istantanee());
                // la stessa macchina tiene i suoi indirizzi e il suo aspetto
                self.mac.set_selected(if a.virtualbox { 0 } else { 1 });
                self.extra.set_active(a.virtualbox);
                *self.app.borrow_mut() = Some(a);
                self.scorri.vadjustment().set_value(0.0);
                self.ridisegna();
                self.vai(true);
            }
            Err(e) => {
                self.app.borrow_mut().take();
                self.presenti.borrow_mut().clear();
                self.ridisegna();
                self.riquadro_avvisi.set_visible(false);
                self.vai(false);
                errore(&self.finestra, &format!("{}\n\n{}", tr(if testo.to_lowercase().ends_with(".vbox") { "Impossibile leggere la macchina di VirtualBox." } else { "Impossibile interpretare l'applicazione virtuale." }), maiuscola(&tr(&e))));
            }
        }
    }

    fn modifica(self: &Rc<Self>, riga: usize) {
        let e = self.editori.borrow().get(riga).cloned().flatten();
        if let Some(e) = e {
            e();
        }
    }

    /// Ricostruisce la tabella al prossimo giro (si può chiamare da un campo
    /// che sta per sparire).
    fn ridisegna(self: &Rc<Self>) {
        let p = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(p) = p.upgrade() {
                p.costruisci();
            }
        });
    }

    fn costruisci(self: &Rc<Self>) {
        let scelta = self.tabella.selected_row().map(|r| r.index());
        let posto = self.scorri.vadjustment().value();
        while let Some(r) = self.tabella.row_at_index(0) {
            self.tabella.remove(&r);
        }
        self.editori.borrow_mut().clear();
        let Some(app) = self.app.borrow().clone() else { return };
        let presenti = self.presenti.borrow().clone();
        for (k, m) in app.macchine.iter().enumerate() {
            let vm = &m.vm;
            let pr = &presenti[k];
            self.riga(0, "", &format!("{} {}", tr("Sistema virtuale"), k + 1), "", None, None, Modo::Fisso, Rc::new(|_, _, _| {}));
            // cambia la macchina k
            let cambia = |f: fn(&mut ovf::Macchina, String, usize)| -> Applica {
                Rc::new(move |p, t, i| {
                    if let Some(a) = p.app.borrow_mut().as_mut() {
                        f(&mut a.macchine[k], t, i);
                    }
                })
            };
            self.riga(1, "nuova", "Nome", &vm.nome, None, None, Modo::Testo, cambia(|m, t, _| m.vm.nome = t));
            for (nome, valore) in [("Prodotto", &m.prodotto), ("URL del prodotto", &m.indirizzo_prodotto), ("Venditore", &m.venditore), ("URL del venditore", &m.indirizzo_venditore), ("Versione", &m.versione)] {
                if !valore.is_empty() {
                    self.riga(1, "sez-descrizione", nome, valore, None, None, Modo::Fisso, Rc::new(|_, _, _| {}));
                }
            }
            self.riga(1, "sez-descrizione", "Descrizione", vm.descrizione.lines().next().unwrap_or(""), None, None, Modo::TestoLungo, {
                let applica = cambia(|m, t, _| m.vm.descrizione = t);
                applica
            });
            if !m.licenza.is_empty() {
                self.riga(1, "sez-descrizione", "Licenza", m.licenza.lines().next().unwrap_or(""), None, None, Modo::Fisso, Rc::new(|_, _, _| {}));
            }
            let t = vm.tipo();
            self.riga(1, "sez-generale", "Sistema operativo guest", t.descrizione, Some(t.icona), None, Modo::Sistema, cambia(|m, t, _| m.vm.tipo_so = t));
            self.riga(1, "sez-sistema", "CPU", &vm.sistema.cpu.to_string(), None, None, Modo::Numero(1.0, 255.0, 1.0), cambia(|m, t, _| m.vm.sistema.cpu = t.parse().unwrap_or(1)));
            self.riga(1, "ram", "RAM", &format!("{} MB", vm.sistema.memoria_mb), None, None, Modo::Numero(4.0, 4194304.0, 256.0), cambia(|m, t, _| m.vm.sistema.memoria_mb = t.parse().unwrap_or(1024)));
            if pr.ottico {
                let f: Rc<dyn Fn(&Rc<Self>, bool)> = Rc::new(move |p, si| p.presenti.borrow_mut()[k].tieni_ottico = si);
                self.riga(1, "cd", "DVD", "", None, Some((pr.tieni_ottico, f)), Modo::Fisso, Rc::new(|_, _, _| {}));
            }
            // spunta che cambia la macchina k
            let spunta = |si: bool, f: Rc<dyn Fn(&mut ovf::Macchina, bool)>| -> Spunta {
                Some((si, Rc::new(move |p: &Rc<Self>, si| {
                    if let Some(a) = p.app.borrow_mut().as_mut() {
                        f(&mut a.macchine[k], si);
                    }
                })))
            };
            if pr.usb {
                self.riga(1, "sez-usb", "Controller USB", "", None, spunta(vm.usb.abilitato, Rc::new(|m, si| m.vm.usb.abilitato = si)), Modo::Fisso, Rc::new(|_, _, _| {}));
            }
            if pr.audio {
                let c = ControllerAudio::TUTTI;
                self.riga(1, "sez-audio", "Scheda audio", vm.audio.controller.etichetta(), None, spunta(vm.audio.abilitato, Rc::new(|m, si| m.vm.audio.abilitato = si)), Modo::Elenco(c.iter().map(|x| x.etichetta().to_string()).collect(), c.iter().position(|x| *x == vm.audio.controller).unwrap_or(0)), cambia(|m, _, i| m.vm.audio.controller = ControllerAudio::TUTTI[i]));
            }
            for &n in &pr.schede {
                let c = ModelloScheda::TUTTI;
                self.riga(1, "sez-rete", "Scheda di rete", vm.rete[n].modello.etichetta(), None, spunta(vm.rete[n].abilitata, Rc::new(move |m, si| m.vm.rete[n].abilitata = si)), Modo::Elenco(c.iter().map(|x| x.etichetta().to_string()).collect(), c.iter().position(|x| *x == vm.rete[n].modello).unwrap_or(0)), Rc::new(move |p, _, i| {
                    if let Some(a) = p.app.borrow_mut().as_mut() {
                        a.macchine[k].vm.rete[n].modello = ModelloScheda::TUTTI[i];
                    }
                }));
            }
            for (n, c) in vm.archiviazione.iter().enumerate() {
                let modelli: &'static [&'static str] = match c.bus {
                    TipoBus::Ide => &["PIIX3", "PIIX4", "ICH6"],
                    TipoBus::Scsi => &["LsiLogic", "BusLogic"],
                    _ => &[],
                };
                let modo = match modelli.iter().position(|m| *m == c.modello) {
                    Some(i) => Modo::Elenco(modelli.iter().map(|m| m.to_string()).collect(), i),
                    None => Modo::Fisso,
                };
                self.riga(1, "controller", &format!("{} ({})", tr("Controller di archiviazione"), c.bus.etichetta()), &c.modello, None, None, modo, Rc::new(move |p, t, _| {
                    if let Some(a) = p.app.borrow_mut().as_mut() {
                        a.macchine[k].vm.archiviazione[n].modello = t;
                    }
                }));
                for d in &c.dispositivi {
                    let Some(i) = ovf::indice(d.supporto.as_deref()) else { continue };
                    let nome = self.nomi.borrow().iter().find(|x| x.0 == k && x.1 == i).map(|x| x.2.clone()).unwrap_or_else(|| app.nome_disco(i));
                    let (icona, testo) = if d.tipo == TipoDispositivo::DiscoFisso { ("disco", "Immagine disco virtuale") } else { ("cd", "Immagine disco ottico") };
                    self.riga(2, icona, testo, &nome, None, None, Modo::Testo, Rc::new(move |p, t, _| {
                        let mut v = p.nomi.borrow_mut();
                        v.retain(|x| (x.0, x.1) != (k, i));
                        if !t.trim().is_empty() {
                            v.push((k, i, t.trim().into()));
                        }
                    }));
                }
            }
            self.riga(1, "cartella", "Cartella di base", &m.cartella.to_string_lossy(), None, None, Modo::Testo, cambia(|m, t, _| {
                if !t.trim().is_empty() {
                    m.cartella = PathBuf::from(t.trim());
                }
            }));
            self.riga(1, "gruppi", "Gruppo primario", &vm.gruppo, None, None, Modo::Testo, cambia(|m, t, _| m.vm.gruppo = crate::gruppi::normalizza(&t)));
        }
        if let Some(r) = scelta.and_then(|i| self.tabella.row_at_index(i)) {
            self.tabella.select_row(Some(&r));
            r.grab_focus();
        }
        let a = self.scorri.vadjustment();
        glib::idle_add_local_once(move || a.set_value(posto));
    }

    #[allow(clippy::too_many_arguments)]
    fn riga(self: &Rc<Self>, livello: i32, icona: &str, nome: &str, valore: &str, icona_valore: Option<&str>, spunta: Spunta, modo: Modo, applica: Applica) {
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let sx = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        sx.set_margin_start(20 * livello);
        sx.set_size_request(270 - 20 * livello, -1);
        if !icona.is_empty() {
            sx.append(&icone::immagine(icona, 16));
        }
        let l = gtk::Label::new(Some(&tr(nome)));
        l.set_xalign(0.0);
        sx.append(&l);
        h.append(&sx);
        if let Some((si, f)) = spunta {
            let c = gtk::CheckButton::new();
            c.set_active(si);
            let p = Rc::downgrade(self);
            c.connect_toggled(move |c| {
                if let Some(p) = p.upgrade() {
                    f(&p, c.is_active());
                }
            });
            h.append(&c);
        }
        let v = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        v.set_hexpand(true);
        if let Some(i) = icona_valore {
            v.append(&icone::immagine(i, 16));
        }
        let lv = gtk::Label::new(Some(valore));
        lv.set_xalign(0.0);
        lv.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        v.append(&lv);
        h.append(&v);
        let r = gtk::ListBoxRow::new();
        r.set_child(Some(&h));
        let n = self.editori.borrow().len();
        if n % 2 == 1 {
            r.add_css_class("pari");
        }
        if livello == 0 {
            r.set_selectable(false);
        }
        self.tabella.append(&r);
        let editore: Option<Rc<dyn Fn()>> = match modo {
            Modo::Fisso => None,
            modo => {
                let (p, valore) = (Rc::downgrade(self), valore.to_string());
                Some(Rc::new(move || {
                    if let Some(p) = p.upgrade() {
                        p.apri_editore(&v, &valore, &modo, &applica);
                    }
                }))
            }
        };
        self.editori.borrow_mut().push(editore);
    }

    /// Mette il campo di modifica al posto del valore.
    fn apri_editore(self: &Rc<Self>, posto: &gtk::Box, valore: &str, modo: &Modo, applica: &Applica) {
        match modo {
            Modo::TestoLungo => return self.apri_descrizione(applica),
            Modo::Sistema => return self.apri_sistema(applica),
            _ => {}
        }
        let fatto = Rc::new(Cell::new(false));
        // vale una volta sola: Invio e la perdita del fuoco arrivano insieme
        let chiudi = {
            let (p, fatto, applica) = (Rc::downgrade(self), fatto.clone(), applica.clone());
            Rc::new(move |t: Option<(String, usize)>| {
                let Some(p) = p.upgrade().filter(|_| !fatto.replace(true)) else { return };
                if let Some((t, i)) = t {
                    applica(&p, t, i);
                }
                p.ridisegna();
            })
        };
        let campo: gtk::Widget = match modo {
            Modo::Numero(min, max, passo) => {
                let s = gtk::SpinButton::with_range(*min, *max, *passo);
                s.set_value(valore.split(' ').next().and_then(|x| x.parse().ok()).unwrap_or(*min));
                s.upcast()
            }
            Modo::Elenco(voci, i) => {
                let v: Vec<&str> = voci.iter().map(String::as_str).collect();
                let d = tendina(&v, Some(*i));
                let (c, voci) = (chiudi.clone(), voci.clone());
                d.connect_selected_notify(move |d| {
                    let i = d.selected() as usize;
                    c(voci.get(i).map(|t| (t.clone(), i)));
                });
                d.upcast()
            }
            _ => {
                let e = gtk::Entry::new();
                e.set_text(valore);
                let c = chiudi.clone();
                e.connect_activate(move |e| c(Some((e.text().to_string(), 0))));
                e.upcast()
            }
        };
        while let Some(w) = posto.first_child() {
            posto.remove(&w);
        }
        campo.set_hexpand(true);
        posto.append(&campo);
        let tasti = gtk::EventControllerKey::new();
        tasti.set_propagation_phase(gtk::PropagationPhase::Capture);
        let c = chiudi.clone();
        tasti.connect_key_pressed(move |t, k, _, _| {
            if k == gtk::gdk::Key::Escape {
                c(None);
                return glib::Propagation::Stop;
            }
            // SpinButton non segnala Invio in GTK 4.6
            if matches!(k, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter) {
                if let Some(s) = t.widget().and_downcast::<gtk::SpinButton>() {
                    s.update();
                    c(Some((s.value_as_int().to_string(), 0)));
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        campo.add_controller(tasti);
        let fuoco = gtk::EventControllerFocus::new();
        let elenco = matches!(modo, Modo::Elenco(..));
        fuoco.connect_leave(move |f| {
            // la tendina aperta prende il fuoco ma il campo resta
            if elenco {
                return;
            }
            let t = match f.widget() {
                Some(w) => match w.downcast::<gtk::SpinButton>() {
                    Ok(s) => {
                        s.update();
                        s.value_as_int().to_string()
                    }
                    Err(w) => w.downcast::<gtk::Entry>().map(|e| e.text().to_string()).unwrap_or_default(),
                },
                None => return,
            };
            chiudi(Some((t, 0)));
        });
        campo.add_controller(fuoco);
        campo.grab_focus();
        if elenco {
            // come VirtualBox: la tendina si apre subito
            campo.activate();
        }
    }

    /// La macchina a cui appartiene la riga scelta.
    fn macchina_scelta(&self) -> Option<usize> {
        let riga = self.tabella.selected_row()?.index();
        let titoli = (0..=riga).filter(|i| self.tabella.row_at_index(*i).is_some_and(|r| !r.is_selectable())).count();
        titoli.checked_sub(1)
    }

    /// Finestra con OK e Annulla per i valori che non stanno in una riga;
    /// `leggi` dà il valore scelto.
    fn dialogo(self: &Rc<Self>, titolo: &str, contenuto: &impl IsA<gtk::Widget>, alto: i32, leggi: impl Fn() -> String + 'static, applica: &Applica) {
        let d = gtk::Dialog::builder().title(tr(titolo)).transient_for(&self.finestra).modal(true).default_width(460).default_height(alto).build();
        d.add_css_class("bisarca");
        d.add_button(&tr("_Annulla"), gtk::ResponseType::Cancel);
        d.add_button(&tr("_OK"), gtk::ResponseType::Ok);
        let area = d.content_area();
        area.set_margin_top(10);
        area.set_margin_bottom(10);
        area.set_margin_start(10);
        area.set_margin_end(10);
        area.set_spacing(10);
        area.append(contenuto);
        let (p, applica) = (self.clone(), applica.clone());
        d.connect_response(move |d, r| {
            if r == gtk::ResponseType::Ok {
                applica(&p, leggi(), 0);
                p.ridisegna();
            }
            d.destroy();
        });
        d.present();
    }

    fn apri_descrizione(self: &Rc<Self>, applica: &Applica) {
        let Some(k) = self.macchina_scelta() else { return };
        let testo = self.app.borrow().as_ref().map(|a| a.macchine[k].vm.descrizione.clone()).unwrap_or_default();
        let t = gtk::TextView::new();
        t.set_wrap_mode(gtk::WrapMode::WordChar);
        t.buffer().set_text(&testo);
        let s = gtk::ScrolledWindow::builder().vexpand(true).has_frame(true).child(&t).build();
        self.dialogo("Descrizione", &s, 260, move || {
            let b = t.buffer();
            b.text(&b.start_iter(), &b.end_iter(), false).to_string()
        }, applica);
    }

    fn apri_sistema(self: &Rc<Self>, applica: &Applica) {
        let Some(k) = self.macchina_scelta() else { return };
        let id = self.app.borrow().as_ref().map(|a| a.macchine[k].vm.tipo_so.clone()).unwrap_or_default();
        let g = griglia();
        let scelto = Rc::new(RefCell::new(id.clone()));
        let s = scelto.clone();
        scelta_so(&g, 0, &id, Rc::new(move |t| *s.borrow_mut() = t.id.into()));
        self.dialogo("Sistema operativo guest", &g, 160, move || scelto.borrow().clone(), applica);
    }

    /// Una richiesta per ogni macchina con una licenza, poi l'importazione.
    fn chiedi_licenze(self: &Rc<Self>, da: usize) {
        let trovata = self.app.borrow().as_ref().and_then(|a| a.macchine.iter().enumerate().skip(da).find(|(_, m)| !m.licenza.is_empty()).map(|(i, m)| (i, m.vm.nome.clone(), m.licenza.clone())));
        let Some((i, nome, licenza)) = trovata else { return self.importa() };
        let d = gtk::Window::builder().title(tr("Accordo di licenza software")).transient_for(&self.finestra).modal(true).default_width(440).default_height(400).build();
        d.add_css_class("bisarca");
        let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
        b.set_margin_top(12);
        b.set_margin_bottom(12);
        b.set_margin_start(12);
        b.set_margin_end(12);
        let l = gtk::Label::new(None);
        l.set_markup(&format!(
            "<b>{}</b>\n\n{}",
            glib::markup_escape_text(&tr("Il sistema virtuale «%1» richiede l'accettazione dei termini e delle condizioni dell'accordo di licenza software mostrato in seguito.").replace("%1", &nome)),
            tr("Fai clic su <b>Accetto</b> per continuare o su <b>Non accetto</b> per annullare l'importazione.")
        ));
        l.set_wrap(true);
        l.set_xalign(0.0);
        l.set_width_chars(50);
        l.set_max_width_chars(60);
        b.append(&l);
        let t = gtk::TextView::new();
        t.set_editable(false);
        t.set_wrap_mode(gtk::WrapMode::WordChar);
        t.set_left_margin(4);
        t.buffer().set_text(&licenza);
        let s = gtk::ScrolledWindow::builder().vexpand(true).child(&t).has_frame(true).build();
        b.append(&s);
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let stampa = gtk::Button::with_mnemonic(&tr("_Stampa..."));
        let salva = gtk::Button::with_mnemonic(&tr("Sal_va..."));
        let no = gtk::Button::with_mnemonic(&tr("_Non accetto"));
        no.set_hexpand(true);
        no.set_halign(gtk::Align::End);
        let si = gtk::Button::with_mnemonic(&tr("_Accetto"));
        for x in [&stampa, &salva, &no, &si] {
            r.append(x);
        }
        b.append(&r);
        d.set_child(Some(&b));
        d.set_default_widget(Some(&si));
        {
            let d = d.clone();
            no.connect_clicked(move |_| d.destroy());
        }
        {
            let (d, p) = (d.clone(), self.clone());
            si.connect_clicked(move |_| {
                d.destroy();
                p.chiedi_licenze(i + 1);
            });
        }
        {
            let (d, t) = (d.clone(), licenza.clone());
            salva.connect_clicked(move |_| salva_testo(&d, &t));
        }
        {
            let d = d.clone();
            stampa.connect_clicked(move |_| stampa_testo(&d, &licenza));
        }
        d.present();
        si.grab_focus();
    }

    fn importa(self: &Rc<Self>) {
        let Some(app) = self.app.borrow().clone() else { return };
        let mut macchine = app.macchine.clone();
        for (m, pr) in macchine.iter_mut().zip(self.presenti.borrow().iter()) {
            if pr.ottico && !pr.tieni_ottico {
                m.vm.archiviazione.iter_mut().for_each(|c| c.dispositivi.retain(|d| d.tipo != TipoDispositivo::LettoreOttico));
                m.vm.archiviazione.retain(|c| c.bus != TipoBus::Ide || !c.dispositivi.is_empty());
            }
        }
        let op = Opzioni {
            mac: match self.mac.selected() {
                0 => CriterioMac::Tutti,
                2 => CriterioMac::Nuovi,
                _ => CriterioMac::SoloNat,
            },
            qcow2: self.qcow2.is_active(),
            dati_aggiuntivi: self.extra.is_active(),
            istantanee: self.istantanee.is_active(),
        };
        let piani = match app.prepara(&macchine, &self.nomi.borrow(), &op, &Globale::carica()) {
            Ok(p) => p,
            Err(e) => return errore(&self.finestra, &maiuscola(&tr(&e))),
        };
        self.ferma.store(false, Ordering::Relaxed);
        self.lavora(true);
        self.stato.set_text(&tr("Importazione in corso..."));
        self.barra.set_fraction(0.0);
        let avanzamento = Arc::new(Mutex::new(0.0f64));
        {
            let (a, p) = (avanzamento.clone(), Rc::downgrade(self));
            glib::timeout_add_local(std::time::Duration::from_millis(150), move || match p.upgrade().filter(|p| p.in_corso.get()) {
                Some(p) => {
                    p.barra.set_fraction(*a.lock().unwrap());
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            });
        }
        let (p, ferma, app2) = (self.clone(), self.ferma.clone(), app.clone());
        glib::spawn_future_local(async move {
            let (r, piani) = gio::spawn_blocking(move || (app.importa(&piani, &|x| *avanzamento.lock().unwrap() = x, &ferma), piani))
                .await
                .unwrap_or_else(|_| (Err("L'importazione si è interrotta.".into()), Vec::new()));
            let r = r.and_then(|_| {
                let mut g = Globale::carica();
                ovf::registra(&mut g, &piani, &app2);
                g.salva().map_err(|e| e.to_string())
            });
            p.lavora(false);
            p.stato.set_text("");
            match r {
                Ok(()) => {
                    p.finestra.close();
                    if let Some(x) = piani.last() {
                        (p.importate)(x.vm.uuid.clone());
                    }
                }
                Err(_) if p.ferma.load(Ordering::Relaxed) => {}
                Err(e) => errore(&p.finestra, &format!("{}\n\n{}", tr("Impossibile importare la macchina virtuale."), maiuscola(&tr(&e)))),
            }
        });
    }

    fn lavora(&self, si: bool) {
        self.in_corso.set(si);
        self.corpo.set_sensitive(!si);
        self.barra.set_visible(si);
        self.aggiorna_pulsanti();
    }
}

type Spunta = Option<(bool, Rc<dyn Fn(&Rc<Procedura>, bool)>)>;

pub(super) fn maiuscola(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|x| x.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn salva_testo(padre: &gtk::Window, testo: &str) {
    thread_local! {
        static SCELTA: RefCell<Option<gtk::FileChooserNative>> = const { RefCell::new(None) };
    }
    let d = gtk::FileChooserNative::new(Some(&tr("Salva la licenza")), Some(padre), gtk::FileChooserAction::Save, Some(&tr("_Salva")), Some(&tr("_Annulla")));
    d.set_current_name(&format!("{}.txt", tr("Licenza")));
    let (padre, testo) = (padre.clone(), testo.to_string());
    d.connect_response(move |d, r| {
        if let Some(f) = d.file().and_then(|f| f.path()).filter(|_| r == gtk::ResponseType::Accept) {
            if let Err(e) = std::fs::write(&f, &testo) {
                errore(&padre, &format!("{}: {e}", f.display()));
            }
        }
        SCELTA.with(|s| s.borrow_mut().take());
    });
    d.show();
    SCELTA.with(|s| *s.borrow_mut() = Some(d));
}

fn stampa_testo(padre: &gtk::Window, testo: &str) {
    let op = gtk::PrintOperation::new();
    op.set_job_name(&tr("Accordo di licenza software"));
    let pagine: Rc<RefCell<Vec<String>>> = Rc::default();
    let disposizione = |c: &gtk::PrintContext| {
        let l = c.create_pango_layout();
        l.set_font_description(Some(&gtk::pango::FontDescription::from_string("Sans 10")));
        l.set_width((c.width() * gtk::pango::SCALE as f64) as i32);
        l.set_wrap(gtk::pango::WrapMode::WordChar);
        l
    };
    {
        let (pagine, testo) = (pagine.clone(), testo.to_string());
        op.connect_begin_print(move |op, c| {
            let l = disposizione(c);
            l.set_text(&testo);
            // divide le righe già impaginate secondo l'altezza del foglio
            let mut v = vec![String::new()];
            let mut alto = 0;
            for r in l.lines_readonly() {
                let a = r.extents().1.height();
                if alto + a > (c.height() * gtk::pango::SCALE as f64) as i32 {
                    v.push(String::new());
                    alto = 0;
                }
                alto += a;
                let (i, n) = (r.start_index() as usize, r.length() as usize);
                v.last_mut().unwrap().push_str(testo[i..i + n].trim_end_matches('\n'));
                v.last_mut().unwrap().push('\n');
            }
            op.set_n_pages(v.len() as i32);
            *pagine.borrow_mut() = v;
        });
    }
    op.connect_draw_page(move |_, c, n| {
        let l = disposizione(c);
        l.set_text(pagine.borrow().get(n as usize).map(String::as_str).unwrap_or(""));
        // pangocairo è già fra le librerie di GTK
        unsafe extern "C" {
            fn pango_cairo_show_layout(cr: *mut gtk::cairo::ffi::cairo_t, l: *mut gtk::pango::ffi::PangoLayout);
        }
        let cr = c.cairo_context();
        unsafe { pango_cairo_show_layout(cr.to_raw_none(), glib::translate::ToGlibPtr::to_glib_none(&l).0) };
    });
    if let Err(e) = op.run(gtk::PrintOperationAction::PrintDialog, Some(padre)) {
        errore(padre, &e.to_string());
    }
}

pub(super) fn errore(padre: &gtk::Window, testo: &str) {
    let d = gtk::MessageDialog::new(Some(padre), gtk::DialogFlags::MODAL, gtk::MessageType::Error, gtk::ButtonsType::Ok, testo);
    d.connect_response(|d, _| d.close());
    d.present();
}
