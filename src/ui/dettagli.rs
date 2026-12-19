// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Scheda "Dettagli" della macchina selezionata: le stesse sezioni, nello
//! stesso ordine e con le stesse voci del gestore di VirtualBox 7.x.

use gtk::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;
use std::cell::RefCell;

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
                    let nome = std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
                    match glob.supporto(p) {
                        Some(s) => format!("{nome} ({}, {})", s.tipo, dimensione(s.dimensione_virtuale)),
                        None => nome,
                    }
                }
                (TipoDispositivo::DiscoFisso, None) => tr("Vuoto"),
                (t, None) => format!("[{}] {}", tr(t.etichetta()), tr("Vuoto")),
                (t, Some(p)) => {
                    let nome = std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
                    format!("[{}] {nome}", tr(t.etichetta()))
                }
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

/// Costruisce il contenuto completo della scheda Dettagli per `vm`.
pub fn costruisci(vm: &Vm, glob: &Globale) -> gtk::Widget {
    ATTUALE.with(|a| *a.borrow_mut() = Some(vm.clone()));
    let tipo = vm.tipo();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.add_css_class("dettagli");

    // --- riga superiore: Generale + Sistema a sinistra, Anteprima a destra ---
    let alto = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let sinistra = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sinistra.set_hexpand(true);
    sinistra.add_css_class("sezione-sinistra");

    sinistra.append(&sezione(
        "sez-generale",
        "Generale",
        &[rm("Nome", vm.nome.clone(), "nome"), rm("Sistema operativo", tipo.descrizione, "tipo")],
    ));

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
    let mut righe_sistema = vec![
        rm("Memoria di base", format!("{} MB", vm.sistema.memoria_mb), "memoria"),
        r("Processori", vm.sistema.cpu.to_string()),
        rm("Ordine di avvio", ordine.join(", "), "avvio"),
    ];
    if vm.sistema.firmware == Firmware::Efi {
        righe_sistema.push(r("EFI", tr("Abilitato")));
    }
    if vm.sistema.tpm != "Nessuno" {
        righe_sistema.push(r("TPM", vm.sistema.tpm.clone()));
    }
    if vm.sistema.secure_boot {
        righe_sistema.push(r("Secure Boot", tr("Abilitato")));
    }
    if !acc.is_empty() {
        righe_sistema.push(r("Accelerazione", acc.join(", ")));
    }
    sinistra.append(&sezione("sez-sistema", "Sistema", &righe_sistema));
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
    col.append(&alto);

    // --- sezioni a tutta larghezza ---
    let sch = &vm.schermo;
    col.append(&sezione(
        "sez-schermo",
        "Schermo",
        &[
            r("Memoria video", format!("{} MB", sch.memoria_video_mb)),
            rm("Scheda grafica", sch.scheda.etichetta(), "grafica"),
            r("Server di desktop remoto", abilitato(sch.desktop_remoto)),
            r("Registrazione", tr(if sch.registrazione { "Abilitata" } else { "Disabilitata" })),
        ],
    ));
    col.append(&sezione("sez-archiviazione", "Archiviazione", &righe_archiviazione(vm, glob)));

    let audio = if vm.audio.abilitato {
        vec![rm("Driver host", tr(&vm.audio.driver), "audio-driver"), rm("Controller", vm.audio.controller.etichetta(), "audio-controller")]
    } else {
        vec![solo("Disabilitato")]
    };
    col.append(&sezione("sez-audio", "Audio", &audio));
    col.append(&sezione("sez-rete", "Rete", &righe_rete(vm)));

    let usb = if vm.usb.abilitato {
        let attivi = vm.usb.filtri.iter().filter(|f| f.attivo).count();
        vec![
            rm("Controller USB", vm.usb.controller.breve(), "usb"),
            r("Filtri dispositivi", format!("{} ({attivi} {})", vm.usb.filtri.len(), tr("attivo"))),
        ]
    } else {
        vec![solo("Disabilitato")]
    };
    col.append(&sezione("sez-usb", "USB", &usb));

    let cartelle = if vm.cartelle_condivise.is_empty() {
        vec![solo("Nessuna")]
    } else {
        vec![r("Cartelle condivise", vm.cartelle_condivise.len().to_string())]
    };
    col.append(&sezione("sez-cartelle", "Cartelle condivise", &cartelle));

    let descr = if vm.descrizione.trim().is_empty() { tr("Nessuna") } else { vm.descrizione.clone() };
    col.append(&sezione("sez-descrizione", "Descrizione", &[(String::new(), descr, String::new())]));

    let scorri = gtk::ScrolledWindow::new();
    scorri.set_hscrollbar_policy(gtk::PolicyType::Never);
    scorri.set_child(Some(&col));
    scorri.set_vexpand(true);
    scorri.upcast()
}

/// Pannello mostrato quando non c'è alcuna macchina selezionata.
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
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    b.set_margin_top(8);
    b.set_margin_bottom(8);
    b.set_margin_start(10);
    b.set_margin_end(10);
    b.append(contenuto);
    let pulsante = gtk::Button::new();
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    h.append(&icone::immagine("ok", 16));
    let l = gtk::Label::with_mnemonic(&tr("_OK"));
    h.append(&l);
    pulsante.set_child(Some(&h));
    pulsante.set_halign(gtk::Align::End);
    b.append(&pulsante);
    pop.set_child(Some(&b));
    pop.set_parent(ancora);
    {
        let p = pop.clone();
        pulsante.connect_clicked(move |_| {
            ok();
            p.popdown();
        });
    }
    pop.set_default_widget(Some(&pulsante));
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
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
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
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
            let voci = [
                ("Scegli/Crea un'immagine disco...", "crea", true),
                ("Scegli un file di disco...", "file", true),
                ("Rimuovi disco dal lettore virtuale", "togli", d.supporto.is_some()),
            ];
            let anc = ancora.clone();
            menu(ancora, &voci, move |scelta| match scelta.as_str() {
                "crea" => {
                    let _ = anc.activate_action("win.non-disponibile", Some(&tr("Selettore dei supporti").to_variant()));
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
