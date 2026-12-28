// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Finestra "<nome VM> - Impostazioni", come in VirtualBox 7.x: modalità
//! Base/Esperto e ricerca in alto, sezioni a sinistra, una sola pagina a
//! scorrimento a destra con tutti i gruppi, Aiuto/Annulla/OK in basso.

mod altre;
pub mod archiviazione;
pub mod campi;
mod cifratura;
pub mod generale;
pub mod periferiche;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use crate::caldo::{self, Accesso};
use crate::config::{self, Globale};
use crate::qemu;
use crate::ui::icone;
use crate::ui::util::tr;
use crate::vm::{Firmware, Vm};
use campi::Sezione;


/// Controlli prima di salvare: (errori bloccanti, avvisi).
fn verifica(vm: &Vm) -> (Vec<String>, Vec<String>) {
    let mut errori = Vec::new();
    let mut avvisi = Vec::new();
    if vm.nome.trim().is_empty() {
        errori.push(tr("Il nome della macchina virtuale non può essere vuoto."));
    }
    if vm.nome.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        errori.push(tr("Il nome non può contenere i caratteri / \\ : * ? \" < > |"));
    }
    if vm.sistema.secure_boot && vm.sistema.firmware != Firmware::Efi {
        errori.push(tr("Secure Boot richiede UEFI."));
    }
    if vm.cifra_dischi {
        let (nuova, conferma) = &vm.nuova_cifratura;
        if nuova != conferma {
            errori.push(tr("Le password di cifratura non coincidono."));
        } else if crate::cifratura::dischi(vm).is_empty() {
            errori.push(tr("La macchina non ha dischi da cifrare."));
        } else if nuova.is_empty() && crate::cifratura::cifrati(vm).is_empty() {
            errori.push(tr("Scrivi la password di cifratura dei dischi."));
        }
    }
    // testi di VirtualBox
    if !vm.sistema.io_apic && qemu::usa_q35(vm) {
        avvisi.push(tr("La funzionalità I/O APIC non è attualmente abilitata nella sezione Scheda madre della pagina Sistema. Questa funzionalità è necessaria per supportare un chipset di tipo ICH9. Sarà abilitata automaticamente se confermi le modifiche."));
    } else if !vm.sistema.io_apic && qemu::apic_necessaria(vm) {
        avvisi.push(tr("La funzionalità I/O APIC non è attualmente abilitata nella sezione Scheda madre della pagina Sistema. Questa funzionalità è richiesta per supportare più di un processore virtuale. Sarà attivata automaticamente se confermi le modifiche."));
    }
    let tipo = vm.tipo();
    if tipo.tpm && vm.sistema.tpm != "2.0" {
        avvisi.push(format!("{} {}", tipo.descrizione, tr("richiede TPM 2.0 per l'installazione.")));
    }
    if tipo.efi && vm.sistema.firmware != Firmware::Efi {
        avvisi.push(format!("{} {}", tipo.descrizione, tr("richiede UEFI.")));
    }
    let ram = crate::host::ram_mb();
    if vm.sistema.memoria_mb > ram * 8 / 10 {
        avvisi.push(tr("La memoria assegnata supera l'80% di quella del computer."));
    }
    (errori, avvisi)
}

