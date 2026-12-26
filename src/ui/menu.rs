// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Barra dei menu del gestore. Come in VirtualBox 7.x il secondo menu cambia
//! con lo strumento attivo (Macchina, Supporto, Rete, Cloud, ...).

use gtk::gio;
use gtk::prelude::*;

use super::util::tr;

fn voce(m: &gio::Menu, testo: &str, azione: &str) {
    m.append(Some(&tr(testo)), Some(azione));
}

fn sezione(m: &gio::Menu, voci: &[(&str, &str)]) {
    let s = gio::Menu::new();
    for (t, a) in voci {
        voce(&s, t, a);
    }
    m.append_section(None, &s);
}

fn sottomenu(m: &gio::Menu, testo: &str, voci: &[(&str, &str)]) {
    let s = gio::Menu::new();
    for (t, a) in voci {
        voce(&s, t, a);
    }
    m.append_submenu(Some(&tr(testo)), &s);
}

/// Cosa è selezionato nell'elenco delle macchine: decide il secondo menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Selezione {
    Niente,
    /// Una macchina: il suo gruppo e i gruppi in cui si può spostare.
    Macchina { gruppo: String, destinazioni: Vec<String> },
    Gruppo,
}

/// Sottomenu «Sposta nel gruppo». Per una macchina, come VirtualBox 7.2:
/// «Nuovo gruppo», «Nessun gruppo» (solo se è in un gruppo), poi gli altri
/// gruppi col percorso completo. Per un gruppo VirtualBox lo lascia vuoto.
fn sposta_nel_gruppo(m: &gio::Menu, sel: &Selezione) {
    let s = gio::Menu::new();
    if let Selezione::Macchina { gruppo, destinazioni } = sel {
        let a = gio::Menu::new();
        voce(&a, "Nuovo gruppo", "win.nuovo-gruppo");
        if gruppo != "/" {
            let v = gio::MenuItem::new(Some(&tr("Nessun gruppo")), None);
            v.set_action_and_target_value(Some("win.sposta-in-gruppo"), Some(&"/".to_variant()));
            a.append_item(&v);
        }
        s.append_section(None, &a);
        let b = gio::Menu::new();
        for d in destinazioni {
            // il nome è dell'utente: niente traduzione e «_» non è un acceleratore
            let testo = crate::gruppi::etichetta(d).replace('_', "__");
            let v = gio::MenuItem::new(Some(&testo), None);
            v.set_action_and_target_value(Some("win.sposta-in-gruppo"), Some(&d.to_variant()));
            b.append_item(&v);
        }
        if b.n_items() > 0 {
            s.append_section(None, &b);
        }
    }
    m.append_submenu(Some(&tr("Sposta nel gruppo")), &s);
}

fn avvia_ferma(m: &gio::Menu) {
    let s = gio::Menu::new();
    sottomenu(
        &s,
        "Avvia",
        &[
            ("Avvia con interfaccia", "win.avvia::normale"),
            ("Avvia senza interfaccia", "win.avvia::senza-interfaccia"),
            ("Avvia con un'interfaccia sganciabile", "win.avvia::sganciabile"),
        ],
    );
    voce(&s, "Pausa", "win.pausa");
    voce(&s, "Reset", "win.reset");
    sottomenu(
        &s,
        "Ferma",
        &[
            ("Salva lo stato", "win.salva-stato"),
            ("Spegnimento ACPI", "win.spegnimento-acpi"),
            ("Spegni", "win.spegni"),
        ],
    );
    m.append_section(None, &s);
}

fn strumenti_vm(m: &gio::Menu) {
    let s = gio::Menu::new();
    sottomenu(
        &s,
        "Strumenti",
        &[
            ("Dettagli", "win.scheda::dettagli"),
            ("Istantanee", "win.scheda::istantanee"),
            ("Log", "win.scheda::registri"),
            ("Attività", "win.scheda::risorse"),
            ("Gestore file", "win.scheda::file"),
        ],
    );
    m.append_section(None, &s);
}

