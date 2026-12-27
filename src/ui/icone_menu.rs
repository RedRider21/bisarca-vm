// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Icone accanto alle voci dei menu, come in VirtualBox. GTK 4 le nasconde
//! quando la voce ha anche un testo: chi crea il menu le dichiara nel modello
//! e `vesti` le mette davvero, nei menu e nei sottomenu.

use gtk::prelude::*;
use gtk::{gio, glib};

use super::icone;

const PREFISSO: &str = "bisarca-";

/// Icona di una voce, dalla sua azione («win.nuova», «win.strumento::home»).
pub fn di_azione(azione: &str) -> Option<&'static str> {
    let nome = azione.split_once('.').map_or(azione, |(_, n)| n);
    Some(match nome {
        "preferenze" => "preferenze",
        "importa" => "importa",
        "esporta" => "esporta",
        "aggiornamenti" => "pref-aggiornamento",
        "ripristina-avvisi" => "avviso",
        "esci" | "chiudi" => "stato-spenta",
        "guida" => "aiuto",
        "documentazione" => "documentazione",
        "sito" => "pref-lingua",
        "bug" => "bug",
        "discussioni" => "discussioni",
        "informazioni" | "sessione" => "info",
        "strumento::home" => "tool-home",
        "strumento::macchine" => "tool-macchine",
        "strumento::estensioni" => "tool-estensioni",
        "strumento::supporti" => "tool-supporti",
        "strumento::rete" => "tool-rete",
        "strumento::cloud" => "tool-cloud",
        "strumento::risorse" => "tool-risorse",
        "scheda::dettagli" => "tab-dettagli",
        "scheda::istantanee" => "tab-istantanee",
        "scheda::registri" | "log" => "tab-registri",
        "scheda::risorse" => "tab-risorse",
        "scheda::file" | "gestore-file" | "mostra-cartella" => "tab-file",
        "nuova" => "nuova",
        "apri" => "apri",
        "impostazioni" => "impostazioni",
        "clona" => "clona",
        "sposta" => "sposta",
        "esporta-oci" => "cloud-esporta",
        "rimuovi" => "elimina",
        "nuovo-gruppo" => "gruppo-nuovo",
        "sposta-in-gruppo" => "gruppi",
        "rinomina-gruppo" => "gruppo-rinomina",
        "separa-gruppo" => "gruppo-separa",
        "avvia::normale" | "avvia::senza-interfaccia" | "avvia::sganciabile" => "avvia",
        "pausa" => "pausa",
        "reset" => "rigenera",
        "salva-stato" => "stato-salvata",
        "spegnimento-acpi" => "stato-spenta",
        "spegni" => "spegni",
        "scarta" => "scarta",
        "aggiorna" => "pref-aggiornamento",
        "scorciatoia" => "scorciatoia",
        "ordina" => "ordina",
        "cerca" => "cerca",
        "rete-crea" => "rete-crea",
        "rete-rimuovi" => "rete-rimuovi",
        "rete-proprieta" => "rete-proprieta",
        "non-disponibile::Installa estensione" => "estensione-installa",
        "non-disponibile::Disinstalla estensione" => "estensione-togli",
        "sup-modifica" => "ottico-modifica",
        "sup-cancella" => "ottico-cancella",
        "sup-aggiungi" => "supporto-aggiungi",
        "sup-crea" => "supporto-crea",
        "sup-copia" => "supporto-copia",
        "sup-sposta" => "supporto-sposta",
        "sup-rimuovi" => "supporto-rimuovi",
        "sup-rilascia" => "supporto-rilascia",
        "sup-cerca" => "supporto-cerca",
        "sup-proprieta" => "supporto-proprieta",
        "sup-aggiorna" => "supporto-aggiorna",
        "non-disponibile::Aggiungi profilo" => "cloud-aggiungi",
        "non-disponibile::Importa profili" => "cloud-importa",
        "non-disponibile::Rimuovi profilo" => "cloud-rimuovi",
        "non-disponibile::Proprietà profilo" => "cloud-proprieta",
        "ris-scheda" => "risorse-vai",
        "att-esporta" => "risorse-esporta",
        "att-risorse" => "tool-risorse",
        "att-preferenze" => "risorse-preferenze",
        // finestra della macchina
        "istantanea" | "ist-crea" => "istantanea-crea",
        "ist-elimina" => "istantanea-elimina",
        "ist-ripristina" => "istantanea-ripristina",
        "ist-proprieta" => "istantanea-proprieta",
        "ist-clona" => "clona",
        "log-salva" => "registro-salva",
        "log-trova" => "registro-trova",
        "log-filtro" => "registro-filtro",
        "log-segnalibri" => "registro-segnalibri",
        "log-preferenze" => "registro-preferenze",
        "log-aggiorna" => "registro-aggiorna",
        "log-ricarica" => "registro-ricarica",
        "schermo-intero" => "schermo-intero",
        "trasparente" => "schermo-trasparente",
        "scala" | "fattore" => "schermo-scalato",
        "adatta" | "adegua" | "risoluzione" => "schermo-adatta",
        "cattura" => "schermo-cattura",
        "mostra-menu" => "schermo-barra",
        "mostra-stato" => "schermo-stato",
        "canc" | "backspace" | "stamp" | "alt-stamp" => "pref-input",
        "cavo" | "impostazioni-di::rete" => "sez-rete",
        "impostazioni-di::archiviazione" => "sez-archiviazione",
        "impostazioni-di::usb" => "sez-usb",
        "impostazioni-di::cartelle" => "sez-cartelle",
        "impostazioni-di::schermo" => "sez-schermo",
        "registra" => "stato-registrazione",
        "audio-uscita" | "audio-ingresso" => "sez-audio",
        "schermo-remoto" => "sez-schermo",
        "ottico" => "cd",
        "appunti" => "appunti",
        "trascinamento" => "trascina",
        n if n.starts_with("abilita-") => "schermo-virtuale",
        _ => return None,
    })
}