/// Apre le Impostazioni della VM salvata in `percorso`. `salvato` viene
/// chiamata dopo un OK andato a buon fine. Con la macchina accesa o salvata
/// (`a`) restano attivi solo i campi che VirtualBox lascia cambiare.
pub fn apri(padre: &gtk::Window, percorso: PathBuf, mut vm: Vm, a: Accesso, glob: Globale, sezione_iniziale: Option<&str>, salvato: Rc<dyn Fn()>) {
    let vecchio_nome = vm.nome.clone();
    if a.accesa() {
        vm.cartelle_condivise.extend(caldo::cartelle(&vm).into_iter().filter(|c| c.di_passaggio));
    }
    let m: campi::Modello = Rc::new(RefCell::new(vm));
    let glob = Rc::new(RefCell::new(glob));
    let rif_finestra: Rc<RefCell<Option<gtk::Window>>> = Rc::new(RefCell::new(None));

    let finestra = gtk::Window::builder()
        .title(format!("{} - {}", m.borrow().nome, tr("Impostazioni")))
        .transient_for(padre)
        .modal(true)
        .default_width(1000)
        .default_height(700)
        .build();
    finestra.add_css_class("bisarca");
    finestra.add_css_class("finestra-impostazioni");
    *rif_finestra.borrow_mut() = Some(finestra.clone());

    let sezioni: Vec<Sezione> = vec![
        generale::generale(&m, a),
        generale::sistema(&m, a),
        periferiche::schermo(&m, a),
        archiviazione::archiviazione(&m, glob.clone(), rif_finestra.clone(), a),
        periferiche::audio(&m, a),
        periferiche::rete(&m, rif_finestra.clone(), a),
        periferiche::porte_seriali(&m, a),
        altre::usb(&m, a),
        altre::cartelle(&m, rif_finestra.clone(), a),
        altre::interfaccia(&m),
    ];

    let Telaio { ok, annulla, aiuto, icona_avviso, testo_avviso, nav, id_sezioni } = telaio(&finestra, &sezioni);

    // Avvisi aggiornati a ogni modifica (controllo leggero, ogni mezzo secondo).
    {
        let (m, ok, icona_avviso, testo_avviso, finestra) = (m.clone(), ok.clone(), icona_avviso.clone(), testo_avviso.clone(), finestra.downgrade());
        let aggiorna = move || {
            let (errori, avvisi) = verifica(&m.borrow());
            ok.set_sensitive(errori.is_empty());
            let tutti: Vec<String> = errori.iter().chain(avvisi.iter()).cloned().collect();
            icona_avviso.set_visible(!tutti.is_empty());
            testo_avviso.set_visible(!tutti.is_empty());
            if let Some(primo) = tutti.first() {
                let testo = if errori.is_empty() { tr("Attenzione") } else { tr("Rilevate impostazioni non valide") };
                testo_avviso.set_text(&format!("{testo}: {primo}"));
                testo_avviso.set_tooltip_text(Some(&tutti.join("\n")));
            }
        };
        aggiorna();
        glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
            if finestra.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            aggiorna();
            glib::ControlFlow::Continue
        });
    }

    // Titolo che segue il nome.
    {
        let (m, f) = (m.clone(), finestra.downgrade());
        glib::timeout_add_local(std::time::Duration::from_millis(400), move || {
            let Some(f) = f.upgrade() else { return glib::ControlFlow::Break };
            let t = format!("{} - {}", m.borrow().nome, tr("Impostazioni"));
            if f.title().as_deref() != Some(t.as_str()) {
                f.set_title(Some(&t));
            }
            glib::ControlFlow::Continue
        });
    }

    {
        let f = finestra.clone();
        annulla.connect_clicked(move |_| f.close());
    }
    {
        let f = finestra.clone();
        aiuto.connect_clicked(move |_| crate::ui::finestra::apri_guida(&f, "impostazioni"));
    }
    let foto = |vm: &Vm| serde_json::to_string(vm).unwrap_or_default();
    let (m2, prima) = (m.clone(), foto(&m.borrow()));
    let salvata = crate::ui::avvisi::conferma_chiusura(&finestra, move || foto(&m2.borrow()) != prima);
    {
        let (m_ok, glob_ok) = (m.clone(), glob.clone());
        let (f, m, glob) = (finestra.clone(), m.clone(), glob.clone());
        let percorso_vm = percorso.clone();
        let salva: Rc<dyn Fn()> = Rc::new(move || {
            let mut vm = m.borrow().clone();
            vm.nome = vm.nome.trim().to_string();
            let mut prima = None;
            vm.sistema.io_apic |= a.pieno() && qemu::apic_necessaria(&vm);
            if !a.pieno() {
                // solo i cambi permessi, sopra quello che c'è adesso nel file
                if let Ok(disco) = config::carica_vm(&percorso) {
                    let voluta = std::mem::replace(&mut vm, caldo::fondi(&disco, &m.borrow(), a));
                    prima = Some((disco, voluta.cartelle_condivise));
                }
            }
            let mut g = glob.borrow_mut();
            // cambiata forse con questa finestra aperta
            g.modalita = Globale::carica().modalita;
            let risultato = config::rinomina_vm(&mut g, &percorso, &mut vm, &vecchio_nome)
                .and_then(|nuovo| {
                    if vm.sistema.ripristina_chiavi {
                        // ricreato all'avvio dalle variabili OVMF con le chiavi Microsoft
                        let _ = std::fs::remove_file(crate::esecuzione::file_nvram(&nuovo));
                    }
                    config::salva_vm(&vm, &nuovo)
                })
                .and_then(|_| g.salva());
            drop(g);
            match risultato {
                Ok(()) => {
                    salvata.set(true);
                    f.close();
                    salvato();
                    if let Some((prima, cartelle)) = prima.filter(|_| a.accesa()) {
                        applica_subito(f.transient_for(), prima, vm, cartelle, percorso.clone());
                    }
                }
                Err(e) => {
                    let d = gtk::MessageDialog::new(
                        Some(&f),
                        gtk::DialogFlags::MODAL,
                        gtk::MessageType::Error,
                        gtk::ButtonsType::Ok,
                        &format!("{}\n\n{e}", tr("Impossibile salvare le impostazioni della macchina virtuale.")),
                    );
                    d.connect_response(|d, _| d.close());
                    d.present();
                }
            }
        });
        let (f, m, glob) = (finestra.clone(), m_ok, glob_ok);
        ok.connect_clicked(move |_| {
            if a.pieno() {
                cifratura::prima_di_salvare(&f, &m, &glob, &percorso_vm, salva.clone())
            } else {
                salva()
            }
        });
    }
    finestra.present();

    // Sezione iniziale (es. aperta da un clic nei Dettagli).
    if let Some(id) = sezione_iniziale {
        vai_a(&finestra, &nav, &id_sezioni, id);
    }
}

