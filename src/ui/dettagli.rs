// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Scheda "Dettagli" della macchina selezionata: le stesse sezioni, nello
//! stesso ordine e con le stesse voci del gestore di VirtualBox 7.x.

use gtk::prelude::*;

use super::icone;
use super::util::{dimensione, etichetta, etichetta_markup, tr};
use crate::config::Globale;
use crate::vm::{Connessione, Firmware, TipoDispositivo, Vm};

/// Una sezione: intestazione (icona + titolo in grassetto) e righe "voce: valore".
fn sezione(icona: &str, titolo: &str, righe: &[(String, String)]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.add_css_class("sezione");

    let testa = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    testa.append(&icone::immagine(icona, 16));
    let t = etichetta(&tr(titolo));
    t.add_css_class("titolo-sezione");
    testa.append(&t);
    b.append(&testa);

    let griglia = gtk::Grid::new();
    griglia.set_column_spacing(10);
    griglia.set_row_spacing(0);
    for (i, (voce, valore)) in righe.iter().enumerate() {
        if voce.is_empty() {
            // riga di solo testo (es. "Nessuna")
            griglia.attach(&etichetta(valore), 0, i as i32, 2, 1);
            continue;
        }
        griglia.attach(&etichetta(voce), 0, i as i32, 1, 1);
        let v = etichetta(valore);
        v.set_wrap(true);
        v.set_selectable(false);
        griglia.attach(&v, 1, i as i32, 1, 1);
    }
    b.append(&griglia);
    b
}

fn r(voce: &str, valore: impl Into<String>) -> (String, String) {
    (format!("{}:", tr(voce)), valore.into())
}

fn solo(valore: &str) -> (String, String) {
    (String::new(), tr(valore))
}

fn abilitato(b: bool) -> String {
    tr(if b { "Abilitato" } else { "Disabilitato" })
}

fn righe_archiviazione(vm: &Vm, glob: &Globale) -> Vec<(String, String)> {
    let mut righe = Vec::new();
    for c in &vm.archiviazione {
        righe.push((format!("{} {}", tr("Controller:"), c.nome), String::new()));
        let mut disp = c.dispositivi.clone();
        disp.sort_by_key(|d| (d.porta, d.dispositivo));
        for d in disp {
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
            righe.push((posizione, valore));
        }
    }
    if righe.is_empty() {
        righe.push(solo("Nessuno"));
    }
    righe
}

fn righe_rete(vm: &Vm) -> Vec<(String, String)> {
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
        &[r("Nome", vm.nome.clone()), r("Sistema operativo", tipo.descrizione)],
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
    if !vm.sistema.paravirtualizzazione.is_empty() && vm.sistema.paravirtualizzazione != "Nessuna" {
        acc.push(format!("{} {}", tr("Paravirtualizzazione"), vm.sistema.paravirtualizzazione));
    }
    let mut righe_sistema = vec![
        r("Memoria di base", format!("{} MB", vm.sistema.memoria_mb)),
        r("Processori", vm.sistema.cpu.to_string()),
        r("Ordine di avvio", ordine.join(", ")),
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
            r("Scheda grafica", sch.scheda.etichetta()),
            r("Server di desktop remoto", abilitato(sch.desktop_remoto)),
            r("Registrazione", tr(if sch.registrazione { "Abilitata" } else { "Disabilitata" })),
        ],
    ));
    col.append(&sezione("sez-archiviazione", "Archiviazione", &righe_archiviazione(vm, glob)));

    let audio = if vm.audio.abilitato {
        vec![r("Driver host", tr(&vm.audio.driver)), r("Controller", vm.audio.controller.etichetta())]
    } else {
        vec![solo("Disabilitato")]
    };
    col.append(&sezione("sez-audio", "Audio", &audio));
    col.append(&sezione("sez-rete", "Rete", &righe_rete(vm)));

    let usb = if vm.usb.abilitato {
        let attivi = vm.usb.filtri.iter().filter(|f| f.attivo).count();
        vec![
            r("Controller USB", vm.usb.controller.breve()),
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
    col.append(&sezione("sez-descrizione", "Descrizione", &[(String::new(), descr)]));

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
