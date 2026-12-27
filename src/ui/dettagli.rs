// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Scheda "Dettagli" della macchina selezionata: le stesse sezioni, nello
//! stesso ordine e con le stesse voci del gestore di VirtualBox 7.x.

use gtk::prelude::*;
use gtk::gio;
use std::rc::Rc;
use std::cell::{Cell, RefCell};

use super::icone;
use super::util::{dimensione, etichetta, etichetta_markup, tr};
use crate::config::Globale;
use crate::vm::{Connessione, Firmware, TipoDispositivo, Vm};

/// Una sezione: intestazione (icona + titolo in grassetto) e righe "voce: valore".
/// Come in VirtualBox il titolo è un collegamento: un clic apre le
/// Impostazioni della macchina su quella sezione (`apre`).
fn sezione(icona: &str, titolo: &str, righe: &[Riga]) -> gtk::Box {
    let apre = match icona {
        "sez-generale" | "sez-descrizione" => "generale",
        "sez-sistema" => "sistema",
        "sez-schermo" => "schermo",
        "sez-archiviazione" => "archiviazione",
        "sez-audio" => "audio",
        "sez-rete" => "rete",
        "sez-usb" => "usb",
        "sez-cartelle" => "cartelle",
        "sez-seriali" => "seriali",
        _ => "",
    };
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.add_css_class("sezione");

    let testa = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    testa.append(&icone::immagine(icona, 16));
    let t = etichetta(&tr(titolo));
    t.add_css_class("titolo-sezione");
    testa.append(&t);
    let freccia = gtk::DrawingArea::new();
    freccia.set_content_width(14);
    freccia.set_content_height(14);
    freccia.set_hexpand(true);
    freccia.set_halign(gtk::Align::End);
    freccia.set_margin_end(6);
    freccia.add_css_class("freccia-sezione");
    testa.append(&freccia);
    if !apre.is_empty() {
        t.add_css_class("collegamento-sezione");
        t.set_cursor_from_name(Some("pointer"));
        let clic = gtk::GestureClick::new();
        let id = apre.to_string();
        clic.connect_released(move |g, _, _, _| {
            if let Some(w) = g.widget() {
                let _ = w.activate_action("win.impostazioni-sezione", Some(&id.to_variant()));
            }
        });
        t.add_controller(clic);
    }
    b.append(&testa);

    let griglia = gtk::Grid::new();
    griglia.set_column_spacing(10);
    griglia.set_row_spacing(0);
    for (i, (voce, valore, chiave)) in righe.iter().enumerate() {
        if voce.is_empty() {
            // riga di solo testo (es. "Nessuna")
            griglia.attach(&etichetta(valore), 0, i as i32, 2, 1);
            continue;
        }
        griglia.attach(&etichetta(voce), 0, i as i32, 1, 1);
        let v = etichetta(valore);
        v.set_wrap(true);
        v.set_selectable(false);
        if !chiave.is_empty() {
            modificabile(&v, chiave);
        }
        griglia.attach(&v, 1, i as i32, 1, 1);
    }
    b.append(&griglia);

    // Freccia di VirtualBox: compare passando sopra il titolo, «⌵» se la
    // sezione è aperta e «‹» se è chiusa; un clic la apre o la richiude.
    let chiave = icona.to_string();
    let chiusa = CHIUSE.with(|c| c.borrow().contains(&chiave));
    griglia.set_visible(!chiusa);
    let sopra = Rc::new(Cell::new(false));
    {
        let (g, sopra) = (griglia.clone(), sopra.clone());
        freccia.set_draw_func(move |_, cr, w, h| {
            if !sopra.get() {
                return;
            }
            let (w, h) = (w as f64, h as f64);
            cr.set_source_rgb(0.35, 0.35, 0.35);
            cr.set_line_width(1.0);
            if g.is_visible() {
                cr.move_to(1.5, h * 0.35);
                cr.line_to(w / 2.0, h * 0.7);
                cr.line_to(w - 1.5, h * 0.35);
            } else {
                cr.move_to(w * 0.65, 1.5);
                cr.line_to(w * 0.3, h / 2.0);
                cr.line_to(w * 0.65, h - 1.5);
            }
            let _ = cr.stroke();
        });
    }
    let movimento = gtk::EventControllerMotion::new();
    {
        let (f, s) = (freccia.clone(), sopra.clone());
        movimento.connect_enter(move |_, _, _| {
            s.set(true);
            f.queue_draw();
        });
    }
    {
        let (f, s) = (freccia.clone(), sopra.clone());
        movimento.connect_leave(move |_| {
            s.set(false);
            f.queue_draw();
        });
    }
    testa.add_controller(movimento);
    let clic = gtk::GestureClick::new();
    {
        let (g, f) = (griglia.clone(), freccia.clone());
        clic.connect_released(move |_, _, _, _| {
            let aperta = !g.is_visible();
            g.set_visible(aperta);
            f.queue_draw();
            CHIUSE.with(|c| {
                let mut c = c.borrow_mut();
                c.retain(|x| *x != chiave);
                if !aperta {
                    c.push(chiave.clone());
                }
            });
            let mut glob = Globale::carica();
            glob.dettagli_chiusi = CHIUSE.with(|c| c.borrow().clone());
            let _ = glob.salva();
        });
    }
    freccia.add_controller(clic);
    b
}

