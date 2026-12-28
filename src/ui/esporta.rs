// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Finestra «Esporta applicazione virtuale» (File → Esporta, Ctrl+E), come in
//! VirtualBox 7.2: Macchine virtuali, Impostazioni di formato, Impostazioni
//! dell'applicazione virtuale. In modalità Esperto sono tre sezioni di una
//! pagina, in modalità Base tre pagine con Indietro e Avanti.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use gtk::prelude::*;
use gtk::{gio, glib};

use super::icone;
use super::importa::{errore, maiuscola};
use super::impostazioni::campi::{casella, etichetta_campo, tendina};
use super::nuova_vm::pagina;
use super::util::tr;
use crate::cifratura::Chiavi;
use crate::config::Globale;
use crate::esporta::{self, CriterioMac, Formato, Macchina, Opzioni};
use crate::vm::StatoVm;

const FORMATI: [&str; 3] = ["Open Virtualization Format 0.9", "Open Virtualization Format 1.0", "Open Virtualization Format 2.0"];
const CRITERI: [&str; 3] = [
    "Rimuovi tutti gli indirizzi MAC delle schede di rete",
    "Includi solo gli indirizzi MAC delle schede di rete con NAT",
    "Includi tutti gli indirizzi MAC delle schede di rete",
];
const TITOLI: [(&str, &str); 3] = [
    ("Macchine virtuali", "Seleziona le macchine virtuali che dovrebbero essere aggiunte all'applicazione virtuale. Puoi selezionarne più di una. Nota che queste macchine devono essere spente prima che possano essere esportate."),
    ("Impostazioni di formato", "Scegli un nome file in cui esportare l'applicazione virtuale. Oltre a ciò puoi specificare una certa quantità di opzioni che influiscono sulla dimensione e sul contenuto dell'archivio risultante."),
    ("Impostazioni dell'applicazione virtuale", "Questa è una descrizione che sarà aggiunta all'applicazione virtuale. Puoi cambiarla facendo doppio clic sulle singole righe."),
];

