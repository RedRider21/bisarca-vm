// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Mattoni comuni della finestra Impostazioni: gruppi, righe "etichetta:
//! campo", tendine, cursori con casella numerica e barra dei valori consigliati.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{glib, pango};

use crate::ui::util::tr;
use crate::vm::Vm;

/// La VM in modifica: tutti i campi scrivono qui, OK la salva.
pub type Modello = Rc<RefCell<Vm>>;

/// Rende grigie le righe della griglia per cui `quali` è vera: sono le
/// impostazioni che non si cambiano con la macchina accesa o salvata.
pub fn blocca_righe(g: &gtk::Grid, quali: impl Fn(i32) -> bool) {
    let mut figlio = g.first_child();
    while let Some(w) = figlio {
        if quali(g.query_child(&w).1) {
            w.set_sensitive(false);
        }
        figlio = w.next_sibling();
    }
}

/// Rende grigia una scheda con la sua linguetta.
pub fn blocca_scheda(n: &gtk::Notebook, i: u32) {
    if let Some(p) = n.nth_page(Some(i)) {
        p.set_sensitive(false);
        if let Some(l) = n.tab_label(&p) {
            l.set_sensitive(false);
        }
    }
}

/// Una sezione della finestra (Generale, Sistema, ...).
pub struct Sezione {
    pub id: &'static str,
    pub titolo: &'static str,
    pub icona: &'static str,
    pub corpo: gtk::Widget,
    /// Widget nascosti in modalità "Base".
    pub esperto: Vec<gtk::Widget>,
    /// Tutta la sezione è solo per la modalità "Esperto".
    pub solo_esperto: bool,
}

/// Riquadro con titolo in grassetto, come i gruppi di VirtualBox 7.
pub fn gruppo(titolo: &str, contenuto: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    b.add_css_class("gruppo-impostazioni");
    let t = gtk::Label::new(Some(&tr(titolo)));
    t.set_xalign(0.0);
    t.add_css_class("titolo-gruppo");
    b.append(&t);
    b.append(contenuto);
    b
}

/// Griglia a due colonne (etichetta a destra, campo a sinistra).
pub fn griglia() -> gtk::Grid {
    let g = gtk::Grid::new();
    g.set_column_spacing(8);
    g.set_row_spacing(6);
    g.set_margin_top(8);
    g.set_margin_bottom(8);
    g.set_margin_start(10);
    g.set_margin_end(10);
    g
}

/// Etichetta di un campo con acceleratore (es. "_Nome MV").
pub fn etichetta_campo(testo: &str, campo: Option<&impl IsA<gtk::Widget>>) -> gtk::Label {
    let l = gtk::Label::with_mnemonic(&tr(testo));
    l.set_xalign(1.0);
    l.set_valign(gtk::Align::Center);
    if let Some(c) = campo {
        l.set_mnemonic_widget(Some(c));
    }
    l
}

/// Aggiunge una riga "etichetta campo" alla griglia e restituisce l'etichetta.
pub fn riga(g: &gtk::Grid, r: i32, testo: &str, campo: &impl IsA<gtk::Widget>) -> gtk::Label {
    let l = etichetta_campo(testo, Some(campo));
    g.attach(&l, 0, r, 1, 1);
    campo.set_hexpand(true);
    g.attach(campo, 1, r, 1, 1);
    l
}

/// Etichetta-titolo di una riga senza campo associato (es. "Funzionalità").
pub fn riga_titolo(g: &gtk::Grid, r: i32, testo: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(&tr(testo)));
    l.set_xalign(1.0);
    g.attach(&l, 0, r, 1, 1);
    l
}

pub fn tendina(voci: &[&str], selezionata: Option<usize>) -> gtk::DropDown {
    let tradotte: Vec<String> = voci.iter().map(|v| tr(v)).collect();
    let rif: Vec<&str> = tradotte.iter().map(|s| s.as_str()).collect();
    let d = gtk::DropDown::from_strings(&rif);
    if let Some(i) = selezionata {
        d.set_selected(i as u32);
    }
    d.set_halign(gtk::Align::Start);
    d
}

/// Tendina che seleziona la voce uguale a `valore` (o la prima).
pub fn tendina_valore(voci: &[&str], valore: &str) -> gtk::DropDown {
    tendina(voci, Some(voci.iter().position(|v| *v == valore).unwrap_or(0)))
}

/// Testo della voce selezionata nella tendina (non tradotto: le voci sono chiavi).
pub fn valore_tendina(voci: &[&str], d: &gtk::DropDown) -> String {
    voci.get(d.selected() as usize).copied().unwrap_or("").to_string()
}

