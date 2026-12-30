// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Procedura "Nuova macchina virtuale", come in VirtualBox 7.2. In modalità
//! Esperto una sola pagina con quattro sezioni richiudibili (nome e SO,
//! installazione non presidiata, hardware, disco fisso). In modalità Base più
//! pagine con Indietro e Avanti: nome e SO, installazione non presidiata (solo
//! se richiesta), hardware con la dimensione del disco, riepilogo.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use super::icone;
use super::impostazioni::archiviazione::{registra_supporto, scegli_file};
use super::impostazioni::campi::{casella, cursore, griglia, riga, scelta_so, tendina, SceltaSo, Soglie};
use super::util::{dimensione, tr};
use crate::config::{self, Globale};
use crate::so::{self, TipoSo};
use crate::supporti::{self, FORMATI_DISCO};
use crate::vm::{NonPresidiata, TipoDispositivo, Vm};

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;
/// Limiti del cursore della dimensione del disco (scala logaritmica, come VirtualBox).
const DISCO_MIN: u64 = 4 * MB;
const DISCO_MAX: u64 = 2048 * GB;

/// Arrotonda una dimensione come la mostra il cursore: GB interi da 1 GB in su, MB interi sotto.
fn arrotonda(byte: u64) -> u64 {
    if byte >= GB {
        ((byte as f64 / GB as f64).round() as u64) * GB
    } else {
        ((byte as f64 / MB as f64).round() as u64).max(1) * MB
    }
}

/// Legge "80,00 GB", "80 GB", "80G", "512 MB", "1,5 TB" (senza unità = GB).
pub fn leggi_dimensione(testo: &str) -> Option<u64> {
    let t = testo.trim().to_uppercase().replace(',', ".");
    let cifre: String = t.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let n: f64 = cifre.parse().ok()?;
    let unita = t[cifre.len()..].trim();
    let fattore = match unita.chars().next() {
        Some('T') => 1024.0 * GB as f64,
        Some('G') | None => GB as f64,
        Some('M') => MB as f64,
        Some('K') => 1024.0,
        Some('B') => 1.0,
        _ => return None,
    };
    let b = (n * fattore) as u64;
    (b > 0).then_some(b)
}

/// Nome host valido derivato dal nome della VM ("Ubuntu 24.04" → "Ubuntu-2404").
fn nome_host(nome: &str) -> String {
    let mut s: String = nome
        .chars()
        .filter_map(|c| match c {
            c if c.is_ascii_alphanumeric() => Some(c),
            ' ' | '-' | '_' => Some('-'),
            _ => None,
        })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-');
    let s: String = s.chars().take(15).collect();
    if s.is_empty() {
        "ospite".into()
    } else {
        s
    }
}

/// Sezione richiudibile con titolo, icona d'avviso e contenuto.
struct Pannello {
    espansore: gtk::Expander,
    avviso: gtk::Image,
}

fn pannello(titolo: &str, contenuto: &impl IsA<gtk::Widget>) -> Pannello {
    let testa = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let l = gtk::Label::with_mnemonic(&tr(titolo));
    testa.append(&l);
    let avviso = icone::immagine("avviso", 16);
    avviso.set_visible(false);
    testa.append(&avviso);
    let e = gtk::Expander::new(None);
    e.set_label_widget(Some(&testa));
    l.set_mnemonic_widget(Some(&e));
    e.add_css_class("sezione-procedura");
    let corpo = gtk::Box::new(gtk::Orientation::Vertical, 0);
    corpo.add_css_class("corpo-sezione-procedura");
    corpo.append(contenuto);
    e.set_child(Some(&corpo));
    Pannello { espansore: e, avviso }
}

fn riquadro(titolo: &str, contenuto: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let l = gtk::Label::new(Some(&tr(titolo)));
    l.set_xalign(0.0);
    b.append(&l);
    let r = gtk::Box::new(gtk::Orientation::Vertical, 0);
    r.add_css_class("riquadro-procedura");
    r.append(contenuto);
    b.append(&r);
    b
}

fn campo_password() -> gtk::PasswordEntry {
    let p = gtk::PasswordEntry::new();
    p.set_show_peek_icon(true);
    p.set_hexpand(true);
    p
}

/// Campo di testo con pulsante "sfoglia" a destra.
fn campo_file(segnaposto: &str) -> (gtk::Box, gtk::Entry, gtk::Button) {
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let e = gtk::Entry::new();
    e.set_placeholder_text(Some(&tr(segnaposto)));
    e.set_hexpand(true);
    let b = gtk::Button::new();
    b.set_child(Some(&icone::immagine("cartella", 16)));
    b.add_css_class("flat");
    h.append(&e);
    h.append(&b);
    (h, e, b)
}

/// Pagine della modalità Base.
const NOME: usize = 0;
const NON_PRESIDIATA: usize = 1;
const HARDWARE: usize = 2;
const RIEPILOGO: usize = 3;

/// Pagina che segue o precede `da`: quella dell'installazione non presidiata
/// c'è solo se serve.
fn vicina(da: usize, avanti: bool, non_presidiata: bool) -> usize {
    match (da, avanti) {
        (NOME, true) if !non_presidiata => HARDWARE,
        (HARDWARE, false) if !non_presidiata => NOME,
        (_, true) => (da + 1).min(RIEPILOGO),
        (_, false) => da.saturating_sub(1),
    }
}

/// Pagina della modalità Base che contiene i campi di un pannello.
fn pagina_di(pannello: usize) -> usize {
    pannello.min(HARDWARE)
}

/// Quello che c'è solo in modalità Base.
struct Pagine {
    pila: gtk::Stack,
    attuale: Cell<usize>,
    indietro: gtk::Button,
    avanti: gtk::Button,
    /// Nota sotto la scelta del sistema.
    nota: gtk::Label,
    riepilogo: gtk::Box,
}

pub(super) fn pagina(titolo: &str, spiegazione: &str, contenuto: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.set_margin_start(8);
    b.set_margin_end(10);
    b.set_margin_top(10);
    b.set_margin_bottom(10);
    let t = gtk::Label::new(Some(&tr(titolo)));
    t.set_xalign(0.0);
    t.add_css_class("titolo-pagina-procedura");
    b.append(&t);
    let s = gtk::Label::new(Some(&tr(spiegazione)));
    s.set_xalign(0.0);
    s.set_wrap(true);
    s.set_margin_start(4);
    b.append(&s);
    b.append(contenuto);
    b
}