type Campo = (&'static str, fn(&mut Macchina) -> &mut String, bool);
/// (nome, valore, su più righe)
const CAMPI: [Campo; 8] = [
    ("Nome", |m| &mut m.nome, false),
    ("Prodotto", |m| &mut m.prodotto, false),
    ("URL del prodotto", |m| &mut m.indirizzo_prodotto, false),
    ("Venditore", |m| &mut m.venditore, false),
    ("URL del venditore", |m| &mut m.indirizzo_venditore, false),
    ("Versione", |m| &mut m.versione, false),
    ("Descrizione", |m| &mut m.descrizione, true),
    ("Licenza", |m| &mut m.licenza, true),
];

struct Procedura {
    finestra: gtk::Window,
    macchine: RefCell<Vec<Macchina>>,
    elenco: gtk::ListBox,
    formato: gtk::DropDown,
    file: gtk::Entry,
    /// Il nome proposto: finché il campo lo contiene, segue le macchine scelte.
    proposto: RefCell<String>,
    mac: gtk::DropDown,
    manifesto: gtk::CheckButton,
    iso: gtk::CheckButton,
    tabella: gtk::ListBox,
    /// Per ogni riga della tabella: (macchina, campo).
    righe: RefCell<Vec<Option<(usize, usize)>>>,
    corpo: gtk::Widget,
    sezioni: Option<[gtk::Expander; 3]>,
    pila: Option<gtk::Stack>,
    indietro: gtk::Button,
    avanti: gtk::Button,
    fine: gtk::Button,
    stato: gtk::Label,
    barra: gtk::ProgressBar,
    in_corso: Cell<bool>,
    ferma: Arc<AtomicBool>,
}

/// Apre la procedura con le macchine `scelte` (UUID) già selezionate.
pub fn apri(padre: &gtk::Window, scelte: &[String]) {
    let base = !super::modalita::esperto();
    let macchine: Vec<Macchina> = Globale::carica()
        .carica_macchine()
        .into_iter()
        .map(|(percorso, vm)| Macchina { nome: vm.nome.clone(), descrizione: vm.descrizione.clone(), percorso, vm, ..Default::default() })
        .collect();
    let finestra = gtk::Window::builder()
        .title(tr("Esporta applicazione virtuale"))
        .transient_for(padre)
        .modal(true)
        .default_width(800)
        .default_height(if base { 560 } else { 500 })
        .build();
    finestra.add_css_class("bisarca");
    finestra.add_css_class("procedura");

    // ---------- Macchine virtuali ----------
    let elenco = gtk::ListBox::new();
    elenco.set_selection_mode(gtk::SelectionMode::Multiple);
    elenco.set_activate_on_single_click(false);
    for m in &macchine {
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        h.append(&icone::immagine(m.vm.tipo().icona, 22));
        let l = gtk::Label::new(Some(&m.nome));
        l.set_xalign(0.0);
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        h.append(&l);
        elenco.append(&h);
    }
    let vuoto = gtk::Label::new(Some(&tr("Non ci sono macchine virtuali.")));
    vuoto.set_margin_top(12);
    elenco.set_placeholder(Some(&vuoto));
    let c1 = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).min_content_height(190).child(&elenco).build();
    c1.add_css_class("tabella-importa");

    // ---------- Impostazioni di formato ----------
    let g = gtk::Grid::new();
    g.set_column_spacing(6);
    g.set_row_spacing(8);
    let formato = tendina(&FORMATI, Some(1));
    let file = gtk::Entry::new();
    file.set_hexpand(true);
    let sfoglia = gtk::Button::new();
    sfoglia.set_child(Some(&icone::immagine("cartella", 16)));
    sfoglia.add_css_class("flat");
    sfoglia.set_tooltip_text(Some(&tr("Scegli un file per esportare l'applicazione virtuale...")));
    let mac = tendina(&CRITERI, Some(1));
    for d in [&formato, &mac] {
        d.set_hexpand(true);
        d.set_halign(gtk::Align::Fill);
    }
    let manifesto = casella("Scrivi il file _Manifest", true);
    manifesto.set_tooltip_text(Some(&tr("Il file Manifest contiene le impronte degli altri file: importando si scopre se qualcuno è rovinato o cambiato.")));
    let iso = casella("_Includi i file immagine ISO", false);
    iso.set_tooltip_text(Some(&tr("Includi i file immagine ISO nell'archivio esportato delle MV.")));
    g.attach(&etichetta_campo("F_ormato", Some(&formato)), 0, 0, 1, 1);
    g.attach(&formato, 1, 0, 2, 1);
    g.attach(&etichetta_campo("_File", Some(&file)), 0, 1, 1, 1);
    g.attach(&file, 1, 1, 1, 1);
    g.attach(&sfoglia, 2, 1, 1, 1);
    g.attach(&etichetta_campo("Criterio in_dirizzi MAC", Some(&mac)), 0, 2, 1, 1);
    g.attach(&mac, 1, 2, 2, 1);
    g.attach(&etichetta_campo("In aggiunta", None::<&gtk::Widget>), 0, 3, 1, 1);
    g.attach(&manifesto, 1, 3, 2, 1);
    g.attach(&iso, 1, 4, 2, 1);
    if base {
        let l = gtk::Label::new(Some(&tr("Con l'estensione «ova» tutto finisce in un file solo. Con «ovf» la descrizione e i dischi restano file separati, nella stessa cartella.")));
        l.set_xalign(0.0);
        l.set_wrap(true);
        l.set_width_chars(60);
        l.set_max_width_chars(80);
        l.set_margin_top(8);
        g.attach(&l, 0, 5, 3, 1);
    }

    // ---------- Impostazioni dell'applicazione virtuale ----------
    let tabella = gtk::ListBox::new();
    tabella.set_activate_on_single_click(false);
    let c3 = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).min_content_height(230).child(&tabella).build();
    c3.add_css_class("tabella-importa");

    // ---------- pagine o sezioni ----------
    let contenuti: [&gtk::Widget; 3] = [c1.upcast_ref(), g.upcast_ref(), c3.upcast_ref()];
    let (mut sezioni, mut pila) = (None, None);
    let corpo: gtk::Widget = if base {
        let s = gtk::Stack::new();
        for (i, c) in contenuti.iter().enumerate() {
            s.add_named(&pagina(TITOLI[i].0, TITOLI[i].1, *c), Some(&i.to_string()));
        }
        pila = Some(s.clone());
        s.upcast()
    } else {
        let colonna = gtk::Box::new(gtk::Orientation::Vertical, 6);
        colonna.set_margin_start(10);
        colonna.set_margin_end(12);
        colonna.set_margin_top(12);
        colonna.set_margin_bottom(8);
        let e = [0, 1, 2].map(|i| {
            let e = gtk::Expander::new(Some(&tr(TITOLI[i].0)));
            e.add_css_class("sezione-procedura");
            let c = gtk::Box::new(gtk::Orientation::Vertical, 0);
            c.add_css_class("corpo-sezione-procedura");
            c.append(contenuti[i]);
            e.set_child(Some(&c));
            colonna.append(&e);
            e
        });
        // una sezione chiusa non deve prendersi spazio
        e.iter().for_each(|e| e.set_vexpand(false));
        e[0].set_expanded(true);
        e[0].set_vexpand(true);
        sezioni = Some(e);
        colonna.upcast()
    };
    corpo.set_hexpand(true);
    corpo.set_vexpand(true);
    let illustrazione = gtk::Picture::new();
    illustrazione.set_paintable(icone::texture("esporta-illustrazione", 500).as_ref());
    illustrazione.set_can_shrink(true);
    illustrazione.set_size_request(145, 440);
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
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    radice.append(&centro);
    radice.append(&fondo);
    finestra.set_child(Some(&radice));

    let p = Rc::new(Procedura {
        finestra: finestra.clone(),
        macchine: RefCell::new(macchine),
        elenco,
        formato,
        file,
        proposto: RefCell::new(String::new()),
        mac,
        manifesto,
        iso,
        tabella,
        righe: RefCell::new(Vec::new()),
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
    });
    for (i, m) in p.macchine.borrow().iter().enumerate() {
        if scelte.contains(&m.vm.uuid) {
            p.elenco.select_row(p.elenco.row_at_index(i as i32).as_ref());
        }
    }
    p.scelta_cambiata();

    // ---------- comandi ----------
    let debole = Rc::downgrade(&p);
    let con = move |f: fn(&Rc<Procedura>)| {
        let d = debole.clone();
        move || {
            if let Some(p) = d.upgrade() {
                f(&p);
            }
        }
    };
    {
        let f = finestra.clone();
        aiuto.connect_clicked(move |_| crate::ui::finestra::apri_guida(&f, "esporta"));
        let f = finestra.clone();
        annulla.connect_clicked(move |_| f.close());
    }
    let f = con(|p| p.scelta_cambiata());
    p.elenco.connect_selected_rows_changed(move |_| f());
    let f = con(|p| p.vai(1));
    p.elenco.connect_row_activated(move |_, _| f());
    let f = con(|p| p.aggiorna_pulsanti());
    p.file.connect_changed(move |_| f());
    let f = con(|p| p.vai(2));
    p.file.connect_activate(move |_| f());
    let f = con(|p| p.scegli_file());
    sfoglia.connect_clicked(move |_| f());
    let f = con(|p| p.vai(p.pagina() + 1));
    p.avanti.connect_clicked(move |_| f());
    let f = con(|p| p.vai(p.pagina().saturating_sub(1)));
    p.indietro.connect_clicked(move |_| f());
    let f = con(|p| p.conferma());
    p.fine.connect_clicked(move |_| f());
    {
        let d = Rc::downgrade(&p);
        p.tabella.connect_row_activated(move |_, r| {
            if let Some(p) = d.upgrade() {
                p.modifica(r.index() as usize);
            }
        });
    }
    if let Some(s) = &p.sezioni {
        // come VirtualBox: una sola aperta alla volta
        for i in 0..3 {
            let altre: Vec<gtk::Expander> = (0..3).filter(|j| *j != i).map(|j| s[j].clone()).collect();
            s[i].connect_expanded_notify(move |e| {
                e.set_vexpand(e.is_expanded() && i != 1);
                if e.is_expanded() {
                    altre.iter().for_each(|a| a.set_expanded(false));
                } else if altre.iter().all(|a| !a.is_expanded()) {
                    e.set_expanded(true);
                }
            });
        }
    }
    {
        let tasti = gtk::EventControllerKey::new();
        let d = Rc::downgrade(&p);
        tasti.connect_key_pressed(move |_, k, _, _| {
            let Some(p) = d.upgrade() else { return glib::Propagation::Proceed };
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
        let p = RefCell::new(Some(p.clone()));
        move |_| {
            if let Some(p) = p.borrow().as_ref().filter(|p| p.in_corso.get()) {
                p.ferma.store(true, Ordering::Relaxed);
                p.stato.set_text(&tr("Annullamento..."));
                return glib::Propagation::Stop;
            }
            p.borrow_mut().take();
            glib::Propagation::Proceed
        }
    });
    finestra.present();
    match p.elenco.selected_rows().first() {
        Some(r) => r.grab_focus(),
        None => p.elenco.grab_focus(),
    };
}

