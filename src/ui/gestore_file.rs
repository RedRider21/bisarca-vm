// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Gestore file: a sinistra i file del computer, a destra quelli della
//! macchina, come in VirtualBox 7.2. Sta nella scheda del gestore e nella
//! finestra «Gestore file...» della macchina; il motore è `crate::gestore_file`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::icone;
use super::util::{dimensione, etichetta, proteggi_campo, tr};
use crate::gestore_file::{self as motore, Lato, Ospite, Voce};
use crate::trascina::Avanzamento;

type Esito<T> = Result<T, String>;

/// Lavoro lungo fuori dal thread grafico.
async fn fuori<T: Send + 'static>(f: impl FnOnce() -> Esito<T> + Send + 'static) -> Esito<T> {
    gio::spawn_blocking(f).await.unwrap_or_else(|_| Err("errore interno".into()))
}

struct Riquadro {
    ospite: bool,
    /// None: macchina spenta o sessione non aperta.
    lato: RefCell<Option<Lato>>,
    cartella: RefCell<PathBuf>,
    storia: RefCell<Vec<PathBuf>>,
    passo: Cell<usize>,
    /// Le risposte arrivate dopo un'altra richiesta si buttano.
    richiesta: Cell<u32>,
    modello: gio::ListStore,
    filtro: gtk::CustomFilter,
    selezione: gtk::MultiSelection,
    vista: gtk::ColumnView,
    scorri: gtk::ScrolledWindow,
    percorso: gtk::ComboBoxText,
    azioni: gio::SimpleActionGroup,
    girella: gtk::Spinner,
    radice: gtk::Box,
}

pub struct GestoreFile {
    pub radice: gtk::Box,
    pc: Rc<Riquadro>,
    ospite: Rc<Riquadro>,
    /// Macchina mostrata: uuid e socket dell'agente (None se spenta).
    macchina: RefCell<Option<(String, Option<PathBuf>)>>,
    sessioni: RefCell<HashMap<String, Arc<Ospite>>>,
    /// Copiati o tagliati: da quale riquadro, macchina, percorsi, se tagliati.
    tenuti: RefCell<Option<(bool, String, Vec<PathBuf>, bool)>>,
    nascosti: Rc<Cell<bool>>,
    leggibili: Rc<Cell<bool>>,
    conferma: Cell<bool>,
    verso_ospite: gtk::Button,
    verso_pc: gtk::Button,
    utente: gtk::Entry,
    apri: gtk::Button,
    avviso: gtk::Label,
    operazioni: gtk::Box,
    riga_operazioni: gtk::ScrolledWindow,
    registro: gtk::TextView,
}

/// Azioni dei riquadri: nome, icona, testo; "" = separatore.
const AZIONI: [(&str, &str, &str); 17] = [
    ("indietro", "file-indietro", "Vai indietro"),
    ("avanti", "file-avanti", "Vai avanti"),
    ("su", "su", "Sali di un livello alla cartella superiore"),
    ("casa", "file-casa", "Vai alla cartella home"),
    ("aggiorna", "file-aggiorna", "Aggiorna"),
    ("", "", ""),
    ("elimina", "elimina", "Elimina gli oggetti selezionati"),
    ("rinomina", "modifica", "Rinomina l'oggetto selezionato"),
    ("nuova", "file-nuova-cartella", "Crea nuova cartella"),
    ("", "", ""),
    ("copia", "file-copia", "Copia gli oggetti selezionati"),
    ("taglia", "file-taglia", "Taglia gli oggetti selezionati"),
    ("incolla", "file-incolla", "Incolla gli oggetti copiati/tagliati"),
    ("", "", ""),
    ("tutto", "file-tutto", "Seleziona tutto"),
    ("inverti", "file-inverti", "Inverti selezione"),
    ("proprieta", "proprieta", "Mostra le proprietà degli oggetti selezionati"),
];

fn data(secondi: i64) -> String {
    glib::DateTime::from_unix_local(secondi).and_then(|d| d.format("%d.%m.%Y %H:%M:%S")).map(|s| s.to_string()).unwrap_or_default()
}

fn permessi(v: &Voce) -> String {
    let m = v.permessi;
    let mut s = String::from(if v.collegamento.is_some() { "l" } else if v.cartella { "d" } else { "-" });
    for i in (0..3).rev() {
        for (b, c) in [(4, 'r'), (2, 'w'), (1, 'x')] {
            s.push(if m >> (i * 3) & b != 0 { c } else { '-' });
        }
    }
    s
}

fn voce(o: &glib::Object) -> Option<Voce> {
    o.downcast_ref::<glib::BoxedAnyObject>().map(|b| b.borrow::<Voce>().clone())
}