pub fn casella(testo: &str, attiva: bool) -> gtk::CheckButton {
    let c = gtk::CheckButton::with_mnemonic(&tr(testo));
    c.set_active(attiva);
    c
}

pub fn campo_testo(testo: &str) -> gtk::Entry {
    let e = gtk::Entry::new();
    e.set_text(testo);
    // Invio in un campo = pulsante predefinito (OK), come in VirtualBox.
    e.set_activates_default(true);
    e
}

/// Schede interne di una sezione.
pub fn schede(pagine: &[(&str, gtk::Widget)]) -> gtk::Notebook {
    let n = gtk::Notebook::new();
    n.add_css_class("schede-impostazioni");
    for (titolo, w) in pagine {
        let l = gtk::Label::with_mnemonic(&tr(titolo));
        n.append_page(w, Some(&l));
    }
    n
}

/// Colori della barra sotto i cursori: verde (consigliato), arancio, rosso.
#[derive(Clone, Copy)]
pub struct Soglie {
    pub verde_fino: f64,
    pub arancio_fino: f64,
}

/// Cursore + casella numerica con unità ("4096 MB") + etichette min/max,
/// come i controlli di VirtualBox. Restituisce il contenitore e l'Adjustment.
pub fn cursore(
    min: f64,
    max: f64,
    valore: f64,
    unita: &str,
    etichetta_min: &str,
    etichetta_max: &str,
    soglie: Option<Soglie>,
) -> (gtk::Grid, gtk::Adjustment) {
    let adj = gtk::Adjustment::new(valore.clamp(min, max), min, max, 1.0, ((max - min) / 16.0).max(1.0).round(), 0.0);
    let g = gtk::Grid::new();
    g.set_column_spacing(8);
    g.set_hexpand(true);

    let scala = gtk::Scale::new(gtk::Orientation::Horizontal, Some(&adj));
    scala.set_draw_value(false);
    scala.set_hexpand(true);
    scala.set_size_request(260, -1);
    g.attach(&scala, 0, 0, 2, 1);

    let spin = gtk::SpinButton::new(Some(&adj), 1.0, 0);
    spin.set_width_chars(8);
    spin.set_valign(gtk::Align::Center);
    let u = unita.to_string();
    spin.connect_output(move |s| {
        let v = s.value().round() as i64;
        s.set_text(&if u.is_empty() { v.to_string() } else if u == "%" { format!("{v}%") } else { format!("{v} {u}") });
        glib::Propagation::Stop
    });
    spin.connect_input(|s| {
        let cifre: String = s.text().chars().filter(|c| c.is_ascii_digit()).collect();
        cifre.parse::<f64>().ok().map(Ok)
    });
    g.attach(&spin, 2, 0, 1, 1);

    if let Some(s) = soglie {
        let barra = gtk::DrawingArea::new();
        barra.set_content_height(4);
        barra.set_margin_start(6);
        barra.set_margin_end(6);
        barra.set_draw_func(move |_, cr, w, h| {
            let w = w as f64;
            let campo = (max - min).max(1.0);
            let x1 = ((s.verde_fino - min) / campo).clamp(0.0, 1.0) * w;
            let x2 = ((s.arancio_fino - min) / campo).clamp(0.0, 1.0) * w;
            for (da, a, (r, g, b)) in [
                (0.0, x1, (0.55, 0.85, 0.55)),
                (x1, x2, (0.98, 0.72, 0.55)),
                (x2, w, (0.95, 0.55, 0.55)),
            ] {
                if a > da {
                    cr.set_source_rgb(r, g, b);
                    cr.rectangle(da, 0.0, a - da, h as f64);
                    let _ = cr.fill();
                }
            }
        });
        g.attach(&barra, 0, 1, 2, 1);
    }

    let lmin = gtk::Label::new(Some(&tr(etichetta_min)));
    lmin.set_xalign(0.0);
    lmin.set_hexpand(true);
    lmin.add_css_class("etichetta-limite");
    let lmax = gtk::Label::new(Some(&tr(etichetta_max)));
    lmax.set_xalign(1.0);
    lmax.add_css_class("etichetta-limite");
    g.attach(&lmin, 0, 2, 1, 1);
    g.attach(&lmax, 1, 2, 1, 1);
    (g, adj)
}

/// Pagina di una scheda: un contenitore con margine, pronta per una griglia.
pub fn pagina(figlio: &impl IsA<gtk::Widget>) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.add_css_class("pagina-scheda");
    b.append(figlio);
    b.upcast()
}

/// Etichetta informativa ridotta (testo grigio, a capo).
pub fn nota(testo: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(&tr(testo)));
    l.set_xalign(0.0);
    l.set_wrap(true);
    l.set_wrap_mode(pango::WrapMode::WordChar);
    l.add_css_class("nota");
    l
}

