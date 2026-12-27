// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Strumenti Estensioni e Cloud. In VirtualBox il primo elenca i pacchetti di
//! estensione, il secondo le macchine su Oracle Cloud: in Bisarca il primo
//! mostra i componenti usati (`crate::componenti`), il secondo spiega che le
//! macchine stanno su questo computer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use super::finestra::{barra_pulsanti, pulsante_grande};
use super::util::{etichetta, etichetta_markup, tr};
use super::{icone, icone_menu, istantanee};
use crate::componenti::{self, Componente};

/// Titolo e larghezza (0 = tutto lo spazio che resta).
const COLONNE: [(&str, i32); 3] = [("Attivo", 80), ("Nome", 0), ("Versione", 150)];

pub struct Estensioni {
    pub radice: gtk::Box,
    pub azioni: Vec<gio::SimpleAction>,
    lista: gtk::ListBox,
    frecce: Vec<gtk::Label>,
    dettagli: gtk::Label,
    componenti: RefCell<Vec<Componente>>,
    ordine: Cell<(usize, bool)>,
    /// Lettura o installazione in corso.
    occupato: Cell<bool>,
}

fn larghezza(w: &impl IsA<gtk::Widget>, colonna: usize) {
    let l = COLONNE[colonna].1;
    w.set_hexpand(l == 0);
    if l > 0 {
        w.set_width_request(l);
    }
}

impl Estensioni {
    pub fn nuovo() -> Rc<Estensioni> {
        let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let barra = barra_pulsanti();
        barra.append(&pulsante_grande("estensione-installa", "Installa", Some("win.est-installa")));
        barra.append(&pulsante_grande("file-aggiorna", "Aggiorna", Some("win.est-aggiorna")));
        radice.append(&barra);

        let elenco = gtk::Box::new(gtk::Orientation::Vertical, 0);
        elenco.add_css_class("elenco-reti");
        elenco.add_css_class("riquadro");
        let testa = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        testa.add_css_class("testa");
        let (mut frecce, mut pulsanti) = (Vec::new(), Vec::new());
        for (c, (t, _)) in COLONNE.iter().enumerate() {
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let l = etichetta(&tr(t));
            l.set_hexpand(true);
            l.set_xalign(0.0);
            let f = etichetta("");
            h.append(&l);
            h.append(&f);
            let b = gtk::Button::new();
            b.set_child(Some(&h));
            larghezza(&b, c);
            testa.append(&b);
            frecce.push(f);
            pulsanti.push(b);
        }
        elenco.append(&testa);
        let lista = gtk::ListBox::new();
        let scorri = gtk::ScrolledWindow::builder().vexpand(true).child(&lista).build();
        elenco.append(&scorri);
        radice.append(&elenco);

        let dettagli = gtk::Label::builder().xalign(0.0).yalign(0.0).wrap(true).selectable(true).focusable(false).build();
        dettagli.add_css_class("dettagli-componente");
        // altezza fissa: l'elenco non si muove passando da un componente all'altro
        let sotto = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).min_content_height(150).child(&dettagli).build();
        radice.append(&sotto);

        let azioni = ["est-installa", "est-aggiorna", "est-copia"].map(|n| gio::SimpleAction::new(n, None)).to_vec();
        azioni.iter().for_each(|a| a.set_enabled(false));
        let g = Rc::new(Estensioni { radice, azioni, lista, frecce, dettagli, componenti: RefCell::default(), ordine: Cell::new((1, true)), occupato: Cell::new(false) });