/// Riga dei Dettagli: voce, valore e, se si può cambiare con un clic come in
/// VirtualBox, la chiave dell'editor rapido.
type Riga = (String, String, String);

fn r(voce: &str, valore: impl Into<String>) -> Riga {
    (format!("{}:", tr(voce)), valore.into(), String::new())
}

/// Riga il cui valore si cambia con un clic (`chiave`, vedi `apri_editor`).
fn rm(voce: &str, valore: impl Into<String>, chiave: &str) -> Riga {
    (format!("{}:", tr(voce)), valore.into(), chiave.to_string())
}

fn solo(valore: &str) -> Riga {
    (String::new(), tr(valore), String::new())
}

fn abilitato(b: bool) -> String {
    tr(if b { "Abilitato" } else { "Disabilitato" })
}

fn righe_archiviazione(vm: &Vm, glob: &Globale) -> Vec<Riga> {
    let mut righe = Vec::new();
    for (ci, c) in vm.archiviazione.iter().enumerate() {
        righe.push((format!("{} {}", tr("Controller:"), c.nome), String::new(), String::new()));
        let mut disp = c.dispositivi.clone();
        disp.sort_by_key(|d| (d.porta, d.dispositivo));
        for d in disp {
            let di = c.dispositivi.iter().position(|x| x.porta == d.porta && x.dispositivo == d.dispositivo).unwrap_or(0);
            let chiave = if d.tipo == TipoDispositivo::DiscoFisso { String::new() } else { format!("supporto:{ci}:{di}") };
            let posizione = format!("  {}:", c.nome_posizione(d.porta, d.dispositivo));
            let valore = match (&d.tipo, &d.supporto) {
                (TipoDispositivo::DiscoFisso, Some(p)) => {
                    let nome = crate::supporti::nome_mostrato(p);
                    match glob.supporto(p) {
                        Some(s) => format!("{nome} ({}, {})", s.tipo, dimensione(s.dimensione_virtuale)),
                        None => nome,
                    }
                }
                (TipoDispositivo::DiscoFisso, None) => tr("Vuoto"),
                (t, None) => format!("[{}] {}", tr(t.etichetta()), tr("Vuoto")),
                (t, Some(p)) => format!("[{}] {}", tr(t.etichetta()), crate::host::nome_supporto(p)),
            };
            righe.push((posizione, valore, chiave));
        }
    }
    if righe.is_empty() {
        righe.push(solo("Nessuno"));
    }
    righe
}

fn righe_rete(vm: &Vm) -> Vec<Riga> {
    let mut righe = Vec::new();
    for (i, s) in vm.rete.iter().enumerate() {
        if !s.abilitata {
            continue;
        }
        let tra_parentesi = match s.connessione {
            Connessione::ReteInterna | Connessione::Bridge | Connessione::SoloHost | Connessione::ReteNat if !s.nome.is_empty() => {
                format!("{}, '{}'", tr(s.connessione.breve()), s.nome)
            }
            c => tr(c.breve()),
        };
        righe.push(r(&format!("Scheda {}", i + 1), format!("{} ({tra_parentesi})", s.modello.breve())));
    }
    if righe.is_empty() {
        righe.push(solo("Disabilitata"));
    }
    righe
}

