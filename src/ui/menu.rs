// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Barra dei menu del gestore. Come in VirtualBox 7.x il secondo menu cambia
//! con lo strumento attivo (Macchina, Supporto, Rete, Cloud, ...).

use gtk::gio;
use gtk::prelude::*;

use super::icone_menu;
use super::util::tr;

fn voce(m: &gio::Menu, testo: &str, azione: &str) {
    m.append_item(&icone_menu::voce(&tr(testo), azione));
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
    icone_menu::aggiungi_sottomenu(m, testo, &tr(testo), &s);
}

/// Che cosa si vede: in modalità Base VirtualBox nasconde gli strumenti
/// Supporti e Rete, Clona, Sposta e la scheda Gestore file; lo strumento
/// Macchine c'è solo se c'è almeno una macchina.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vista {
    pub esperto: bool,
    pub macchine: bool,
    /// È aperta la scheda Istantanee: c'è anche il suo menu.
    pub istantanee: bool,
    /// Lo stesso per la scheda Registri.
    pub registri: bool,
    pub risorse: bool,
}

impl Vista {
    pub fn strumento(&self, id: &str) -> bool {
        match id {
            "supporti" | "rete" => self.esperto,
            "macchine" => self.macchine,
            _ => true,
        }
    }

    pub fn scheda(&self, id: &str) -> bool {
        id != "file" || self.esperto
    }

    pub fn azione(&self, nome: &str) -> bool {
        !matches!(nome, "clona" | "sposta" | "ist-clona") || self.esperto
    }

    /// Le voci dei menu che si vedono in questa modalità.
    fn voci<'a>(&self, voci: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        let si = |a: &str| {
            if let Some(id) = a.strip_prefix("win.strumento::") {
                self.strumento(id)
            } else if let Some(id) = a.strip_prefix("win.scheda::") {
                self.scheda(id)
            } else {
                self.azione(a.strip_prefix("win.").unwrap_or(a))
            }
        };
        voci.iter().copied().filter(|(_, a)| si(a)).collect()
    }
}

/// Cosa è selezionato nell'elenco delle macchine: decide il secondo menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Selezione {
    Niente,
    /// Una macchina: il suo gruppo e i gruppi in cui si può spostare.
    /// Anche più macchine: `gruppo` è "/" se nessuna è in un gruppo.
    Macchina { gruppo: String, destinazioni: Vec<String> },
    Gruppo,
    /// Più righe con almeno un gruppo: come VirtualBox, il menu delle macchine
    /// ma senza spostamenti.
    Miste,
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
            let v = icone_menu::voce_con_valore(&tr("Nessun gruppo"), "win.sposta-in-gruppo", &"/".to_variant());
            a.append_item(&v);
        }
        s.append_section(None, &a);
        let b = gio::Menu::new();
        for d in destinazioni {
            // il nome è dell'utente: niente traduzione e «_» non è un acceleratore
            let testo = crate::gruppi::etichetta(d).replace('_', "__");
            let v = icone_menu::voce_con_valore(&testo, "win.sposta-in-gruppo", &d.to_variant());
            b.append_item(&v);
        }
        if b.n_items() > 0 {
            s.append_section(None, &b);
        }
    }
    icone_menu::aggiungi_sottomenu(m, "Sposta nel gruppo", &tr("Sposta nel gruppo"), &s);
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

