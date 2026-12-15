// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Finestra principale "Bisarca VM Gestore": striscia degli strumenti a
//! sinistra, barra dei pulsanti grandi, elenco delle macchine e pannello delle
//! schede (Dettagli, Istantanee, Registri, Utilizzo delle risorse, Gestore file).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use super::util::{etichetta, etichetta_markup, svuota, tr};
use super::{dettagli, icone, menu};
use crate::config::Globale;
use crate::vm::{StatoVm, Vm};

/// Strumenti globali: (id, etichetta, icona).
const STRUMENTI: [(&str, &str, &str); 7] = [
    ("home", "Home", "tool-home"),
    ("macchine", "Macchine", "tool-macchine"),
    ("estensioni", "Estensioni", "tool-estensioni"),
    ("supporti", "Supporti", "tool-supporti"),
    ("rete", "Rete", "tool-rete"),
    ("cloud", "Cloud", "tool-cloud"),
    ("risorse", "Risorse", "tool-risorse"),
];

/// Schede della macchina: (id, etichetta, icona).
const SCHEDE: [(&str, &str, &str); 5] = [
    ("dettagli", "Dettagli", "tab-dettagli"),
    ("istantanee", "Istantanee", "tab-istantanee"),
    ("registri", "Registri", "tab-registri"),
    ("risorse", "Utilizzo delle risorse", "tab-risorse"),
    ("file", "Gestore file", "tab-file"),
];

struct Widget {
    finestra: gtk::ApplicationWindow,
    barra_menu: gtk::PopoverMenuBar,
    pagine: gtk::Stack,
    strumenti: gtk::ListBox,
    etichette_strumenti: Vec<gtk::Label>,
    elenco: gtk::ListBox,
    contenuto_dettagli: gtk::Box,
    schede: gtk::Stack,
    pulsanti_scheda: Vec<(gtk::ToggleButton, gtk::Label)>,
    btn_avvia_menu: gtk::MenuButton,
}

pub struct Gestore {
    glob: RefCell<Globale>,
    vm: RefCell<Vec<(PathBuf, Vm)>>,
    strumento: RefCell<String>,
    w: std::cell::OnceCell<Widget>,
    aggiornando: Cell<bool>,
}

impl Gestore {
    fn w(&self) -> &Widget {
        self.w.get().expect("finestra non ancora costruita")
    }

    fn selezionata(&self) -> Option<usize> {
        self.w().elenco.selected_row().map(|r| r.index() as usize)
    }

    fn finestra(&self) -> gtk::Window {
        self.w().finestra.clone().upcast()
    }

    /// Ricarica configurazione e VM dal disco e ridisegna l'elenco.
    fn ricarica(&self) {
        let glob = Globale::carica();
        // stesso ordine di registrazione, come l'elenco di VirtualBox
        let vm = glob.carica_macchine();
        *self.glob.borrow_mut() = glob;
        *self.vm.borrow_mut() = vm;
        self.riempi_elenco();
    }

    /// Dopo la creazione di una VM: la mostra selezionata nell'elenco (e passa
    /// allo strumento Macchine se si era nella Home).
    fn ricarica_e_seleziona(self: &Rc<Self>, uuid: &str) {
        self.ricarica();
        let i = self.vm.borrow().iter().position(|(_, v)| v.uuid == uuid);
        if let Some(i) = i {
            let w = self.w();
            w.elenco.select_row(w.elenco.row_at_index(i as i32).as_ref());
        }
        let _ = WidgetExt::activate_action(&self.w().finestra, "win.strumento", Some(&"macchine".to_variant()));
    }

    fn riempi_elenco(&self) {
        let w = self.w();
        let precedente = self.selezionata();
        self.aggiornando.set(true);
        while let Some(r) = w.elenco.row_at_index(0) {
            w.elenco.remove(&r);
        }
        for (_, vm) in self.vm.borrow().iter() {
            w.elenco.append(&riga_macchina(vm));
        }
        let n = self.vm.borrow().len();
        if n > 0 {
            let i = precedente.unwrap_or(0).min(n - 1);
            w.elenco.select_row(w.elenco.row_at_index(i as i32).as_ref());
        }
        self.aggiornando.set(false);
        self.selezione_cambiata();
    }