fn righe_generale(vm: &Vm) -> Vec<Riga> {
    let tipo = vm.tipo();
    let mut righe = vec![rm("Nome", vm.nome.clone(), "nome"), rm("Sistema operativo", tipo.descrizione, "tipo")];
    // come VirtualBox: la riga «Gruppi» c'è solo per una macchina in un gruppo
    let gruppo = crate::gruppi::normalizza(&vm.gruppo);
    if gruppo != "/" {
        righe.push(r("Gruppi", crate::gruppi::etichetta(&gruppo).to_string()));
    }
    righe
}

fn righe_sistema(vm: &Vm) -> Vec<Riga> {
    let ordine: Vec<String> = vm
        .sistema
        .ordine_avvio
        .iter()
        .filter(|(_, on)| *on)
        .map(|(d, _)| tr(d.etichetta()))
        .collect();
    let mut acc = Vec::new();
    if vm.sistema.paginazione_nidificata {
        acc.push(tr("Paginazione nidificata"));
    }
    if let Some(pv) = vm.paravirtualizzazione_effettiva() {
        acc.push(format!("{} {pv}", tr("Paravirtualizzazione")));
    }
    let mut righe = vec![
        rm("Memoria di base", format!("{} MB", vm.sistema.memoria_mb), "memoria"),
        r("Processori", vm.sistema.cpu.to_string()),
        rm("Ordine di avvio", ordine.join(", "), "avvio"),
    ];
    if vm.sistema.firmware == Firmware::Efi {
        righe.push(r("EFI", tr("Abilitato")));
    }
    if vm.sistema.tpm != "Nessuno" {
        righe.push(r("TPM", vm.sistema.tpm.clone()));
    }
    if vm.sistema.secure_boot {
        righe.push(r("Secure Boot", tr("Abilitato")));
    }
    if !acc.is_empty() {
        righe.push(r("Accelerazione", acc.join(", ")));
    }
    righe
}

/// Riga superiore dei Dettagli: Generale e Sistema a sinistra, Anteprima a destra.
fn parte_alta(vm: &Vm) -> gtk::Box {
    // --- riga superiore: Generale + Sistema a sinistra, Anteprima a destra ---
    let alto = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let sinistra = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sinistra.set_hexpand(true);
    sinistra.add_css_class("sezione-sinistra");

    sinistra.append(&sezione("sez-generale", "Generale", &righe_generale(vm)));
    sinistra.append(&sezione("sez-sistema", "Sistema", &righe_sistema(vm)));
    alto.append(&sinistra);

    // Anteprima
    let anteprima = gtk::Box::new(gtk::Orientation::Vertical, 6);
    anteprima.add_css_class("sezione");
    let testa = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    testa.append(&icone::immagine("sez-anteprima", 16));
    let t = etichetta(&tr("Anteprima"));
    t.add_css_class("titolo-sezione");
    testa.append(&t);
    anteprima.append(&testa);
    let cornice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    cornice.add_css_class("anteprima-cornice");
    cornice.set_halign(gtk::Align::Center);
    cornice.set_valign(gtk::Align::Start);
    cornice.set_margin_start(6);
    cornice.set_margin_end(6);
    // L'etichetta stessa fa da schermo: nessun figlio con vexpand, che in GTK4
    // si propagherebbe ai contenitori e allungherebbe tutta la riga.
    let schermo = gtk::Label::new(Some(&vm.nome));
    schermo.add_css_class("anteprima-schermo");
    schermo.set_size_request(200, 112);
    schermo.set_wrap(true);
    schermo.set_justify(gtk::Justification::Center);
    cornice.append(&schermo);
    anteprima.append(&cornice);
    alto.append(&anteprima);
    alto
}