fn strumenti_vm(m: &gio::Menu, vista: Vista) {
    let s = gio::Menu::new();
    sottomenu(
        &s,
        "Strumenti",
        &vista.voci(&[
            ("Dettagli", "win.scheda::dettagli"),
            ("Istantanee", "win.scheda::istantanee"),
            ("Log", "win.scheda::registri"),
            ("Attività", "win.scheda::risorse"),
            ("Gestore file", "win.scheda::file"),
        ]),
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
pub fn gruppo(con_strumenti: bool, vista: Vista) -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Nuova macchina...", "win.nuova"), ("Apri macchina...", "win.apri")]);
    let s = gio::Menu::new();
    voce(&s, "Rinomina gruppo...", "win.rinomina-gruppo");
    voce(&s, "Separa gruppo", "win.separa-gruppo");
    sposta_nel_gruppo(&s, &Selezione::Gruppo);
    m.append_section(None, &s);
    avvia_ferma(&m);
    if con_strumenti {
        strumenti_vm(&m, vista);
    }
    coda(&m);
    m
}

pub fn file(vista: Vista) -> gio::Menu {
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
        &vista.voci(&[
            ("Home", "win.strumento::home"),
            ("Macchine", "win.strumento::macchine"),
            ("Estensioni", "win.strumento::estensioni"),
            ("Supporti", "win.strumento::supporti"),
            ("Rete", "win.strumento::rete"),
            ("Cloud", "win.strumento::cloud"),
            ("Risorse", "win.strumento::risorse"),
        ]),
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

fn macchina_completo(sel: &Selezione, vista: Vista) -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Nuova...", "win.nuova"), ("Apri...", "win.apri")]);

    let s = gio::Menu::new();
    voce(&s, "Impostazioni...", "win.impostazioni");
    for (t, a) in vista.voci(&[("Clona...", "win.clona"), ("Sposta...", "win.sposta")]) {
        voce(&s, t, a);
    }
    voce(&s, "Rimuovi...", "win.rimuovi");
    sposta_nel_gruppo(&s, sel);
    m.append_section(None, &s);
    avvia_ferma(&m);
    strumenti_vm(&m, vista);
    coda(&m);
    m
}

/// Menu che si apre col tasto destro su una macchina dell'elenco: stesse voci e
/// stesso ordine di VirtualBox 7.2 (verificato sul programma originale).
/// «Esporta in OCI» è spenta come in VirtualBox senza un profilo cloud.
pub fn contestuale_macchina(sel: &Selezione, vista: Vista) -> gio::Menu {
    let m = gio::Menu::new();
    let s = gio::Menu::new();
    voce(&s, "Impostazioni...", "win.impostazioni");
    for (t, a) in vista.voci(&[("Clona...", "win.clona"), ("Sposta...", "win.sposta")]) {
        voce(&s, t, a);
    }
    voce(&s, "Esporta in OCI...", "win.esporta-oci");
    voce(&s, "Rimuovi...", "win.rimuovi");
    sposta_nel_gruppo(&s, sel);
    m.append_section(None, &s);
    avvia_ferma(&m);
    coda(&m);
    m
}

const VOCI_ISTANTANEA: [(&str, &str); 5] =
    [("Crea...", "win.ist-crea"), ("Elimina...", "win.ist-elimina"), ("Ripristina...", "win.ist-ripristina"), ("Proprietà", "win.ist-proprieta"), ("Clona...", "win.ist-clona")];

/// Menu «Istantanea» della barra, come VirtualBox 7.2.
fn istantanea(vista: Vista) -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &VOCI_ISTANTANEA[..1]);
    sezione(&m, &VOCI_ISTANTANEA[1..4]);
    let c = vista.voci(&VOCI_ISTANTANEA[4..]);
    if !c.is_empty() {
        sezione(&m, &c);
    }
    m
}

/// Menu «Log» del visualizzatore dei registri, come VirtualBox 7.2.
pub fn registro() -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Salva...", "win.log-salva")]);
    sezione(&m, &[("Trova", "win.log-trova"), ("Filtro", "win.log-filtro"), ("Segnalibri", "win.log-segnalibri"), ("Preferenze", "win.log-preferenze")]);
    sezione(&m, &[("Aggiorna", "win.log-aggiorna"), ("Ricarica", "win.log-ricarica")]);
    m
}

/// Menu «Utilizzo delle risorse» della scheda, come VirtualBox 7.2.
fn attivita() -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Esporta...", "win.att-esporta"), ("Risorse...", "win.att-risorse"), ("Preferenze", "win.att-preferenze")]);
    m
}

/// Tasto destro su un grafico; la torta e l'area ci sono solo per CPU e RAM.
pub fn contestuale_grafico(a_torta: bool) -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Esporta", "win.att-esporta")]);
    let v = [("Ripristina", "win.att-azzera"), ("Mostra grafico a torta", "win.att-torta"), ("Traccia grafico ad area", "win.att-area")];
    sezione(&m, if a_torta { &v } else { &v[..1] });
    m
}

/// Le colonne della tabella delle risorse, con la spunta.
pub fn colonne_risorse() -> gio::Menu {
    let m = gio::Menu::new();
    for (k, titolo) in super::risorse::COLONNE {
        voce(&m, titolo, &format!("win.ris-col-{k}"));
    }
    m
}

/// Tasto destro nella tabella delle risorse.
pub fn contestuale_risorse() -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Utilizzo delle risorse", "win.ris-scheda")]);
    sezione(&m, &[("Elenca tutte le macchine virtuali", "win.ris-tutte")]);
    m
}

/// Tasto destro sul testo di un registro.
pub fn contestuale_registro() -> gio::Menu {
    let m = gio::Menu::new();
    sezione(&m, &[("Copia", "win.log-copia")]);
    sezione(&m, &[("Seleziona tutto", "win.log-seleziona"), ("Segnalibro", "win.log-segnalibro")]);
    m
}

/// Tasto destro su un'istantanea o sullo stato attuale.
pub fn contestuale_istantanea(istantanea: bool, esperto: bool) -> gio::Menu {
    let m = gio::Menu::new();
    let v = &VOCI_ISTANTANEA;
    let clona = if esperto { &v[4..] } else { &[] };
    if istantanea {
        sezione(&m, &v[1..3]);
        sezione(&m, &[&v[3..4], clona].concat());
    } else {
        sezione(&m, &[&v[..1], clona].concat());
    }
    m
}