/// Raccoglie tutti i testi visibili di un albero di widget (per la ricerca).
pub fn testi_widget(w: &gtk::Widget, out: &mut Vec<String>) {
    if let Some(l) = w.downcast_ref::<gtk::Label>() {
        out.push(l.text().to_lowercase().replace('_', ""));
    } else if let Some(c) = w.downcast_ref::<gtk::CheckButton>() {
        if let Some(t) = c.label() {
            out.push(t.to_lowercase().replace('_', ""));
        }
    } else if let Some(n) = w.downcast_ref::<gtk::Notebook>() {
        for i in 0..n.n_pages() {
            if let Some(p) = n.nth_page(Some(i)) {
                if let Some(t) = n.tab_label_text(&p) {
                    out.push(t.to_lowercase().replace('_', ""));
                }
            }
        }
    }
    let mut figlio = w.first_child();
    while let Some(f) = figlio {
        testi_widget(&f, out);
        figlio = f.next_sibling();
    }
}

// ---------------------------------------------------------------------------
// Scelta del sistema operativo: SO → Distribuzione → Versione + icona.
// Usata dalle Impostazioni (Generale) e dalla procedura Nuova macchina virtuale.

fn distribuzioni(famiglia: &str) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for t in crate::so::CATALOGO.iter().filter(|t| crate::so::visibile(t) && t.famiglia == famiglia && !t.distribuzione.is_empty()) {
        if !v.contains(&t.distribuzione) {
            v.push(t.distribuzione);
        }
    }
    v
}

fn versioni(famiglia: &str, distribuzione: &str) -> Vec<&'static crate::so::TipoSo> {
    crate::so::CATALOGO
        .iter()
        .filter(|t| crate::so::visibile(t) && t.famiglia == famiglia && (distribuzione.is_empty() || t.distribuzione == distribuzione))
        .collect()
}

pub struct SceltaSo {
    /// Seleziona da programma un tipo (es. riconosciuto dal nome della VM).
    pub imposta: Rc<dyn Fn(&str)>,
}

/// Mette le tre tendine nelle righe `r`, `r+1`, `r+2` della griglia e l'icona a
/// destra. `cambio` è chiamata a ogni nuovo tipo scelto (anche da `imposta`).
pub fn scelta_so(g: &gtk::Grid, r: i32, id: &str, cambio: Rc<dyn Fn(&'static crate::so::TipoSo)>) -> SceltaSo {
    use crate::so::FAMIGLIE;
    let fam = tendina(&FAMIGLIE, Some(0));
    riga(g, r, "S_O", &fam);
    let distr = gtk::DropDown::from_strings(&[]);
    distr.set_hexpand(true);
    riga(g, r + 1, "_Distribuzione SO", &distr);
    let vers = gtk::DropDown::from_strings(&[]);
    riga(g, r + 2, "_Versione SO", &vers);
    for d in [&fam, &distr, &vers] {
        d.set_halign(gtk::Align::Fill);
    }
    let icona = gtk::Image::new();
    icona.set_pixel_size(32);
    icona.set_valign(gtk::Align::Start);
    g.attach(&icona, 2, r, 1, 2);

    let blocco = Rc::new(Cell::new(false));
    let scelto = {
        let (icona, cambio) = (icona.clone(), cambio.clone());
        Rc::new(move |t: &'static crate::so::TipoSo| {
            if let Some(tx) = crate::ui::icone::texture(t.icona, 32) {
                icona.set_paintable(Some(&tx));
            }
            cambio(t);
        })
    };
    let corrente_famiglia = {
        let fam = fam.clone();
        move || FAMIGLIE[(fam.selected() as usize).min(FAMIGLIE.len() - 1)]
    };
    let riempi_versioni = {
        let (distr, vers, blocco, scelto, cf) = (distr.clone(), vers.clone(), blocco.clone(), scelto.clone(), corrente_famiglia.clone());
        Rc::new(move |scegli: Option<&str>| {
            let famiglia = cf();
            let ds = distribuzioni(famiglia);
            let d = ds.get(distr.selected() as usize).copied().unwrap_or("");
            let vs = versioni(famiglia, d);
            blocco.set(true);
            let voci: Vec<&str> = vs.iter().map(|t| t.descrizione).collect();
            vers.set_model(Some(&gtk::StringList::new(&voci)));
            // senza una scelta si propone quella di VirtualBox
            let proposta = crate::so::predefinito(famiglia, d).map(|t| t.id);
            let i = scegli.or(proposta).and_then(|id| vs.iter().position(|t| t.id == id)).unwrap_or(0);
            vers.set_selected(i as u32);
            blocco.set(false);
            if let Some(t) = vs.get(i) {
                scelto(t);
            }
        })
    };
    let riempi_distribuzioni = {
        let (distr, blocco, rv, cf) = (distr.clone(), blocco.clone(), riempi_versioni.clone(), corrente_famiglia.clone());
        Rc::new(move |scegli_distr: Option<&str>, scegli_id: Option<&str>| {
            let famiglia = cf();
            let ds = distribuzioni(famiglia);
            blocco.set(true);
            distr.set_model(Some(&gtk::StringList::new(&ds)));
            let proposta = crate::so::predefinito(famiglia, "").map(|t| t.distribuzione);
            let i = scegli_distr.or(proposta).and_then(|n| ds.iter().position(|d| *d == n)).unwrap_or(0);
            distr.set_selected(i as u32);
            distr.set_sensitive(!ds.is_empty());
            blocco.set(false);
            rv(scegli_id);
        })
    };
    let imposta: Rc<dyn Fn(&str)> = {
        let (fam, blocco, rd) = (fam.clone(), blocco.clone(), riempi_distribuzioni.clone());
        Rc::new(move |id: &str| {
            let t = crate::so::cerca(id);
            blocco.set(true);
            fam.set_selected(FAMIGLIE.iter().position(|f| *f == t.famiglia).unwrap_or(0) as u32);
            blocco.set(false);
            rd(Some(t.distribuzione), Some(t.id));
        })
    };
    imposta(id);
    {
        let (rd, blocco) = (riempi_distribuzioni.clone(), blocco.clone());
        fam.connect_selected_notify(move |_| {
            if !blocco.get() {
                rd(None, None)
            }
        });
    }
    {
        let (rv, blocco) = (riempi_versioni.clone(), blocco.clone());
        distr.connect_selected_notify(move |_| {
            if !blocco.get() {
                rv(None)
            }
        });
    }
    {
        let (distr, blocco, scelto, cf) = (distr.clone(), blocco.clone(), scelto.clone(), corrente_famiglia.clone());
        vers.connect_selected_notify(move |v| {
            if blocco.get() {
                return;
            }
            let famiglia = cf();
            let ds = distribuzioni(famiglia);
            let d = ds.get(distr.selected() as usize).copied().unwrap_or("");
            if let Some(t) = versioni(famiglia, d).get(v.selected() as usize) {
                scelto(t);
            }
        });
    }
    SceltaSo { imposta }
}