struct Procedura {
    finestra: gtk::Window,
    tipo: Cell<&'static TipoSo>,
    so: RefCell<Option<SceltaSo>>,
    nome: gtk::Entry,
    cartella: gtk::Entry,
    iso: gtk::Entry,
    edizione: gtk::DropDown,
    /// Edizioni di Windows nella ISO: (indice, nome).
    edizioni: RefCell<Vec<(u32, String)>>,
    procedi_np: gtk::CheckButton,
    /// La ISO scelta è di un sistema conosciuto (se no si installa a mano).
    iso_nota: Cell<bool>,
    // non presidiata
    corpo_np: gtk::Box,
    utente: gtk::Entry,
    password: gtk::PasswordEntry,
    conferma: gtk::PasswordEntry,
    product_key: gtk::Entry,
    host: gtk::Entry,
    host_modificato: Cell<bool>,
    dominio: gtk::Entry,
    sfondo: gtk::CheckButton,
    strumenti: gtk::CheckButton,
    iso_driver: gtk::Entry,
    // hardware
    memoria: gtk::Adjustment,
    cpu: gtk::Adjustment,
    efi: gtk::CheckButton,
    // disco
    crea: gtk::CheckButton,
    esistente: gtk::CheckButton,
    nessuno: gtk::CheckButton,
    percorso_disco: gtk::Entry,
    disco_modificato: Cell<bool>,
    dimensione: gtk::Adjustment,
    dimensione_testo: gtk::Entry,
    formato: gtk::DropDown,
    prealloca: gtk::CheckButton,
    dividi: gtk::CheckButton,
    dischi: RefCell<Vec<PathBuf>>,
    scelta_disco: gtk::DropDown,
    // fondo
    pannelli: Vec<Pannello>,
    pagine: Option<Pagine>,
    fine: gtk::Button,
    annulla: gtk::Button,
    stato: gtk::Label,
    attesa: gtk::Spinner,
    blocco: Cell<bool>,
    glob: Rc<RefCell<Globale>>,
}