/// La cartella Documenti, o la home.
fn cartella_predefinita() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Documents).filter(|d| d.is_dir()).unwrap_or_else(glib::home_dir)
}

impl Procedura {
    fn scelte(&self) -> Vec<usize> {
        self.elenco.selected_rows().iter().map(|r| r.index() as usize).collect()
    }

    fn scelta_cambiata(self: &Rc<Self>) {
        let scelte = self.scelte();
        let nome = match scelte[..] {
            [i] => crate::ovf::nome_pulito(&self.macchine.borrow()[i].nome),
            _ => tr("Applicazione"),
        };
        let adesso = self.file.text().to_string();
        if adesso.is_empty() || adesso == *self.proposto.borrow() {
            let nuovo = cartella_predefinita().join(format!("{nome}.ova")).to_string_lossy().into_owned();
            *self.proposto.borrow_mut() = nuovo.clone();
            self.file.set_text(&nuovo);
        }
        self.costruisci();
        self.aggiorna_pulsanti();
    }

    fn pagina(&self) -> usize {
        match (&self.pila, &self.sezioni) {
            (Some(s), _) => s.visible_child_name().and_then(|n| n.parse().ok()).unwrap_or(0),
            (_, Some(e)) => e.iter().position(|e| e.is_expanded()).unwrap_or(0),
            _ => 0,
        }
    }