/// Dettagli di un gruppo selezionato: come VirtualBox, per ogni macchina del
/// gruppo (sottogruppi compresi) solo Generale, Sistema e Anteprima.
pub fn gruppo(vms: &[&Vm]) -> gtk::Widget {
    ATTUALE.with(|a| *a.borrow_mut() = None);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.add_css_class("dettagli");
    for vm in vms {
        col.append(&parte_alta(vm));
    }
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_hscrollbar_policy(gtk::PolicyType::Never);
    scorri.set_vexpand(true);
    scorri.set_child(Some(&col));
    scorri.upcast()
}

type Sezione = (&'static str, &'static str, Vec<Riga>);

/// Le sezioni a tutta larghezza, nell'ordine di VirtualBox.
fn sezioni_basse(vm: &Vm, glob: &Globale) -> Vec<Sezione> {
    let mut v: Vec<Sezione> = Vec::new();
    let sch = &vm.schermo;
    v.push(("sez-schermo",
        "Schermo",
        vec![
            r("Memoria video", format!("{} MB", sch.memoria_video_mb)),
            rm("Scheda grafica", sch.scheda.etichetta(), "grafica"),
            r("Server di desktop remoto", abilitato(sch.desktop_remoto)),
            r("Registrazione", tr(if sch.registrazione { "Abilitata" } else { "Disabilitata" })),
        ],
    ));
    v.push(("sez-archiviazione", "Archiviazione", righe_archiviazione(vm, glob)));

    let audio = if vm.audio.abilitato {
        vec![rm("Driver host", tr(&vm.audio.driver), "audio-driver"), rm("Controller", vm.audio.controller.etichetta(), "audio-controller")]
    } else {
        vec![solo("Disabilitato")]
    };
    v.push(("sez-audio", "Audio", audio));
    v.push(("sez-rete", "Rete", righe_rete(vm)));

    let usb = if vm.usb.abilitato {
        let attivi = vm.usb.filtri.iter().filter(|f| f.attivo).count();
        vec![
            rm("Controller USB", vm.usb.controller.breve(), "usb"),
            r("Filtri dispositivi", format!("{} ({attivi} {})", vm.usb.filtri.len(), tr("attivo"))),
        ]
    } else {
        vec![solo("Disabilitato")]
    };
    v.push(("sez-usb", "USB", usb));

    let cartelle = if vm.cartelle_condivise.is_empty() {
        vec![solo("Nessuna")]
    } else {
        vec![r("Cartelle condivise", vm.cartelle_condivise.len().to_string())]
    };
    v.push(("sez-cartelle", "Cartelle condivise", cartelle));

    let descr = if vm.descrizione.trim().is_empty() { tr("Nessuna") } else { vm.descrizione.clone() };
    v.push(("sez-descrizione", "Descrizione", vec![(String::new(), descr, String::new())]));
    v
}

/// Scheda «Informazioni» di un'istantanea: le sezioni dei Dettagli in riquadri,
/// sottolineato ciò che nella macchina di adesso è diverso.
pub fn informazioni(allora: &Vm, adesso: &Vm, percorso: &std::path::Path, glob: &Globale) -> Vec<gtk::Widget> {
    let tutte = |vm: &Vm| {
        let mut g = righe_generale(vm);
        g.push(r("Posizione del file delle impostazioni", percorso.to_string_lossy()));
        let mut v: Vec<Sezione> = vec![("sez-generale", "Generale", g), ("sez-sistema", "Sistema", righe_sistema(vm))];
        v.extend(sezioni_basse(vm, glob));
        v
    };
    let ora = tutte(adesso);
    tutte(allora)
        .into_iter()
        .map(|(icona, titolo, righe)| {
            let oggi = ora.iter().find(|(i, _, _)| *i == icona).map(|(_, _, r)| r.as_slice()).unwrap_or_default();
            let g = gtk::Grid::new();
            g.add_css_class("riquadro-informazioni");
            g.set_column_spacing(8);
            g.attach(&icone::immagine(icona, 16), 0, 0, 1, 1);
            let t = etichetta(&format!("{}:", tr(titolo)));
            t.add_css_class("titolo-sezione");
            g.attach(&t, 1, 0, 2, 1);
            for (i, (voce, valore, _)) in righe.iter().enumerate() {
                let uguale = oggi.iter().any(|(v, x, _)| v == voce && x == valore);
                let l = etichetta(valore);
                if !uguale {
                    // GTK 4.6 non disegna la sottolineatura del testo: la fa il bordo
                    l.set_halign(gtk::Align::Start);
                    l.add_css_class("diverso");
                }
                if voce.is_empty() {
                    g.attach(&l, 1, i as i32 + 1, 2, 1);
                } else {
                    let e = etichetta(voce);
                    e.set_valign(gtk::Align::Start);
                    g.attach(&e, 1, i as i32 + 1, 1, 1);
                    l.set_margin_start(16);
                    g.attach(&l, 2, i as i32 + 1, 1, 1);
                }
            }
            g.upcast()
        })
        .collect()
}

