// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Piccole funzioni di supporto per l'interfaccia.

use gtk::prelude::*;

/// Traduzione dei testi. Per ora l'interfaccia è in italiano; il punto unico
/// di passaggio permetterà di aggiungere le altre lingue senza toccare il codice.
pub fn tr(s: &str) -> String {
    s.to_string()
}

/// Dimensione in formato italiano, come VirtualBox: "25,00 GB", "2,00 MB".
pub fn dimensione(byte: u64) -> String {
    const UNITA: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = byte as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITA.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{byte} B")
    } else {
        format!("{v:.2} {}", UNITA[i]).replace('.', ",")
    }
}

/// Etichetta allineata a sinistra.
pub fn etichetta(testo: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(testo));
    l.set_xalign(0.0);
    l
}

/// Etichetta con markup Pango.
pub fn etichetta_markup(markup: &str) -> gtk::Label {
    let l = gtk::Label::new(None);
    l.set_markup(markup);
    l.set_xalign(0.0);
    l
}

pub fn svuota(contenitore: &gtk::Box) {
    while let Some(figlio) = contenitore.first_child() {
        contenitore.remove(&figlio);
    }
}

/// Finestra di avviso "funzione non ancora disponibile".
pub fn non_disponibile(parent: Option<&gtk::Window>, funzione: &str) {
    let d = gtk::MessageDialog::new(
        parent,
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        gtk::MessageType::Info,
        gtk::ButtonsType::Ok,
        &format!("«{funzione}» non è ancora disponibile in questa versione di Bisarca VM."),
    );
    d.set_title(Some("Bisarca VM"));
    d.connect_response(|d, _| d.close());
    d.present();
}

thread_local! {
    /// L'ultimo menu creato al volo, ancora attaccato al suo widget.
    static MENU_AL_VOLO: std::cell::RefCell<Option<gtk::glib::WeakRef<gtk::Popover>>> = const { std::cell::RefCell::new(None) };
}

/// Apre un menu creato al volo, già attaccato al suo widget. Alla chiusura non
/// lo si stacca: GTK 4.6 lo crederebbe ancora sotto il puntatore e alla
/// successiva impaginazione il programma cadrebbe. Si stacca quando se ne apre
/// un altro o quando sparisce il widget che lo contiene.
pub fn apri_al_volo(pop: &impl IsA<gtk::Popover>) {
    let stacca = |p: gtk::Popover| {
        if p.parent().is_some() {
            p.unparent();
        }
    };
    let pop = pop.upcast_ref::<gtk::Popover>();
    if let Some(p) = MENU_AL_VOLO.with(|m| m.replace(Some(pop.downgrade()))).and_then(|p| p.upgrade()) {
        stacca(p);
    }
    if let Some(padre) = pop.parent() {
        let debole = pop.downgrade();
        padre.connect_destroy(move |_| {
            if let Some(p) = debole.upgrade() {
                stacca(p);
            }
        });
    }
    pop.popup();
}

/// Il testo fra `<a …>` e `</a>`: inizio e fine, in byte, nel testo senza markup.
fn tratti_link(markup: &str) -> Vec<(usize, usize)> {
    let puro = |m: &str| gtk::pango::parse_markup(m, '\0').map(|(_, t, _)| t.len()).unwrap_or(0);
    let (mut v, mut pos, mut resto) = (Vec::new(), 0, markup);
    while let Some((prima, dopo)) = resto.split_once("<a ") {
        let Some((dentro, coda)) = dopo.split_once('>').and_then(|(_, d)| d.split_once("</a>")) else { break };
        let inizio = pos + puro(prima);
        pos = inizio + puro(dentro);
        v.push((inizio, pos));
        resto = coda;
    }
    v
}