impl Procedura {
    fn estensione(&self) -> &'static str {
        FORMATI_DISCO[(self.formato.selected() as usize).min(FORMATI_DISCO.len() - 1)].2
    }

    fn cartella_vm(&self) -> PathBuf {
        PathBuf::from(self.cartella.text().trim()).join(self.nome.text().trim())
    }

    /// Percorso proposto per il disco: <cartella>/<nome>/<nome>.<est>.
    fn aggiorna_percorso_disco(&self) {
        if self.disco_modificato.get() {
            // cambia solo l'estensione se l'utente ha scelto un percorso suo
            let p = PathBuf::from(self.percorso_disco.text().as_str()).with_extension(self.estensione());
            self.imposta_testo(&self.percorso_disco, &p.to_string_lossy());
            return;
        }
        let nome = self.nome.text().trim().to_string();
        let file = if nome.is_empty() { "NuovoDisco1".to_string() } else { nome };
        let p = self.cartella_vm().join(format!("{file}.{}", self.estensione()));
        self.imposta_testo(&self.percorso_disco, &p.to_string_lossy());
    }

    fn imposta_testo(&self, e: &gtk::Entry, t: &str) {
        if e.text() != t {
            self.blocco.set(true);
            e.set_text(t);
            self.blocco.set(false);
        }
    }

    fn byte_disco(&self) -> u64 {
        arrotonda(2f64.powf(self.dimensione.value()) as u64).clamp(DISCO_MIN, DISCO_MAX)
    }

    fn imposta_disco(&self, byte: u64) {
        self.blocco.set(true);
        self.dimensione.set_value((byte.clamp(DISCO_MIN, DISCO_MAX) as f64).log2());
        self.dimensione_testo.set_text(&dimensione(byte));
        self.blocco.set(false);
    }

    /// Nuovo tipo di SO: valori consigliati per memoria, CPU, EFI e disco.
    fn tipo_cambiato(&self, t: &'static TipoSo) {
        self.tipo.set(t);
        self.memoria.set_value(t.ram_mb as f64);
        self.cpu.set_value(t.cpu as f64);
        self.efi.set_active(t.efi);
        self.imposta_disco(t.disco_mb as u64 * MB);
        self.verifica();
    }

    /// Controlli: (pannello, messaggio). Fine resta disattivato finché ce n'è uno.
    fn errori(&self) -> Vec<(usize, String)> {
        let mut e = Vec::new();
        let nome = self.nome.text().trim().to_string();
        if nome.is_empty() {
            e.push((0, tr("Il nome della macchina virtuale è vuoto.")));
        } else if nome.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            e.push((0, tr("Il nome non può contenere i caratteri / \\ : * ? \" < > |")));
        } else if self.glob.borrow().macchine.iter().any(|m| {
            m.percorso.file_stem().map(|s| s.to_string_lossy().eq_ignore_ascii_case(&nome)).unwrap_or(false)
        }) {
            e.push((0, format!("{} «{nome}».", tr("Esiste già una macchina virtuale di nome"))));
        } else if self.cartella_vm().exists() {
            e.push((0, format!("{} {}", tr("La cartella della macchina virtuale esiste già:"), self.cartella_vm().display())));
        }
        if self.cartella.text().trim().is_empty() {
            e.push((0, tr("Scegli la cartella delle macchine virtuali.")));
        }
        let iso = self.iso.text().trim().to_string();
        if !iso.is_empty() && !Path::new(&iso).is_file() {
            e.push((0, tr("Il file dell'immagine ISO non esiste.")));
        }
        if self.vuole_non_presidiata() {
            if self.utente.text().trim().is_empty() {
                e.push((1, tr("Il nome utente è vuoto.")));
            }
            if self.password.text().is_empty() {
                e.push((1, tr("La password è vuota.")));
            } else if self.password.text() != self.conferma.text() {
                e.push((1, tr("Le due password non coincidono.")));
            }
            if self.host.text().trim().is_empty() {
                e.push((1, tr("Il nome host è vuoto.")));
            }
        }
        if self.crea.is_active() {
            let p = self.percorso_disco.text().trim().to_string();
            if p.is_empty() {
                e.push((3, tr("Indica il percorso del nuovo disco fisso.")));
            } else if Path::new(&p).exists() {
                e.push((3, tr("Il file del disco fisso esiste già.")));
            }
            if leggi_dimensione(&self.dimensione_testo.text()).is_none() {
                e.push((3, tr("La dimensione del disco non è valida.")));
            }
        } else if self.esistente.is_active() && self.dischi.borrow().is_empty() {
            e.push((3, tr("Scegli un file di disco fisso esistente.")));
        }
        e
    }

    fn verifica(&self) {
        if self.blocco.get() {
            return;
        }
        let errori = self.errori();
        for (i, p) in self.pannelli.iter().enumerate() {
            let miei: Vec<&str> = errori.iter().filter(|(s, _)| *s == i).map(|(_, m)| m.as_str()).collect();
            p.avviso.set_visible(!miei.is_empty());
            p.avviso.set_tooltip_text(if miei.is_empty() { None } else { Some(miei.join("\n")) }.as_deref());
        }
        self.fine.set_sensitive(errori.is_empty());
        // installazione non presidiata: solo con ISO di un sistema supportato
        let possibile = self.iso_nota.get() && !self.iso.text().trim().is_empty() && so::supporta_non_presidiata(self.tipo.get().id);
        self.procedi_np.set_sensitive(possibile);
        self.corpo_np.set_sensitive(possibile && self.procedi_np.is_active());
        let windows = self.tipo.get().famiglia == "Microsoft Windows";
        self.product_key.set_sensitive(windows);
        // i driver VirtIO servono solo agli ospiti Windows
        if let Some(riga) = self.iso_driver.parent().and_then(|h| h.parent()).and_then(|g| g.parent()) {
            riga.set_visible(windows);
        }
        let vmdk = self.estensione() == "vmdk";
        self.dividi.set_sensitive(vmdk && !self.prealloca.is_active());
        for w in [self.percorso_disco.upcast_ref::<gtk::Widget>(), self.formato.upcast_ref(), self.prealloca.upcast_ref()] {
            w.set_sensitive(self.crea.is_active());
        }
        self.scelta_disco.set_sensitive(self.esistente.is_active());
        if let Some(pg) = &self.pagine {
            let attuale = pg.attuale.get();
            let qui = errori.iter().find(|(i, _)| pagina_di(*i) == attuale).map(|(_, m)| m.as_str());
            pg.avanti.set_sensitive(qui.is_none());
            // il nome ancora da scrivere non è uno sbaglio da segnalare
            let da_dire = qui.filter(|_| attuale != NOME || !self.nome.text().trim().is_empty());
            self.stato.set_text(da_dire.unwrap_or(""));
            let nota = if self.iso.text().trim().is_empty() {
                tr("Nessuna immagine ISO è selezionata: il sistema operativo dovrà essere installato a mano.")
            } else if self.vuole_non_presidiata() {
                format!(
                    "{} {}. {}",
                    tr("Sistema operativo rilevato:"),
                    self.tipo.get().descrizione,
                    tr("Bisarca VM lo installerà da solo alla creazione della macchina. Nella prossima pagina inserisci le informazioni richieste.")
                )
            } else {
                tr("Il sistema operativo dovrà essere installato a mano dall'immagine ISO.")
            };
            pg.nota.set_text(&nota);
        }
    }

    fn vuole_non_presidiata(&self) -> bool {
        self.procedi_np.is_active() && self.procedi_np.is_sensitive()
    }

    /// Modalità Base: mostra la pagina `n` con i suoi pulsanti.
    fn vai_a_pagina(&self, n: usize) {
        let Some(pg) = &self.pagine else { return };
        pg.attuale.set(n);
        if n == RIEPILOGO {
            self.riempi_riepilogo(&pg.riepilogo);
        }
        pg.pila.set_visible_child_name(&n.to_string());
        pg.indietro.set_sensitive(n != NOME);
        pg.avanti.set_visible(n != RIEPILOGO);
        self.fine.set_visible(n == RIEPILOGO);
        self.finestra.set_default_widget(Some(if n == RIEPILOGO { &self.fine } else { &pg.avanti }));
        self.verifica();
        match n {
            NOME => self.nome.grab_focus(),
            NON_PRESIDIATA => self.password.grab_focus(),
            RIEPILOGO => self.fine.grab_focus(),
            _ => pg.avanti.grab_focus(),
        };
    }

    fn riempi_riepilogo(&self, b: &gtk::Box) {
        super::util::svuota(b);
        let si_no = |v: bool| tr(if v { "Sì" } else { "No" });
        let mut parti: Vec<(&str, &str, Vec<(&str, String)>)> = vec![(
            "nuova",
            "Nome della macchina virtuale e sistema operativo",
            vec![
                ("Nome MV", self.nome.text().trim().to_string()),
                ("Cartella MV", self.cartella.text().trim().to_string()),
                ("Immagine ISO", self.iso.text().trim().to_string()),
                ("Tipo sistema operativo guest", self.tipo.get().descrizione.to_string()),
            ],
        )];
        if self.vuole_non_presidiata() {
            let mut v = vec![
                ("Nome utente", self.utente.text().trim().to_string()),
                ("Nome host", self.host.text().trim().to_string()),
                ("Nome dominio", self.dominio.text().trim().to_string()),
                ("Installa sullo sfondo", si_no(self.sfondo.is_active())),
                ("Strumenti ospite", si_no(self.strumenti.is_active())),
            ];
            if !self.product_key.text().trim().is_empty() {
                v.insert(1, ("Product key", self.product_key.text().trim().to_string()));
            }
            parti.push(("sez-generale", "Installazione non presidiata", v));
        }
        parti.push((
            "sez-sistema",
            "Hardware virtuale",
            vec![
                ("Memoria di base", format!("{} MB", self.memoria.value() as u32)),
                ("Processori", (self.cpu.value() as u32).to_string()),
                ("Utilizza EFI", si_no(self.efi.is_active())),
                ("Dimensione disco fisso", dimensione(leggi_dimensione(&self.dimensione_testo.text()).unwrap_or(0))),
            ],
        ));
        let mut pari = false;
        for (icona, titolo, righe) in parti {
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            h.append(&icone::immagine(icona, 16));
            h.append(&super::util::etichetta_markup(&format!("<b>{}</b>", glib::markup_escape_text(&tr(titolo)))));
            for (nome, valore) in std::iter::once((None, String::new())).chain(righe.into_iter().map(|(n, v)| (Some(n), v))) {
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                r.add_css_class("riga-riepilogo");
                if pari {
                    r.add_css_class("pari");
                }
                pari = !pari;
                match nome {
                    None => r.append(&h),
                    Some(n) => {
                        let n = super::util::etichetta(&tr(n));
                        n.set_margin_start(26);
                        n.set_size_request(300, -1);
                        r.append(&n);
                        let v = super::util::etichetta(&valore);
                        v.set_hexpand(true);
                        v.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                        v.set_tooltip_text(Some(&valore));
                        r.append(&v);
                    }
                }
                b.append(&r);
            }
        }
    }

    /// ISO scelta: riconosce il sistema dall'etichetta del volume o dal nome del file.
    fn iso_scelta(&self) {
        let t = self.iso.text().to_string();
        let p = Path::new(t.trim());
        self.iso_nota.set(false);
        if p.is_file() {
            let etichetta = supporti::etichetta_iso(p).unwrap_or_default();
            let nome_file = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // ISO di Windows: le edizioni dentro install.wim/esd (come la tendina di VirtualBox)
            let edizioni = crate::non_presidiata::edizioni_windows(p);
            let nomi: Vec<&str> = edizioni.iter().map(|e| e.1.as_str()).collect();
            self.edizione.set_model(Some(&gtk::StringList::new(&nomi)));
            self.edizione.set_sensitive(!edizioni.is_empty());
            let prima = edizioni.first().map(|e| e.1.clone()).unwrap_or_default();
            *self.edizioni.borrow_mut() = edizioni;
            let trovato = so::indovina(&nome_file).or_else(|| so::indovina(&etichetta)).or_else(|| so::indovina(&prima));
            self.iso_nota.set(trovato.is_some());
            if let Some(tipo) = trovato {
                if tipo.id != self.tipo.get().id {
                    if let Some(s) = self.so.borrow().as_ref() {
                        (s.imposta)(tipo.id);
                    }
                }
            }
            self.procedi_np.set_active(trovato.is_some() && so::supporta_non_presidiata(self.tipo.get().id));
        }
        self.verifica();
    }

    fn dati_non_presidiata(&self) -> Option<NonPresidiata> {
        if !self.vuole_non_presidiata() {
            return None;
        }
        Some(NonPresidiata {
            iso: self.iso.text().trim().to_string(),
            utente: self.utente.text().trim().to_string(),
            password: self.password.text().to_string(),
            product_key: self.product_key.text().trim().to_string(),
            nome_host: self.host.text().trim().to_string(),
            dominio: self.dominio.text().trim().to_string(),
            in_background: self.sfondo.is_active(),
            strumenti_ospite: self.strumenti.is_active(),
            iso_driver: self.iso_driver.text().trim().to_string(),
            edizione: self.edizioni.borrow().get(self.edizione.selected() as usize).map(|e| e.0).unwrap_or(0),
        })
    }
}