/// Porta alla macchina accesa le modifiche già salvate e mostra quello che non
/// si è potuto applicare subito.
pub fn applica_subito(padre: Option<gtk::Window>, prima: Vm, dopo: Vm, cartelle: Vec<crate::vm::CartellaCondivisa>, percorso: PathBuf) {
    glib::spawn_future_local(async move {
        let avvisi = gtk::gio::spawn_blocking(move || caldo::applica(&prima, &dopo, &cartelle, &percorso))
            .await
            .unwrap_or_else(|_| vec!["errore interno".into()]);
        if avvisi.is_empty() {
            return;
        }
        let d = gtk::MessageDialog::new(
            padre.as_ref(),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Warning,
            gtk::ButtonsType::Ok,
            &format!("{}\n\n{}", tr("Le impostazioni sono salvate, ma non tutte valgono da subito."), avvisi.join("\n\n")),
        );
        d.connect_response(|d, _| d.close());
        d.present();
    });
}

/// Parti della finestra a sezioni comuni a Impostazioni e Preferenze.
pub struct Telaio {
    pub ok: gtk::Button,
    pub annulla: gtk::Button,
    pub aiuto: gtk::Button,
    pub icona_avviso: gtk::Image,
    pub testo_avviso: gtk::Label,
    pub nav: gtk::ListBox,
    pub id_sezioni: Vec<&'static str>,
}