/// Sottolinea i link di un'etichetta, come in VirtualBox. GTK 4.6 toglie la
/// sottolineatura ai link, da CSS e da markup: qui la si disegna sotto il testo.
pub fn sottolinea_link(l: &gtk::Label) -> gtk::Overlay {
    let tratti = tratti_link(&l.label());
    let linee = gtk::DrawingArea::new();
    linee.set_can_target(false);
    let etichetta = l.downgrade();
    linee.set_draw_func(move |_, cr, _, _| {
        let Some(l) = etichetta.upgrade() else { return };
        let (ox, oy) = l.layout_offsets();
        let layout = l.layout();
        let px = |v: i32| v as f64 / gtk::pango::SCALE as f64;
        cr.set_source_rgb(0.0, 0.0, 0xee as f64 / 255.0);
        cr.set_line_width(1.0);
        let mut righe = layout.iter();
        loop {
            if let Some(riga) = righe.line_readonly() {
                let (da, a) = (riga.start_index() as usize, (riga.start_index() + riga.length()) as usize);
                let y = (oy as f64 + px(righe.baseline())).round() + 1.5;
                let x0 = ox as f64 + px(righe.line_extents().1.x());
                for (i, f) in tratti.iter().map(|(i, f)| (*i.max(&da), *f.min(&a))).filter(|(i, f)| i < f) {
                    cr.move_to(x0 + px(riga.index_to_x(i as i32, false)), y);
                    cr.line_to(x0 + px(riga.index_to_x(f as i32, false)), y);
                }
            }
            if !righe.next_line() {
                break;
            }
        }
        let _ = cr.stroke();
    });
    let o = gtk::Overlay::new();
    o.set_child(Some(l));
    o.add_overlay(&linee);
    o
}

#[cfg(test)]
mod test {
    #[test]
    fn tratti_dei_link() {
        let v = super::tratti_link("Vai alla <a href=\"x\">pagina è qui</a> &amp; <b>poi</b> <a href=\"y\">là</a>.");
        let puro = "Vai alla pagina è qui & poi là.";
        assert_eq!(v.iter().map(|(a, b)| &puro[*a..*b]).collect::<Vec<_>>(), ["pagina è qui", "là"]);
    }

    #[test]
    fn dimensioni_italiane() {
        assert_eq!(super::dimensione(25 * 1024 * 1024 * 1024), "25,00 GB");
        assert_eq!(super::dimensione(2 * 1024 * 1024), "2,00 MB");
        assert_eq!(super::dimensione(512), "512 B");
    }
}

/// Tasti che in un campo di testo servono per scrivere (seleziona tutto,
/// copia, incolla, taglia, annulla, ripeti).
fn tasto_di_scrittura(accel: &str) -> bool {
    let Some((tasto, mod_)) = gtk::accelerator_parse(accel) else { return false };
    let t = tasto.to_lower().name().map(|n| n.to_string()).unwrap_or_default();
    mod_.contains(gtk::gdk::ModifierType::CONTROL_MASK) && !mod_.contains(gtk::gdk::ModifierType::ALT_MASK) && ["a", "c", "v", "x", "z", "y"].contains(&t.as_str())
}

/// Le scorciatoie dell'applicazione hanno la precedenza sui campi di testo: con
/// Ctrl+A = «Apri...» (come in VirtualBox) Ctrl+A non selezionerebbe il testo.
/// Finché `campo` ha il fuoco quelle scorciatoie si tolgono, poi si rimettono.
pub fn proteggi_campo(campo: &impl IsA<gtk::Widget>) {
    use std::cell::RefCell;
    use std::rc::Rc;
    let tolte: Rc<RefCell<Vec<(String, Vec<String>)>>> = Rc::new(RefCell::new(Vec::new()));
    let app = |w: &Option<gtk::Widget>| w.as_ref()?.root().and_then(|r| r.downcast::<gtk::Window>().ok()).and_then(|w| w.application());
    let fuoco = gtk::EventControllerFocus::new();
    {
        let tolte = tolte.clone();
        fuoco.connect_enter(move |c| {
            let Some(app) = app(&c.widget()) else { return };
            let mut tolte = tolte.borrow_mut();
            if !tolte.is_empty() {
                return;
            }
            for azione in app.list_action_descriptions() {
                let accels: Vec<String> = app.accels_for_action(&azione).iter().map(|s| s.to_string()).collect();
                if accels.iter().any(|a| tasto_di_scrittura(a)) {
                    let resto: Vec<&str> = accels.iter().filter(|a| !tasto_di_scrittura(a)).map(String::as_str).collect();
                    app.set_accels_for_action(&azione, &resto);
                    tolte.push((azione.to_string(), accels));
                }
            }
        });
    }
    fuoco.connect_leave(move |c| {
        let Some(app) = app(&c.widget()) else { return };
        for (azione, accels) in tolte.borrow_mut().drain(..) {
            let a: Vec<&str> = accels.iter().map(String::as_str).collect();
            app.set_accels_for_action(&azione, &a);
        }
    });
    campo.add_controller(fuoco);
}