/// Icona di una voce che apre un sottomenu, dal testo non tradotto.
fn di_sottomenu(testo: &str) -> Option<&'static str> {
    Some(match testo {
        "Strumenti" => "tool-testo",
        "Avvia" => "avvia",
        "Ferma" => "stato-spenta",
        "Sposta nel gruppo" => "gruppi",
        "Barra dei menu" => "schermo-barra",
        "Barra di stato" => "schermo-stato",
        "Schermo virtuale" => "schermo-virtuale",
        "Tastiera" => "pref-input",
        "Lettori ottici" => "cd",
        "Rete" => "sez-rete",
        "Dischi fissi" => "disco",
        "Colonne" => "risorse-colonne",
        "USB" => "sez-usb",
        "Audio" => "sez-audio",
        "Cartelle condivise" => "sez-cartelle",
        "Registrazione" => "stato-registrazione",
        "Appunti condivisi" => "appunti",
        "Trascinamento e rilascio" => "trascina",
        _ => return None,
    })
}

pub fn metti(voce: &gio::MenuItem, icona: &str) {
    voce.set_icon(&gio::ThemedIcon::new(&format!("{PREFISSO}{icona}")));
}

/// Voce con la sua icona e un'azione scritta come «win.nome::valore».
pub fn voce(testo: &str, azione: &str) -> gio::MenuItem {
    let v = gio::MenuItem::new(Some(testo), Some(azione));
    if let Some(i) = di_azione(azione) {
        metti(&v, i);
    }
    v
}

/// Voce con la sua icona, un'azione e un valore qualsiasi.
pub fn voce_con_valore(testo: &str, azione: &str, valore: &glib::Variant) -> gio::MenuItem {
    let v = gio::MenuItem::new(Some(testo), None);
    v.set_action_and_target_value(Some(azione), Some(valore));
    if let Some(i) = di_azione(azione) {
        metti(&v, i);
    }
    v
}

/// Sottomenu con la sua icona; `chiave` è il testo prima della traduzione.
pub fn aggiungi_sottomenu(m: &gio::Menu, chiave: &str, testo: &str, s: &gio::Menu) {
    let v = gio::MenuItem::new_submenu(Some(testo), s);
    if let Some(i) = di_sottomenu(chiave) {
        metti(&v, i);
    }
    m.append_item(&v);
}

fn figli(w: &gtk::Widget) -> Vec<gtk::Widget> {
    std::iter::successors(w.first_child(), |c| c.next_sibling()).collect()
}

/// Apre un menu col tasto destro nel punto (`rx`, `ry`) di `radice`, la finestra.
pub fn contestuale(radice: &gtk::Widget, rx: f64, ry: f64, modello: &gio::Menu) -> gtk::PopoverMenu {
    // sottomenu a cascata come nella barra dei menu (quelli «scorrevoli»
    // di GTK misurano male l'altezza e tagliano le ultime voci)
    let pop = gtk::PopoverMenu::from_model_full(modello, gtk::PopoverMenuFlags::NESTED);
    pop.set_parent(radice);
    vesti(&pop);
    pop.set_has_arrow(false);
    pop.set_halign(gtk::Align::Start);
    pop.set_pointing_to(Some(&gtk::gdk::Rectangle::new(rx as i32, ry as i32, 1, 1)));
    // GTK 4.6 misura il menu prima di applicargli lo stile (352 pixel) e,
    // una volta aperto, non ingrandisce la finestrella quando le voci ne
    // occupano 380: l'ultima finirebbe sotto lo scorrimento. Appena aperto
    // si misura di nuovo e si ridimensiona.
    {
        let p = pop.clone();
        pop.connect_map(move |_| {
            let p = p.clone();
            glib::idle_add_local_once(move || {
                let Some(c) = p.child() else { return };
                let (_, alto, _, _) = c.measure(gtk::Orientation::Vertical, -1);
                if c.height() > 0 && c.height() < alto {
                    p.set_size_request(-1, p.height() + alto - c.height());
                    p.present();
                }
            });
        });
    }
    super::util::apri_al_volo(&pop);
    pop
}