/// Costruisce dentro `finestra` la struttura di VirtualBox: Base/Esperto e
/// ricerca in alto, sezioni a sinistra, una pagina a scorrimento con tutti i
/// gruppi, Aiuto ... avvisi ... Annulla OK in basso; Esc chiude.
pub fn telaio(finestra: &gtk::Window, sezioni: &[Sezione]) -> Telaio {
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);

    // --- in alto: Base | Esperto ... ricerca ---
    let alto = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    alto.add_css_class("barra-alta-impostazioni");
    let modalita = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    modalita.add_css_class("selettore-modalita");
    let base = gtk::ToggleButton::with_label(&tr("Base"));
    let esperto = gtk::ToggleButton::with_label(&tr("Esperto"));
    esperto.set_group(Some(&base));
    modalita.append(&base);
    modalita.append(&esperto);
    alto.append(&modalita);
    let spazio = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spazio.set_hexpand(true);
    alto.append(&spazio);
    let ricerca = gtk::SearchEntry::new();
    ricerca.set_placeholder_text(Some(&tr("Impostazioni di ricerca")));
    ricerca.set_width_chars(22);
    alto.append(&ricerca);
    radice.append(&alto);

    // --- centro: elenco sezioni | pagina a scorrimento ---
    let centro = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    centro.set_vexpand(true);
    let nav = gtk::ListBox::new();
    nav.add_css_class("navigazione-impostazioni");
    nav.set_selection_mode(gtk::SelectionMode::Single);
    let mut righe_nav = Vec::new();
    for s in sezioni {
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        h.append(&icone::immagine(s.icona, 24));
        h.append(&gtk::Label::new(Some(&tr(s.titolo))));
        let r = gtk::ListBoxRow::new();
        r.set_child(Some(&h));
        nav.append(&r);
        righe_nav.push(r);
    }
    nav.set_size_request(205, -1);
    centro.append(&nav);

    let colonna = gtk::Box::new(gtk::Orientation::Vertical, 10);
    colonna.set_margin_start(10);
    colonna.set_margin_end(10);
    colonna.set_margin_top(8);
    colonna.set_margin_bottom(8);
    for s in sezioni {
        colonna.append(&s.corpo);
    }
    // spazio finale: permette di portare in cima anche l'ultima sezione
    let coda = gtk::Box::new(gtk::Orientation::Vertical, 0);
    coda.set_size_request(-1, 400);
    colonna.append(&coda);
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_hscrollbar_policy(gtk::PolicyType::Never);
    scorri.set_child(Some(&colonna));
    scorri.set_hexpand(true);
    scorri.add_css_class("pagina-impostazioni");
    centro.append(&scorri);
    radice.append(&centro);

    // --- in basso: Aiuto ... avvisi ... Annulla OK ---
    let basso = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    basso.add_css_class("barra-bassa-impostazioni");
    let aiuto = gtk::Button::new();
    let ha = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    ha.append(&icone::immagine("aiuto", 16));
    ha.append(&gtk::Label::with_mnemonic(&tr("_Aiuto")));
    aiuto.set_child(Some(&ha));
    basso.append(&aiuto);
    let messaggio = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    messaggio.set_hexpand(true);
    messaggio.set_halign(gtk::Align::End);
    let icona_avviso = icone::immagine("avviso", 16);
    let testo_avviso = gtk::Label::new(None);
    testo_avviso.set_ellipsize(gtk::pango::EllipsizeMode::End);
    messaggio.append(&icona_avviso);
    messaggio.append(&testo_avviso);
    basso.append(&messaggio);
    let annulla = gtk::Button::new();
    let hn = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    hn.append(&icone::immagine("annulla", 16));
    hn.append(&gtk::Label::with_mnemonic(&tr("_Annulla")));
    annulla.set_child(Some(&hn));
    let ok = gtk::Button::new();
    let ho = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    ho.append(&icone::immagine("ok", 16));
    ho.append(&gtk::Label::with_mnemonic(&tr("_OK")));
    ok.set_child(Some(&ho));
    ok.add_css_class("predefinito");
    basso.append(&annulla);
    basso.append(&ok);
    radice.append(&basso);
    finestra.set_child(Some(&radice));
    finestra.set_default_widget(Some(&ok));

    // Testi di ogni sezione per la ricerca.
    let testi: Vec<Vec<String>> = sezioni
        .iter()
        .map(|s| {
            let mut v = vec![tr(s.titolo).to_lowercase()];
            campi::testi_widget(&s.corpo, &mut v);
            v
        })
        .collect();

    let corpi: Vec<gtk::Widget> = sezioni.iter().map(|s| s.corpo.clone()).collect();
    let esperti: Vec<Vec<gtk::Widget>> = sezioni.iter().map(|s| s.esperto.clone()).collect();
    let solo_esperto: Vec<bool> = sezioni.iter().map(|s| s.solo_esperto).collect();
    let id_sezioni: Vec<&'static str> = sezioni.iter().map(|s| s.id).collect();

    // Visibilità: modalità + ricerca.
    let applica = {
        let (corpi, righe_nav, ricerca, esperto) = (corpi.clone(), righe_nav.clone(), ricerca.clone(), esperto.clone());
        Rc::new(move || {
            let esp = esperto.is_active();
            let q = ricerca.text().to_lowercase();
            for (i, corpo) in corpi.iter().enumerate() {
                for w in &esperti[i] {
                    w.set_visible(esp);
                }
                let per_modalita = esp || !solo_esperto[i];
                let per_ricerca = q.is_empty() || testi[i].iter().any(|t| t.contains(q.as_str()));
                let vis = per_modalita && per_ricerca;
                corpo.set_visible(vis);
                righe_nav[i].set_visible(vis);
            }
        })
    };
    if crate::ui::modalita::esperto() {
        esperto.set_active(true);
    } else {
        base.set_active(true);
    }
    applica();
    {
        let (ap, scorri) = (applica.clone(), scorri.clone());
        esperto.connect_toggled(move |b| {
            crate::ui::modalita::imposta(b.is_active());
            ap();
            // come VirtualBox: cambiando modalità la pagina riparte dall'inizio
            scorri.vadjustment().set_value(0.0);
        });
    }
    {
        let ap = applica.clone();
        ricerca.connect_search_changed(move |_| ap());
    }

    // Navigazione: clic su una sezione = scorri fino al suo gruppo.
    let scorrendo = Rc::new(Cell::new(false));
    {
        let (scorri, colonna, corpi, scorrendo) = (scorri.clone(), colonna.clone(), corpi.clone(), scorrendo.clone());
        nav.connect_row_activated(move |_, r| {
            let i = r.index() as usize;
            if let Some((_, y)) = corpi[i].translate_coordinates(&colonna, 0.0, 0.0) {
                scorrendo.set(true);
                scorri.vadjustment().set_value((y - 8.0).max(0.0));
                scorrendo.set(false);
            }
        });
    }
    // Scorrimento: evidenzia la sezione in cima.
    {
        let (nav, colonna, corpi, scorrendo) = (nav.clone(), colonna.clone(), corpi.clone(), scorrendo.clone());
        scorri.vadjustment().connect_value_changed(move |a| {
            let v = a.value() + 20.0;
            let mut attuale = 0;
            for (i, c) in corpi.iter().enumerate() {
                if !c.is_visible() {
                    continue;
                }
                if let Some((_, y)) = c.translate_coordinates(&colonna, 0.0, 0.0) {
                    if y <= v {
                        attuale = i;
                    }
                }
            }
            let riga = nav.row_at_index(attuale as i32);
            if nav.selected_row() != riga {
                let _ = scorrendo.get();
                nav.select_row(riga.as_ref());
            }
        });
    }
    nav.select_row(nav.row_at_index(0).as_ref());

    // Esc = Annulla
    {
        let tasti = gtk::EventControllerKey::new();
        let f = finestra.clone();
        tasti.connect_key_pressed(move |_, k, _, _| {
            if k == gtk::gdk::Key::Escape {
                f.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        finestra.add_controller(tasti);
    }
    Telaio { ok, annulla, aiuto, icona_avviso, testo_avviso, nav, id_sezioni }
}

/// Porta la pagina sulla sezione `id` appena la finestra è visibile.
pub fn vai_a(finestra: &gtk::Window, nav: &gtk::ListBox, id_sezioni: &[&'static str], id: &str) {
    if let Some(i) = id_sezioni.iter().position(|s| *s == id) {
        let (nav, f) = (nav.clone(), finestra.downgrade());
        glib::idle_add_local_once(move || {
            if f.upgrade().is_some() {
                if let Some(r) = nav.row_at_index(i as i32) {
                    nav.select_row(Some(&r));
                    r.emit_activate();
                }
            }
        });
    }
}