    fn vai(&self, n: usize) {
        let n = n.min(2);
        if n > 0 && self.scelte().is_empty() {
            return;
        }
        if let Some(s) = &self.pila {
            s.set_visible_child_name(&n.to_string());
        }
        if let Some(e) = &self.sezioni {
            e[n].set_expanded(true);
        }
        if n == 1 {
            self.file.grab_focus();
        }
        self.aggiorna_pulsanti();
    }

    fn aggiorna_pulsanti(&self) {
        let libera = !self.in_corso.get();
        let (base, n) = (self.pila.is_some(), self.pagina());
        let pronta = libera && !self.scelte().is_empty();
        let col_file = pronta && !self.file.text().trim().is_empty();
        self.indietro.set_visible(base);
        self.avanti.set_visible(base && n < 2);
        self.fine.set_visible(!base || n == 2);
        self.indietro.set_sensitive(libera && n > 0);
        self.avanti.set_sensitive(if n == 0 { pronta } else { col_file });
        self.fine.set_sensitive(col_file);
        self.finestra.set_default_widget(Some(if self.fine.is_visible() { &self.fine } else { &self.avanti }));
    }

    fn scegli_file(self: &Rc<Self>) {
        thread_local! {
            static SCELTA: RefCell<Option<gtk::FileChooserNative>> = const { RefCell::new(None) };
        }
        let d = gtk::FileChooserNative::new(Some(&tr("Scegli un file con il quale esportare l'applicazione virtuale")), Some(&self.finestra), gtk::FileChooserAction::Save, Some(&tr("_Salva")), Some(&tr("_Annulla")));
        for (nome, schema) in [("Archivio Open Virtualization Format (*.ova)", "*.ova"), ("Open Virtualization Format (*.ovf)", "*.ovf")] {
            let f = gtk::FileFilter::new();
            f.set_name(Some(&tr(nome)));
            f.add_pattern(schema);
            d.add_filter(&f);
        }
        let adesso = PathBuf::from(self.file.text().trim());
        if let Some(c) = adesso.parent().filter(|c| c.is_dir()) {
            let _ = d.set_current_folder(Some(&gio::File::for_path(c)));
        }
        d.set_current_name(&adesso.file_name().unwrap_or_default().to_string_lossy());
        let p = self.clone();
        d.connect_response(move |d, r| {
            if let Some(mut f) = d.file().and_then(|f| f.path()).filter(|_| r == gtk::ResponseType::Accept) {
                if f.extension().is_none_or(|e| !e.eq_ignore_ascii_case("ova") && !e.eq_ignore_ascii_case("ovf")) {
                    let ovf = d.filter().and_then(|f| f.name()).is_some_and(|n| n.contains("*.ovf"));
                    f.as_mut_os_string().push(if ovf { ".ovf" } else { ".ova" });
                }
                p.file.set_text(&f.to_string_lossy());
            }
            SCELTA.with(|s| s.borrow_mut().take());
        });
        d.show();
        SCELTA.with(|s| *s.borrow_mut() = Some(d));
    }