fn coda(m: &gio::Menu) {
    sezione(m, &[("Scarta lo stato salvato...", "win.scarta"), ("Aggiorna", "win.aggiorna")]);
    sezione(
        m,
        &[
            ("Mostra nel gestore file", "win.mostra-cartella"),
            ("Crea scorciatoia sul desktop", "win.scorciatoia"),
        ],
    );
    sezione(m, &[("Ordina", "win.ordina"), ("Cerca", "win.cerca")]);
}

/// Menu «Gruppo» (barra dei menu, `con_strumenti`) e menu col tasto destro su un
/// gruppo: stesse voci di VirtualBox 7.2, il secondo senza «Strumenti».
pub fn gruppo(con_strumenti: bool) -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Nuova macchina...", "win.nuova"), ("Apri macchina...", "win.apri")]);
    let s = gio::Menu::new();
    voce(&s, "Rinomina gruppo...", "win.rinomina-gruppo");
    voce(&s, "Separa gruppo", "win.separa-gruppo");
    sposta_nel_gruppo(&s, &Selezione::Gruppo);
    m.append_section(None, &s);
    avvia_ferma(&m);
    if con_strumenti {
        strumenti_vm(&m);
    }
    coda(&m);
    m
}

pub fn file() -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Preferenze...", "app.preferenze")]);
    sezione(
        &m,
        &[
            ("Importa applicazione virtuale...", "app.importa"),
            ("Esporta applicazione virtuale...", "app.esporta"),
        ],
    );
    let s = gio::Menu::new();
    sottomenu(
        &s,
        "Strumenti",
        &[
            ("Home", "win.strumento::home"),
            ("Macchine", "win.strumento::macchine"),
            ("Estensioni", "win.strumento::estensioni"),
            ("Supporti", "win.strumento::supporti"),
            ("Rete", "win.strumento::rete"),
            ("Cloud", "win.strumento::cloud"),
            ("Risorse", "win.strumento::risorse"),
        ],
    );
    m.append_section(None, &s);
    sezione(
        &m,
        &[
            ("Controlla aggiornamenti...", "app.aggiornamenti"),
            ("Ripristina tutti gli avvisi", "app.ripristina-avvisi"),
        ],
    );
    sezione(&m, &[("Esci", "app.esci")]);
    m
}

pub fn aiuto() -> gio::Menu {
    let m = gio::Menu::new();
    sezione(
        &m,
        &[
            ("Contenuto...", "app.guida"),
            ("Documentazione in linea...", "app.documentazione"),
            ("Sito web di Bisarca VM...", "app.sito"),
            ("Tracciamento bug di Bisarca VM...", "app.bug"),
            ("Discussioni di Bisarca VM...", "app.discussioni"),
        ],
    );
    sezione(&m, &[("Informazioni su Bisarca VM...", "app.informazioni")]);
    m
}

fn macchina_ridotto() -> gio::Menu {
    let m = gio::Menu::new();
    voce(&m, "Nuova...", "win.nuova");
    voce(&m, "Apri...", "win.apri");
    m
}

fn macchina_completo(sel: &Selezione) -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Nuova...", "win.nuova"), ("Apri...", "win.apri")]);

    let s = gio::Menu::new();
    voce(&s, "Impostazioni...", "win.impostazioni");
    voce(&s, "Clona...", "win.clona");
    voce(&s, "Sposta...", "win.sposta");
    voce(&s, "Rimuovi...", "win.rimuovi");
    sposta_nel_gruppo(&s, sel);
    m.append_section(None, &s);
    avvia_ferma(&m);
    strumenti_vm(&m);
    coda(&m);
    m
}