    fn selezione_cambiata(&self) {
        if self.aggiornando.get() {
            return;
        }
        let w = self.w();
        svuota(&w.contenuto_dettagli);
        let sel = self.selezionata();
        let vms = self.vm.borrow();
        match sel.and_then(|i| vms.get(i)) {
            Some((_, vm)) => {
                w.contenuto_dettagli.append(&dettagli::costruisci(vm, &self.glob.borrow()));
                let ferma = matches!(vm.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata);
                let in_corso = matches!(vm.stato, StatoVm::InEsecuzione | StatoVm::InPausa);
                self.abilita(&["impostazioni", "clona", "sposta", "rimuovi", "mostra-cartella", "scorciatoia", "aggiorna"], true);
                self.abilita(&["scarta"], vm.stato == StatoVm::Salvata);
                self.abilita(&["avvia-normale", "avvia"], ferma);
                self.abilita(&["pausa", "reset", "salva-stato", "spegnimento-acpi", "spegni"], in_corso);
                w.btn_avvia_menu.set_sensitive(ferma);
            }
            None => {
                w.contenuto_dettagli.append(&dettagli::vuoto());
                self.abilita(
                    &["impostazioni", "clona", "sposta", "rimuovi", "mostra-cartella", "scorciatoia", "scarta", "avvia-normale",
                      "avvia", "pausa", "reset", "salva-stato", "spegnimento-acpi", "spegni"],
                    false,
                );
                w.btn_avvia_menu.set_sensitive(false);
            }
        }
        drop(vms);
        self.aggiorna_menu();
    }

    /// Abilita o disabilita le azioni: pulsanti e voci di menu le seguono da soli.
    fn abilita(&self, azioni: &[&str], si: bool) {
        for nome in azioni {
            if let Some(a) = self.w().finestra.lookup_action(nome).and_then(|a| a.downcast::<gio::SimpleAction>().ok()) {
                a.set_enabled(si);
            }
        }
    }

    fn aggiorna_menu(&self) {
        let con_macchina = self.selezionata().is_some();
        let modello = menu::barra(&self.strumento.borrow(), con_macchina);
        self.w().barra_menu.set_menu_model(Some(&modello));
    }

    fn mostra_strumento(&self, id: &str) {
        let w = self.w();
        let pagina = if id == "home" || id == "macchine" { id } else { "altro" };
        if pagina == "altro" {
            if let Some(p) = w.pagine.child_by_name("altro") {
                w.pagine.remove(&p);
            }
            w.pagine.add_named(&pagina_segnaposto(id), Some("altro"));
        }
        w.pagine.set_visible_child_name(pagina);
        *self.strumento.borrow_mut() = id.to_string();
        if let Some(pos) = STRUMENTI.iter().position(|(s, _, _)| *s == id) {
            let riga = w.strumenti.row_at_index(pos as i32);
            if w.strumenti.selected_row() != riga {
                w.strumenti.select_row(riga.as_ref());
            }
        }
        if let Some(a) = w.finestra.lookup_action("strumento") {
            a.change_state(&id.to_variant());
        }
        self.aggiorna_menu();
    }

    fn mostra_scheda(&self, id: &str) {
        let w = self.w();
        w.schede.set_visible_child_name(id);
        for ((sid, _, _), (btn, lab)) in SCHEDE.iter().zip(&w.pulsanti_scheda) {
            let attiva = *sid == id;
            if btn.is_active() != attiva {
                btn.set_active(attiva);
            }
            lab.set_visible(attiva);
        }
    }

    /// Apre la finestra Impostazioni della VM selezionata (ricaricata dal disco).
    fn apri_impostazioni(self: &Rc<Self>, sezione: Option<&str>) {
        let Some(i) = self.selezionata() else { return };
        let Some((percorso, _)) = self.vm.borrow().get(i).cloned() else { return };
        let vm = match crate::config::carica_vm(&percorso) {
            Ok(vm) => vm,
            Err(e) => {
                super::util::non_disponibile(Some(&self.finestra()), &format!("{} ({e})", percorso.display()));
                return;
            }
        };
        let g = self.clone();
        super::impostazioni::apri(
            &self.finestra(),
            percorso,
            vm,
            Globale::carica(),
            sezione,
            Rc::new(move || g.ricarica()),
        );
    }