impl Riquadro {
    fn nuovo(ospite: bool, nascosti: &Rc<Cell<bool>>, leggibili: &Rc<Cell<bool>>) -> Rc<Riquadro> {
        let modello = gio::ListStore::new::<glib::BoxedAnyObject>();
        let n = nascosti.clone();
        let filtro = gtk::CustomFilter::new(move |o| n.get() || voce(o).is_some_and(|v| !v.nascosta()));
        let filtrati = gtk::FilterListModel::new(Some(modello.clone()), Some(filtro.clone()));
        let vista = gtk::ColumnView::new(None::<gtk::MultiSelection>);
        type Chiave = fn(&Voce, &Voce) -> std::cmp::Ordering;
        type Testo = Box<dyn Fn(&Voce) -> String>;
        let l = leggibili.clone();
        let colonne: [(&str, i32, Chiave, Testo); 5] = [
            ("Nome", 190, |a, b| a.nome.to_string_lossy().to_lowercase().cmp(&b.nome.to_string_lossy().to_lowercase()), Box::new(|v| v.nome.to_string_lossy().into_owned())),
            ("Dimensione", 95, |a, b| a.byte.cmp(&b.byte), Box::new(move |v| if l.get() { dimensione(v.byte) } else { v.byte.to_string() })),
            ("Cambia orario", 145, |a, b| a.data.cmp(&b.data), Box::new(|v| if v.data == 0 { String::new() } else { data(v.data) })),
            ("Proprietario", 90, |a, b| a.proprietario.cmp(&b.proprietario), Box::new(|v| v.proprietario.clone())),
            ("Permessi", 90, |a, b| a.permessi.cmp(&b.permessi), Box::new(permessi)),
        ];
        for (i, (nome, largo, chiave, testo)) in colonne.into_iter().enumerate() {
            let f = gtk::SignalListItemFactory::new();
            let v = vista.downgrade();
            f.connect_setup(move |_, li| {
                let li = li.downcast_ref::<gtk::ListItem>().unwrap();
                let b = gtk::Box::new(gtk::Orientation::Horizontal, 5);
                if i == 0 {
                    let im = gtk::Image::new();
                    im.set_pixel_size(16);
                    b.append(&im);
                }
                let t = gtk::Label::new(None);
                t.set_xalign(0.0);
                t.set_ellipsize(gtk::pango::EllipsizeMode::End);
                t.set_hexpand(true);
                b.append(&t);
                li.set_child(Some(&b));
                // premere una voce non selezionata la seleziona subito: il menu e il
                // trascinamento devono riguardare quella (GTK aspetta il rilascio)
                let g = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
                let (li, v) = (li.downgrade(), v.clone());
                g.connect_pressed(move |g, _, _, _| {
                    let (Some(li), Some(v)) = (li.upgrade(), v.upgrade()) else { return };
                    let piu = g.current_event_state().intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK);
                    if !li.is_selected() && !piu {
                        if let Some(m) = v.model() {
                            m.select_item(li.position(), true);
                        }
                    }
                });
                b.add_controller(g);
            });
            f.connect_bind(move |_, li| {
                let li = li.downcast_ref::<gtk::ListItem>().unwrap();
                let (Some(v), Some(b)) = (li.item().as_ref().and_then(voce), li.child()) else { return };
                if i == 0 {
                    if let Some(im) = b.first_child().and_downcast::<gtk::Image>() {
                        let n = match (v.cartella, v.collegamento.is_some()) {
                            (true, false) => "cartella",
                            (true, true) => "file-cartella-link",
                            (false, false) => "file-documento",
                            (false, true) => "file-documento-link",
                        };
                        im.set_paintable(icone::texture(n, 16).as_ref());
                    }
                }
                if let Some(t) = b.last_child().and_downcast::<gtk::Label>() {
                    t.set_text(&testo(&v));
                }
            });
            let c = gtk::ColumnViewColumn::new(Some(&tr(nome)), Some(f));
            c.set_fixed_width(largo);
            c.set_resizable(true);
            c.set_sorter(Some(&gtk::CustomSorter::new(move |a, b| match (voce(a), voce(b)) {
                (Some(a), Some(b)) => chiave(&a, &b).into(),
                _ => gtk::Ordering::Equal,
            })));
            vista.append_column(&c);
            if i == 0 {
                vista.sort_by_column(Some(&c), gtk::SortType::Ascending);
            }
        }
        // le cartelle restano sempre in cima
        let ordine = gtk::MultiSorter::new();
        ordine.append(gtk::CustomSorter::new(|a, b| voce(b).is_some_and(|v| v.cartella).cmp(&voce(a).is_some_and(|v| v.cartella)).into()));
        if let Some(s) = vista.sorter() {
            ordine.append(s);
        }
        let selezione = gtk::MultiSelection::new(Some(gtk::SortListModel::new(Some(filtrati), Some(ordine))));
        vista.set_model(Some(&selezione));
        vista.set_show_row_separators(false);
        vista.add_css_class("data-table");

        let azioni = gio::SimpleActionGroup::new();
        let barra = gtk::Box::new(gtk::Orientation::Horizontal, 1);
        for (nome, icona, testo) in AZIONI {
            if nome.is_empty() {
                barra.append(&gtk::Separator::new(gtk::Orientation::Vertical));
                continue;
            }
            azioni.add_action(&gio::SimpleAction::new(nome, None));
            let b = gtk::Button::new();
            b.set_child(Some(&icone::immagine(icona, 20)));
            b.set_tooltip_text(Some(&tr(testo)));
            b.add_css_class("flat");
            b.set_action_name(Some(&format!("file.{nome}")));
            barra.append(&b);
        }
        let girella = gtk::Spinner::new();
        barra.append(&girella);
        // se la barra non ci sta tutta, a destra compare «»» col resto, come in VirtualBox
        let scorri_barra = gtk::ScrolledWindow::builder().child(&barra).hexpand(true).vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).build();
        let altro = gtk::MenuButton::builder().child(&gtk::Label::new(Some("»"))).has_frame(false).menu_model(&menu_azioni()).opacity(0.0).sensitive(false).build();
        altro.set_tooltip_text(Some(&tr("Altre operazioni")));
        let a = altro.downgrade();
        scorri_barra.hadjustment().connect_changed(move |h| {
            if let Some(a) = a.upgrade() {
                let taglia = h.upper() > h.page_size() + 1.0;
                a.set_opacity(if taglia { 1.0 } else { 0.0 });
                a.set_sensitive(taglia);
            }
        });
        let barra_s = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        barra_s.append(&scorri_barra);
        barra_s.append(&altro);

        let riga = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        riga.append(&etichetta(&tr(if ospite { "File system del guest:" } else { "File system dell'host:" })));
        let percorso = gtk::ComboBoxText::with_entry();
        percorso.set_hexpand(true);
        riga.append(&percorso);

        let scorri = gtk::ScrolledWindow::builder().child(&vista).vexpand(true).hexpand(true).has_frame(true).focusable(true).build();
        let radice = gtk::Box::new(gtk::Orientation::Vertical, 3);
        radice.append(&barra_s);
        radice.append(&riga);
        radice.append(&scorri);
        radice.set_size_request(220, -1);
        radice.insert_action_group("file", Some(&azioni));
        Rc::new(Riquadro {
            ospite,
            lato: RefCell::new(None),
            cartella: Default::default(),
            storia: Default::default(),
            passo: Cell::new(0),
            richiesta: Cell::new(0),
            modello,
            filtro,
            selezione,
            vista,
            scorri,
            percorso,
            azioni,
            girella,
            radice,
        })
    }

    fn campo(&self) -> gtk::Entry {
        self.percorso.child().and_downcast::<gtk::Entry>().expect("casella con campo")
    }

    fn scelte(&self) -> Vec<Voce> {
        let b = self.selezione.selection();
        (0..b.size()).filter_map(|i| self.selezione.item(b.nth(i as u32)).as_ref().and_then(voce)).collect()
    }

    /// Percorsi completi delle voci scelte.
    fn percorsi(&self) -> Vec<PathBuf> {
        let l = self.lato.borrow();
        let Some(l) = l.as_ref() else { return Vec::new() };
        self.scelte().iter().map(|v| l.unisci(&self.cartella.borrow(), &v.nome)).collect()
    }

    fn abilita(&self, nome: &str, si: bool) {
        if let Some(a) = self.azioni.lookup_action(nome).and_downcast::<gio::SimpleAction>() {
            a.set_enabled(si);
        }
    }
}