    // ------------------------------------------------------------- tabella

    fn costruisci(&self) {
        let scelta = self.tabella.selected_row().map(|r| r.index());
        while let Some(r) = self.tabella.row_at_index(0) {
            self.tabella.remove(&r);
        }
        let mut righe = Vec::new();
        for (n, k) in self.scelte().into_iter().enumerate() {
            self.riga(0, &format!("{} {}", tr("Sistema virtuale"), n + 1), "", righe.len());
            righe.push(None);
            for (c, (nome, valore, _)) in CAMPI.iter().enumerate() {
                let v = valore(&mut self.macchine.borrow_mut()[k]).lines().next().unwrap_or("").to_string();
                self.riga(1, &tr(nome), &v, righe.len());
                righe.push(Some((k, c)));
            }
        }
        *self.righe.borrow_mut() = righe;
        if let Some(r) = scelta.and_then(|i| self.tabella.row_at_index(i)) {
            self.tabella.select_row(Some(&r));
        }
    }

    fn riga(&self, livello: i32, nome: &str, valore: &str, n: usize) {
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let sx = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        sx.set_margin_start(20 * livello);
        sx.set_size_request(270 - 20 * livello, -1);
        if livello > 0 {
            sx.append(&icone::immagine(if nome == tr("Nome") { "nuova" } else { "sez-descrizione" }, 16));
        }
        let l = gtk::Label::new(Some(nome));
        l.set_xalign(0.0);
        sx.append(&l);
        h.append(&sx);
        let v = gtk::Label::new(Some(valore));
        v.set_xalign(0.0);
        v.set_hexpand(true);
        v.set_ellipsize(gtk::pango::EllipsizeMode::End);
        h.append(&v);
        let r = gtk::ListBoxRow::new();
        r.set_child(Some(&h));
        if n % 2 == 1 {
            r.add_css_class("pari");
        }
        r.set_selectable(livello > 0);
        self.tabella.append(&r);
    }