/// Costruisce il contenuto completo della scheda Dettagli per `vm`.
pub fn costruisci(vm: &Vm, glob: &Globale) -> gtk::Widget {
    ATTUALE.with(|a| *a.borrow_mut() = Some(vm.clone()));
    CHIUSE.with(|c| *c.borrow_mut() = glob.dettagli_chiusi.clone());
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.add_css_class("dettagli");

    col.append(&parte_alta(vm));

    for (icona, titolo, righe) in sezioni_basse(vm, glob) {
        col.append(&sezione(icona, titolo, &righe));
    }

    let scorri = gtk::ScrolledWindow::new();
    scorri.set_hscrollbar_policy(gtk::PolicyType::Never);
    scorri.set_child(Some(&col));
    scorri.set_vexpand(true);
    scorri.upcast()
}

/// Pannello mostrato quando non c'è alcuna macchina selezionata.
/// Al posto dei Dettagli di una macchina che non si legge: file ed errore.
pub fn inaccessibile(percorso: &std::path::Path, errore: &str) -> gtk::Widget {
    let v = gtk::Box::new(gtk::Orientation::Vertical, 10);
    v.set_margin_top(10);
    v.set_margin_start(10);
    v.set_margin_end(10);
    let file = gtk::glib::markup_escape_text(&percorso.to_string_lossy()).to_string();
    for t in [
        format!("{} <b>{file}</b>", tr("Impossibile leggere il file della macchina virtuale")),
        gtk::glib::markup_escape_text(errore).to_string(),
        tr("Rimetti il file al suo posto (o ricollega il disco che lo contiene) e scegli <b>Aggiorna</b>. Se la macchina non ti serve più, scegli <b>Macchina → Rimuovi</b>."),
    ] {
        let l = etichetta_markup(&t);
        l.set_wrap(true);
        l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        l.set_selectable(true);
        v.append(&l);
    }
    v.upcast()
}

pub fn vuoto() -> gtk::Widget {
    let l = etichetta_markup(&format!(
        "<span size='large'>{}</span>",
        tr("Nessuna macchina virtuale selezionata.")
    ));
    l.add_css_class("segnaposto");
    l.set_margin_top(20);
    l.set_margin_start(20);
    l.set_valign(gtk::Align::Start);
    l.upcast()
}

// ---------------------------------------------------------------------------
// Editor rapidi: come in VirtualBox un clic su alcuni valori dei Dettagli apre
// un piccolo riquadro (o un menu) per cambiarli senza aprire le Impostazioni.
// Verificati sul programma originale: Nome, Sistema operativo, Memoria di base,
// Ordine di avvio, Scheda grafica, Driver e Controller audio, Controller USB,
// lettori ottici e floppy.

/// Applica una modifica alla macchina selezionata e la salva (lo fa la
/// finestra principale, che sa dove sta il file e ricarica l'elenco).
pub type Modifica = Rc<dyn Fn(Box<dyn FnOnce(&mut Vm, &mut Globale)>)>;