impl GestoreFile {
    pub fn nuovo() -> Rc<GestoreFile> {
        let (nascosti, leggibili) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(false)));
        let pc = Riquadro::nuovo(false, &nascosti, &leggibili);
        let ospite = Riquadro::nuovo(true, &nascosti, &leggibili);
        *pc.lato.borrow_mut() = Some(Lato::Computer);

        let radice = gtk::Box::new(gtk::Orientation::Vertical, 4);
        radice.add_css_class("gestore-file");
        for m in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
            m(radice.upcast_ref(), 4);
        }

        let mezzo = gtk::Box::new(gtk::Orientation::Vertical, 6);
        mezzo.set_valign(gtk::Align::Center);
        let freccia = |icona: &str, testo: &str| {
            let b = gtk::Button::new();
            b.set_child(Some(&icone::immagine(icona, 24)));
            b.set_tooltip_text(Some(&tr(testo)));
            b.add_css_class("flat");
            b.set_sensitive(false);
            mezzo.append(&b);
            b
        };
        let verso_pc = freccia("file-indietro", "Copia gli oggetti selezionati da guest a host");
        let verso_ospite = freccia("file-avanti", "Copia gli oggetti selezionati da host a guest");

        let sessione = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let utente = gtk::Entry::builder().placeholder_text(tr("Nome utente")).hexpand(true).build();
        utente.set_tooltip_text(Some(&tr("Utente del sistema ospite coi cui permessi si lavora. Vuoto = chi ha aperto la sessione grafica.")));
        proteggi_campo(&utente);
        let apri = gtk::Button::with_label(&tr("Apri sessione"));
        sessione.append(&utente);
        sessione.append(&apri);
        let avviso = gtk::Label::new(None);
        avviso.set_wrap(true);
        avviso.set_xalign(0.0);
        ospite.radice.append(&avviso);
        ospite.radice.append(&sessione);

        let destra = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        destra.append(&mezzo);
        ospite.radice.set_hexpand(true);
        destra.append(&ospite.radice);
        let due = gtk::Paned::new(gtk::Orientation::Horizontal);
        due.set_start_child(Some(&pc.radice));
        due.set_end_child(Some(&destra));
        due.set_shrink_start_child(false);
        due.set_shrink_end_child(false);
        due.set_vexpand(true);

        let operazioni = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let riga_operazioni = gtk::ScrolledWindow::builder().child(&operazioni).has_frame(true).min_content_height(80).visible(false).build();
        let registro = gtk::TextView::builder().editable(false).monospace(true).build();
        let riga_registro = gtk::ScrolledWindow::builder().child(&registro).has_frame(true).min_content_height(90).visible(false).build();

        // pannelli, come i pulsanti Preferenze, Operazioni e Log di VirtualBox
        let pannelli = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let pref = gtk::MenuButton::builder().label(tr("Preferenze")).direction(gtk::ArrowType::Up).build();
        pannelli.append(&pref);
        for (nome, w) in [("Operazioni", &riga_operazioni), ("Log", &riga_registro)] {
            let b = gtk::ToggleButton::with_label(&tr(nome));
            b.bind_property("active", w, "visible").bidirectional().build();
            pannelli.append(&b);
        }
        radice.append(&due);
        radice.append(&riga_operazioni);
        radice.append(&riga_registro);
        radice.append(&pannelli);

        let g = Rc::new(GestoreFile {
            radice,
            pc,
            ospite,
            macchina: RefCell::new(None),
            sessioni: Default::default(),
            tenuti: RefCell::new(None),
            nascosti,
            leggibili,
            conferma: Cell::new(true),
            verso_ospite,
            verso_pc,
            utente,
            apri,
            avviso,
            operazioni,
            riga_operazioni,
            registro,
        });
        g.collega(&pref);
        g.aggiorna_pulsanti();
        g.mostra_stato_sessione();
        g
    }

    fn collega(self: &Rc<Self>, pref: &gtk::MenuButton) {
        let scelte = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let spunta = |testo: &str, valore: bool, f: Box<dyn Fn(&Rc<GestoreFile>, bool)>| {
            let c = gtk::CheckButton::with_label(&tr(testo));
            c.set_active(valore);
            let g = Rc::downgrade(self);
            c.connect_toggled(move |c| {
                if let Some(g) = g.upgrade() {
                    f(&g, c.is_active());
                }
            });
            scelte.append(&c);
        };
        spunta("Mostra oggetti nascosti", true, Box::new(|g, v| {
            g.nascosti.set(v);
            g.pc.filtro.changed(gtk::FilterChange::Different);
            g.ospite.filtro.changed(gtk::FilterChange::Different);
        }));
        spunta("Mostra dimensioni leggibili", false, Box::new(|g, v| {
            g.leggibili.set(v);
            for r in [&g.pc, &g.ospite] {
                r.modello.items_changed(0, r.modello.n_items(), r.modello.n_items());
            }
        }));
        spunta("Chiedi prima di eliminare", true, Box::new(|g, v| g.conferma.set(v)));
        pref.set_popover(Some(&gtk::Popover::builder().child(&scelte).build()));

        for r in [self.pc.clone(), self.ospite.clone()] {
            for (nome, _, _) in AZIONI.iter().filter(|a| !a.0.is_empty()) {
                let Some(a) = r.azioni.lookup_action(nome).and_downcast::<gio::SimpleAction>() else { continue };
                let (g, r) = (Rc::downgrade(self), Rc::downgrade(&r));
                a.connect_activate(move |_, _| {
                    if let (Some(g), Some(r)) = (g.upgrade(), r.upgrade()) {
                        g.azione(&r, nome);
                    }
                });
            }
            let (g, q) = (Rc::downgrade(self), Rc::downgrade(&r));
            r.vista.connect_activate(move |_, i| {
                let (Some(g), Some(r)) = (g.upgrade(), q.upgrade()) else { return };
                let Some(v) = r.selezione.item(i).as_ref().and_then(voce).filter(|v| v.cartella) else { return };
                let p = r.lato.borrow().as_ref().map(|l| l.unisci(&r.cartella.borrow(), &v.nome));
                if let Some(p) = p {
                    g.vai(&r, p, true);
                }
            });
            let g = Rc::downgrade(self);
            r.selezione.connect_selection_changed(move |_, _, _| {
                if let Some(g) = g.upgrade() {
                    g.aggiorna_pulsanti();
                }
            });
            // percorso scritto a mano o scelto fra quelli visitati
            let campo = r.campo();
            proteggi_campo(&campo);
            let (g, q) = (Rc::downgrade(self), Rc::downgrade(&r));
            let vai = Rc::new(move |t: String| {
                if let (Some(g), Some(r)) = (g.upgrade(), q.upgrade()) {
                    if Path::new(&t) != *r.cartella.borrow() {
                        g.vai(&r, t.into(), true);
                    }
                }
            });
            let v = vai.clone();
            campo.connect_activate(move |c| v(c.text().to_string()));
            r.percorso.connect_changed(move |c| {
                if c.active().is_some() {
                    vai(c.active_text().unwrap_or_default().to_string());
                }
            });
            // scorciatoie: Ctrl+A, C, X e V del programma cedono il passo
            proteggi_campo(&r.scorri);
            let k = gtk::EventControllerKey::new();
            k.set_propagation_phase(gtk::PropagationPhase::Capture);
            let q = Rc::downgrade(&r);
            k.connect_key_pressed(move |_, t, _, m| {
                let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
                let nome = match t.to_lower() {
                    gdk::Key::a if ctrl => "tutto",
                    gdk::Key::c if ctrl => "copia",
                    gdk::Key::x if ctrl => "taglia",
                    gdk::Key::v if ctrl => "incolla",
                    gdk::Key::Delete => "elimina",
                    gdk::Key::F2 => "rinomina",
                    gdk::Key::F5 => "aggiorna",
                    gdk::Key::BackSpace => "su",
                    _ => return glib::Propagation::Proceed,
                };
                if let Some(r) = q.upgrade() {
                    r.azioni.activate_action(nome, None);
                }
                glib::Propagation::Stop
            });
            r.scorri.add_controller(k);
            // un clic nel vuoto toglie la selezione e dà il fuoco anche a una cartella vuota
            let c = gtk::GestureClick::new();
            let q = Rc::downgrade(&r);
            c.connect_pressed(move |_, _, x, y| {
                let Some(r) = q.upgrade() else { return };
                let mut w = r.scorri.pick(x, y, gtk::PickFlags::DEFAULT);
                while let Some(v) = w {
                    if ["row", "header", "scrollbar"].contains(&v.css_name().as_str()) {
                        return;
                    }
                    w = v.parent();
                }
                r.selezione.unselect_all();
                r.scorri.grab_focus();
            });
            r.scorri.add_controller(c);
            // menu del tasto destro
            let c = gtk::GestureClick::builder().button(3).build();
            let q = Rc::downgrade(&r);
            c.connect_released(move |_, _, x, y| {
                if let Some(r) = q.upgrade() {
                    r.menu(x, y);
                }
            });
            r.vista.add_controller(c);
            self.trascinamento(&r);
        }

        for (b, da_ospite) in [(&self.verso_pc, true), (&self.verso_ospite, false)] {
            let g = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(g) = g.upgrade() {
                    let v = if da_ospite { &g.ospite } else { &g.pc }.percorsi();
                    let dest = if da_ospite { &g.pc } else { &g.ospite }.cartella.borrow().clone();
                    g.porta(da_ospite, v, dest);
                }
            });
        }
        let g = Rc::downgrade(self);
        let apri = move || {
            if let Some(g) = g.upgrade() {
                g.apri_o_chiudi_sessione();
            }
        };
        let a = apri.clone();
        self.apri.connect_clicked(move |_| a());
        self.utente.connect_activate(move |_| apri());
        self.radice.connect_map({
            let g = Rc::downgrade(self);
            move |_| {
                if let Some(g) = g.upgrade().filter(|g| g.pc.storia.borrow().is_empty()) {
                    g.vai(&g.pc, Lato::Computer.casa(), true);
                }
            }
        });
    }

    /// Da un riquadro all'altro col mouse; nella macchina anche i file presi
    /// da un altro programma.
    fn trascinamento(self: &Rc<Self>, r: &Rc<Riquadro>) {
        const MIO: &str = "bisarca-gestore-file:";
        let sorgente = gtk::DragSource::new();
        let q = Rc::downgrade(r);
        sorgente.connect_prepare(move |_, _, _| {
            let r = q.upgrade()?;
            (!r.percorsi().is_empty()).then(|| gdk::ContentProvider::for_value(&format!("{MIO}{}", r.ospite).to_value()))
        });
        r.vista.add_controller(sorgente);
        let arrivo = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY);
        arrivo.set_types(&[gdk::FileList::static_type(), String::static_type()]);
        let (g, q) = (Rc::downgrade(self), Rc::downgrade(r));
        arrivo.connect_drop(move |_, v, _, _| {
            let (Some(g), Some(r)) = (g.upgrade(), q.upgrade()) else { return false };
            if r.lato.borrow().is_none() {
                return false;
            }
            let dest = r.cartella.borrow().clone();
            if let Ok(f) = v.get::<gdk::FileList>() {
                let v: Vec<PathBuf> = f.files().iter().filter_map(|f| f.path()).collect();
                if r.ospite && !v.is_empty() {
                    g.porta(false, v, dest);
                    return true;
                }
            } else if v.get::<String>().is_ok_and(|t| t == format!("{MIO}{}", !r.ospite)) {
                let da = if r.ospite { &g.pc } else { &g.ospite };
                g.porta(!r.ospite, da.percorsi(), dest);
                return true;
            }
            false
        });
        r.vista.add_controller(arrivo);
    }

    // ------------------------------------------------------------ macchina e sessione

    /// Macchina da mostrare; `qga` c'è solo se è accesa.
    pub fn imposta_macchina(self: &Rc<Self>, macchina: Option<(String, Option<PathBuf>)>) {
        if *self.macchina.borrow() == macchina {
            return;
        }
        if let Some((u, None)) = &macchina {
            self.sessioni.borrow_mut().remove(u);
        }
        *self.macchina.borrow_mut() = macchina;
        self.usa_sessione();
    }

    fn usa_sessione(self: &Rc<Self>) {
        let s = self.macchina.borrow().as_ref().and_then(|(u, _)| self.sessioni.borrow().get(u).cloned());
        let r = &self.ospite;
        r.richiesta.set(r.richiesta.get() + 1);
        r.girella.stop();
        r.modello.remove_all();
        r.percorso.remove_all();
        r.campo().set_text("");
        r.storia.borrow_mut().clear();
        r.passo.set(0);
        r.cartella.take();
        let casa = s.as_ref().map(|s| s.casa.clone());
        *r.lato.borrow_mut() = s.map(Lato::Ospite);
        self.mostra_stato_sessione();
        self.aggiorna_pulsanti();
        if let Some(c) = casa {
            self.vai(r, c, true);
        }
    }

    fn mostra_stato_sessione(&self) {
        let accesa = self.macchina.borrow().as_ref().is_some_and(|m| m.1.is_some());
        let sessione = match self.ospite.lato.borrow().as_ref() {
            Some(Lato::Ospite(o)) => Some(o.utente.clone()),
            _ => None,
        };
        self.apri.set_label(&tr(if sessione.is_some() { "Chiudi sessione" } else { "Apri sessione" }));
        self.apri.set_sensitive(accesa);
        self.utente.set_sensitive(accesa && sessione.is_none());
        if let Some(u) = &sessione {
            self.utente.set_text(u);
        }
        self.avviso.remove_css_class("errore");
        self.avviso.set_text(&match (accesa, sessione) {
            (false, _) => tr("Per vedere i suoi file la macchina deve essere accesa."),
            (true, None) => tr("Apri una sessione: nella macchina serve l'agente QEMU (qemu-guest-agent)."),
            (true, Some(_)) => String::new(),
        });
        self.avviso.set_visible(!self.avviso.text().is_empty());
    }

    fn apri_o_chiudi_sessione(self: &Rc<Self>) {
        let Some((uuid, Some(qga))) = self.macchina.borrow().clone() else { return };
        if self.sessioni.borrow_mut().remove(&uuid).is_some() {
            self.scrivi_log("Sessione chiusa");
            return self.usa_sessione();
        }
        let (g, utente) = (self.clone(), self.utente.text().trim().to_string());
        self.apri.set_sensitive(false);
        self.ospite.girella.start();
        glib::spawn_future_local(async move {
            let r = fuori(move || Ospite::apri(&qga, &utente)).await;
            g.ospite.girella.stop();
            // nel frattempo si può aver scelto un'altra macchina, o questa si è spenta
            let ancora = g.macchina.borrow().as_ref().is_some_and(|(u, q)| *u == uuid && q.is_some());
            match r {
                Ok(o) => {
                    g.scrivi_log(&format!("Sessione aperta come «{}»", o.utente));
                    g.sessioni.borrow_mut().insert(uuid, Arc::new(o));
                    if ancora {
                        g.usa_sessione();
                    }
                }
                Err(e) => {
                    g.scrivi_log(&format!("Errore: {e}"));
                    g.mostra_stato_sessione();
                    if ancora {
                        g.avviso.add_css_class("errore");
                        g.avviso.set_text(&e);
                        g.avviso.set_visible(true);
                    }
                }
            }
        });
    }

    // ------------------------------------------------------------ navigazione

    fn vai(self: &Rc<Self>, r: &Rc<Riquadro>, p: PathBuf, in_storia: bool) {
        let Some(l) = r.lato.borrow().clone() else { return };
        let n = r.richiesta.get() + 1;
        r.richiesta.set(n);
        r.girella.start();
        let (g, r) = (self.clone(), r.clone());
        glib::spawn_future_local(async move {
            let q = p.clone();
            let esito = fuori(move || l.elenca(&q)).await;
            if r.richiesta.get() != n {
                return;
            }
            r.girella.stop();
            match esito {
                Ok(v) => {
                    let v: Vec<glib::BoxedAnyObject> = v.into_iter().map(glib::BoxedAnyObject::new).collect();
                    r.modello.splice(0, r.modello.n_items(), &v);
                    let cambiata = *r.cartella.borrow() != p;
                    if cambiata {
                        r.selezione.unselect_all();
                        r.scorri.vadjustment().set_value(0.0);
                    }
                    *r.cartella.borrow_mut() = p.clone();
                    if in_storia && (cambiata || r.storia.borrow().is_empty()) {
                        let mut s = r.storia.borrow_mut();
                        if !s.is_empty() {
                            s.truncate(r.passo.get() + 1);
                        }
                        s.push(p);
                        r.passo.set(s.len() - 1);
                    }
                }
                Err(e) => {
                    g.scrivi_log(&format!("Errore: {e}"));
                    g.messaggio(&e);
                }
            }
            r.percorso.remove_all();
            let mut gia = Vec::new();
            for p in r.storia.borrow().iter().rev() {
                let t = p.to_string_lossy().into_owned();
                if !gia.contains(&t) && gia.len() < 20 {
                    r.percorso.append_text(&t);
                    gia.push(t);
                }
            }
            r.campo().set_text(&r.cartella.borrow().to_string_lossy());
            g.aggiorna_pulsanti();
        });
    }

    fn rileggi(self: &Rc<Self>, r: &Rc<Riquadro>) {
        if r.lato.borrow().is_some() {
            let c = r.cartella.borrow().clone();
            self.vai(r, c, false);
        }
    }

    fn aggiorna_pulsanti(&self) {
        for r in [&self.pc, &self.ospite] {
            let (vivo, n) = (r.lato.borrow().is_some(), r.selezione.selection().size());
            let sopra = r.lato.borrow().as_ref().and_then(|l| l.sopra(&r.cartella.borrow())).is_some();
            r.abilita("indietro", vivo && r.passo.get() > 0);
            r.abilita("avanti", vivo && r.passo.get() + 1 < r.storia.borrow().len());
            r.abilita("su", vivo && sopra);
            for a in ["casa", "aggiorna", "nuova", "tutto", "inverti"] {
                r.abilita(a, vivo);
            }
            for a in ["elimina", "copia", "taglia", "proprieta"] {
                r.abilita(a, vivo && n > 0);
            }
            r.abilita("rinomina", vivo && n == 1);
            let qui = self.tenuti.borrow().as_ref().is_some_and(|t| t.0 == r.ospite && (!r.ospite || self.uuid() == t.1));
            let di_la = self.tenuti.borrow().as_ref().is_some_and(|t| t.0 != r.ospite);
            r.abilita("incolla", vivo && (qui || di_la));
            r.percorso.set_sensitive(vivo);
        }
        let tutti_e_due = self.ospite.lato.borrow().is_some();
        self.verso_pc.set_sensitive(tutti_e_due && self.ospite.selezione.selection().size() > 0);
        self.verso_ospite.set_sensitive(tutti_e_due && self.pc.selezione.selection().size() > 0);
    }

    fn uuid(&self) -> String {
        self.macchina.borrow().as_ref().map(|m| m.0.clone()).unwrap_or_default()
    }

    // ------------------------------------------------------------ azioni

    fn azione(self: &Rc<Self>, r: &Rc<Riquadro>, nome: &str) {
        let Some(l) = r.lato.borrow().clone() else { return };
        let cartella = r.cartella.borrow().clone();
        match nome {
            "indietro" | "avanti" => {
                let i = if nome == "avanti" { r.passo.get() + 1 } else { r.passo.get().saturating_sub(1) };
                let p = r.storia.borrow().get(i).cloned();
                if let Some(p) = p {
                    r.passo.set(i);
                    self.vai(r, p, false);
                }
            }
            "su" => {
                if let Some(p) = l.sopra(&cartella) {
                    self.vai(r, p, true);
                }
            }
            "casa" => self.vai(r, l.casa(), true),
            "aggiorna" => self.rileggi(r),
            "tutto" => {
                r.selezione.select_all();
            }
            "inverti" => {
                let tutti = gtk::Bitset::new_range(0, r.selezione.n_items());
                let nuovi = tutti.copy();
                nuovi.subtract(&r.selezione.selection());
                r.selezione.set_selection(&nuovi, &tutti);
            }
            "copia" | "taglia" => {
                *self.tenuti.borrow_mut() = Some((r.ospite, self.uuid(), r.percorsi(), nome == "taglia"));
                self.aggiorna_pulsanti();
            }
            "incolla" => self.incolla(r, l, cartella),
            "elimina" => self.elimina(r, l),
            "nuova" => {
                let g = self.clone();
                let r = r.clone();
                self.chiedi_nome("Crea nuova cartella", "Nuova cartella", move |n| {
                    let l = l.clone();
                    let p = l.unisci(&cartella, Path::new(&n));
                    g.semplice(&r, format!("Crea la cartella {}", p.display()), move || l.crea(&p));
                });
            }
            "rinomina" => {
                let Some(v) = r.scelte().into_iter().next() else { return };
                let (g, r, vecchio) = (self.clone(), r.clone(), v.nome.to_string_lossy().into_owned());
                self.chiedi_nome("Rinomina", &vecchio.clone(), move |n| {
                    if n != vecchio {
                        let l = l.clone();
                        let (da, a) = (l.unisci(&cartella, &v.nome), l.unisci(&cartella, Path::new(&n)));
                        g.semplice(&r, format!("Rinomina {} in {n}", da.display()), move || l.rinomina(&da, &a));
                    }
                });
            }
            "proprieta" => self.proprieta(r),
            _ => {}
        }
    }

    /// Operazione breve: esito nel registro, errore a schermo, elenco riletto.
    fn semplice(self: &Rc<Self>, r: &Rc<Riquadro>, testo: String, f: impl FnOnce() -> Esito<()> + Send + 'static) {
        let (g, r) = (self.clone(), r.clone());
        r.girella.start();
        glib::spawn_future_local(async move {
            let e = fuori(f).await;
            g.concluso(&testo, &e);
            if let Err(e) = e {
                g.messaggio(&e);
            }
            g.rileggi(&r);
        });
    }

    fn elimina(self: &Rc<Self>, r: &Rc<Riquadro>, l: Lato) {
        let v = r.percorsi();
        if v.is_empty() {
            return;
        }
        let nomi: Vec<String> = v.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let elenco = elenco_nomi(&nomi);
        let (g, r) = (self.clone(), r.clone());
        let fai = move || g.semplice(&r, format!("Elimina {}", nomi.join(", ")), move || l.elimina(&v));
        if !self.conferma.get() {
            return fai();
        }
        self.domanda(&format!("{}\n\n{elenco}", tr("Eliminare definitivamente gli oggetti selezionati?")), "Elimina", fai);
    }

    fn incolla(self: &Rc<Self>, r: &Rc<Riquadro>, l: Lato, dest: PathBuf) {
        let Some((da_ospite, _, v, taglia)) = self.tenuti.borrow().clone() else { return };
        if da_ospite != r.ospite {
            // fra i due lati si copia sempre: l'originale resta al suo posto
            return self.porta(da_ospite, v, dest);
        }
        let (g, r) = (self.clone(), r.clone());
        self.se_libero(&r.clone(), &v.clone(), &dest.clone(), move || {
            if taglia {
                g.tenuti.take();
            }
            let testo = format!("{} {} oggetti in {}", if taglia { "Sposta" } else { "Copia" }, v.len(), dest.display());
            g.semplice(&r, testo, move || l.trasferisci(&v, &dest, taglia));
        });
    }

    /// Se nella destinazione ci sono già oggetti con quei nomi, chiede.
    fn se_libero(self: &Rc<Self>, r: &Rc<Riquadro>, v: &[PathBuf], dest: &Path, f: impl FnOnce() + 'static) {
        let Some(l) = r.lato.borrow().clone() else { return };
        let nomi: Vec<String> = v.iter().map(|p| nome_di(p)).collect();
        let (g, dest) = (self.clone(), dest.to_path_buf());
        glib::spawn_future_local(async move {
            match fuori(move || l.elenca(&dest)).await {
                Err(e) => g.messaggio(&e),
                Ok(ci_sono) => {
                    let doppi: Vec<String> = nomi.into_iter().filter(|n| ci_sono.iter().any(|v| v.nome.to_string_lossy() == *n)).collect();
                    if doppi.is_empty() {
                        f();
                    } else {
                        g.domanda(&format!("{}\n\n{}", tr("Nella destinazione ci sono già: i file verranno sostituiti, le cartelle completate."), elenco_nomi(&doppi)), "Sostituisci", f);
                    }
                }
            }
        });
    }

    /// Copia da un lato all'altro, con avanzamento.
    fn porta(self: &Rc<Self>, da_ospite: bool, v: Vec<PathBuf>, dest: PathBuf) {
        let o = match self.ospite.lato.borrow().as_ref() {
            Some(Lato::Ospite(o)) => o.clone(),
            _ => return,
        };
        if v.is_empty() {
            return;
        }
        let arrivo = if da_ospite { self.pc.clone() } else { self.ospite.clone() };
        let g = self.clone();
        self.se_libero(&arrivo.clone(), &v.clone(), &dest.clone(), move || {
            let nomi: Vec<String> = v.iter().map(|p| nome_di(p)).collect();
            let testo = format!("{} {} → {}", tr(if da_ospite { "Copia su host" } else { "Copia su guest" }), nomi.join(", "), dest.display());
            let av = Arc::new(Avanzamento::default());
            let fine = g.nuova_operazione(&testo, &av);
            glib::spawn_future_local(async move {
                let r = fuori(move || if da_ospite { motore::verso_computer(&o, &v, &dest, &av) } else { motore::verso_ospite(&o, &v, &dest, &av) }).await;
                fine(&r);
                g.concluso(&testo, &r);
                g.rileggi(&arrivo);
            });
        });
    }

    fn proprieta(self: &Rc<Self>, r: &Rc<Riquadro>) {
        let v = r.scelte();
        let testo = match v.as_slice() {
            [] => return,
            [u] => {
                let mut t = format!("{}: {}\n{}: {}\n", tr("Nome"), u.nome.display(), tr("Posizione"), r.cartella.borrow().display());
                if let Some(c) = &u.collegamento {
                    t += &format!("{}: {}\n", tr("Collegamento simbolico"), c.display());
                }
                if !u.cartella {
                    t += &format!("{}: {} ({} byte)\n", tr("Dimensione"), dimensione(u.byte), u.byte);
                }
                t + &format!("{}: {}\n{}: {}\n{}: {}", tr("Cambia orario"), data(u.data), tr("Proprietario"), u.proprietario, tr("Permessi"), permessi(u))
            }
            v => {
                let c = v.iter().filter(|v| v.cartella).count();
                let b: u64 = v.iter().filter(|v| !v.cartella).map(|v| v.byte).sum();
                format!("{} {}\n{} {}\n{}: {}", c, tr("cartelle"), v.len() - c, tr("file"), tr("Dimensione dei file"), dimensione(b))
            }
        };
        self.dialogo(gtk::MessageType::Info, &testo).present();
    }

    // ------------------------------------------------------------ operazioni, registro, dialoghi

    /// Riga con avanzamento e «Annulla»; la funzione restituita la conclude.
    fn nuova_operazione(self: &Rc<Self>, testo: &str, av: &Arc<Avanzamento>) -> impl Fn(&Esito<()>) + 'static {
        let riga = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        riga.add_css_class("operazione");
        let t = etichetta(testo);
        t.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        t.set_hexpand(true);
        t.set_tooltip_text(Some(testo));
        let barra = gtk::ProgressBar::builder().show_text(true).width_request(220).valign(gtk::Align::Center).build();
        let ferma = gtk::Button::with_label(&tr("Annulla"));
        riga.append(&t);
        riga.append(&barra);
        riga.append(&ferma);
        self.operazioni.prepend(&riga);
        self.riga_operazioni.set_visible(true);
        let finita = Rc::new(Cell::new(false));
        let (a, f, lista, q) = (av.clone(), finita.clone(), self.operazioni.clone(), riga.downgrade());
        ferma.connect_clicked(move |b| match q.upgrade() {
            Some(r) if f.get() => lista.remove(&r),
            _ => {
                a.ferma.store(true, Ordering::Relaxed);
                b.set_sensitive(false);
            }
        });
        let (a, f, b) = (av.clone(), finita.clone(), barra.downgrade());
        glib::timeout_add_local(std::time::Duration::from_millis(150), move || {
            let Some(b) = b.upgrade().filter(|_| !f.get()) else { return glib::ControlFlow::Break };
            let (x, t) = (a.fatti.load(Ordering::Relaxed), a.totale.load(Ordering::Relaxed));
            if t > 0 {
                b.set_fraction((x as f64 / t as f64).min(1.0));
                b.set_text(Some(&format!("{} / {}", dimensione(x), dimensione(t))));
            }
            glib::ControlFlow::Continue
        });
        move |r| {
            finita.set(true);
            ferma.set_sensitive(true);
            ferma.set_label(&tr("Chiudi"));
            match r {
                Ok(()) => {
                    barra.set_fraction(1.0);
                    barra.set_text(Some(&tr("Completata")));
                }
                Err(e) => {
                    if e == "annullato" {
                        return barra.set_text(Some(&tr("Annullata")));
                    }
                    barra.set_text(Some(&tr("Non riuscita")));
                    t.set_text(e);
                    t.set_tooltip_text(Some(e));
                    t.add_css_class("errore");
                }
            }
        }
    }

    fn concluso(&self, testo: &str, r: &Esito<()>) {
        self.scrivi_log(&match r {
            Ok(()) => format!("{testo}: fatto"),
            Err(e) => format!("{testo}: {e}"),
        });
    }

    fn scrivi_log(&self, testo: &str) {
        let ora = glib::DateTime::now_local().and_then(|d| d.format("%H:%M:%S")).map(|s| s.to_string()).unwrap_or_default();
        let b = self.registro.buffer();
        b.insert(&mut b.end_iter(), &format!("{ora} {testo}\n"));
    }

    fn dialogo(&self, tipo: gtk::MessageType, testo: &str) -> gtk::MessageDialog {
        let w = self.radice.root().and_downcast::<gtk::Window>();
        let d = gtk::MessageDialog::new(w.as_ref(), gtk::DialogFlags::MODAL, tipo, gtk::ButtonsType::None, testo);
        d.add_css_class("bisarca");
        if tipo != gtk::MessageType::Question {
            d.add_button("OK", gtk::ResponseType::Ok);
            d.connect_response(|d, _| d.close());
        }
        d
    }

    fn messaggio(&self, testo: &str) {
        self.dialogo(gtk::MessageType::Error, testo).present();
    }

    fn domanda(&self, testo: &str, si: &str, f: impl FnOnce() + 'static) {
        let d = self.dialogo(gtk::MessageType::Question, testo);
        d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
        d.add_button(&tr(si), gtk::ResponseType::Accept);
        d.set_default_response(gtk::ResponseType::Cancel);
        let f = RefCell::new(Some(f));
        d.connect_response(move |d, r| {
            // chiudere manda una seconda risposta: l'azione va presa prima
            let f = f.take().filter(|_| r == gtk::ResponseType::Accept);
            d.close();
            if let Some(f) = f {
                f();
            }
        });
        d.present();
    }

    fn chiedi_nome(&self, titolo: &str, nome: &str, f: impl Fn(String) + 'static) {
        let d = self.dialogo(gtk::MessageType::Question, &tr(titolo));
        let campo = gtk::Entry::builder().text(nome).activates_default(true).build();
        d.message_area().downcast_ref::<gtk::Box>().inspect(|b| b.append(&campo));
        d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
        d.add_button("OK", gtk::ResponseType::Accept);
        d.set_default_response(gtk::ResponseType::Accept);
        let d2 = d.downgrade();
        let valido = |t: &str| !t.is_empty() && t != "." && t != ".." && !t.contains(['/', '\\']);
        campo.connect_changed(move |c| {
            if let Some(d) = d2.upgrade() {
                d.set_response_sensitive(gtk::ResponseType::Accept, valido(&c.text()));
            }
        });
        let c = campo.clone();
        d.connect_response(move |d, r| {
            let t = c.text().to_string();
            d.close();
            if r == gtk::ResponseType::Accept && valido(&t) {
                f(t);
            }
        });
        d.present();
        campo.grab_focus();
    }
}