/// Mette le icone in tutti i menu contenuti in `radice` (una barra, un menu).
/// Va richiamata ogni volta che si cambia il modello.
pub fn vesti(radice: &impl IsA<gtk::Widget>) {
    let radice = radice.upcast_ref::<gtk::Widget>();
    if radice.type_().name() == "GtkModelButton" {
        vesti_voce(radice);
    }
    if let Some(p) = radice.downcast_ref::<gtk::Popover>() {
        spegni_vuoti(p.upcast_ref());
        p.connect_map(|p| spegni_vuoti(p.upcast_ref()));
    }
    for f in figli(radice) {
        vesti(&f);
    }
}

fn vesti_voce(w: &gtk::Widget) {
    // scorciatoie e frecce dei sottomenu in colonna a destra
    if let Some(l) = figli(w).into_iter().find(|c| c.is::<gtk::Label>()) {
        l.set_hexpand(true);
        l.set_halign(gtk::Align::Fill);
        if let Some(l) = l.downcast_ref::<gtk::Label>() {
            l.set_xalign(0.0);
        }
    }
    let nome = w
        .property::<Option<gio::Icon>>("icon")
        .and_downcast::<gio::ThemedIcon>()
        .and_then(|i| i.names().iter().find_map(|n| n.strip_prefix(PREFISSO).map(str::to_string)));
    let Some(nome) = nome else { return };
    let Some(img) = figli(w).into_iter().find_map(|c| c.downcast::<gtk::Image>().ok()) else { return };
    img.set_paintable(icone::texture(&nome, 16).as_ref());
    img.set_pixel_size(16);
    img.add_css_class("icona-voce");
    img.set_visible(true);
}

/// Come VirtualBox: un sottomenu con tutte le voci spente è spento anche lui.
fn spegni_vuoti(w: &gtk::Widget) {
    for f in figli(w) {
        if f.type_().name() == "GtkModelButton" {
            if let Some(p) = figli(&f).into_iter().find(|c| c.is::<gtk::Popover>()) {
                let mut foglie = Vec::new();
                voci(&p, &mut foglie);
                f.set_sensitive(foglie.is_empty() || foglie.iter().any(|v| v.get_sensitive()));
                continue;
            }
        }
        spegni_vuoti(&f);
    }
}

fn voci(w: &gtk::Widget, v: &mut Vec<gtk::Widget>) {
    for f in figli(w) {
        if f.type_().name() == "GtkModelButton" {
            v.push(f);
        } else {
            voci(&f, v);
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn controlla(m: &gio::MenuModel, senza: &mut Vec<String>) {
        for i in 0..m.n_items() {
            let testo = m.item_attribute_value(i, "label", None).and_then(|t| t.get::<String>());
            let azione = m.item_attribute_value(i, "action", None).and_then(|t| t.get::<String>());
            if let Some(s) = m.item_link(i, "section") {
                controlla(&s, senza);
                continue;
            }
            let icona = m.item_attribute_value(i, "icon", None).and_then(|v| gio::Icon::deserialize(&v)).and_downcast::<gio::ThemedIcon>();
            let nome = icona.and_then(|i| i.names().first().and_then(|n| n.strip_prefix(PREFISSO).map(str::to_string)));
            match nome {
                Some(n) => assert!(icone::esiste(&n), "manca il disegno {n}"),
                // le colonne della tabella hanno la spunta al posto dell'icona, come in VirtualBox
                None if azione.is_some_and(|a| a.starts_with("win.ris-col-")) => {}
                None => senza.push(testo.unwrap_or_default()),
            }
            if let Some(s) = m.item_link(i, "submenu") {
                controlla(&s, senza);
            }
        }
    }

    /// Nel gestore di VirtualBox ogni voce ha la sua icona.
    #[test]
    fn ogni_voce_ha_la_sua_icona() {
        use crate::ui::menu::{barra, contestuale_macchina, gruppo, Selezione, Vista};
        let vista = Vista { esperto: true, macchine: true, istantanee: true, registri: true, risorse: true };
        let sel = Selezione::Macchina { gruppo: "/a".into(), destinazioni: vec!["/b".into()] };
        for s in ["home", "macchine", "estensioni", "supporti", "rete", "cloud", "risorse"] {
            let b = barra(s, &sel, vista);
            for i in 0..b.n_items() {
                let mut senza = Vec::new();
                controlla(&b.item_link(i, "submenu").unwrap(), &mut senza);
                assert!(senza.is_empty(), "{s}: {senza:?}");
            }
        }
        for m in [contestuale_macchina(&sel, vista), gruppo(true, vista)] {
            let mut senza = Vec::new();
            controlla(m.upcast_ref(), &mut senza);
            assert!(senza.is_empty(), "{senza:?}");
        }
    }
}