/// Tendina "percorso | Altro... | Ripristina" di VirtualBox.
pub fn tendina_percorso(
    valore: &str,
    cartella: bool,
    predefinito: String,
    padre: Rc<RefCell<Option<gtk::Window>>>,
    cambiato: Rc<dyn Fn(String)>,
) -> gtk::DropDown {
    let d = gtk::DropDown::from_strings(&[valore, &tr("Altro..."), &tr("Ripristina")]);
    d.set_hexpand(true);
    let attuale = Rc::new(RefCell::new(valore.to_string()));
    let imposta = {
        let (d, attuale, cambiato) = (d.clone(), attuale.clone(), cambiato.clone());
        Rc::new(move |v: String| {
            if let Some(m) = d.model().and_downcast::<gtk::StringList>() {
                m.splice(0, 1, &[v.as_str()]);
            }
            d.set_selected(0);
            *attuale.borrow_mut() = v.clone();
            cambiato(v);
        })
    };
    d.connect_selected_notify(move |d| match d.selected() {
        1 => {
            d.set_selected(0);
            let titolo = if cartella { tr("Scegli la cartella predefinita delle macchine") } else { tr("Scegli la libreria di autenticazione") };
            let azione = if cartella { gtk::FileChooserAction::SelectFolder } else { gtk::FileChooserAction::Open };
            let fc = gtk::FileChooserNative::new(Some(&titolo), padre.borrow().as_ref(), azione, Some(&tr("_Scegli")), Some(&tr("_Annulla")));
            if cartella {
                let _ = fc.set_current_folder(Some(&gtk::gio::File::for_path(attuale.borrow().as_str())));
            }
            let tieni = Rc::new(RefCell::new(None::<gtk::FileChooserNative>));
            let (t2, imposta) = (tieni.clone(), imposta.clone());
            fc.connect_response(move |fc, r| {
                if r == gtk::ResponseType::Accept {
                    if let Some(p) = fc.file().and_then(|f| f.path()) {
                        imposta(p.to_string_lossy().to_string());
                    }
                }
                t2.borrow_mut().take();
            });
            fc.show();
            *tieni.borrow_mut() = Some(fc);
        }
        2 => imposta(predefinito.clone()),
        _ => {}
    });
    d
}