fn avviso_errore(padre: &gtk::Window, testo: &str) {
    let d = gtk::MessageDialog::new(Some(padre), gtk::DialogFlags::MODAL, gtk::MessageType::Error, gtk::ButtonsType::Ok, testo);
    d.connect_response(|d, _| d.close());
    d.present();
}

/// Percorso del file ISO dei driver VirtIO per Windows, se installato nel sistema.
fn iso_driver_predefinita() -> String {
    ["/usr/share/virtio-win/virtio-win.iso", "/usr/share/virtio/virtio-win.iso"]
        .iter()
        .find(|p| Path::new(p).is_file())
        .map(|p| p.to_string())
        .unwrap_or_default()
}

/// Apre la procedura. `creata` riceve l'uuid della nuova VM, a creazione finita.
pub fn apri(padre: &gtk::Window, creata: Rc<dyn Fn(String)>) {
    let glob = Rc::new(RefCell::new(Globale::carica()));
    let base = !super::modalita::esperto();
    let finestra = gtk::Window::builder()
        .title(tr("Nuova macchina virtuale"))
        .transient_for(padre)
        .modal(true)
        .default_width(if base { 876 } else { 1000 })
        .default_height(if base { 470 } else { 760 })
        .build();
    finestra.add_css_class("bisarca");
    finestra.add_css_class("procedura");

    // ---------- 1. Nome macchina virtuale e sistema operativo ----------
    let g1 = griglia();
    let nome = gtk::Entry::new();
    nome.set_hexpand(true);
    riga(&g1, 0, "_Nome MV", &nome);
    let (h, cartella, sfoglia_cartella) = campo_file("");
    cartella.set_text(&glob.borrow().cartella_macchine.to_string_lossy());
    riga(&g1, 1, "Cartell_a MV", &h);
    let (h, iso, sfoglia_iso) = campo_file("<non selezionato>");
    riga(&g1, 2, "Immagine _ISO", &h);
    let edizione = gtk::DropDown::from_strings(&[]);
    edizione.set_sensitive(false);
    riga(&g1, 3, "_Edizione SO", &edizione);
    // righe 4-6: SO, Distribuzione, Versione (dopo, quando la procedura esiste)
    let procedi_np = casella("_Procedi con l'installazione non presidiata", false);
    g1.attach(&procedi_np, 1, 7, 1, 1);

    // ---------- 2. Installazione non presidiata ----------
    let corpo_np = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let due = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    due.set_homogeneous(true);
    let gu = griglia();
    let utente = gtk::Entry::new();
    utente.set_text("utente");
    riga(&gu, 0, "Nome ut_ente", &utente);
    let password = campo_password();
    riga(&gu, 1, "Pass_word", &password);
    let conferma = campo_password();
    riga(&gu, 2, "C_onferma password", &conferma);
    due.append(&riquadro("Nome utente e password", &gu));
    let go = griglia();
    let product_key = gtk::Entry::new();
    product_key.set_placeholder_text(Some("_____-_____-_____-_____-_____"));
    product_key.set_max_length(29);
    product_key.set_hexpand(true);
    riga(&go, 0, "_Product key", &product_key);
    let host = gtk::Entry::new();
    riga(&go, 1, "No_me host", &host);
    let dominio = gtk::Entry::new();
    dominio.set_text("myguest.bisarca.lan");
    riga(&go, 2, "Nome _dominio", &dominio);
    let sfondo = casella("Installa sullo sf_ondo", false);
    go.attach(&sfondo, 1, 3, 1, 1);
    due.append(&riquadro("Opzioni d'installazione SO", &go));
    corpo_np.append(&due);
    let strumenti = casella("Installa gli _strumenti ospite (qemu-guest-agent, SPICE)", true);
    corpo_np.append(&strumenti);
    let gd = griglia();
    let (h, iso_driver, sfoglia_driver) = campo_file("<non selezionato>");
    iso_driver.set_text(&iso_driver_predefinita());
    riga(&gd, 0, "Immagine ISO driver VirtIO (Windows):", &h);
    let r = gtk::Box::new(gtk::Orientation::Vertical, 0);
    r.add_css_class("riquadro-procedura");
    r.append(&gd);
    corpo_np.append(&r);
    corpo_np.set_margin_start(2);

    // ---------- 3. Hardware ----------
    let g3 = griglia();
    let ram = crate::host::ram_mb().max(512);
    let (c_mem, memoria) = cursore(
        4.0,
        ram as f64,
        2048.0,
        "MB",
        "4 MB",
        &format!("{ram} MB"),
        Some(Soglie { verde_fino: ram as f64 * 0.5, arancio_fino: ram as f64 * 0.8 }),
    );
    let l = riga(&g3, 0, "_Memoria di base", &c_mem);
    l.set_valign(gtk::Align::Start);
    let n_cpu = crate::host::cpu().max(1);
    let (c_cpu, cpu) = cursore(
        1.0,
        n_cpu as f64,
        1.0,
        "",
        "1 CPU",
        &format!("{n_cpu} CPU"),
        Some(Soglie { verde_fino: (n_cpu as f64 / 2.0).max(1.0), arancio_fino: n_cpu as f64 }),
    );
    let l = riga(&g3, 1, "Numero di _CPU", &c_cpu);
    l.set_valign(gtk::Align::Start);
    let efi = casella("_Utilizza EFI", false);
    g3.attach(&efi, 0, 3, 2, 1);

    // ---------- 4. Disco fisso ----------
    let corpo_disco = gtk::Box::new(gtk::Orientation::Vertical, 6);
    corpo_disco.set_margin_start(2);
    let crea = casella("C_rea un nuovo disco fisso virtuale", true);
    corpo_disco.append(&crea);
    let gp = gtk::Grid::new();
    gp.set_column_spacing(8);
    gp.set_row_spacing(4);
    gp.set_margin_top(8);
    gp.set_margin_bottom(8);
    gp.set_margin_start(10);
    gp.set_margin_end(10);
    let (h, percorso_disco, sfoglia_disco) = campo_file("");
    gp.attach(&h, 0, 0, 3, 1);
    // in modalità Base la dimensione del disco sta nella pagina dell'hardware
    let (gdim, r0) = if base {
        let g = gtk::Grid::new();
        g.set_column_spacing(8);
        (g, 0)
    } else {
        (gp.clone(), 1)
    };
    let l = gtk::Label::with_mnemonic(&tr("D_imensione disco"));
    if base {
        l.set_xalign(1.0);
        l.set_valign(gtk::Align::Start);
        g3.attach(&l, 0, 2, 1, 1);
        g3.attach(&gdim, 1, 2, 1, 1);
    } else {
        gp.attach(&l, 0, 1, 1, 1);
    }
    let dimensione_adj = gtk::Adjustment::new(25.0f64.log2() + 30.0, (DISCO_MIN as f64).log2(), (DISCO_MAX as f64).log2(), 0.05, 1.0, 0.0);
    let scala = gtk::Scale::new(gtk::Orientation::Horizontal, Some(&dimensione_adj));
    scala.set_draw_value(false);
    scala.set_hexpand(true);
    l.set_mnemonic_widget(Some(&scala));
    gdim.attach(&scala, 1, r0, 1, 1);
    let dimensione_testo = gtk::Entry::new();
    dimensione_testo.set_width_chars(10);
    EntryExt::set_alignment(&dimensione_testo, 1.0);
    gdim.attach(&dimensione_testo, 2, r0, 1, 1);
    let lmin = gtk::Label::new(Some(&dimensione(DISCO_MIN)));
    lmin.set_xalign(0.0);
    lmin.add_css_class("etichetta-limite");
    let lmax = gtk::Label::new(Some(&dimensione(DISCO_MAX)));
    lmax.set_xalign(1.0);
    lmax.add_css_class("etichetta-limite");
    let limiti = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    lmin.set_hexpand(true);
    limiti.append(&lmin);
    limiti.append(&lmax);
    gdim.attach(&limiti, 1, r0 + 1, 1, 1);
    let rp = riquadro("Posizione e dimensione del file di disco fisso", &gp);
    rp.set_margin_start(20);
    corpo_disco.append(&rp);
    let gf = gtk::Grid::new();
    gf.set_column_spacing(12);
    gf.set_row_spacing(4);
    gf.set_margin_top(8);
    gf.set_margin_bottom(8);
    gf.set_margin_start(10);
    gf.set_margin_end(10);
    let etichette: Vec<&str> = FORMATI_DISCO.iter().map(|f| f.0).collect();
    let formato = tendina(&etichette, Some(0));
    formato.set_hexpand(true);
    gf.attach(&formato, 0, 0, 1, 1);
    let prealloca = casella("Pre-a_llocazione a dimensione intera", false);
    gf.attach(&prealloca, 1, 0, 1, 1);
    let dividi = casella("Dividi il di_sco in parti da 2 GB", false);
    gf.attach(&dividi, 1, 1, 1, 1);
    let rf = riquadro("Tipo e formato del file di disco fisso", &gf);
    rf.set_margin_start(20);
    corpo_disco.append(&rf);
    let esistente = casella("U_sa un file di disco fisso virtuale esistente", false);
    esistente.set_group(Some(&crea));
    corpo_disco.append(&esistente);
    let he = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    he.set_margin_start(20);
    let scelta_disco = gtk::DropDown::from_strings(&[]);
    scelta_disco.set_hexpand(true);
    let sfoglia_esistente = gtk::Button::new();
    sfoglia_esistente.set_child(Some(&icone::immagine("cartella", 16)));
    sfoglia_esistente.set_tooltip_text(Some(&tr("Seleziona un file di disco fisso virtuale")));
    sfoglia_esistente.add_css_class("flat");
    he.append(&scelta_disco);
    he.append(&sfoglia_esistente);
    corpo_disco.append(&he);
    let nessuno = casella("Cr_ea macchina virtuale senza un disco fisso virtuale", false);
    nessuno.set_group(Some(&crea));
    corpo_disco.append(&nessuno);

    // ---------- pannelli ----------
    let mut pagine = None;
    let pannelli = if base { Vec::new() } else { vec![
        pannello("Nome macchina virtuale e sistema _operativo", &g1),
        pannello("Config_ura l'installazione del SO non presidiata", &corpo_np),
        pannello("Specificare l'h_ardware virtuale", &g3),
        pannello("Specifi_ca il disco fisso virtuale", &corpo_disco),
    ] };
    let colonna = gtk::Box::new(gtk::Orientation::Vertical, 4);
    colonna.set_margin_start(14);
    colonna.set_margin_end(18);
    colonna.set_margin_top(16);
    for p in &pannelli {
        colonna.append(&p.espansore);
    }
    if let Some(p) = pannelli.first() {
        p.espansore.set_expanded(true);
    }
    // un solo pannello aperto alla volta
    let espansori: Vec<gtk::Expander> = pannelli.iter().map(|p| p.espansore.clone()).collect();
    for (i, e) in espansori.iter().enumerate() {
        let altri = espansori.clone();
        e.connect_expanded_notify(move |e| {
            if e.is_expanded() {
                for (j, a) in altri.iter().enumerate() {
                    if j != i && a.is_expanded() {
                        a.set_expanded(false);
                    }
                }
            }
        });
    }
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_hscrollbar_policy(gtk::PolicyType::Never);
    scorri.set_hexpand(true);
    scorri.set_vexpand(true);
    if base {
        let nota = gtk::Label::new(None);
        nota.set_xalign(0.0);
        nota.set_wrap(true);
        nota.set_max_width_chars(70);
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        let i = icone::immagine("info", 16);
        i.set_valign(gtk::Align::Start);
        h.append(&i);
        h.append(&nota);
        g1.attach(&h, 1, 8, 1, 1);
        let riepilogo = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let rs = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&riepilogo).build();
        rs.add_css_class("riepilogo-procedura");
        let pila = gtk::Stack::new();
        for (n, titolo, testo, corpo) in [
            (NOME, "Nome della macchina virtuale e sistema operativo", "L'immagine ISO viene utilizzata per installare il sistema operativo sulla MV.", g1.upcast_ref::<gtk::Widget>()),
            (NON_PRESIDIATA, "Configura l'installazione del SO non presidiata", "Inserisci le informazioni che saranno richieste durante l'installazione del sistema operativo.", corpo_np.upcast_ref()),
            (HARDWARE, "Specificare l'hardware virtuale", "Specifica l'hardware della MV. Le risorse assegnate alla MV non saranno disponibili per il computer quando la MV è in esecuzione.", g3.upcast_ref()),
            (RIEPILOGO, "Riepilogo", "Sarà creata una nuova MV con la seguente configurazione.", rs.upcast_ref()),
        ] {
            pila.add_named(&pagina(titolo, testo, corpo), Some(&n.to_string()));
        }
        scorri.set_child(Some(&pila));
        pagine = Some(Pagine {
            pila,
            attuale: Cell::new(NOME),
            indietro: gtk::Button::with_mnemonic(&tr("_Indietro")),
            avanti: gtk::Button::with_mnemonic(&tr("A_vanti")),
            nota,
            riepilogo,
        });
    } else {
        scorri.set_child(Some(&colonna));
    }

    let illustrazione = gtk::Picture::new();
    if let Some(t) = icone::texture("procedura-illustrazione", 500) {
        illustrazione.set_paintable(Some(&t));
    }
    illustrazione.set_can_shrink(true);
    illustrazione.set_size_request(145, 500);
    illustrazione.set_halign(gtk::Align::Start);
    illustrazione.set_valign(gtk::Align::Start);
    let striscia = gtk::Box::new(gtk::Orientation::Vertical, 0);
    striscia.add_css_class("illustrazione-procedura");
    striscia.append(&illustrazione);
    let centro = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    centro.append(&striscia);
    centro.append(&scorri);

    // ---------- fondo ----------
    let fondo = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fondo.add_css_class("fondo-procedura");
    let aiuto = gtk::Button::with_mnemonic(&tr("_Aiuto"));
    fondo.append(&aiuto);
    let attesa = gtk::Spinner::new();
    let stato = gtk::Label::new(None);
    stato.set_hexpand(true);
    stato.set_xalign(1.0);
    fondo.append(&stato);
    fondo.append(&attesa);
    let fine = gtk::Button::with_mnemonic(&tr("_Fine"));
    let annulla = gtk::Button::with_mnemonic(&tr("A_nnulla"));
    if let Some(pg) = &pagine {
        fondo.append(&pg.indietro);
        fondo.append(&pg.avanti);
    }
    fondo.append(&fine);
    fondo.append(&annulla);
    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    radice.append(&centro);
    radice.append(&fondo);
    finestra.set_child(Some(&radice));
    finestra.set_default_widget(Some(&fine));

    let p = Rc::new(Procedura {
        finestra: finestra.clone(),
        tipo: Cell::new(so::cerca("Other_64")),
        so: RefCell::new(None),
        nome,
        cartella,
        iso,
        edizione,
        edizioni: RefCell::new(Vec::new()),
        procedi_np,
        iso_nota: Cell::new(false),
        corpo_np,
        utente,
        password,
        conferma,
        product_key,
        host,
        host_modificato: Cell::new(false),
        dominio,
        sfondo,
        strumenti,
        iso_driver,
        memoria,
        cpu,
        efi,
        crea,
        esistente,
        nessuno,
        percorso_disco,
        disco_modificato: Cell::new(false),
        dimensione: dimensione_adj,
        dimensione_testo,
        formato,
        prealloca,
        dividi,
        dischi: RefCell::new(Vec::new()),
        scelta_disco,
        pannelli,
        pagine,
        fine,
        annulla,
        stato,
        attesa,
        blocco: Cell::new(false),
        glob: glob.clone(),
    });

    // Scelta del SO: righe 4-6 del primo pannello.
    {
        let debole = Rc::downgrade(&p);
        let scelta = scelta_so(
            &g1,
            4,
            "Ubuntu_64",
            Rc::new(move |t| {
                if let Some(p) = debole.upgrade() {
                    p.tipo_cambiato(t);
                }
            }),
        );
        *p.so.borrow_mut() = Some(scelta);
        p.tipo_cambiato(so::cerca("Ubuntu_64"));
    }

    // Elenco dei dischi già conosciuti.
    {
        let dischi: Vec<PathBuf> = glob
            .borrow()
            .supporti
            .iter()
            .filter(|s| s.formato != "ISO")
            .map(|s| s.percorso.clone())
            .collect();
        let voci: Vec<String> = glob
            .borrow()
            .supporti
            .iter()
            .filter(|s| s.formato != "ISO")
            .map(|s| {
                let n = s.percorso.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                format!("{n} ({}, {})", tr(&s.tipo), dimensione(s.dimensione_virtuale))
            })
            .collect();
        let rif: Vec<&str> = voci.iter().map(|s| s.as_str()).collect();
        p.scelta_disco.set_model(Some(&gtk::StringList::new(&rif)));
        *p.dischi.borrow_mut() = dischi;
    }

    // ---------- collegamenti ----------
    {
        let p2 = p.clone();
        p.nome.connect_changed(move |e| {
            if p2.blocco.get() {
                return;
            }
            // come VirtualBox: scrivendo "Ubuntu" o "Windows 11" si sceglie il tipo
            if let Some(t) = so::dal_nome(&e.text()) {
                if t.id != p2.tipo.get().id {
                    if let Some(s) = p2.so.borrow().as_ref() {
                        (s.imposta)(t.id);
                    }
                }
            }
            if !p2.host_modificato.get() {
                p2.imposta_testo(&p2.host, &nome_host(&e.text()));
            }
            p2.aggiorna_percorso_disco();
            p2.verifica();
        });
    }
    {
        let p2 = p.clone();
        p.cartella.connect_changed(move |_| {
            p2.aggiorna_percorso_disco();
            p2.verifica();
        });
    }
    {
        let p2 = p.clone();
        p.iso.connect_changed(move |_| {
            if !p2.blocco.get() {
                p2.iso_scelta();
            }
        });
    }
    {
        let p2 = p.clone();
        p.host.connect_changed(move |_| {
            if !p2.blocco.get() {
                p2.host_modificato.set(true);
                p2.verifica();
            }
        });
    }
    {
        let p2 = p.clone();
        p.percorso_disco.connect_changed(move |_| {
            if !p2.blocco.get() {
                p2.disco_modificato.set(true);
                p2.verifica();
            }
        });
    }
    for e in [&p.utente, &p.product_key, &p.dominio] {
        let p2 = p.clone();
        e.connect_changed(move |_| p2.verifica());
    }
    for e in [&p.password, &p.conferma] {
        let p2 = p.clone();
        e.connect_changed(move |_| p2.verifica());
    }
    for c in [&p.procedi_np, &p.crea, &p.esistente, &p.nessuno, &p.prealloca] {
        let p2 = p.clone();
        c.connect_toggled(move |_| p2.verifica());
    }
    {
        let p2 = p.clone();
        p.formato.connect_selected_notify(move |_| {
            p2.aggiorna_percorso_disco();
            p2.verifica();
        });
    }
    {
        let p2 = p.clone();
        p.dimensione.connect_value_changed(move |_| {
            if p2.blocco.get() {
                return;
            }
            let b = p2.byte_disco();
            p2.blocco.set(true);
            p2.dimensione_testo.set_text(&dimensione(b));
            p2.blocco.set(false);
            p2.verifica();
        });
    }
    {
        let p2 = p.clone();
        p.dimensione_testo.connect_changed(move |e| {
            if p2.blocco.get() {
                return;
            }
            if let Some(b) = leggi_dimensione(&e.text()) {
                p2.blocco.set(true);
                p2.dimensione.set_value((b.clamp(DISCO_MIN, DISCO_MAX) as f64).log2());
                p2.blocco.set(false);
            }
            p2.verifica();
        });
    }
    // sfoglia
    {
        let p2 = p.clone();
        sfoglia_cartella.connect_clicked(move |_| {
            let fc = gtk::FileChooserNative::new(
                Some(&tr("Cartella delle macchine virtuali")),
                Some(&p2.finestra),
                gtk::FileChooserAction::SelectFolder,
                Some(&tr("_Scegli")),
                Some(&tr("_Annulla")),
            );
            let p3 = p2.clone();
            let tieni = Rc::new(RefCell::new(None::<gtk::FileChooserNative>));
            let t2 = tieni.clone();
            fc.connect_response(move |fc, r| {
                if r == gtk::ResponseType::Accept {
                    if let Some(d) = fc.file().and_then(|f| f.path()) {
                        p3.cartella.set_text(&d.to_string_lossy());
                    }
                }
                t2.borrow_mut().take();
            });
            fc.show();
            *tieni.borrow_mut() = Some(fc);
        });
    }
    {
        let p2 = p.clone();
        sfoglia_iso.connect_clicked(move |_| {
            let p3 = p2.clone();
            scegli_file(Some(&p2.finestra), "Scegli un file di disco ottico virtuale", TipoDispositivo::LettoreOttico, move |f| {
                p3.iso.set_text(&f.to_string_lossy());
            });
        });
    }
    {
        let p2 = p.clone();
        sfoglia_driver.connect_clicked(move |_| {
            let p3 = p2.clone();
            scegli_file(Some(&p2.finestra), "Immagine ISO dei driver VirtIO", TipoDispositivo::LettoreOttico, move |f| {
                p3.iso_driver.set_text(&f.to_string_lossy());
            });
        });
    }
    {
        let p2 = p.clone();
        sfoglia_disco.connect_clicked(move |_| {
            let fc = gtk::FileChooserNative::new(
                Some(&tr("Posizione del nuovo file di disco fisso virtuale")),
                Some(&p2.finestra),
                gtk::FileChooserAction::Save,
                Some(&tr("_Salva")),
                Some(&tr("_Annulla")),
            );
            fc.set_current_name(&format!("{}.{}", nome_host(&p2.nome.text()), p2.estensione()));
            let p3 = p2.clone();
            let tieni = Rc::new(RefCell::new(None::<gtk::FileChooserNative>));
            let t2 = tieni.clone();
            fc.connect_response(move |fc, r| {
                if r == gtk::ResponseType::Accept {
                    if let Some(f) = fc.file().and_then(|f| f.path()) {
                        p3.percorso_disco.set_text(&f.with_extension(p3.estensione()).to_string_lossy());
                    }
                }
                t2.borrow_mut().take();
            });
            fc.show();
            *tieni.borrow_mut() = Some(fc);
        });
    }
    {
        let p2 = p.clone();
        sfoglia_esistente.connect_clicked(move |_| {
            let p3 = p2.clone();
            scegli_file(Some(&p2.finestra), "Scegli un file di disco fisso virtuale", TipoDispositivo::DiscoFisso, move |f| {
                let mut d = p3.dischi.borrow_mut();
                let i = match d.iter().position(|x| *x == f) {
                    Some(i) => i,
                    None => {
                        d.push(f.clone());
                        if let Some(m) = p3.scelta_disco.model().and_then(|m| m.downcast::<gtk::StringList>().ok()) {
                            let n = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            m.append(&n);
                        }
                        d.len() - 1
                    }
                };
                drop(d);
                p3.scelta_disco.set_selected(i as u32);
                p3.verifica();
            });
        });
    }
    {
        let f = finestra.clone();
        p.annulla.connect_clicked(move |_| f.close());
    }
    {
        let f = finestra.clone();
        aiuto.connect_clicked(move |_| super::finestra::apri_guida(&f, "nuova"));
    }
    {
        let p2 = p.clone();
        p.fine.connect_clicked(move |_| conferma_fine(p2.clone(), creata.clone()));
    }
    {
        let tasti = gtk::EventControllerKey::new();
        let p2 = p.clone();
        tasti.connect_key_pressed(move |_, k, _, _| {
            if k == gtk::gdk::Key::Escape && p2.annulla.is_sensitive() {
                p2.finestra.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        finestra.add_controller(tasti);
    }

    if let Some(pg) = &p.pagine {
        for (b, avanti) in [(&pg.indietro, false), (&pg.avanti, true)] {
            let p2 = p.clone();
            b.connect_clicked(move |_| {
                if let Some(pg) = &p2.pagine {
                    p2.vai_a_pagina(vicina(pg.attuale.get(), avanti, p2.vuole_non_presidiata()));
                }
            });
        }
    }

    p.aggiorna_percorso_disco();
    p.verifica();
    p.vai_a_pagina(NOME);
    finestra.present();
    p.nome.grab_focus();
}

/// "Fine": crea il disco (in un thread a parte), salva la VM e la registra.
fn conferma_fine(p: Rc<Procedura>, creata: Rc<dyn Fn(String)>) {
    if !p.errori().is_empty() {
        return;
    }
    let nome = p.nome.text().trim().to_string();
    let cartella = PathBuf::from(p.cartella.text().trim());
    let percorso_vm = config::percorso_nuova_vm(&cartella, &nome);
    let iso = Some(p.iso.text().trim().to_string()).filter(|s| !s.is_empty());
    let nuovo_disco = p.crea.is_active().then(|| {
        let (_, fmt, _) = FORMATI_DISCO[(p.formato.selected() as usize).min(FORMATI_DISCO.len() - 1)];
        (
            PathBuf::from(p.percorso_disco.text().trim()),
            fmt,
            leggi_dimensione(&p.dimensione_testo.text()).unwrap_or(25 * GB),
            p.prealloca.is_active(),
            p.dividi.is_active() && p.dividi.is_sensitive(),
        )
    });
    let disco_esistente = if p.esistente.is_active() { p.dischi.borrow().get(p.scelta_disco.selected() as usize).cloned() } else { None };
    let disco = nuovo_disco.as_ref().map(|d| d.0.clone()).or(disco_esistente);

    let mut vm = Vm::nuova(
        &nome,
        p.tipo.get().id,
        p.memoria.value() as u32,
        p.cpu.value() as u32,
        p.efi.is_active(),
        iso.clone(),
        disco.as_ref().map(|d| d.to_string_lossy().into_owned()),
    );
    vm.non_presidiata = p.dati_non_presidiata();

    for w in [p.fine.upcast_ref::<gtk::Widget>(), p.annulla.upcast_ref()] {
        w.set_sensitive(false);
    }
    if let Some(pg) = &p.pagine {
        pg.indietro.set_sensitive(false);
    }
    p.attesa.start();
    p.stato.set_text(&tr(if nuovo_disco.is_some() { "Creazione del disco fisso virtuale..." } else { "Creazione della macchina virtuale..." }));

    glib::spawn_future_local(async move {
        let risultato = match nuovo_disco {
            Some((percorso, fmt, byte, prealloca, dividi)) => {
                gio::spawn_blocking(move || supporti::crea_disco(&percorso, fmt, byte, prealloca, dividi))
                    .await
                    .unwrap_or_else(|_| Err("errore interno".into()))
            }
            None => Ok(()),
        };
        let risultato = risultato.and_then(|_| {
            config::salva_vm(&vm, &percorso_vm).map_err(|e| e.to_string())?;
            let glob = Rc::new(RefCell::new(Globale::carica()));
            glob.borrow_mut().registra(&vm, &percorso_vm);
            for s in [&disco, &iso.map(PathBuf::from)].into_iter().flatten() {
                registra_supporto(&glob, s);
            }
            let r = glob.borrow().salva();
            r.map_err(|e| e.to_string())
        });
        p.attesa.stop();
        match risultato {
            Ok(()) => {
                p.finestra.close();
                creata(vm.uuid.clone());
            }
            Err(e) => {
                p.stato.set_text("");
                p.fine.set_sensitive(true);
                p.annulla.set_sensitive(true);
                if let Some(pg) = &p.pagine {
                    pg.indietro.set_sensitive(true);
                }
                avviso_errore(&p.finestra, &format!("{}\n\n{e}", tr("Impossibile creare la macchina virtuale.")));
            }
        }
    });
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn dimensioni_scritte_a_mano() {
        assert_eq!(leggi_dimensione("80,00 GB"), Some(80 * GB));
        assert_eq!(leggi_dimensione("512 MB"), Some(512 * MB));
        assert_eq!(leggi_dimensione("1,5 TB"), Some(1536 * GB));
        assert_eq!(leggi_dimensione("20"), Some(20 * GB));
        assert_eq!(leggi_dimensione("abc"), None);
        assert_eq!(arrotonda(80 * GB + 3 * MB), 80 * GB);
    }

    #[test]
    fn ordine_delle_pagine() {
        let giro = |np| {
            let mut v = vec![NOME];
            while v[v.len() - 1] != RIEPILOGO {
                v.push(vicina(v[v.len() - 1], true, np));
            }
            v
        };
        for (np, attese) in [(true, vec![NOME, NON_PRESIDIATA, HARDWARE, RIEPILOGO]), (false, vec![NOME, HARDWARE, RIEPILOGO])] {
            assert_eq!(giro(np), attese);
            for c in attese.windows(2) {
                assert_eq!(vicina(c[1], false, np), c[0]);
            }
        }
        assert_eq!(pagina_di(3), HARDWARE);
    }

    #[test]
    fn nome_host_valido() {
        assert_eq!(nome_host("Ubuntu 24.04"), "Ubuntu-2404");
        assert_eq!(nome_host("***"), "ospite");
        assert!(nome_host("Una macchina con un nome lunghissimo").len() <= 15);
    }
}