const VOCI_SUPPORTO: [(&str, &str); 11] = [
    ("Aggiungi...", "win.sup-aggiungi"),
    ("Crea...", "win.sup-crea"),
    ("Modifica", "win.sup-modifica"),
    ("Copia...", "win.sup-copia"),
    ("Sposta...", "win.sup-sposta"),
    ("Rimuovi...", "win.sup-rimuovi"),
    ("Rilascia...", "win.sup-rilascia"),
    ("Cancella", "win.sup-cancella"),
    ("Cerca", "win.sup-cerca"),
    ("Proprietà", "win.sup-proprieta"),
    ("Aggiorna...", "win.sup-aggiorna"),
];

/// Tasto destro su un supporto.
pub fn contestuale_supporto(genere: crate::vm::TipoDispositivo) -> gio::Menu {
    let m = gio::Menu::new();
    let ottico = genere == crate::vm::TipoDispositivo::LettoreOttico;
    sezione(&m, &VOCI_SUPPORTO[if ottico { 2 } else { 3 }..7]);
    sezione(&m, &VOCI_SUPPORTO[8..10]);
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
            let v = &VOCI_SUPPORTO;
            sezione(&m, &v[..2]);
            sezione(&m, &v[2..10]);
            sezione(&m, &v[10..]);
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
            icone_menu::aggiungi_sottomenu(&m, "Colonne", &tr("Colonne"), &colonne_risorse());
            voce(&m, "Utilizzo delle risorse", "win.ris-scheda");
            "Risorse"
        }
    };
    (titolo.to_string(), m)
}

/// Modello completo della barra dei menu per lo strumento attivo.
/// `sel`: cosa è selezionato nello strumento Macchine.
pub fn barra(strumento: &str, sel: &Selezione, vista: Vista) -> gio::Menu {
    let barra = gio::Menu::new();
    barra.append_submenu(Some(&tr("_File")), &file(vista));
    match strumento {
        "home" => barra.append_submenu(Some(&tr("_Macchina")), &macchina_ridotto()),
        "macchine" => match sel {
            Selezione::Niente => barra.append_submenu(Some(&tr("_Macchina")), &macchina_ridotto()),
            Selezione::Macchina { .. } | Selezione::Miste => barra.append_submenu(Some(&tr("_Macchina")), &macchina_completo(sel, vista)),
            Selezione::Gruppo => barra.append_submenu(Some(&tr("_Gruppo")), &gruppo(true, vista)),
        },
        altro => {
            barra.append_submenu(Some(&tr("_Macchina")), &macchina_ridotto());
            let (titolo, m) = menu_strumento(altro);
            barra.append_submenu(Some(&tr(&titolo)), &m);
        }
    }
    if strumento == "macchine" && vista.istantanee {
        barra.append_submenu(Some(&tr("I_stantanea")), &istantanea(vista));
    }
    if strumento == "macchine" && vista.registri {
        barra.append_submenu(Some(&tr("_Log")), &registro());
    }
    if strumento == "macchine" && vista.risorse {
        barra.append_submenu(Some(&tr("_Utilizzo delle risorse")), &attivita());
    }
    barra.append_submenu(Some(&tr("_Aiuto")), &aiuto());
    barra
}

#[cfg(test)]
mod test {
    use super::*;

    fn azioni(m: &gio::MenuModel, v: &mut Vec<String>) {
        for i in 0..m.n_items() {
            if let Some(a) = m.item_attribute_value(i, "action", None).and_then(|a| a.get::<String>()) {
                let t = m.item_attribute_value(i, "target", None).and_then(|t| t.get::<String>());
                v.push(t.map(|t| format!("{a}::{t}")).unwrap_or(a));
            }
            for l in ["section", "submenu"] {
                if let Some(s) = m.item_link(i, l) {
                    azioni(&s, v);
                }
            }
        }
    }

    /// Rilevato sul VirtualBox 7.2 vero, confrontando le due modalità.
    #[test]
    fn voci_nascoste_in_base() {
        let sel = Selezione::Macchina { gruppo: "/".into(), destinazioni: vec![] };
        let elenco = |esperto| {
            let vista = Vista { esperto, macchine: true, istantanee: true, registri: true, risorse: true };
            let mut v = Vec::new();
            azioni(barra("macchine", &sel, vista).upcast_ref(), &mut v);
            azioni(contestuale_macchina(&sel, vista).upcast_ref(), &mut v);
            v
        };
        let (base, esperto) = (elenco(false), elenco(true));
        let mut tolte: Vec<_> = esperto.iter().filter(|a| !base.contains(a)).cloned().collect();
        tolte.sort();
        tolte.dedup();
        assert_eq!(tolte, ["win.clona", "win.ist-clona", "win.scheda::file", "win.sposta", "win.strumento::rete", "win.strumento::supporti"]);
        assert!(base.iter().all(|a| esperto.contains(a)));
    }
}
