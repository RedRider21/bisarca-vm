// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Barra dei menu del gestore. Come in VirtualBox 7.x il secondo menu cambia
//! con lo strumento attivo (Macchina, Supporto, Rete, Cloud, ...).

use gtk::gio;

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

fn macchina_completo() -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Nuova...", "win.nuova"), ("Apri...", "win.apri")]);

    let s = gio::Menu::new();
    voce(&s, "Impostazioni...", "win.impostazioni");
    voce(&s, "Clona...", "win.clona");
    voce(&s, "Sposta...", "win.sposta");
    voce(&s, "Rimuovi...", "win.rimuovi");
    sottomenu(&s, "Sposta nel gruppo", &[("Nuovo gruppo", "win.nuovo-gruppo")]);
    m.append_section(None, &s);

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

    sezione(&m, &[("Scarta lo stato salvato...", "win.scarta"), ("Aggiorna", "win.aggiorna")]);
    sezione(
        &m,
        &[
            ("Mostra nel gestore file", "win.mostra-cartella"),
            ("Crea scorciatoia sul desktop", "win.scorciatoia"),
        ],
    );
    sezione(&m, &[("Ordina", "win.ordina"), ("Cerca", "win.cerca")]);
    m
}

/// Menu che si apre col tasto destro su una macchina dell'elenco: stesse voci e
/// stesso ordine di VirtualBox 7.2 (verificato sul programma originale).
/// «Esporta in OCI» è spenta come in VirtualBox senza un profilo cloud.
pub fn contestuale_macchina() -> gio::Menu {
    let m = gio::Menu::new();
    let s = gio::Menu::new();
    voce(&s, "Impostazioni...", "win.impostazioni");
    voce(&s, "Clona...", "win.clona");
    voce(&s, "Sposta...", "win.sposta");
    voce(&s, "Esporta in OCI...", "win.esporta-oci");
    voce(&s, "Rimuovi...", "win.rimuovi");
    sottomenu(&s, "Sposta nel gruppo", &[("Nuovo gruppo", "win.nuovo-gruppo")]);
    m.append_section(None, &s);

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
    sezione(&m, &[("Scarta lo stato salvato...", "win.scarta"), ("Aggiorna", "win.aggiorna")]);
    sezione(
        &m,
        &[
            ("Mostra nel gestore file", "win.mostra-cartella"),
            ("Crea scorciatoia sul desktop", "win.scorciatoia"),
        ],
    );
    sezione(&m, &[("Ordina", "win.ordina"), ("Cerca", "win.cerca")]);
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
            sezione(&m, &[("Crea...", "win.non-disponibile::Crea rete")]);
            sezione(&m, &[("Rimuovi...", "win.non-disponibile::Rimuovi rete"), ("Proprietà", "win.non-disponibile::Proprietà rete")]);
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
/// `con_macchina`: nello strumento Macchine c'è almeno una VM selezionabile.
pub fn barra(strumento: &str, con_macchina: bool) -> gio::Menu {
    let barra = gio::Menu::new();
    barra.append_submenu(Some(&tr("_File")), &file());
    match strumento {
        "home" => barra.append_submenu(Some(&tr("_Macchina")), &macchina_ridotto()),
        "macchine" => barra.append_submenu(
            Some(&tr("_Macchina")),
            &if con_macchina { macchina_completo() } else { macchina_ridotto() },
        ),
        altro => {
            let (titolo, m) = menu_strumento(altro);
            barra.append_submenu(Some(&tr(&titolo)), &m);
        }
    }
    barra.append_submenu(Some(&tr("_Aiuto")), &aiuto());
    barra
}