    fn mostra_cartella_vm(&self) {
        let Some(i) = self.selezionata() else { return };
        let vms = self.vm.borrow();
        let Some((percorso, _)) = vms.get(i) else { return };
        if let Some(dir) = percorso.parent() {
            let uri = gio::File::for_path(dir).uri();
            if let Err(e) = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE) {
                eprintln!("bisarca: impossibile aprire {uri}: {e}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Costruzione dei widget
// ---------------------------------------------------------------------------

fn pulsante_grande(icona: &str, testo: &str, azione: Option<&str>) -> gtk::Button {
    let b = gtk::Button::new();
    b.add_css_class("pulsante-grande");
    let v = gtk::Box::new(gtk::Orientation::Vertical, 1);
    v.append(&icone::immagine(icona, 32));
    v.append(&gtk::Label::new(Some(&tr(testo))));
    b.set_child(Some(&v));
    b.set_tooltip_text(Some(&tr(testo)));
    if let Some(a) = azione {
        b.set_action_name(Some(a));
    }
    b
}

fn separatore() -> gtk::Separator {
    gtk::Separator::new(gtk::Orientation::Vertical)
}

fn barra_pulsanti() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    b.add_css_class("barra-pulsanti");
    b
}

fn riga_macchina(vm: &Vm) -> gtk::ListBoxRow {
    let riga = gtk::ListBoxRow::new();
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let icona = icone::immagine(vm.tipo().icona, 32);
    icona.set_valign(gtk::Align::Center);
    h.append(&icona);
    let v = gtk::Box::new(gtk::Orientation::Vertical, 1);
    let nome = glib::markup_escape_text(&vm.nome);
    let titolo = match vm.nome_istantanea_corrente() {
        Some(s) => format!("<b>{nome}</b> ({})", glib::markup_escape_text(s)),
        None => format!("<b>{nome}</b>"),
    };
    v.append(&etichetta_markup(&titolo));
    let stato = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    stato.append(&icone::immagine(vm.stato.icona(), 16));
    stato.append(&etichetta(&tr(vm.stato.etichetta())));
    v.append(&stato);
    h.append(&v);
    riga.set_child(Some(&h));
    riga
}

fn pagina_home() -> gtk::Box {
    let pagina = gtk::Box::new(gtk::Orientation::Vertical, 0);
    pagina.add_css_class("pagina-home");
    let barra = barra_pulsanti();
    barra.append(&pulsante_grande("nuova", "Nuova", Some("win.nuova")));
    barra.append(&pulsante_grande("apri", "Apri", Some("win.apri")));
    barra.append(&separatore());
    barra.append(&pulsante_grande("preferenze", "Preferenze", Some("app.preferenze")));
    barra.append(&separatore());
    barra.append(&pulsante_grande("importa", "Importa", Some("app.importa")));
    barra.append(&pulsante_grande("esporta", "Esporta", Some("app.esporta")));
    pagina.append(&barra);

    let corpo = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    corpo.set_vexpand(true);
    let testi = gtk::Box::new(gtk::Orientation::Vertical, 12);
    testi.set_margin_start(9);
    testi.set_margin_top(10);
    testi.set_hexpand(true);
    let titolo = etichetta(&tr("Inizia a usare Bisarca VM"));
    titolo.add_css_class("titolo-home");
    testi.append(&titolo);
    for (testo, link) in [
        ("Configura Bisarca VM per funzionare con il tuo computer", "azione:preferenze"),
        ("Crea una nuova macchina virtuale (VM)", "azione:nuova"),
        ("Apri una VM Bisarca salvata", "azione:apri"),
        ("Importa una VM da VirtualBox o da formati di virtualizzazione aperti", "azione:importa"),
    ] {
        let l = etichetta_markup(&format!("<a href=\"{link}\">{}</a>", glib::markup_escape_text(&tr(testo))));
        l.connect_activate_link(|l, uri| {
            if let Some(azione) = uri.strip_prefix("azione:") {
                let nome = if azione == "preferenze" || azione == "importa" { format!("app.{azione}") } else { format!("win.{azione}") };
                let _ = l.activate_action(&nome, None);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        testi.append(&l);
    }
    testi.append(&etichetta_markup(&tr(
        "Fai riferimento alla <a href=\"azione:guida\">documentazione di Bisarca VM</a> o premi F1 per assistenza.",
    )));
    corpo.append(&testi);
    let illustrazione = icone::immagine("home-illustrazione", 200);
    illustrazione.set_valign(gtk::Align::Start);
    illustrazione.set_margin_top(48);
    corpo.append(&illustrazione);
    pagina.append(&corpo);
    pagina
}

fn pagina_segnaposto(id: &str) -> gtk::Box {
    let pagina = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let (_, nome, icona) = STRUMENTI.iter().find(|(s, _, _)| *s == id).copied().unwrap_or(("", "", "tool-home"));
    let barra = barra_pulsanti();
    let pulsanti: &[(&str, &str)] = match id {
        "estensioni" => &[("apri", "Installa"), ("elimina", "Disinstalla")],
        "supporti" => &[("apri", "Aggiungi"), ("nuova", "Crea"), ("clona", "Copia"), ("elimina", "Rimuovi"), ("proprieta", "Proprietà")],
        "rete" => &[("apri", "Crea"), ("elimina", "Rimuovi"), ("proprieta", "Proprietà")],
        "cloud" => &[("apri", "Aggiungi"), ("importa", "Importa"), ("elimina", "Rimuovi"), ("proprieta", "Proprietà")],
        _ => &[],
    };
    for (ic, testo) in pulsanti {
        let b = pulsante_grande(ic, testo, None);
        b.set_sensitive(false);
        barra.append(&b);
    }
    pagina.append(&barra);
    let v = gtk::Box::new(gtk::Orientation::Vertical, 10);
    v.set_margin_top(40);
    v.set_halign(gtk::Align::Center);
    v.append(&icone::immagine(icona, 64));
    let l = etichetta_markup(&format!(
        "<span size='large'><b>{}</b></span>\n{}",
        glib::markup_escape_text(&tr(nome)),
        tr("Questo strumento arriverà nelle prossime versioni di Bisarca VM.")
    ));
    l.set_justify(gtk::Justification::Center);
    l.add_css_class("segnaposto");
    v.append(&l);
    pagina.append(&v);
    pagina
}

fn pagina_scheda_segnaposto(testo: &str) -> gtk::Widget {
    let l = etichetta(&tr(testo));
    l.add_css_class("segnaposto");
    l.set_margin_top(20);
    l.set_margin_start(20);
    l.set_valign(gtk::Align::Start);
    l.upcast()
}

pub fn costruisci(app: &gtk::Application) {
    let g = Rc::new(Gestore {
        glob: RefCell::new(Globale::carica()),
        vm: RefCell::new(Vec::new()),
        strumento: RefCell::new("home".into()),
        w: std::cell::OnceCell::new(),
        aggiornando: Cell::new(false),
    });

    let finestra = gtk::ApplicationWindow::builder()
        .application(app)
        .title(tr("Bisarca VM Gestore"))
        .default_width(1180)
        .default_height(760)
        .build();
    finestra.add_css_class("bisarca");

    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let barra_menu = gtk::PopoverMenuBar::from_model(Some(&menu::barra("home", false)));
    barra_menu.add_css_class("barra-menu");
    radice.append(&barra_menu);

    let corpo = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    corpo.set_vexpand(true);

    // --- striscia degli strumenti ---
    let striscia = gtk::Box::new(gtk::Orientation::Vertical, 0);
    striscia.add_css_class("striscia-strumenti");
    let strumenti = gtk::ListBox::new();
    strumenti.set_selection_mode(gtk::SelectionMode::Browse);
    let mut etichette_strumenti = Vec::new();
    for (_, nome, icona) in STRUMENTI {
        let riga = gtk::ListBoxRow::new();
        riga.set_tooltip_text(Some(&tr(nome)));
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        h.set_margin_start(11);
        h.set_margin_end(11);
        h.append(&icone::immagine(icona, 18));
        let l = etichetta(&tr(nome));
        l.set_visible(false);
        h.append(&l);
        etichette_strumenti.push(l);
        riga.set_child(Some(&h));
        strumenti.append(&riga);
    }
    striscia.append(&strumenti);
    let spazio = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spazio.set_vexpand(true);
    striscia.append(&spazio);
    let mostra_testo = gtk::ToggleButton::new();
    mostra_testo.add_css_class("mostra-testo");
    mostra_testo.set_child(Some(&icone::immagine("tool-testo", 18)));
    mostra_testo.set_tooltip_text(Some(&tr("Mostra testo")));
    striscia.append(&mostra_testo);
    corpo.append(&striscia);

    // --- pagine degli strumenti ---
    let pagine = gtk::Stack::new();
    pagine.set_hexpand(true);
    pagine.add_named(&pagina_home(), Some("home"));

    let macchine = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let barra = barra_pulsanti();
    barra.append(&pulsante_grande("nuova", "Nuova", Some("win.nuova")));
    barra.append(&pulsante_grande("apri", "Apri", Some("win.apri")));
    barra.append(&separatore());
    let btn_impostazioni = pulsante_grande("impostazioni", "Impostazioni", Some("win.impostazioni"));
    barra.append(&btn_impostazioni);
    let btn_scarta = pulsante_grande("scarta", "Scarta", Some("win.scarta"));
    barra.append(&btn_scarta);
    let btn_avvia = pulsante_grande("avvia", "Avvia", Some("win.avvia-normale"));
    barra.append(&btn_avvia);
    let btn_avvia_menu = gtk::MenuButton::new();
    btn_avvia_menu.add_css_class("freccia");
    btn_avvia_menu.set_icon_name("pan-down-symbolic");
    btn_avvia_menu.set_valign(gtk::Align::Center);
    let menu_avvia = gio::Menu::new();
    menu_avvia.append(Some(&tr("Avvio normale")), Some("win.avvia::normale"));
    menu_avvia.append(Some(&tr("Avvio senza interfaccia")), Some("win.avvia::senza-interfaccia"));
    menu_avvia.append(Some(&tr("Avvio sganciabile")), Some("win.avvia::sganciabile"));
    btn_avvia_menu.set_menu_model(Some(&menu_avvia));
    barra.append(&btn_avvia_menu);
    macchine.append(&barra);

    let divisore = gtk::Paned::new(gtk::Orientation::Horizontal);
    divisore.set_vexpand(true);
    divisore.set_position(630);
    let elenco = gtk::ListBox::new();
    elenco.add_css_class("elenco-macchine");
    elenco.set_selection_mode(gtk::SelectionMode::Browse);
    let scorri_elenco = gtk::ScrolledWindow::new();
    scorri_elenco.set_hscrollbar_policy(gtk::PolicyType::Never);
    scorri_elenco.add_css_class("contenitore-elenco");
    let contenitore_elenco = gtk::Box::new(gtk::Orientation::Vertical, 0);
    contenitore_elenco.append(&elenco);
    scorri_elenco.set_child(Some(&contenitore_elenco));
    divisore.set_start_child(Some(&scorri_elenco));
    divisore.set_resize_start_child(false);
    divisore.set_shrink_start_child(false);

    let destra = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let barra_schede = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    barra_schede.add_css_class("schede-vm");
    let schede = gtk::Stack::new();
    schede.set_vexpand(true);
    let contenuto_dettagli = gtk::Box::new(gtk::Orientation::Vertical, 0);
    contenuto_dettagli.set_vexpand(true);
    let mut pulsanti_scheda: Vec<(gtk::ToggleButton, gtk::Label)> = Vec::new();
    for (i, (id, nome, icona)) in SCHEDE.iter().enumerate() {
        let b = gtk::ToggleButton::new();
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        h.append(&icone::immagine(icona, 16));
        let l = gtk::Label::new(Some(&tr(nome)));
        l.set_visible(i == 0);
        h.append(&l);
        b.set_child(Some(&h));
        b.set_tooltip_text(Some(&tr(nome)));
        if let Some((primo, _)) = pulsanti_scheda.first() {
            b.set_group(Some(primo));
        }
        b.set_action_name(Some("win.scheda"));
        b.set_action_target_value(Some(&id.to_variant()));
        barra_schede.append(&b);
        pulsanti_scheda.push((b, l));
        let pagina = match *id {
            "dettagli" => contenuto_dettagli.clone().upcast(),
            "istantanee" => pagina_scheda_segnaposto("Le istantanee arriveranno nella tappa 2."),
            "registri" => pagina_scheda_segnaposto("I registri di QEMU saranno mostrati qui."),
            "risorse" => pagina_scheda_segnaposto("L'utilizzo delle risorse sarà mostrato qui durante l'esecuzione."),
            _ => pagina_scheda_segnaposto("Il gestore file dell'ospite arriverà con l'agente ospite di QEMU."),
        };
        schede.add_named(&pagina, Some(id));
    }
    destra.append(&barra_schede);
    destra.append(&schede);
    divisore.set_end_child(Some(&destra));
    divisore.set_shrink_end_child(false);
    macchine.append(&divisore);
    pagine.add_named(&macchine, Some("macchine"));

    corpo.append(&pagine);
    radice.append(&corpo);
    finestra.set_child(Some(&radice));

    let _ = g.w.set(Widget {
        finestra: finestra.clone(),
        barra_menu,
        pagine,
        strumenti: strumenti.clone(),
        etichette_strumenti,
        elenco: elenco.clone(),
        contenuto_dettagli,
        schede,
        pulsanti_scheda,
        btn_avvia_menu,
    });

    // --- segnali ---
    {
        let g = g.clone();
        strumenti.connect_row_selected(move |_, riga| {
            if let Some(r) = riga {
                let id = STRUMENTI[r.index() as usize].0;
                if *g.strumento.borrow() != id {
                    g.mostra_strumento(id);
                }
            }
        });
    }
    {
        let g = g.clone();
        mostra_testo.connect_toggled(move |b| {
            for l in &g.w().etichette_strumenti {
                l.set_visible(b.is_active());
            }
        });
    }
    {
        let g = g.clone();
        elenco.connect_row_selected(move |_, _| g.selezione_cambiata());
    }
    {
        // doppio clic su una VM = Avvia, come in VirtualBox
        let g2 = g.clone();
        elenco.connect_row_activated(move |_, _| {
            let _ = WidgetExt::activate_action(&g2.w().finestra, "win.avvia-normale", None);
        });
    }

    installa_azioni(&g);
    g.ricarica();
    // All'avvio VirtualBox mostra "Macchine" se ci sono VM, altrimenti "Home".
    let iniziale = if g.vm.borrow().is_empty() { "home" } else { "macchine" };
    g.mostra_strumento(iniziale);
    g.mostra_scheda("dettagli");
    finestra.present();
}

fn installa_azioni(g: &Rc<Gestore>) {
    let win = g.w().finestra.clone();

    let strumento = gio::SimpleAction::new_stateful("strumento", Some(glib::VariantTy::STRING), &"home".to_variant());
    {
        let g = g.clone();
        strumento.connect_activate(move |_, p| {
            if let Some(id) = p.and_then(|v| v.get::<String>()) {
                g.mostra_strumento(&id);
            }
        });
    }
    win.add_action(&strumento);

    let scheda = gio::SimpleAction::new_stateful("scheda", Some(glib::VariantTy::STRING), &"dettagli".to_variant());
    {
        let g = g.clone();
        scheda.connect_activate(move |a, p| {
            if let Some(id) = p.and_then(|v| v.get::<String>()) {
                a.set_state(&id.to_variant());
                g.mostra_scheda(&id);
            }
        });
    }
    win.add_action(&scheda);

    let semplice = |nome: &str, f: Box<dyn Fn()>| {
        let a = gio::SimpleAction::new(nome, None);
        a.connect_activate(move |_, _| f());
        win.add_action(&a);
    };

    {
        let g = g.clone();
        semplice("aggiorna", Box::new(move || g.ricarica()));
    }
    {
        let g = g.clone();
        semplice("mostra-cartella", Box::new(move || g.mostra_cartella_vm()));
    }
    {
        let g2 = g.clone();
        semplice("impostazioni", Box::new(move || g2.apri_impostazioni(None)));
    }
    {
        let g2 = g.clone();
        semplice(
            "nuova",
            Box::new(move || {
                let g3 = g2.clone();
                super::nuova_vm::apri(&g2.finestra(), Rc::new(move |uuid| g3.ricarica_e_seleziona(&uuid)));
            }),
        );
    }
    for (nome, testo) in [
        ("apri", "Apri macchina virtuale"),
        ("clona", "Clona"),
        ("sposta", "Sposta"),
        ("rimuovi", "Rimuovi"),
        ("nuovo-gruppo", "Sposta nel gruppo"),
        ("avvia-normale", "Avvia"),
        ("pausa", "Pausa"),
        ("reset", "Reset"),
        ("salva-stato", "Salva lo stato"),
        ("spegnimento-acpi", "Spegnimento ACPI"),
        ("spegni", "Spegni"),
        ("scarta", "Scarta lo stato salvato"),
        ("scorciatoia", "Crea scorciatoia sul desktop"),
        ("ordina", "Ordina"),
        ("cerca", "Cerca"),
    ] {
        let g = g.clone();
        semplice(nome, Box::new(move || super::util::non_disponibile(Some(&g.finestra()), &tr(testo))));
    }

    let avvia = gio::SimpleAction::new("avvia", Some(glib::VariantTy::STRING));
    {
        let g = g.clone();
        avvia.connect_activate(move |_, _| super::util::non_disponibile(Some(&g.finestra()), &tr("Avvia")));
    }
    win.add_action(&avvia);

    let nd = gio::SimpleAction::new("non-disponibile", Some(glib::VariantTy::STRING));
    {
        let g = g.clone();
        nd.connect_activate(move |_, p| {
            let testo = p.and_then(|v| v.get::<String>()).unwrap_or_default();
            super::util::non_disponibile(Some(&g.finestra()), &testo);
        });
    }
    win.add_action(&nd);
}

/// Azioni a livello di applicazione (menu File e Aiuto).
pub fn installa_azioni_app(app: &gtk::Application) {
    let finestra_attiva = |app: &gtk::Application| app.active_window();

    let esci = gio::SimpleAction::new("esci", None);
    {
        let app = app.clone();
        esci.connect_activate(move |_, _| app.quit());
    }
    app.add_action(&esci);

    let info = gio::SimpleAction::new("informazioni", None);
    {
        let app = app.clone();
        info.connect_activate(move |_, _| {
            let d = gtk::AboutDialog::builder()
                .program_name("Bisarca VM")
                .version(env!("CARGO_PKG_VERSION"))
                .comments(tr("Gestore di macchine virtuali basato su QEMU, con l'interfaccia familiare a chi usa VirtualBox."))
                .license_type(gtk::License::Gpl30)
                .copyright("© 2026 RedRider21")
                .modal(true)
                .build();
            if let Some(t) = icone::texture("bisarca", 128) {
                d.set_logo(Some(&t));
            }
            if let Some(w) = finestra_attiva(&app) {
                d.set_transient_for(Some(&w));
            }
            d.present();
        });
    }
    app.add_action(&info);

    for (nome, testo) in [
        ("preferenze", "Preferenze"),
        ("importa", "Importa applicazione virtuale"),
        ("esporta", "Esporta applicazione virtuale"),
        ("aggiornamenti", "Controlla aggiornamenti"),
        ("ripristina-avvisi", "Ripristina tutti gli avvisi"),
        ("guida", "Guida"),
        ("documentazione", "Documentazione in linea"),
        ("sito", "Sito web"),
        ("bug", "Tracciamento bug"),
        ("discussioni", "Discussioni"),
    ] {
        let a = gio::SimpleAction::new(nome, None);
        let app2 = app.clone();
        a.connect_activate(move |_, _| super::util::non_disponibile(finestra_attiva(&app2).as_ref(), &tr(testo)));
        app.add_action(&a);
    }

    // Scorciatoie da tastiera di VirtualBox.
    for (azione, tasti) in [
        ("app.preferenze", &["<Control>g"][..]),
        ("app.importa", &["<Control>i"]),
        ("app.esporta", &["<Control>e"]),
        ("app.esci", &["<Control>q"]),
        ("app.guida", &["F1"]),
        ("win.nuova", &["<Control>n"]),
        ("win.apri", &["<Control>o"]),
        ("win.impostazioni", &["<Control>s"]),
        ("win.clona", &["<Control><Shift>o"]),
        ("win.rimuovi", &["<Control>r"]),
        ("win.pausa", &["<Control>p"]),
        ("win.reset", &["<Control>t"]),
        ("win.scarta", &["<Control>j"]),
        ("win.aggiorna", &["F5"]),
        ("win.cerca", &["<Control>f"]),
    ] {
        app.set_accels_for_action(azione, tasti);
    }
}
