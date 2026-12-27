// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Generatore di dischi ottici da file del computer, come il «Generatore
//! VISO» di VirtualBox: a sinistra i file del computer, a destra il contenuto
//! del disco. Quello che si salva è una vera immagine ISO.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::istantanee::{chiudi_con_esc, domanda, errore, lavora, pulsante};
use super::util::{dimensione, etichetta, proteggi_campo, tr};
use super::{icone, strumento_supporti};
use crate::config::{ContenutoIso, Globale};
use crate::iso_crea::{self, VoceIso};
use crate::media::{self, Voce};
use crate::vm::TipoDispositivo;

// ----------------------------------------------------------------- contenuto

#[derive(Clone, Debug, PartialEq)]
struct Riga {
    nome: String,
    cartella: bool,
    byte: u64,
    /// File o cartella del computer; `None` per una cartella nuova.
    da: Option<PathBuf>,
}

fn riga_di(p: &Path, nome: String) -> Riga {
    let m = std::fs::metadata(p).ok();
    let cartella = m.as_ref().is_some_and(|m| m.is_dir());
    Riga { nome, cartella, byte: if cartella { 0 } else { m.map(|m| m.len()).unwrap_or(0) }, da: Some(p.into()) }
}

fn del_computer(dir: &Path) -> Result<Vec<Riga>, String> {
    let v = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(v.flatten().map(|e| riga_di(&e.path(), e.file_name().to_string_lossy().into_owned())).collect())
}

/// Le voci del disco: posto («/Documenti/a.txt») e da dove viene. Una cartella
/// del computer vale con tutto il suo contenuto finché non si cambia qualcosa
/// dentro: allora diventa una cartella nuova con le stesse voci.
#[derive(Clone, Default, PartialEq)]
struct Contenuto(BTreeMap<String, Option<PathBuf>>);

fn unisci(dir: &str, nome: &str) -> String {
    format!("{}/{nome}", dir.trim_end_matches('/'))
}

fn sopra(posto: &str) -> String {
    match posto.trim_end_matches('/').rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => posto[..i].into(),
    }
}

impl Contenuto {
    /// Dove sta sul computer una cartella del disco, se viene da lì.
    fn origine(&self, dir: &str) -> Option<PathBuf> {
        let mut p = dir.to_string();
        while p != "/" {
            if let Some(o) = self.0.get(&p) {
                return o.as_ref().map(|o| o.join(dir[p.len()..].trim_start_matches('/')));
            }
            p = sopra(&p);
        }
        None
    }

    fn elenco(&self, dir: &str) -> Vec<Riga> {
        if let Some(o) = self.origine(dir) {
            return del_computer(&o).unwrap_or_default();
        }
        let mie = self.0.iter().filter(|(k, _)| k.as_str() != "/" && sopra(k) == dir);
        mie.map(|(k, o)| {
            let nome = k.rsplit('/').next().unwrap_or_default().to_string();
            match o {
                Some(o) => riga_di(o, nome),
                None => Riga { nome, cartella: true, byte: 0, da: None },
            }
        })
        .collect()
    }

    /// Rende modificabile una cartella che viene dal computer.
    fn apri(&mut self, dir: &str) -> Result<(), String> {
        let mut qui = String::new();
        for parte in dir.split('/').filter(|p| !p.is_empty()) {
            qui = unisci(&qui, parte);
            if let Some(Some(o)) = self.0.get(&qui).cloned() {
                let dentro = del_computer(&o)?;
                self.0.insert(qui.clone(), None);
                for r in dentro {
                    self.0.insert(unisci(&qui, &r.nome), r.da);
                }
            }
        }
        Ok(())
    }

    fn togli(&mut self, posto: &str) {
        let dentro = format!("{posto}/");
        self.0.retain(|k, _| k != posto && !k.starts_with(&dentro));
    }

    fn aggiungi(&mut self, dir: &str, da: &Path) -> Result<(), String> {
        let nome = da.file_name().ok_or("Non si può aggiungere tutto il computer.")?.to_string_lossy().into_owned();
        self.apri(dir)?;
        let posto = unisci(dir, &nome);
        self.togli(&posto);
        self.0.insert(posto, Some(da.into()));
        Ok(())
    }