        for (c, b) in pulsanti.into_iter().enumerate() {
            let d = Rc::downgrade(&g);
            b.connect_clicked(move |_| {
                if let Some(g) = d.upgrade() {
                    let (prima, su) = g.ordine.get();
                    g.ordine.set((c, prima != c || !su));
                    g.riempi();
                }
            });
        }
        let d = Rc::downgrade(&g);
        g.lista.connect_row_selected(move |_, _| {
            if let Some(g) = d.upgrade() {
                g.mostra();
            }
        });
        let fai: [fn(&Rc<Estensioni>); 3] = [Estensioni::installa, Estensioni::rileggi, |g| g.radice.clipboard().set_text(&componenti::in_testo(&g.componenti.borrow()))];
        for (a, f) in g.azioni.iter().zip(fai) {
            let d = Rc::downgrade(&g);
            a.connect_activate(move |_, _| {
                if let Some(g) = d.upgrade() {
                    f(&g);
                }
            });
        }
        let destro = gtk::GestureClick::new();
        destro.set_button(3);
        let d = Rc::downgrade(&g);
        destro.connect_pressed(move |gesto, _, x, y| {
            let Some(g) = d.upgrade() else { return };
            gesto.set_state(gtk::EventSequenceState::Claimed);
            if let Some(r) = g.lista.row_at_y(y as i32) {
                g.lista.select_row(Some(&r));
            }
            let Some(radice) = g.lista.root() else { return };
            let radice: gtk::Widget = radice.upcast();
            let (rx, ry) = g.lista.translate_coordinates(&radice, x, y).unwrap_or((x, y));
            icone_menu::contestuale(&radice, rx, ry, &super::menu::estensione());
        });
        g.lista.add_controller(destro);
        g
    }

    /// Lo strumento è comparso o sparito: da nascosto le scorciatoie non agiscono.
    pub fn apri(self: &Rc<Self>, si: bool) {
        if si {
            self.rileggi();
        } else {
            self.azioni.iter().for_each(|a| a.set_enabled(false));
        }
    }

    fn rileggi(self: &Rc<Self>) {
        if self.occupato.replace(true) {
            return;
        }
        if self.componenti.borrow().is_empty() {
            self.dettagli.set_text(&tr("Controllo dei componenti in corso…"));
        }
        let g = self.clone();
        glib::spawn_future_local(async move {
            let v = gio::spawn_blocking(componenti::rileva).await;
            g.occupato.set(false);
            if let Ok(v) = v {
                *g.componenti.borrow_mut() = v;
                g.riempi();
            }
        });
    }

    fn scelto(&self) -> Option<Componente> {
        let nome = self.lista.selected_row()?.widget_name();
        self.componenti.borrow().iter().find(|c| c.nome == nome).cloned()
    }

    fn riempi(&self) {
        let prima = self.scelto().map(|c| c.nome);
        let mut v = self.componenti.borrow().clone();
        let (c, su) = self.ordine.get();
        let chiave = |x: &Componente| match c {
            0 => (if x.attivo { "1" } else { "0" }).to_string(),
            1 => x.nome.to_lowercase(),
            _ => x.versione.clone(),
        };
        v.sort_by_key(chiave);
        if !su {
            v.reverse();
        }
        for (i, f) in self.frecce.iter().enumerate() {
            f.set_text(if i != c { "" } else if su { "▾" } else { "▴" });
        }
        while let Some(r) = self.lista.first_child() {
            self.lista.remove(&r);
        }
        for x in &v {
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let celle = [if x.attivo { tr("Sì") } else { tr("No") }, tr(x.nome), x.versione.clone()];
            for (c, t) in celle.iter().enumerate() {
                let l = etichetta(t);
                l.set_xalign(0.0);
                larghezza(&l, c);
                h.append(&l);
            }
            if !x.attivo || x.da_aggiornare {
                h.add_css_class("componente-manca");
            }
            let r = gtk::ListBoxRow::new();
            r.set_widget_name(x.nome);
            r.set_child(Some(&h));
            self.lista.append(&r);
        }
        let i = v.iter().position(|x| Some(x.nome) == prima).unwrap_or(0);
        self.lista.select_row(self.lista.row_at_index(i as i32).as_ref());
        self.mostra();
    }

    /// Dettagli del componente scelto e comandi possibili.
    fn mostra(&self) {
        let scelto = self.scelto();
        let visibile = self.radice.is_mapped();
        self.azioni[0].set_enabled(visibile && scelto.as_ref().is_some_and(|c| (!c.attivo || c.da_aggiornare) && c.permesso.is_some()));
        self.azioni[1].set_enabled(visibile);
        self.azioni[2].set_enabled(visibile && scelto.is_some());
        let Some(c) = scelto else { return };
        let e = |t: &str| glib::markup_escape_text(t).to_string();
        let mut t = format!("<b>{}</b>\n{}", e(&tr(c.nome)), e(&tr(c.serve)));
        if !c.attivo || c.da_aggiornare {
            let stato = if c.attivo { "Da aggiornare." } else { "Non attivo." };
            t += &format!("\n\n<b>{}</b>\n{}", e(&tr(stato)), e(&c.rimedio));
        } else if !c.origine.is_empty() {
            t += &format!("\n\n{}: {}", e(&tr("Origine")), e(&c.origine));
        }
        self.dettagli.set_markup(&t);
    }

    fn installa(self: &Rc<Self>) {
        let Some(p) = self.scelto().filter(|c| !c.attivo || c.da_aggiornare).and_then(|c| c.permesso) else { return };
        if self.occupato.replace(true) {
            return;
        }
        self.azioni[0].set_enabled(false);
        let g = self.clone();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || componenti::concedi(p)).await.unwrap_or_else(|_| Err("errore interno".into()));
            g.occupato.set(false);
            if let (Err(e), Some(w)) = (r, g.radice.root().and_downcast::<gtk::Window>()) {
                istantanee::errore(&w, &format!("{}\n\n{e}", tr("Il permesso non è stato installato.")));
            }
            g.rileggi();
        });
    }
}

/// Strumento Cloud: solo una spiegazione, perché non c'è niente da gestire.
pub fn pagina_cloud() -> gtk::Box {
    let v = gtk::Box::new(gtk::Orientation::Vertical, 14);
    v.set_margin_top(48);
    v.set_halign(gtk::Align::Center);
    v.append(&icone::immagine("tool-cloud", 64));
    let paragrafi = [
        "In VirtualBox questo strumento gestisce le macchine su Oracle Cloud, il servizio a pagamento di Oracle.",
        "Bisarca fa funzionare le macchine su questo computer: non serve un account e le macchine non vengono caricate su Internet. Qui non c'è quindi nulla da configurare.",
        "Per lavorare con una macchina di un servizio cloud, usa il sito o il programma di quel servizio.",
    ];
    let testo: Vec<String> = paragrafi.iter().map(|p| glib::markup_escape_text(&tr(p)).to_string()).collect();
    let l = etichetta_markup(&format!("<span size='large'><b>{}</b></span>\n\n{}", glib::markup_escape_text(&tr("Le tue macchine restano su questo computer")), testo.join("\n\n")));
    l.set_wrap(true);
    l.set_width_chars(64);
    l.set_max_width_chars(64);
    l.set_justify(gtk::Justification::Center);
    v.append(&l);
    v
}