    /// Doppio clic, Invio o F2: il campo prende il posto del valore.
    fn modifica(self: &Rc<Self>, riga: usize) {
        let Some((k, c)) = self.righe.borrow().get(riga).copied().flatten() else { return };
        let (nome, campo, lungo) = CAMPI[c];
        let valore = campo(&mut self.macchine.borrow_mut()[k]).clone();
        if lungo {
            return self.testo_lungo(nome, &valore, k, c);
        }
        let Some(posto) = self.tabella.row_at_index(riga as i32).and_then(|r| r.child()).and_downcast::<gtk::Box>() else { return };
        let Some(vecchio) = posto.last_child().filter(|w| w.is::<gtk::Label>()) else { return };
        posto.remove(&vecchio);
        let e = gtk::Entry::new();
        e.set_text(&valore);
        e.set_hexpand(true);
        posto.append(&e);
        let fatto = Rc::new(Cell::new(false));
        // vale una volta sola: Invio e la perdita del fuoco arrivano insieme
        let chiudi = {
            let p = Rc::downgrade(self);
            Rc::new(move |t: Option<String>| {
                let Some(p) = p.upgrade().filter(|_| !fatto.replace(true)) else { return };
                if let Some(t) = t {
                    *campo(&mut p.macchine.borrow_mut()[k]) = t;
                }
                // il campo sta per sparire: la tabella si rifà al prossimo giro
                glib::idle_add_local_once(move || {
                    p.costruisci();
                    if let Some(r) = p.tabella.row_at_index(riga as i32) {
                        r.grab_focus();
                    }
                });
            })
        };
        let f = chiudi.clone();
        e.connect_activate(move |e| f(Some(e.text().into())));
        let tasti = gtk::EventControllerKey::new();
        tasti.set_propagation_phase(gtk::PropagationPhase::Capture);
        let f = chiudi.clone();
        tasti.connect_key_pressed(move |_, k, _, _| {
            if k == gtk::gdk::Key::Escape {
                f(None);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        e.add_controller(tasti);
        let fuoco = gtk::EventControllerFocus::new();
        let e2 = e.downgrade();
        fuoco.connect_leave(move |_| chiudi(e2.upgrade().map(|e| e.text().into())));
        e.add_controller(fuoco);
        e.grab_focus();
    }

    fn testo_lungo(self: &Rc<Self>, nome: &str, valore: &str, k: usize, c: usize) {
        let t = gtk::TextView::new();
        t.set_wrap_mode(gtk::WrapMode::WordChar);
        t.buffer().set_text(valore);
        let s = gtk::ScrolledWindow::builder().vexpand(true).has_frame(true).child(&t).build();
        let d = gtk::Dialog::builder().title(tr(nome)).transient_for(&self.finestra).modal(true).default_width(460).default_height(300).build();
        d.add_css_class("bisarca");
        d.add_button(&tr("_Annulla"), gtk::ResponseType::Cancel);
        d.add_button(&tr("_OK"), gtk::ResponseType::Ok);
        let area = d.content_area();
        area.set_margin_top(10);
        area.set_margin_bottom(10);
        area.set_margin_start(10);
        area.set_margin_end(10);
        area.set_spacing(10);
        area.append(&s);
        let p = self.clone();
        d.connect_response(move |d, r| {
            if r == gtk::ResponseType::Ok {
                let b = t.buffer();
                *CAMPI[c].1(&mut p.macchine.borrow_mut()[k]) = b.text(&b.start_iter(), &b.end_iter(), false).into();
                p.costruisci();
            }
            d.destroy();
        });
        d.present();
    }

    // --------------------------------------------------------- esportazione

    /// Le domande prima di cominciare: stati salvati, file che c'è già,
    /// avvisi, password dei dischi cifrati.
    fn conferma(self: &Rc<Self>) {
        // lo stato può essere cambiato da quando la finestra è aperta
        let adesso = Globale::carica().carica_macchine();
        let mut macchine = Vec::new();
        for k in self.scelte() {
            let mut m = self.macchine.borrow()[k].clone();
            match adesso.iter().find(|(_, v)| v.uuid == m.vm.uuid) {
                Some((percorso, vm)) => (m.percorso, m.vm) = (percorso.clone(), vm.clone()),
                None => return errore(&self.finestra, &tr("La macchina «%1» non c'è più.").replace("%1", &m.nome)),
            }
            macchine.push(m);
        }
        let op = Opzioni {
            file: PathBuf::from(self.file.text().trim()),
            formato: [Formato::Ovf09, Formato::Ovf10, Formato::Ovf20][self.formato.selected().min(2) as usize],
            mac: [CriterioMac::Nessuno, CriterioMac::SoloNat, CriterioMac::Tutti][self.mac.selected().min(2) as usize],
            manifesto: self.manifesto.is_active(),
            iso: self.iso.is_active(),
        };
        let piano = match esporta::prepara(&macchine, &op) {
            Ok(p) => p,
            Err(e) => return errore(&self.finestra, &maiuscola(&tr(&e))),
        };
        let mut domande = Vec::new();
        let salvate: Vec<String> = macchine.iter().filter(|m| m.vm.stato == StatoVm::Salvata).map(|m| m.nome.clone()).collect();
        if !salvate.is_empty() {
            domande.push(format!(
                "{} <b>{}</b>\n\n{}",
                tr("Le seguenti macchine virtuali sono attualmente in uno stato salvato:"),
                glib::markup_escape_text(&salvate.join(", ")),
                tr("Se continui, nell'applicazione virtuale lo stato di esecuzione sarà scartato: sarà come se fosse mancata la corrente. Le macchine qui restano come sono.")
            ));
        }
        if !piano.avvisi.is_empty() {
            domande.push(glib::markup_escape_text(&piano.avvisi.join("\n\n")).to_string());
        }
        if op.file.exists() {
            domande.push(tr("Il file <b>%1</b> esiste già. Vuoi sostituirlo?").replace("%1", &glib::markup_escape_text(&op.file.file_name().unwrap_or_default().to_string_lossy())));
        }
        let da_aprire = esporta::da_aprire(&macchine);
        let nome = macchine[0].nome.clone();
        let p = self.clone();
        self.domanda(domande, Box::new(move || {
            let p2 = p.clone();
            super::password::chiedi(&p.finestra, &nome, da_aprire, move |chiavi| p2.esporta(piano, chiavi));
        }));
    }

    fn domanda(self: &Rc<Self>, mut domande: Vec<String>, poi: Box<dyn FnOnce()>) {
        if domande.is_empty() {
            return poi();
        }
        let testo = domande.remove(0);
        let d = gtk::MessageDialog::new(Some(&self.finestra), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, "");
        d.set_markup(&testo);
        d.add_button(&tr("_Annulla"), gtk::ResponseType::Cancel);
        d.add_button(&tr("_Continua"), gtk::ResponseType::Accept);
        d.set_default_response(gtk::ResponseType::Accept);
        let resto = Cell::new(Some((self.clone(), domande, poi)));
        d.connect_response(move |d, r| {
            // chiudere la finestra manda un'altra risposta: conta la prima
            let Some((p, domande, poi)) = resto.take() else { return };
            d.close();
            if r == gtk::ResponseType::Accept {
                p.domanda(domande, poi);
            }
        });
        d.present();
    }

    fn esporta(self: &Rc<Self>, piano: esporta::Piano, chiavi: Chiavi) {
        self.ferma.store(false, Ordering::Relaxed);
        self.lavora(true);
        self.stato.set_text(&tr("Esportazione in corso..."));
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
        let (p, ferma) = (self.clone(), self.ferma.clone());
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || piano.esegui(&chiavi, &|x| *avanzamento.lock().unwrap() = x, &ferma)).await.unwrap_or_else(|_| Err("L'esportazione si è interrotta.".into()));
            p.lavora(false);
            p.stato.set_text("");
            match r {
                Ok(()) => p.finestra.close(),
                Err(_) if p.ferma.load(Ordering::Relaxed) => {}
                Err(e) => errore(&p.finestra, &format!("{}\n\n{}", tr("Impossibile esportare la macchina virtuale."), maiuscola(&tr(&e)))),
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