thread_local! {
    static MODIFICA: RefCell<Option<Modifica>> = const { RefCell::new(None) };
    static ATTUALE: RefCell<Option<Vm>> = const { RefCell::new(None) };
    static CHIUSE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub fn imposta_modifica(m: Modifica) {
    MODIFICA.with(|x| *x.borrow_mut() = Some(m));
}

fn modifica(f: impl FnOnce(&mut Vm, &mut Globale) + 'static) {
    if let Some(m) = MODIFICA.with(|x| x.borrow().clone()) {
        m(Box::new(f));
    }
}

fn modificabile(v: &gtk::Label, chiave: &str) {
    v.add_css_class("valore-modificabile");
    v.set_cursor_from_name(Some("pointer"));
    let clic = gtk::GestureClick::new();
    let chiave = chiave.to_string();
    clic.connect_released(move |g, _, _, _| {
        if let Some(w) = g.widget() {
            apri_editor(&w, &chiave);
        }
    });
    v.add_controller(clic);
}

/// Riquadro con il campo e il pulsante OK sotto il valore cliccato.
fn riquadro(ancora: &gtk::Widget, contenuto: &impl IsA<gtk::Widget>, ok: impl Fn() + 'static) {
    let pop = gtk::Popover::new();
    pop.add_css_class("editor-rapido");
    pop.set_has_arrow(false);
    pop.set_position(gtk::PositionType::Bottom);
    // barra del titolo come la finestrella di VirtualBox: nome del programma
    // al centro e pulsante di chiusura a destra
    let esterno = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let barra = gtk::CenterBox::new();
    barra.add_css_class("barra-riquadro");
    let titolo = gtk::Label::new(Some("Bisarca VM"));
    titolo.add_css_class("titolo-riquadro");
    barra.set_center_widget(Some(&titolo));
    let chiudi = gtk::Button::new();
    chiudi.add_css_class("chiudi-riquadro");
    let x = gtk::Label::new(Some("✕"));
    chiudi.set_child(Some(&x));
    chiudi.set_valign(gtk::Align::Center);
    barra.set_end_widget(Some(&chiudi));
    esterno.append(&barra);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    b.set_margin_top(8);
    b.set_margin_bottom(8);
    b.set_margin_start(10);
    b.set_margin_end(10);
    b.append(contenuto);
    esterno.append(&b);
    let pulsante = gtk::Button::new();
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    h.append(&icone::immagine("ok", 16));
    let l = gtk::Label::with_mnemonic(&tr("_OK"));
    h.append(&l);
    pulsante.set_child(Some(&h));
    pulsante.set_halign(gtk::Align::End);
    b.append(&pulsante);
    pop.set_child(Some(&esterno));
    pop.set_parent(ancora);
    {
        let p = pop.clone();
        chiudi.connect_clicked(move |_| p.popdown());
    }
    {
        let p = pop.clone();
        pulsante.connect_clicked(move |_| {
            ok();
            p.popdown();
        });
    }
    pop.set_default_widget(Some(&pulsante));
    super::util::apri_al_volo(&pop);
}

/// Menu sotto il valore cliccato: (testo, azione con il suo valore, attiva).
fn menu(ancora: &gtk::Widget, voci: &[(&str, &str, bool)], scelto: impl Fn(String) + 'static) {
    let modello = gio::Menu::new();
    let gruppo = gio::SimpleActionGroup::new();
    let scelto = Rc::new(scelto);
    for (i, (testo, valore, attiva)) in voci.iter().enumerate() {
        let nome = format!("v{i}");
        modello.append(Some(&tr(testo)), Some(&format!("editor.{nome}")));
        let a = gio::SimpleAction::new(&nome, None);
        a.set_enabled(*attiva);
        let (v, s) = (valore.to_string(), scelto.clone());
        a.connect_activate(move |_, _| s(v.clone()));
        gruppo.add_action(&a);
    }
    let pop = gtk::PopoverMenu::from_model(Some(&modello));
    pop.set_has_arrow(false);
    pop.set_position(gtk::PositionType::Bottom);
    pop.set_halign(gtk::Align::Start);
    pop.insert_action_group("editor", Some(&gruppo));
    pop.set_parent(ancora);
    super::util::apri_al_volo(&pop);
}

fn riga_campo(testo: &str, campo: &impl IsA<gtk::Widget>) -> gtk::Grid {
    let g = gtk::Grid::new();
    g.set_column_spacing(8);
    g.set_row_spacing(6);
    super::impostazioni::campi::riga(&g, 0, testo, campo);
    g
}

fn apri_editor(ancora: &gtk::Widget, chiave: &str) {
    use super::impostazioni::campi::{cursore, scelta_so, tendina, tendina_valore, valore_tendina, Soglie};
    use crate::vm::{ControllerAudio, ControllerUsb, SchedaGrafica};
    let Some(vm) = ATTUALE.with(|a| a.borrow().clone()) else { return };
    let m = Rc::new(RefCell::new(vm.clone()));
    match chiave {
        "nome" => {
            let e = gtk::Entry::new();
            e.set_text(&vm.nome);
            e.set_width_chars(20);
            e.set_activates_default(true);
            super::util::proteggi_campo(&e);
            riquadro(ancora, &riga_campo("_Nome MV", &e), move || {
                let n = e.text().trim().to_string();
                if !n.is_empty() {
                    modifica(move |vm, _| vm.nome = n);
                }
            });
        }
        "tipo" => {
            let g = gtk::Grid::new();
            g.set_column_spacing(8);
            g.set_row_spacing(6);
            g.set_size_request(460, -1);
            let m2 = m.clone();
            scelta_so(&g, 0, &vm.tipo_so, Rc::new(move |t| m2.borrow_mut().tipo_so = t.id.to_string()));
            riquadro(ancora, &g, move || {
                let id = m.borrow().tipo_so.clone();
                modifica(move |vm, _| vm.tipo_so = id);
            });
        }
        "memoria" => {
            let ram = crate::host::ram_mb() as f64;
            let (c, adj) = cursore(
                4.0,
                ram,
                vm.sistema.memoria_mb as f64,
                "MB",
                "4 MB",
                &format!("{} MB", ram as u32),
                Some(Soglie { verde_fino: ram * 0.5, arancio_fino: ram * 0.8 }),
            );
            riquadro(ancora, &riga_campo("_Memoria di base", &c), move || {
                let v = adj.value() as u32;
                modifica(move |vm, _| vm.sistema.memoria_mb = v);
            });
        }
        "avvio" => {
            let o = super::impostazioni::generale::ordine_avvio(&m);
            riquadro(ancora, &riga_campo("Ordine dispositivi di avvio (solo _BIOS)", &o), move || {
                let v = m.borrow().sistema.ordine_avvio.clone();
                modifica(move |vm, _| vm.sistema.ordine_avvio = v);
            });
        }
        "grafica" => {
            let voci: Vec<&str> = SchedaGrafica::TUTTE.iter().map(|s| s.etichetta()).collect();
            let d = tendina(&voci, SchedaGrafica::TUTTE.iter().position(|x| *x == vm.schermo.scheda));
            riquadro(ancora, &riga_campo("Scheda _grafica", &d), move || {
                let v = SchedaGrafica::TUTTE[(d.selected() as usize).min(SchedaGrafica::TUTTE.len() - 1)];
                modifica(move |vm, _| vm.schermo.scheda = v);
            });
        }
        "audio-driver" => {
            let voci = super::impostazioni::periferiche::driver_audio();
            let d = tendina_valore(&voci, &vm.audio.driver);
            riquadro(ancora, &riga_campo("_Driver audio host", &d), move || {
                let v = valore_tendina(&voci, &d);
                modifica(move |vm, _| vm.audio.driver = v);
            });
        }
        "audio-controller" => {
            let voci: Vec<&str> = ControllerAudio::TUTTI.iter().map(|c| c.etichetta()).collect();
            let d = tendina(&voci, ControllerAudio::TUTTI.iter().position(|c| *c == vm.audio.controller));
            riquadro(ancora, &riga_campo("_Controller audio", &d), move || {
                let v = ControllerAudio::TUTTI[(d.selected() as usize).min(ControllerAudio::TUTTI.len() - 1)];
                modifica(move |vm, _| vm.audio.controller = v);
            });
        }
        "usb" => {
            let attuale = |c: ControllerUsb| vm.usb.abilitato && vm.usb.controller == c;
            let pallino = |on: bool, t: &str| if on { format!("• {}", tr(t)) } else { format!("   {}", tr(t)) };
            let voci = [
                (pallino(!vm.usb.abilitato, "Disabilitato"), "no"),
                (pallino(attuale(ControllerUsb::Ohci), "Controller USB 1.1 (OHCI)"), "ohci"),
                (pallino(attuale(ControllerUsb::Ehci), "Controller USB 2.0 (OHCI + EHCI)"), "ehci"),
                (pallino(attuale(ControllerUsb::Xhci), "Controller USB 3.0 (xHCI)"), "xhci"),
            ];
            let v: Vec<(&str, &str, bool)> = voci.iter().map(|(t, v)| (t.as_str(), *v, true)).collect();
            menu(ancora, &v, |scelta| {
                modifica(move |vm, _| match scelta.as_str() {
                    "no" => vm.usb.abilitato = false,
                    c => {
                        vm.usb.abilitato = true;
                        vm.usb.controller = match c {
                            "ohci" => ControllerUsb::Ohci,
                            "ehci" => ControllerUsb::Ehci,
                            _ => ControllerUsb::Xhci,
                        };
                    }
                });
            });
        }
        k if k.starts_with("supporto:") => {
            let mut parti = k.split(':').skip(1).filter_map(|x| x.parse::<usize>().ok());
            let (Some(ci), Some(di)) = (parti.next(), parti.next()) else { return };
            let Some(d) = vm.archiviazione.get(ci).and_then(|c| c.dispositivi.get(di)).cloned() else { return };
            let finestra = ancora.root().and_downcast::<gtk::Window>();
            let mut proprie: Vec<(String, String, bool)> = vec![
                ("Scegli/Crea un'immagine disco...".into(), "crea".into(), true),
                ("Scegli un file di disco...".into(), "file".into(), true),
            ];
            // i lettori ottici del computer, come in VirtualBox
            if d.tipo == TipoDispositivo::LettoreOttico {
                for u in crate::host::unita_ottiche() {
                    proprie.push((u.etichetta(), format!("host:{}", u.dispositivo), true));
                }
            }
            proprie.push(("Rimuovi disco dal lettore virtuale".into(), "togli".into(), d.supporto.is_some()));
            let voci: Vec<(&str, &str, bool)> = proprie.iter().map(|(a, b, c)| (a.as_str(), b.as_str(), *c)).collect();
            let nome_vm = vm.nome.clone();
            menu(ancora, &voci, move |scelta| match scelta.as_str() {
                k if k.starts_with(crate::vm::PREFISSO_UNITA_HOST) => {
                    let k = k.to_string();
                    modifica(move |vm, _| {
                        if let Some(x) = vm.archiviazione.get_mut(ci).and_then(|c| c.dispositivi.get_mut(di)) {
                            x.supporto = Some(k);
                        }
                    });
                }
                "crea" => {
                    let Some(f) = finestra.as_ref() else { return };
                    super::strumento_supporti::selettore(f, &nome_vm, d.tipo, move |p| {
                        modifica(move |vm, _| {
                            if let Some(x) = vm.archiviazione.get_mut(ci).and_then(|c| c.dispositivi.get_mut(di)) {
                                x.supporto = p.as_ref().map(|p| p.to_string_lossy().into_owned());
                            }
                        });
                    });
                }
                "file" => {
                    super::impostazioni::archiviazione::scegli_file(finestra.as_ref(), "Scegli un file di disco virtuale", d.tipo, move |p| {
                        modifica(move |vm, g| {
                            let rg = Rc::new(RefCell::new(std::mem::take(g)));
                            super::impostazioni::archiviazione::registra_supporto(&rg, &p);
                            *g = Rc::try_unwrap(rg).map(|c| c.into_inner()).unwrap_or_default();
                            if let Some(x) = vm.archiviazione.get_mut(ci).and_then(|c| c.dispositivi.get_mut(di)) {
                                x.supporto = Some(p.to_string_lossy().into_owned());
                            }
                        });
                    });
                }
                _ => modifica(move |vm, _| {
                    if let Some(x) = vm.archiviazione.get_mut(ci).and_then(|c| c.dispositivi.get_mut(di)) {
                        x.supporto = None;
                    }
                }),
            });
        }
        _ => {}
    }
}