    fn rimuovi(&mut self, dir: &str, nome: &str) -> Result<(), String> {
        self.apri(dir)?;
        self.togli(&unisci(dir, nome));
        Ok(())
    }

    /// Un nome non ancora usato nella cartella.
    fn libero(&self, dir: &str, nome: &str) -> String {
        let usati: HashSet<String> = self.elenco(dir).into_iter().map(|r| r.nome).collect();
        (1..).map(|k| if k == 1 { nome.to_string() } else { format!("{nome} {k}") }).find(|n| !usati.contains(n)).unwrap()
    }

    fn buono(&self, dir: &str, nome: &str) -> Result<(), String> {
        if nome.is_empty() || nome.contains('/') || nome == "." || nome == ".." {
            return Err("Il nome non è valido.".into());
        }
        if self.elenco(dir).iter().any(|r| r.nome == nome) {
            return Err("C'è già una voce con questo nome.".into());
        }
        Ok(())
    }

    fn cartella(&mut self, dir: &str, nome: &str) -> Result<(), String> {
        self.buono(dir, nome)?;
        self.apri(dir)?;
        self.0.insert(unisci(dir, nome), None);
        Ok(())
    }

    fn rinomina(&mut self, dir: &str, da: &str, a: &str) -> Result<(), String> {
        if da == a {
            return Ok(());
        }
        self.buono(dir, a)?;
        self.apri(dir)?;
        let (vecchio, nuovo) = (unisci(dir, da), unisci(dir, a));
        let dentro = format!("{vecchio}/");
        let voci: Vec<(String, Option<PathBuf>)> = self.0.iter().filter(|(k, _)| **k == vecchio || k.starts_with(&dentro)).map(|(k, o)| (format!("{nuovo}{}", &k[vecchio.len()..]), o.clone())).collect();
        self.togli(&vecchio);
        self.0.extend(voci);
        Ok(())
    }

    fn voci(&self) -> Vec<VoceIso> {
        self.0.iter().map(|(k, o)| (k.clone(), o.clone())).collect()
    }
}

// ------------------------------------------------------------------ riquadri

/// Barra, percorso ed elenco di una delle due metà della finestra.
struct Riquadro {
    radice: gtk::Box,
    barra: gtk::Box,
    percorso: gtk::Entry,
    modello: gio::ListStore,
    selezione: gtk::MultiSelection,
    vista: gtk::ColumnView,
}

fn riga(o: &glib::Object) -> Option<Riga> {
    o.downcast_ref::<glib::BoxedAnyObject>().map(|b| b.borrow::<Riga>().clone())
}