impl Riquadro {
    fn menu(&self, x: f64, y: f64) {
        let p = gtk::PopoverMenu::from_model(Some(&menu_azioni()));
        p.set_parent(&self.radice);
        p.set_has_arrow(false);
        p.set_halign(gtk::Align::Start);
        let (x, y) = self.vista.translate_coordinates(&self.radice, x, y).unwrap_or((x, y));
        p.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        // si stacca dopo che la voce scelta ha avuto effetto
        p.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        p.popup();
    }
}

fn menu_azioni() -> gio::Menu {
    let m = gio::Menu::new();
    for gruppo in [&[("Aggiorna", "aggiorna"), ("Crea nuova cartella", "nuova")][..], &[("Elimina", "elimina"), ("Rinomina", "rinomina")], &[("Copia", "copia"), ("Taglia", "taglia"), ("Incolla", "incolla")], &[("Seleziona tutto", "tutto"), ("Inverti selezione", "inverti")], &[("Mostra proprietà", "proprieta")]] {
        let s = gio::Menu::new();
        for (t, a) in gruppo {
            s.append(Some(&tr(t)), Some(&format!("file.{a}")));
        }
        m.append_section(None, &s);
    }
    m
}

/// Ultima parte di un percorso, anche di Windows.
fn nome_di(p: &Path) -> String {
    let t = p.to_string_lossy();
    let sep = if t.starts_with('/') { '/' } else { '\\' };
    t.trim_end_matches(sep).rsplit(sep).next().unwrap_or_default().to_string()
}

fn elenco_nomi(v: &[String]) -> String {
    let mut t = v.iter().take(8).cloned().collect::<Vec<_>>().join("\n");
    if v.len() > 8 {
        t += &format!("\n… {} {}", tr("e altri"), v.len() - 8);
    }
    t
}

/// Finestra «Gestore file...» della macchina accesa.
pub fn finestra(padre: &gtk::Window, titolo: &str, uuid: &str, qga: &Path) -> (gtk::Window, Rc<GestoreFile>) {
    let g = GestoreFile::nuovo();
    let w = gtk::Window::builder().title(titolo).default_width(980).default_height(600).build();
    w.set_application(padre.application().as_ref());
    w.add_css_class("bisarca");
    w.set_child(Some(&g.radice));
    w.set_hide_on_close(true);
    g.imposta_macchina(Some((uuid.into(), Some(qga.into()))));
    w.present();
    (w, g)
}