/// Menu che si apre col tasto destro su una macchina dell'elenco: stesse voci e
/// stesso ordine di VirtualBox 7.2 (verificato sul programma originale).
/// «Esporta in OCI» è spenta come in VirtualBox senza un profilo cloud.
pub fn contestuale_macchina(sel: &Selezione) -> gio::Menu {
    let m = gio::Menu::new();
    let s = gio::Menu::new();
    voce(&s, "Impostazioni...", "win.impostazioni");
    voce(&s, "Clona...", "win.clona");
    voce(&s, "Sposta...", "win.sposta");
    voce(&s, "Esporta in OCI...", "win.esporta-oci");
    voce(&s, "Rimuovi...", "win.rimuovi");
    sposta_nel_gruppo(&s, sel);
    m.append_section(None, &s);
    avvia_ferma(&m);
    coda(&m);
    m
}

fn menu_strumento(strumento: &str) -> (String, gio::Menu) {
    let m = gio::Menu::new();
    let titolo = match strumento {
        "estensioni" => {
            sezione(&m, &[("Installa...", "win.non-disponibile::Installa estensione"), ("Disinstalla...", "win.non-disponibile::Disinstalla estensione")]);
            "Estensione"
        }
        "supporti" => {
            sezione(&m, &[("Aggiungi...", "win.non-disponibile::Aggiungi supporto"), ("Crea...", "win.non-disponibile::Crea supporto")]);
            sezione(
                &m,
                &[
                    ("Copia...", "win.non-disponibile::Copia supporto"),
                    ("Sposta...", "win.non-disponibile::Sposta supporto"),
                    ("Rimuovi...", "win.non-disponibile::Rimuovi supporto"),
                    ("Rilascia...", "win.non-disponibile::Rilascia supporto"),
                    ("Cerca", "win.non-disponibile::Cerca supporto"),
                    ("Proprietà", "win.non-disponibile::Proprietà supporto"),
                ],
            );
            sezione(&m, &[("Aggiorna...", "win.non-disponibile::Aggiorna supporti")]);
            "Supporto"
        }
        "rete" => {
            sezione(&m, &[("Crea...", "win.rete-crea")]);
            sezione(&m, &[("Rimuovi...", "win.rete-rimuovi"), ("Proprietà", "win.rete-proprieta")]);
            "Rete"
        }
        "cloud" => {
            sezione(&m, &[("Aggiungi profilo...", "win.non-disponibile::Aggiungi profilo"), ("Importa profili...", "win.non-disponibile::Importa profili")]);
            sezione(&m, &[("Rimuovi profilo...", "win.non-disponibile::Rimuovi profilo"), ("Proprietà profilo", "win.non-disponibile::Proprietà profilo")]);
            "Cloud"
        }
        _ => {
            sezione(&m, &[("Utilizzo delle risorse", "win.non-disponibile::Utilizzo delle risorse")]);
            "Risorse"
        }
    };
    (titolo.to_string(), m)
}

/// Modello completo della barra dei menu per lo strumento attivo.
/// `sel`: cosa è selezionato nello strumento Macchine.
pub fn barra(strumento: &str, sel: &Selezione) -> gio::Menu {
    let barra = gio::Menu::new();
    barra.append_submenu(Some(&tr("_File")), &file());
    match strumento {
        "home" => barra.append_submenu(Some(&tr("_Macchina")), &macchina_ridotto()),
        "macchine" => match sel {
            Selezione::Niente => barra.append_submenu(Some(&tr("_Macchina")), &macchina_ridotto()),
            Selezione::Macchina { .. } => barra.append_submenu(Some(&tr("_Macchina")), &macchina_completo(sel)),
            Selezione::Gruppo => barra.append_submenu(Some(&tr("_Gruppo")), &gruppo(true)),
        },
        altro => {
            barra.append_submenu(Some(&tr("_Macchina")), &macchina_ridotto());
            let (titolo, m) = menu_strumento(altro);
            barra.append_submenu(Some(&tr(&titolo)), &m);
        }
    }
    barra.append_submenu(Some(&tr("_Aiuto")), &aiuto());
    barra
}