impl Riquadro {
    fn nuovo(titolo: &str, disco: bool) -> Riquadro {
        let modello = gio::ListStore::new::<glib::BoxedAnyObject>();
        let vista = gtk::ColumnView::new(None::<gtk::MultiSelection>);
        type Chiave = fn(&Riga, &Riga) -> std::cmp::Ordering;
        type Testo = fn(&Riga) -> String;
        let mut colonne: Vec<(&str, i32, Chiave, Testo)> = vec![
            ("Nome", 190, |a, b| a.nome.to_lowercase().cmp(&b.nome.to_lowercase()), |r| r.nome.clone()),
            ("Dimensione", 95, |a, b| a.byte.cmp(&b.byte), |r| if r.cartella { String::new() } else { dimensione(r.byte) }),
        ];
        if disco {
            colonne.push(("Percorso locale", 240, |a, b| a.da.cmp(&b.da), |r| r.da.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()));
        }
        for (i, (nome, largo, chiave, testo)) in colonne.into_iter().enumerate() {
            let f = gtk::SignalListItemFactory::new();
            f.connect_setup(move |_, li| {
                let Some(li) = li.downcast_ref::<gtk::ListItem>() else { return };
                let b = gtk::Box::new(gtk::Orientation::Horizontal, 5);
                if i == 0 {
                    let im = gtk::Image::new();
                    im.set_pixel_size(16);
                    b.append(&im);
                }
                let t = etichetta("");
                t.set_ellipsize(gtk::pango::EllipsizeMode::End);
                t.set_hexpand(true);
                b.append(&t);
                li.set_child(Some(&b));
            });
            f.connect_bind(move |_, li| {
                let Some(li) = li.downcast_ref::<gtk::ListItem>() else { return };
                let (Some(r), Some(b)) = (li.item().as_ref().and_then(riga), li.child()) else { return };
                if let Some(im) = b.first_child().and_downcast::<gtk::Image>() {
                    im.set_paintable(icone::texture(if r.cartella { "cartella" } else { "file-documento" }, 16).as_ref());
                }
                if let Some(t) = b.last_child().and_downcast::<gtk::Label>() {
                    t.set_text(&testo(&r));
                }
            });
            let c = gtk::ColumnViewColumn::new(Some(&tr(nome)), Some(f));
            c.set_fixed_width(largo);
            c.set_resizable(true);
            // senza, a destra resterebbe una striscia vuota
            c.set_expand(i == 0);
            c.set_sorter(Some(&gtk::CustomSorter::new(move |a, b| match (riga(a), riga(b)) {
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
        ordine.append(gtk::CustomSorter::new(|a, b| riga(b).is_some_and(|v| v.cartella).cmp(&riga(a).is_some_and(|v| v.cartella)).into()));
        if let Some(s) = vista.sorter() {
            ordine.append(s);
        }
        let selezione = gtk::MultiSelection::new(Some(gtk::SortListModel::new(Some(modello.clone()), Some(ordine))));
        vista.set_model(Some(&selezione));
        vista.add_css_class("data-table");
        let barra = gtk::Box::new(gtk::Orientation::Horizontal, 1);
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        h.append(&etichetta(&tr(titolo)));
        let percorso = gtk::Entry::new();
        percorso.set_hexpand(true);
        proteggi_campo(&percorso);
        h.append(&percorso);
        let scorri = gtk::ScrolledWindow::builder().child(&vista).vexpand(true).hexpand(true).has_frame(true).build();
        let radice = gtk::Box::new(gtk::Orientation::Vertical, 3);
        radice.append(&barra);
        radice.append(&h);
        radice.append(&scorri);
        radice.set_size_request(300, -1);
        Riquadro { radice, barra, percorso, modello, selezione, vista }
    }

    fn tasto(&self, icona: &str, testo: &str) -> gtk::Button {
        let b = gtk::Button::new();
        b.set_child(Some(&icone::immagine(icona, 20)));
        b.set_tooltip_text(Some(&tr(testo)));
        b.add_css_class("flat");
        self.barra.append(&b);
        b
    }

    fn riempi(&self, dir: &str, righe: Vec<Riga>) {
        let v: Vec<glib::BoxedAnyObject> = righe.into_iter().map(glib::BoxedAnyObject::new).collect();
        self.modello.splice(0, self.modello.n_items(), &v);
        self.percorso.set_text(dir);
        self.selezione.unselect_all();
    }

    fn scelte(&self) -> Vec<Riga> {
        let s = self.selezione.selection();
        (0..s.size() as u32).filter_map(|i| self.selezione.item(s.nth(i)).as_ref().and_then(riga)).collect()
    }
}

// ------------------------------------------------------------------ finestra

struct Generatore {
    finestra: gtk::Window,
    computer: Riquadro,
    disco: Riquadro,
    nascosti: gtk::ToggleButton,
    qui: RefCell<PathBuf>,
    la: RefCell<String>,
    contenuto: RefCell<Contenuto>,
}

impl Generatore {
    fn vai(&self, p: PathBuf) {
        match del_computer(&p) {
            Ok(v) => {
                let tutti = self.nascosti.is_active();
                self.computer.riempi(&p.to_string_lossy(), v.into_iter().filter(|r| tutti || !r.nome.starts_with('.')).collect());
                *self.qui.borrow_mut() = p;
            }
            Err(e) => {
                self.computer.percorso.set_text(&self.qui.borrow().to_string_lossy());
                errore(&self.finestra, &e);
            }
        }
    }

    fn entra(&self, dir: String) {
        let righe = self.contenuto.borrow().elenco(&dir);
        self.disco.riempi(&dir, righe);
        *self.la.borrow_mut() = dir;
    }

    /// Cambia il contenuto nella cartella mostrata e la ridisegna.
    fn cambia(&self, f: impl FnOnce(&mut Contenuto, &str) -> Result<(), String>) {
        let dir = self.la.borrow().clone();
        let r = f(&mut self.contenuto.borrow_mut(), &dir);
        self.entra(dir);
        if let Err(e) = r {
            errore(&self.finestra, &tr(&e));
        }
    }

    fn aggiungi(&self) {
        let v = self.computer.scelte();
        self.cambia(|c, dir| v.iter().filter_map(|r| r.da.as_ref()).try_for_each(|p| c.aggiungi(dir, p)));
    }

    fn togli(&self) {
        let v = self.disco.scelte();
        self.cambia(|c, dir| v.iter().try_for_each(|r| c.rimuovi(dir, &r.nome)));
    }
}

/// Chiede un testo in una finestrella.
fn chiedi(padre: &gtk::Window, titolo: &str, scritta: &str, testo: &str, poi: impl FnOnce(String) + 'static) {
    let d = gtk::Window::builder().title(tr(titolo)).transient_for(padre).modal(true).resizable(false).default_width(340).build();
    d.add_css_class("bisarca");
    let e = gtk::Entry::new();
    e.set_text(testo);
    e.set_hexpand(true);
    e.set_activates_default(true);
    let l = gtk::Label::with_mnemonic(&tr(scritta));
    l.set_mnemonic_widget(Some(&e));
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    h.append(&l);
    h.append(&e);
    let (annulla, _) = pulsante("annulla", "A_nnulla");
    let (ok, _) = pulsante("ok", "_Ok");
    ok.add_css_class("predefinito");
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.set_halign(gtk::Align::End);
    fondo.append(&annulla);
    fondo.append(&ok);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        f(b.upcast_ref(), 11);
    }
    b.append(&h);
    b.append(&fondo);
    d.set_child(Some(&b));
    d.set_default_widget(Some(&ok));
    chiudi_con_esc(&d);
    let w = d.clone();
    annulla.connect_clicked(move |_| w.close());
    let (w, e2) = (d.clone(), e.clone());
    let poi = std::cell::Cell::new(Some(poi));
    ok.connect_clicked(move |_| {
        w.close();
        if let Some(f) = poi.take() {
            f(e2.text().trim().to_string());
        }
    });
    d.present();
    e.grab_focus();
    e.select_region(0, -1);
}

/// Apre il generatore: `da` è un'immagine fatta qui da modificare. `poi`
/// riceve il percorso dell'immagine salvata.
pub fn apri(padre: &gtk::Window, da: Option<&Voce>, poi: impl Fn(PathBuf) + 'static) {
    let vecchio = da.and_then(|v| v.s.iso.clone()).unwrap_or_default();
    let percorso = da.map(|v| v.s.percorso.clone()).unwrap_or_else(|| media::nome_libero(&Globale::carica().cartella_macchine, &tr("Nuovo disco ottico"), "iso"));
    let modifica = da.is_some();
    let d = gtk::Window::builder().transient_for(padre).modal(true).default_width(860).default_height(600).build();
    d.add_css_class("bisarca");

    // percorso dell'immagine e nome del volume
    let g = gtk::Grid::new();
    g.set_row_spacing(6);
    g.set_column_spacing(6);
    let file = gtk::Entry::new();
    file.set_text(&percorso.to_string_lossy());
    file.set_hexpand(true);
    file.set_sensitive(!modifica);
    proteggi_campo(&file);
    let sfoglia = gtk::Button::new();
    sfoglia.add_css_class("flat");
    sfoglia.set_child(Some(&icone::immagine("cartella", 16)));
    sfoglia.set_sensitive(!modifica);
    let volume = gtk::Entry::new();
    volume.set_max_length(16);
    volume.set_text(if modifica { &vecchio.etichetta } else { "BISARCA" });
    proteggi_campo(&volume);
    for (r, t, w) in [(0, "_Percorso file:", file.upcast_ref::<gtk::Widget>()), (1, "Nome del _volume:", volume.upcast_ref())] {
        let l = gtk::Label::with_mnemonic(&tr(t));
        l.set_xalign(1.0);
        l.set_mnemonic_widget(Some(w));
        g.attach(&l, 0, r, 1, 1);
        g.attach(w, 1, r, 1, 1);
    }
    g.attach(&sfoglia, 2, 0, 1, 1);

    let computer = Riquadro::nuovo("File system dell'host:", false);
    let su = computer.tasto("su", "Sali di un livello alla cartella superiore");
    let casa = computer.tasto("file-casa", "Vai alla cartella home");
    let aggiorna = computer.tasto("file-aggiorna", "Aggiorna");
    let nascosti = gtk::ToggleButton::with_label(&tr("Mostra gli oggetti nascosti"));
    nascosti.add_css_class("flat");
    computer.barra.append(&nascosti);
    let disco = Riquadro::nuovo("Contenuto del disco:", true);
    let su_disco = disco.tasto("su", "Sali di un livello alla cartella superiore");
    let nuova = disco.tasto("file-nuova-cartella", "Crea una nuova cartella");
    let nome = disco.tasto("modifica", "Rinomina la voce selezionata");
    let svuota = disco.tasto("ripristina", "Togli tutto dal disco");
    disco.percorso.set_editable(false);

    let mezzo = gtk::Box::new(gtk::Orientation::Vertical, 6);
    mezzo.set_valign(gtk::Align::Center);
    let freccia = |icona: &str, testo: &str| {
        let b = gtk::Button::new();
        b.add_css_class("flat");
        b.set_child(Some(&icone::immagine(icona, 24)));
        b.set_tooltip_text(Some(&tr(testo)));
        b.set_sensitive(false);
        mezzo.append(&b);
        b
    };
    let metti = freccia("aggiungi-collegamento", "Aggiungi al disco gli oggetti selezionati");
    let togli = freccia("rimuovi-collegamento", "Togli dal disco gli oggetti selezionati");
    let centro = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    centro.set_vexpand(true);
    centro.add_css_class("gestore-file");
    centro.append(&computer.radice);
    centro.append(&mezzo);
    centro.append(&disco.radice);
    let (fondo, annulla, salva) = strumento_supporti::fondo(&d, "supporti", "_Salva e chiudi");
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        f(radice.upcast_ref(), 11);
    }
    radice.append(&g);
    radice.append(&centro);
    radice.append(&fondo);
    d.set_child(Some(&radice));
    let _ = annulla;

    let contenuto = Contenuto(vecchio.voci.iter().cloned().collect());
    let s = Rc::new(Generatore { finestra: d.clone(), computer, disco, nascosti, qui: RefCell::new(glib::home_dir()), la: RefCell::new("/".into()), contenuto: RefCell::new(contenuto) });

    // chi chiude senza salvare perderebbe la scelta dei file
    {
        let (w, prima) = (Rc::downgrade(&s), s.contenuto.borrow().clone());
        d.connect_close_request(move |d| {
            let Some(s) = w.upgrade() else { return glib::Propagation::Proceed };
            if *s.contenuto.borrow() == prima {
                return glib::Propagation::Proceed;
            }
            let d2 = d.clone();
            domanda(d, &tr("Vuoi chiudere senza salvare? Il contenuto scelto per il disco andrà perso."), "Chiudi", None, move |_| d2.destroy());
            glib::Propagation::Stop
        });
    }
    chiudi_con_esc(&d);

    let con = |f: fn(&Rc<Generatore>)| {
        let w = Rc::downgrade(&s);
        move || {
            if let Some(s) = w.upgrade() {
                f(&s);
            }
        }
    };
    let clic = |b: &gtk::Button, f: fn(&Rc<Generatore>)| {
        let f = con(f);
        b.connect_clicked(move |_| f());
    };
    clic(&su, |s| {
        let p = s.qui.borrow().parent().map(Path::to_path_buf);
        if let Some(p) = p {
            s.vai(p);
        }
    });
    clic(&casa, |s| s.vai(glib::home_dir()));
    let rileggi: fn(&Rc<Generatore>) = |s| {
        let p = s.qui.borrow().clone();
        s.vai(p);
    };
    clic(&aggiorna, rileggi);
    let f = con(rileggi);
    s.nascosti.connect_toggled(move |_| f());
    let f = con(|s| s.vai(PathBuf::from(s.computer.percorso.text().as_str())));
    s.computer.percorso.connect_activate(move |_| f());
    clic(&su_disco, |s| {
        let p = sopra(&s.la.borrow());
        s.entra(p);
    });
    clic(&metti, |s| s.aggiungi());
    clic(&togli, |s| s.togli());
    clic(&nuova, |s| {
        let proposto = s.contenuto.borrow().libero(&s.la.borrow(), &tr("Nuova cartella"));
        let s2 = s.clone();
        chiedi(&s.finestra, "Crea una nuova cartella", "_Nome:", &proposto, move |n| s2.cambia(|c, dir| c.cartella(dir, &n)));
    });
    clic(&nome, |s| {
        let Some(r) = s.disco.scelte().into_iter().next() else { return };
        let s2 = s.clone();
        chiedi(&s.finestra, "Rinomina", "_Nome:", &r.nome.clone(), move |n| s2.cambia(|c, dir| c.rinomina(dir, &r.nome, &n)));
    });
    clic(&svuota, |s| {
        s.contenuto.borrow_mut().0.clear();
        s.entra("/".into());
    });
    {
        let w = Rc::downgrade(&s);
        s.computer.vista.connect_activate(move |v, i| {
            let (Some(s), Some(r)) = (w.upgrade(), v.model().and_then(|m| m.item(i)).as_ref().and_then(riga)) else { return };
            match r.da {
                Some(p) if r.cartella => s.vai(p),
                _ => s.aggiungi(),
            }
        });
        let w = Rc::downgrade(&s);
        s.disco.vista.connect_activate(move |v, i| {
            let (Some(s), Some(r)) = (w.upgrade(), v.model().and_then(|m| m.item(i)).as_ref().and_then(riga)) else { return };
            if r.cartella {
                let p = unisci(&s.la.borrow(), &r.nome);
                s.entra(p);
            }
        });
        let tasti = gtk::EventControllerKey::new();
        let f = con(|s| s.togli());
        tasti.connect_key_pressed(move |_, k, _, _| {
            if k == gdk::Key::Delete {
                f();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        s.disco.vista.add_controller(tasti);
        // trascinando i file da sinistra a destra si aggiungono
        let porta = gtk::DragSource::new();
        porta.set_actions(gdk::DragAction::COPY);
        let w = Rc::downgrade(&s);
        porta.connect_prepare(move |_, _, _| {
            let s = w.upgrade()?;
            let v: String = s.computer.scelte().into_iter().filter_map(|r| r.da).map(|p| format!("{}\r\n", gio::File::for_path(p).uri())).collect();
            (!v.is_empty()).then(|| gdk::ContentProvider::for_bytes("text/uri-list", &glib::Bytes::from_owned(v.into_bytes())))
        });
        s.computer.vista.add_controller(porta);
        // e da un gestore di file qualsiasi
        let posa = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let w = Rc::downgrade(&s);
        posa.connect_drop(move |_, v, _, _| {
            let (Some(s), Ok(l)) = (w.upgrade(), v.get::<gdk::FileList>()) else { return false };
            s.cambia(|c, dir| l.files().iter().filter_map(|f| f.path()).try_for_each(|p| c.aggiungi(dir, &p)));
            true
        });
        s.disco.radice.add_controller(posa);
    }
    let m = metti.clone();
    s.computer.selezione.connect_selection_changed(move |x, _, _| m.set_sensitive(x.selection().size() > 0));
    let (t, n) = (togli.clone(), nome.clone());
    nome.set_sensitive(false);
    s.disco.selezione.connect_selection_changed(move |x, _, _| {
        t.set_sensitive(x.selection().size() > 0);
        n.set_sensitive(x.selection().size() == 1);
    });

    let titolo = {
        let d = d.downgrade();
        move |e: &gtk::Entry| {
            if let Some(d) = d.upgrade() {
                d.set_title(Some(&format!("{} - {}", tr("Generatore di dischi ottici"), e.text())));
            }
        }
    };
    titolo(&file);
    file.connect_changed(titolo);
    {
        let (d, file) = (d.clone(), file.clone());
        sfoglia.connect_clicked(move |_| {
            let c = file.clone();
            strumento_supporti::scegli(&d, "Scegli dove salvare il disco ottico", Path::new(&file.text()), TipoDispositivo::LettoreOttico, move |p| c.set_text(&p.to_string_lossy()));
        });
    }
    let poi = Rc::new(poi);
    let s2 = s.clone();
    salva.connect_clicked(move |_| {
        let w = s2.finestra.clone();
        let mut p = PathBuf::from(file.text().trim());
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso")) {
            p = PathBuf::from(format!("{}.iso", p.display()));
        }
        if !p.is_absolute() || p.file_name().is_some_and(|n| n == ".iso") {
            return errore(&w, &tr("Scrivi il percorso completo del file."));
        }
        if !modifica && p.exists() {
            return errore(&w, &tr("Il file esiste già: scegli un altro nome."));
        }
        let iso = ContenutoIso { etichetta: volume.text().trim().to_string(), voci: s2.contenuto.borrow().voci() };
        if iso.voci.is_empty() {
            return errore(&w, &tr("Il disco è vuoto: aggiungi almeno un file o una cartella."));
        }
        let annulla = Arc::new(AtomicBool::new(false));
        let (an, p2, iso2, poi) = (annulla.clone(), p.clone(), iso.clone(), poi.clone());
        let testo = format!("{} «{}»...", tr("Creazione di"), p.file_name().unwrap_or_default().to_string_lossy());
        lavora(&w.clone(), &testo, Some(annulla), move |av| iso_crea::crea(&p2, &iso2.etichetta, &iso2.voci, av, &an), move |r| {
            let r = r.and_then(|_| {
                let mut g = Globale::carica();
                media::aggiungi(&mut g, &p, Some(TipoDispositivo::LettoreOttico));
                let byte = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                for x in g.supporti.iter_mut().filter(|x| x.percorso == p) {
                    x.iso = Some(iso.clone());
                    x.dimensione_virtuale = byte;
                }
                g.salva().map_err(|e| e.to_string())
            });
            match r {
                Ok(()) => {
                    // salvato: niente domanda di conferma
                    w.destroy();
                    poi(p);
                }
                Err(e) => errore(&w, &format!("{}\n\n{}", tr("Impossibile creare il disco ottico."), tr(&e))),
            }
        });
    });
    // il generatore vive quanto la sua finestra
    let tenuto = RefCell::new(Some(s.clone()));
    d.connect_unrealize(move |_| {
        tenuto.borrow_mut().take();
    });
    s.entra("/".into());
    s.vai(glib::home_dir());
    d.present();
}

#[cfg(test)]
mod test {
    use super::*;
    use std::fs;

    #[test]
    fn contenuto_del_disco() {
        let d = std::env::temp_dir().join(format!("bisarca-gen-iso-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("doc/sotto")).unwrap();
        fs::write(d.join("doc/a.txt"), "aaa").unwrap();
        fs::write(d.join("doc/sotto/b.txt"), "b").unwrap();
        fs::write(d.join("c.txt"), "c").unwrap();
        let nomi = |c: &Contenuto, p: &str| {
            let mut v: Vec<String> = c.elenco(p).into_iter().map(|r| r.nome).collect();
            v.sort();
            v.join(" ")
        };
        let mut c = Contenuto::default();
        c.aggiungi("/", &d.join("doc")).unwrap();
        assert_eq!((nomi(&c, "/").as_str(), nomi(&c, "/doc").as_str(), nomi(&c, "/doc/sotto").as_str()), ("doc", "a.txt sotto", "b.txt"));
        assert_eq!(c.voci().len(), 1, "la cartella intera è una voce sola");
        // si toglie un file in fondo: il resto della cartella rimane
        c.rimuovi("/doc/sotto", "b.txt").unwrap();
        assert_eq!((nomi(&c, "/doc").as_str(), nomi(&c, "/doc/sotto").as_str()), ("a.txt sotto", ""));
        c.aggiungi("/doc/sotto", &d.join("c.txt")).unwrap();
        c.cartella("/doc", "docile").unwrap();
        assert!(c.cartella("/doc", "docile").is_err() && c.cartella("/", "a/b").is_err());
        c.rinomina("/", "doc", "Documenti").unwrap();
        assert_eq!((nomi(&c, "/").as_str(), nomi(&c, "/Documenti").as_str(), nomi(&c, "/Documenti/sotto").as_str()), ("Documenti", "a.txt docile sotto", "c.txt"));
        assert_eq!(c.libero("/", "Documenti"), "Documenti 2");
        let iso = d.join("x.iso");
        iso_crea::crea(&iso, "PROVA", &c.voci(), &|_| (), &AtomicBool::new(false)).unwrap();
        c.rimuovi("/", "Documenti").unwrap();
        assert!(c.0.is_empty() && fs::metadata(&iso).unwrap().len() > 0);
        fs::remove_dir_all(&d).unwrap();
    }
}
