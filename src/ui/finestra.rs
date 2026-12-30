// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Finestra principale "Bisarca VM Gestore": striscia degli strumenti a
//! sinistra, barra dei pulsanti grandi, elenco delle macchine e pannello delle
//! schede (Dettagli, Istantanee, Registri, Utilizzo delle risorse, Gestore file).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use super::strumento_rete::Strumento as StrumentoRete;
use super::strumento_supporti::Strumento as StrumentoSupporti;
use super::util::{etichetta, etichetta_markup, svuota, tr};
use super::{dettagli, icone, icone_menu, menu};
use crate::caldo::{self, Accesso};
use crate::config::{self, Globale, Modalita};
use crate::esecuzione::{self, Sessione};
use crate::gruppi::{self, Elemento, Posto, Voce};
use crate::qemu::Schermata;
use crate::vm::{StatoVm, Vm};

/// Strumenti globali: (id, etichetta, icona).
/// Rientro di ogni livello di gruppo nell'elenco (come VirtualBox).
const RIENTRO: i32 = 10;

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
    gestore_file: Rc<super::gestore_file::GestoreFile>,
    istantanee: Rc<super::istantanee::Scheda>,
    registri: Rc<super::registri::Registri>,
    /// Pulsanti della scheda Registri, al posto di quelli delle macchine.
    btn_registri: Vec<gtk::Widget>,
    risorse: Rc<super::risorse::Scheda>,
    btn_risorse: Vec<gtk::Widget>,
    misure: Rc<super::risorse::Misure>,
    /// Pulsanti delle macchine (Nuova, Apri) e delle istantanee: gli uni o gli altri.
    btn_macchine: Vec<gtk::Widget>,
    btn_istantanee: Vec<gtk::Widget>,
    btn_ist_clona: gtk::Button,
    pulsanti_scheda: Vec<(gtk::ToggleButton, gtk::Label)>,
    btn_avvia: gtk::Button,
    btn_avvia_menu: gtk::MenuButton,
    btn_impostazioni: gtk::Button,
    btn_scarta: gtk::Button,
    /// Solo per le macchine inaccessibili, al posto degli altri.
    btn_aggiorna: gtk::Button,
    /// Home: scelta fra Base ed Esperto, finché non è fatta.
    scelta_modalita: gtk::Box,
    barra_cerca: gtk::Box,
    campo_cerca: gtk::Entry,
    conta_cerca: gtk::Label,
}

/// Elemento da selezionare dopo aver ridisegnato l'elenco.
#[derive(Clone, Debug, PartialEq)]
enum Chiave {
    Vm(String),
    Gruppo(String),
}

pub struct Gestore {
    glob: RefCell<Globale>,
    vm: RefCell<Vec<(PathBuf, Vm)>>,
    strumento: RefCell<String>,
    w: std::cell::OnceCell<Widget>,
    rete: std::cell::OnceCell<Rc<StrumentoRete>>,
    supporti: std::cell::OnceCell<Rc<StrumentoSupporti>>,
    risorse: std::cell::OnceCell<Rc<super::risorse::Strumento>>,
    estensioni: std::cell::OnceCell<Rc<super::strumento_estensioni::Estensioni>>,
    sorveglia: std::cell::OnceCell<gio::FileMonitor>,
    aggiornando: Cell<bool>,
    /// Righe dell'elenco (gruppi e macchine), nello stesso ordine del ListBox.
    righe: RefCell<Vec<Voce>>,
    /// Contatori delle intestazioni dei gruppi (None per le macchine).
    contatori: RefCell<Vec<Option<gtk::Box>>>,
    /// Selezione da ripristinare dopo aver ridisegnato (vuota = quella attuale).
    da_selezionare: RefCell<Vec<Chiave>>,
    /// Righe che si stanno trascinando.
    trascinate: RefCell<Vec<Chiave>>,
    /// Scorrimento dell'elenco durante il trascinamento, vicino ai bordi.
    scorri_trascinando: Cell<f64>,
    /// Cerca: uuid delle macchine trovate (in ordine di elenco) e quella attuale.
    trovate: RefCell<Vec<String>>,
    trovata: Cell<usize>,
    /// USB: per ogni macchina accesa, i dispositivi già passati (id QEMU).
    usb_passati: std::sync::Arc<std::sync::Mutex<HashMap<String, Vec<String>>>>,
    /// Cartelle condivise automatiche: per ogni macchina accesa, il segnale
    /// che ferma il suo «montatore».
    /// Per macchina: script di montaggio in uso e segnale per fermarlo.
    montatori: RefCell<HashMap<String, (String, std::sync::Arc<std::sync::atomic::AtomicBool>)>>,
    /// Ultima modifica vista del file di ogni macchina.
    file_visti: RefCell<HashMap<PathBuf, Option<std::time::SystemTime>>>,
    /// VM in esecuzione, per uuid.
    sessioni: RefCell<HashMap<String, Sessione>>,
}

impl Gestore {
    fn w(&self) -> &Widget {
        self.w.get().expect("finestra non ancora costruita")
    }

    /// Le righe selezionate, dall'alto in basso.
    fn voci_selezionate(&self) -> Vec<Voce> {
        let righe = self.righe.borrow();
        let mut i: Vec<usize> = self.w().elenco.selected_rows().iter().map(|r| r.index() as usize).collect();
        i.sort_unstable();
        i.into_iter().filter_map(|i| righe.get(i).cloned()).collect()
    }

    /// La riga selezionata, se è una sola.
    fn voce_selezionata(&self) -> Option<Voce> {
        let mut v = self.voci_selezionate();
        if v.len() == 1 { v.pop() } else { None }
    }

    /// Indice della macchina selezionata (None se è un gruppo o se sono più righe).
    fn selezionata(&self) -> Option<usize> {
        match self.voce_selezionata()? {
            Voce::Macchina { indice, .. } => Some(indice),
            Voce::Gruppo { .. } => None,
        }
    }

    fn gruppo_selezionato(&self) -> Option<String> {
        match self.voce_selezionata()? {
            Voce::Gruppo { percorso, .. } => Some(percorso),
            Voce::Macchina { .. } => None,
        }
    }

    /// Le macchine selezionate direttamente; vuoto se c'è anche un gruppo.
    fn macchine_selezionate(&self) -> Vec<(PathBuf, Vm)> {
        let vms = self.vm.borrow();
        let v: Option<Vec<_>> = self
            .voci_selezionate()
            .iter()
            .map(|v| match v {
                Voce::Macchina { indice, .. } => vms.get(*indice).cloned(),
                Voce::Gruppo { .. } => None,
            })
            .collect();
        v.unwrap_or_default()
    }

    fn chiave(&self, v: &Voce) -> Option<Chiave> {
        match v {
            Voce::Gruppo { percorso, .. } => Some(Chiave::Gruppo(percorso.clone())),
            Voce::Macchina { indice, .. } => self.vm.borrow().get(*indice).map(|(_, v)| Chiave::Vm(v.uuid.clone())),
        }
    }

    fn chiavi_selezionate(&self) -> Vec<Chiave> {
        self.voci_selezionate().iter().filter_map(|v| self.chiave(v)).collect()
    }

    /// Seleziona solo quella riga.
    fn seleziona_riga(&self, riga: Option<&gtk::ListBoxRow>) {
        let el = &self.w().elenco;
        let prima = self.aggiornando.replace(true);
        el.unselect_all();
        el.select_row(riga);
        self.aggiornando.set(prima);
        self.selezione_cambiata();
    }

    /// Gruppo di ogni macchina, nell'ordine dell'elenco delle macchine.
    fn gruppi_vm(&self) -> Vec<String> {
        self.vm.borrow().iter().map(|(_, v)| gruppi::normalizza(&v.gruppo)).collect()
    }

    /// Macchine su cui agiscono Avvia, Pausa, Ferma...: quelle selezionate e
    /// tutte quelle dei gruppi selezionati (sottogruppi compresi).
    fn bersagli(&self) -> Vec<(PathBuf, Vm)> {
        let mut indici: Vec<usize> = Vec::new();
        for v in self.voci_selezionate() {
            let nuovi = match v {
                Voce::Macchina { indice, .. } => vec![indice],
                Voce::Gruppo { percorso, .. } => gruppi::macchine_in(&percorso, &self.gruppi_vm(), &self.glob.borrow().gruppi),
            };
            for i in nuovi {
                if !indici.contains(&i) {
                    indici.push(i);
                }
            }
        }
        let vms = self.vm.borrow();
        indici.into_iter().filter_map(|i| vms.get(i).cloned()).collect()
    }

    /// Cosa è selezionato, per i menu.
    fn selezione_menu(&self) -> menu::Selezione {
        if self.gruppo_selezionato().is_some() {
            return menu::Selezione::Gruppo;
        }
        let macchine = self.macchine_selezionate();
        let gruppi_sel: Vec<String> = macchine.iter().map(|(_, v)| gruppi::normalizza(&v.gruppo)).collect();
        let Some(primo) = gruppi_sel.first() else {
            return if self.voci_selezionate().is_empty() { menu::Selezione::Niente } else { menu::Selezione::Miste };
        };
        // si toglie dall'elenco solo il gruppo in cui stanno già tutte
        let comune = gruppi_sel.iter().all(|g| g == primo);
        let destinazioni = gruppi::destinazioni(if comune { primo } else { "/" }, &self.gruppi_vm(), &self.glob.borrow().gruppi);
        let gruppo = gruppi_sel.iter().find(|g| *g != "/").unwrap_or(primo).clone();
        menu::Selezione::Macchina { gruppo, destinazioni }
    }

    fn menu_contestuale(&self) -> gio::Menu {
        match self.selezione_menu() {
            menu::Selezione::Gruppo => menu::gruppo(false, self.vista()),
            s => menu::contestuale_macchina(&s, self.vista()),
        }
    }

    fn finestra(&self) -> gtk::Window {
        self.w().finestra.clone().upcast()
    }

    /// Ricarica configurazione e VM dal disco e ridisegna l'elenco.
    fn ricarica(&self) {
        // la riga selezionata va riconosciuta prima di cambiare l'elenco delle
        // macchine (gli indici delle righe valgono per quello vecchio)
        if self.da_selezionare.borrow().is_empty() && self.w.get().is_some() {
            *self.da_selezionare.borrow_mut() = self.chiavi_selezionate();
        }
        let glob = Globale::carica();
        // stesso ordine di registrazione, come l'elenco di VirtualBox
        let vm = glob.macchine_da_mostrare();
        let mut glob = glob;
        let gv: Vec<String> = vm.iter().map(|(_, v)| gruppi::normalizza(&v.gruppo)).collect();
        gruppi::pulisci(&mut glob.gruppi, &gv);
        *self.glob.borrow_mut() = glob;
        *self.vm.borrow_mut() = vm;
        self.riempi_elenco();
    }

    /// Dopo la creazione di una VM: la mostra selezionata nell'elenco (e passa
    /// allo strumento Macchine se si era nella Home).
    fn ricarica_e_seleziona(self: &Rc<Self>, uuid: &str) {
        self.ricarica();
        // se sta in un gruppo chiuso, lo si apre per mostrarla
        let gruppo = self.vm.borrow().iter().find(|(_, v)| v.uuid == uuid).map(|(_, v)| gruppi::normalizza(&v.gruppo));
        if let Some(g) = gruppo.filter(|g| g != "/") {
            self.apri_antenati(&g);
        }
        *self.da_selezionare.borrow_mut() = vec![Chiave::Vm(uuid.to_string())];
        self.riempi_elenco();
        let _ = WidgetExt::activate_action(&self.w().finestra, "win.strumento", Some(&"macchine".to_variant()));
    }

    fn riempi_elenco(&self) {
        let w = self.w();
        let mut volute = self.da_selezionare.take();
        if volute.is_empty() {
            volute = self.chiavi_selezionate();
        }
        let precedente = w.elenco.selected_rows().iter().map(|r| r.index() as usize).min();
        self.aggiornando.set(true);
        while let Some(r) = w.elenco.row_at_index(0) {
            w.elenco.remove(&r);
        }
        let righe = gruppi::righe(&self.gruppi_vm(), &self.glob.borrow().gruppi);
        *self.righe.borrow_mut() = righe.clone();
        let mut contatori = Vec::new();
        {
            let vms = self.vm.borrow();
            for v in &righe {
                match v {
                    Voce::Gruppo { percorso, livello, aperto, sottogruppi, macchine } => {
                        let (riga, c) = riga_gruppo(percorso, *livello, *aperto, *sottogruppi, *macchine);
                        w.elenco.append(&riga);
                        contatori.push(Some(c));
                    }
                    Voce::Macchina { indice, livello } => {
                        let riga = riga_macchina(&vms[*indice].1);
                        // durante una ricerca le macchine che non corrispondono sono grigie
                        if w.barra_cerca.is_visible() && !w.campo_cerca.text().is_empty() && !self.trovate.borrow().contains(&vms[*indice].1.uuid) {
                            riga.add_css_class("non-trovata");
                        }
                        if let Some(c) = riga.child() {
                            c.set_margin_start(RIENTRO * *livello as i32);
                        }
                        w.elenco.append(&riga);
                        contatori.push(None);
                    }
                }
            }
        }
        *self.contatori.borrow_mut() = contatori;
        let n = righe.len();
        if n > 0 {
            let mut posti: Vec<usize> = volute.iter().filter_map(|k| self.posizione(k)).collect();
            if posti.is_empty() {
                posti.push(precedente.map(|p| p.min(n - 1)).unwrap_or(0));
            }
            for p in posti {
                w.elenco.select_row(w.elenco.row_at_index(p as i32).as_ref());
            }
        }
        self.aggiornando.set(false);
        self.applica_vista();
        self.selezione_cambiata();
    }

    /// Riga dell'elenco che mostra `k`.
    fn posizione(&self, k: &Chiave) -> Option<usize> {
        let vms = self.vm.borrow();
        self.righe.borrow().iter().position(|v| match (v, k) {
            (Voce::Gruppo { percorso, .. }, Chiave::Gruppo(p)) => percorso == p,
            (Voce::Macchina { indice, .. }, Chiave::Vm(u)) => vms.get(*indice).is_some_and(|(_, vm)| &vm.uuid == u),
            _ => false,
        })
    }

    /// Salva lo stato aperto/chiuso dei gruppi (anche nel file di configurazione).
    fn salva_aperti(&self, f: impl Fn(&mut Vec<gruppi::GruppoSalvato>)) {
        f(&mut self.glob.borrow_mut().gruppi);
        let mut g = Globale::carica();
        f(&mut g.gruppi);
        if let Err(e) = g.salva() {
            eprintln!("bisarca: impossibile salvare i gruppi: {e}");
        }
    }

    /// Apre `gruppo` e tutti i gruppi che lo contengono.
    fn apri_antenati(&self, gruppo: &str) {
        let gruppo = gruppo.to_string();
        self.salva_aperti(move |s| {
            let mut p = gruppo.clone();
            while p != "/" {
                gruppi::imposta_aperto(s, &p, true);
                p = gruppi::genitore(&p);
            }
        });
    }

    /// Apre o chiude un gruppo. Se si chiude il gruppo che contiene la riga
    /// selezionata, la selezione passa al gruppo.
    fn apri_chiudi(&self, percorso: &str, si: bool) {
        if !si {
            let dentro = |k: &Chiave| match k {
                Chiave::Gruppo(p) => p != percorso && gruppi::dentro(p, percorso),
                Chiave::Vm(u) => self.vm.borrow().iter().any(|(_, v)| &v.uuid == u && gruppi::dentro(&gruppi::normalizza(&v.gruppo), percorso)),
            };
            let mut chiavi = self.chiavi_selezionate();
            if chiavi.iter().any(dentro) {
                chiavi.retain(|k| !dentro(k) && *k != Chiave::Gruppo(percorso.to_string()));
                chiavi.push(Chiave::Gruppo(percorso.to_string()));
                *self.da_selezionare.borrow_mut() = chiavi;
            }
        }
        let p = percorso.to_string();
        self.salva_aperti(move |s| gruppi::imposta_aperto(s, &p, si));
        self.riempi_elenco();
    }

    /// Cambia il gruppo delle macchine: `f` dà il nuovo percorso a partire dal
    /// vecchio (vale anche per l'ordine e lo stato salvati dei gruppi). `in_coda`:
    /// macchina che va in fondo all'elenco (come VirtualBox quando la si sposta).
    fn cambia_gruppi(self: &Rc<Self>, f: &dyn Fn(&str) -> String, in_coda: &[String], poi: Vec<Chiave>) {
        let mut errori = Vec::new();
        for (p, v) in self.vm.borrow().iter() {
            let vecchio = gruppi::normalizza(&v.gruppo);
            let nuovo = f(&vecchio);
            if nuovo == vecchio {
                continue;
            }
            let esito = config::carica_vm(p).and_then(|mut vm| {
                vm.gruppo = nuovo;
                config::salva_vm(&vm, p)
            });
            if let Err(e) = esito {
                errori.push(format!("{}: {e}", v.nome));
            }
        }
        let mut glob = Globale::carica();
        gruppi::rinomina_salvati(&mut glob.gruppi, f);
        for u in in_coda {
            if let Some(i) = glob.macchine.iter().position(|m| &m.uuid == u) {
                let m = glob.macchine.remove(i);
                glob.macchine.push(m);
            }
        }
        if let Err(e) = glob.salva() {
            errori.push(e.to_string());
        }
        self.ricarica();
        self.mostra_e_seleziona(poi);
        self.errori_gruppo(&errori);
    }

    /// Apre i gruppi che contengono quegli elementi e li seleziona.
    fn mostra_e_seleziona(&self, chiavi: Vec<Chiave>) {
        for k in &chiavi {
            let gruppo = match k {
                Chiave::Gruppo(p) => Some(p.clone()),
                Chiave::Vm(u) => self.vm.borrow().iter().find(|(_, v)| &v.uuid == u).map(|(_, v)| gruppi::normalizza(&v.gruppo)),
            };
            if let Some(g) = gruppo.filter(|g| g != "/") {
                self.apri_antenati(&g);
            }
        }
        *self.da_selezionare.borrow_mut() = chiavi;
        self.riempi_elenco();
    }

    /// Macchina → Sposta nel gruppo → Nuovo gruppo.
    fn nuovo_gruppo(self: &Rc<Self>) {
        let nuovo = gruppi::nuovo_gruppo(&self.gruppi_vm(), &self.glob.borrow().gruppi);
        self.sposta_in_gruppo(&nuovo);
    }

    /// Macchina → Sposta nel gruppo → «Nessun gruppo» o un gruppo esistente:
    /// vale per tutte le macchine selezionate.
    fn sposta_in_gruppo(self: &Rc<Self>, gruppo: &str) {
        let gruppo = gruppi::normalizza(gruppo);
        let mut errori = Vec::new();
        let mut spostate = Vec::new();
        for (percorso, vm) in self.macchine_selezionate() {
            // chi c'è già resta al suo posto
            if gruppi::normalizza(&vm.gruppo) == gruppo {
                continue;
            }
            match cambia_gruppo_vm(&percorso, &gruppo) {
                Ok(()) => spostate.push(vm.uuid),
                Err(e) => errori.push(format!("{}: {e}", vm.nome)),
            }
        }
        let poi = self.chiavi_selezionate();
        self.cambia_gruppi(&|p| p.to_string(), &spostate, poi);
        self.errori_gruppo(&errori);
    }

    fn errori_gruppo(&self, errori: &[String]) {
        if !errori.is_empty() {
            self.messaggio(gtk::MessageType::Error, &format!("{}\n\n{}", tr("Impossibile cambiare il gruppo delle macchine virtuali."), errori.join("\n")));
        }
    }

    // ---------------------------------------------------------- trascinamento

    fn elemento(&self, k: &Chiave) -> Option<Elemento> {
        match k {
            Chiave::Gruppo(p) => Some(Elemento::Gruppo(p.clone())),
            Chiave::Vm(u) => self.vm.borrow().iter().position(|(_, v)| &v.uuid == u).map(Elemento::Macchina),
        }
    }

    /// Che cosa succede rilasciando a quell'altezza dell'elenco (None = niente).
    fn rilascio(&self, y: f64) -> Option<(gtk::ListBoxRow, Posto, gruppi::Spostati)> {
        let elenco = &self.w().elenco;
        let riga = elenco.row_at_y(y as i32)?;
        let zona = riga.compute_bounds(elenco)?;
        let mut posto = gruppi::posto(y - zona.y() as f64, zona.height() as f64);
        let bersaglio = match self.righe.borrow().get(riga.index() as usize)? {
            Voce::Macchina { indice, .. } => {
                // il file di una macchina inaccessibile non si può cambiare
                if posto == Posto::Dentro && self.vm.borrow().get(*indice)?.1.stato == StatoVm::Inaccessibile {
                    return None;
                }
                Elemento::Macchina(*indice)
            }
            Voce::Gruppo { percorso, aperto, .. } => {
                // sotto l'intestazione di un gruppo aperto c'è il suo contenuto
                if *aperto && posto == Posto::Sotto {
                    posto = Posto::Dentro;
                }
                Elemento::Gruppo(percorso.clone())
            }
        };
        let oggetti: Vec<Elemento> = self.trascinate.borrow().iter().filter_map(|k| self.elemento(k)).collect();
        let esito = gruppi::trascina(&oggetti, &bersaglio, posto, &self.gruppi_vm(), &self.glob.borrow().gruppi)?;
        Some((riga, posto, esito))
    }

    /// Scrive il risultato di un trascinamento.
    fn applica_rilascio(self: &Rc<Self>, x: gruppi::Spostati) {
        let vms = self.vm.borrow().clone();
        let mut errori = Vec::new();
        for ((percorso, vm), nuovo) in vms.iter().zip(&x.gruppi) {
            if gruppi::normalizza(&vm.gruppo) != *nuovo {
                if let Err(e) = cambia_gruppo_vm(percorso, nuovo) {
                    errori.push(format!("{}: {e}", vm.nome));
                }
            }
        }
        let mut glob = Globale::carica();
        // le macchine registrate nel frattempo restano in fondo
        let posto = |u: &str| x.ordine.iter().position(|&i| vms[i].1.uuid == u).unwrap_or(usize::MAX);
        glob.macchine.sort_by_key(|m| posto(&m.uuid));
        glob.gruppi = x.salvati;
        if let Err(e) = glob.salva() {
            errori.push(e.to_string());
        }
        let poi = x
            .selezione
            .iter()
            .map(|e| match e {
                Elemento::Gruppo(p) => Chiave::Gruppo(p.clone()),
                Elemento::Macchina(i) => Chiave::Vm(vms[*i].1.uuid.clone()),
            })
            .collect();
        self.ricarica();
        self.mostra_e_seleziona(poi);
        self.errori_gruppo(&errori);
    }

    fn segna_rilascio(&self, dove: Option<(&gtk::ListBoxRow, Posto)>) {
        let elenco = &self.w().elenco;
        let mut i = 0;
        while let Some(r) = elenco.row_at_index(i) {
            for (classe, posto) in [("rilascio-sopra", Posto::Sopra), ("rilascio-sotto", Posto::Sotto), ("rilascio-dentro", Posto::Dentro)] {
                if dove.is_some_and(|(d, p)| *d == r && p == posto) { r.add_css_class(classe) } else { r.remove_css_class(classe) }
            }
            i += 1;
        }
    }

    /// Trascinamento delle righe dell'elenco. In VirtualBox si muove solo la
    /// riga afferrata; qui, se fa parte di una selezione, si muovono tutte.
    fn installa_trascinamento(self: &Rc<Self>, scorri: &gtk::ScrolledWindow) {
        let elenco = self.w().elenco.clone();
        let sorgente = gtk::DragSource::new();
        sorgente.set_actions(gtk::gdk::DragAction::MOVE);
        let debole = Rc::downgrade(self);
        sorgente.connect_prepare(move |s, _, y| {
            let g = debole.upgrade()?;
            let elenco = &g.w().elenco;
            let riga = elenco.row_at_y(y as i32)?;
            // mentre si rinomina un gruppo si trascina il testo, non la riga
            if riga.child().is_some_and(|c| c.is::<gtk::Entry>()) {
                return None;
            }
            if !riga.is_selected() {
                g.seleziona_riga(Some(&riga));
            }
            if g.bersagli().iter().any(|(_, v)| v.stato == StatoVm::Inaccessibile) {
                return None;
            }
            *g.trascinate.borrow_mut() = g.chiavi_selezionate();
            // accanto al puntatore, come VirtualBox: la riga d'arrivo resta visibile
            s.set_icon(immagine_righe(elenco).as_ref(), 0, 0);
            Some(gtk::gdk::ContentProvider::for_value(&glib::BoxedAnyObject::new(()).to_value()))
        });
        let debole = Rc::downgrade(self);
        let area = scorri.downgrade();
        sorgente.connect_drag_begin(move |_, _| {
            let (debole, area) = (debole.clone(), area.clone());
            glib::timeout_add_local(std::time::Duration::from_millis(30), move || {
                let (Some(g), Some(area)) = (debole.upgrade(), area.upgrade()) else { return glib::ControlFlow::Break };
                if g.trascinate.borrow().is_empty() {
                    return glib::ControlFlow::Break;
                }
                let v = area.vadjustment();
                v.set_value(v.value() + g.scorri_trascinando.get());
                glib::ControlFlow::Continue
            });
        });
        let debole = Rc::downgrade(self);
        sorgente.connect_drag_end(move |_, _, _| {
            if let Some(g) = debole.upgrade() {
                g.trascinate.borrow_mut().clear();
                g.scorri_trascinando.set(0.0);
                g.segna_rilascio(None);
            }
        });
        elenco.add_controller(sorgente);

        let arrivo = gtk::DropTarget::new(glib::BoxedAnyObject::static_type(), gtk::gdk::DragAction::MOVE);
        let debole = Rc::downgrade(self);
        let area = scorri.downgrade();
        arrivo.connect_motion(move |_, x, y| {
            let Some(g) = debole.upgrade() else { return gtk::gdk::DragAction::empty() };
            if let Some(area) = area.upgrade() {
                let y = g.w().elenco.translate_coordinates(&area, x, y).map(|(_, y)| y).unwrap_or(0.0);
                let alto = area.height() as f64;
                g.scorri_trascinando.set(if y < 24.0 { -8.0 } else if y > alto - 24.0 { 8.0 } else { 0.0 });
            }
            let r = g.rilascio(y);
            g.segna_rilascio(r.as_ref().map(|(riga, p, _)| (riga, *p)));
            if r.is_some() { gtk::gdk::DragAction::MOVE } else { gtk::gdk::DragAction::empty() }
        });
        let debole = Rc::downgrade(self);
        arrivo.connect_leave(move |_| {
            if let Some(g) = debole.upgrade() {
                g.scorri_trascinando.set(0.0);
                g.segna_rilascio(None);
            }
        });
        let debole = Rc::downgrade(self);
        arrivo.connect_drop(move |_, _, _, y| {
            let Some(g) = debole.upgrade() else { return false };
            let Some((_, _, esito)) = g.rilascio(y) else { return false };
            // l'elenco si ridisegna a trascinamento finito
            glib::idle_add_local_once(move || g.applica_rilascio(esito));
            true
        });
        elenco.add_controller(arrivo);
    }

    /// Macchina/Gruppo → Crea scorciatoia sul desktop: come VirtualBox, una
    /// per ogni macchina selezionata (o del gruppo), senza messaggi se va bene.
    fn crea_scorciatoie(&self) {
        let errori: Vec<String> = self
            .bersagli()
            .into_iter()
            .filter_map(|(_, vm)| crate::scorciatoia::crea(&vm.nome, &vm.uuid, icone::dati("bisarca")).err().map(|e| format!("«{}»: {e}", vm.nome)))
            .collect();
        if !errori.is_empty() {
            self.messaggio(gtk::MessageType::Error, &format!("{}\n\n{}", tr("Impossibile creare la scorciatoia sul desktop."), errori.join("\n")));
        }
    }

    /// Macchina → Cerca (Ctrl+F): mostra la barra in fondo all'elenco.
    fn apri_cerca(&self) {
        let w = self.w();
        if *self.strumento.borrow() != "macchine" {
            self.mostra_strumento("macchine");
        }
        w.barra_cerca.set_visible(true);
        w.campo_cerca.grab_focus();
    }

    /// Esc o la X: la barra sparisce, le macchine tornano normali, la
    /// selezione resta dov'è.
    fn chiudi_cerca(&self) {
        let w = self.w();
        w.barra_cerca.set_visible(false);
        w.campo_cerca.set_text("");
        w.elenco.grab_focus();
    }

    /// Macchine in ordine di elenco, come se tutti i gruppi fossero aperti.
    fn macchine_in_ordine(&self) -> Vec<usize> {
        let gv = self.gruppi_vm();
        let mut tutti_aperti = self.glob.borrow().gruppi.clone();
        for p in gruppi::tutti(&gv, &tutti_aperti) {
            gruppi::imposta_aperto(&mut tutti_aperti, &p, true);
        }
        gruppi::righe(&gv, &tutti_aperti)
            .into_iter()
            .filter_map(|v| match v {
                Voce::Macchina { indice, .. } => Some(indice),
                Voce::Gruppo { .. } => None,
            })
            .collect()
    }

    /// Come VirtualBox: si cercano i nomi delle macchine (non dei gruppi), senza
    /// distinguere maiuscole e minuscole; si va alla prima trovata, le altre
    /// macchine diventano grigie, il contatore dice «n/totale» e il campo
    /// diventa rosso se non si trova niente.
    fn cerca_cambiata(&self) {
        let w = self.w();
        let testo = w.campo_cerca.text().to_lowercase();
        let trovate: Vec<String> = if testo.is_empty() {
            Vec::new()
        } else {
            let vms = self.vm.borrow();
            self.macchine_in_ordine().into_iter().filter(|&i| vms[i].1.nome.to_lowercase().contains(&testo)).map(|i| vms[i].1.uuid.clone()).collect()
        };
        let nessuna = !testo.is_empty() && trovate.is_empty();
        if nessuna {
            w.campo_cerca.add_css_class("nessun-risultato");
        } else {
            w.campo_cerca.remove_css_class("nessun-risultato");
        }
        *self.trovate.borrow_mut() = trovate;
        self.trovata.set(0);
        self.vai_a_trovata(0);
    }

    /// Passa alla corrispondenza successiva (+1), precedente (-1) o resta (0).
    fn vai_a_trovata(&self, passo: i32) {
        let w = self.w();
        let n = self.trovate.borrow().len();
        if w.campo_cerca.text().is_empty() {
            w.conta_cerca.set_text("");
        } else if n == 0 {
            w.conta_cerca.set_text("0/0");
        }
        if n > 0 {
            let i = (self.trovata.get() as i32 + passo).rem_euclid(n as i32) as usize;
            self.trovata.set(i);
            w.conta_cerca.set_text(&format!("{}/{n}", i + 1));
            let uuid = self.trovate.borrow()[i].clone();
            let gruppo = self.vm.borrow().iter().find(|(_, v)| v.uuid == uuid).map(|(_, v)| gruppi::normalizza(&v.gruppo));
            if let Some(g) = gruppo.filter(|g| g != "/") {
                self.apri_antenati(&g);
            }
            *self.da_selezionare.borrow_mut() = vec![Chiave::Vm(uuid)];
        }
        self.riempi_elenco();
    }

    /// Macchina/Gruppo → Ordina, come VirtualBox 7.2: con una macchina si ordina
    /// il livello in cui si trova, con un gruppo il suo contenuto; prima i
    /// gruppi, poi le macchine, in ordine alfabetico, senza scendere più in basso.
    fn ordina(self: &Rc<Self>) {
        let gv = self.gruppi_vm();
        let livello = match self.voci_selezionate().into_iter().next() {
            Some(Voce::Gruppo { percorso, .. }) => percorso,
            Some(Voce::Macchina { indice, .. }) => gv[indice].clone(),
            None => "/".into(),
        };
        let info: HashMap<String, (String, String)> =
            self.vm.borrow().iter().map(|(_, v)| (v.uuid.clone(), (gruppi::normalizza(&v.gruppo), v.nome.clone()))).collect();
        let mut glob = Globale::carica();
        gruppi::ordina_gruppi(&mut glob.gruppi, &livello, &gv);
        gruppi::ordina_al_posto(
            &mut glob.macchine,
            |m| info.get(&m.uuid).is_some_and(|(g, _)| *g == livello),
            |m| info.get(&m.uuid).map(|(_, n)| n.clone()).unwrap_or_default(),
        );
        if let Err(e) = glob.salva() {
            return self.messaggio(gtk::MessageType::Error, &e.to_string());
        }
        self.ricarica();
    }

    /// Gruppo → Separa gruppo: il contenuto sale di un livello.
    fn separa_gruppo(self: &Rc<Self>) {
        let Some(gruppo) = self.gruppo_selezionato() else { return };
        // resta selezionato tutto quello che c'era dentro, come in VirtualBox
        let gv = self.gruppi_vm();
        let salvati = self.glob.borrow().gruppi.clone();
        let mut contenuto: Vec<Chiave> = gruppi::tutti(&gv, &salvati)
            .into_iter()
            .filter(|p| gruppi::genitore(p) == gruppo)
            .map(|p| Chiave::Gruppo(gruppi::dopo_separa(&p, &gruppo)))
            .collect();
        contenuto.extend(self.vm.borrow().iter().zip(&gv).filter(|(_, g)| **g == gruppo).map(|((_, v), _)| Chiave::Vm(v.uuid.clone())));
        let g2 = gruppo.clone();
        self.cambia_gruppi(&move |p| gruppi::dopo_separa(p, &g2), &[], contenuto);
    }

    /// Gruppo → Rinomina gruppo: il nome si cambia nell'intestazione, come in
    /// VirtualBox (Invio conferma, Esc annulla).
    fn rinomina_gruppo(self: &Rc<Self>) {
        let Some(percorso) = self.gruppo_selezionato() else { return };
        let Some(riga) = self.w().elenco.selected_rows().into_iter().next() else { return };
        let campo = gtk::Entry::new();
        campo.set_text(gruppi::nome(&percorso));
        campo.add_css_class("modifica-gruppo");
        riga.set_child(Some(&campo));
        campo.grab_focus();
        super::util::proteggi_campo(&campo);
        let fatto = Rc::new(Cell::new(false));
        let conferma = {
            let (g, fatto, percorso) = (self.clone(), fatto.clone(), percorso.clone());
            Rc::new(move |testo: Option<String>| {
                if fatto.replace(true) {
                    return;
                }
                let (g, percorso) = (g.clone(), percorso.clone());
                // il campo sparisce col ridisegno: lo si fa fuori dal suo segnale
                glib::idle_add_local_once(move || {
                    let nuovo = testo.as_deref().and_then(gruppi::nome_valido).map(|n| {
                        let padre = gruppi::genitore(&percorso);
                        gruppi::normalizza(&format!("{padre}/{n}"))
                    });
                    match nuovo {
                        Some(nuovo) if nuovo != percorso => {
                            let (v, n2) = (percorso.clone(), nuovo.clone());
                            g.cambia_gruppi(&move |p| gruppi::sostituisci(p, &v, &n2), &[], vec![Chiave::Gruppo(nuovo)]);
                        }
                        _ => g.riempi_elenco(),
                    }
                });
            })
        };
        {
            let c = conferma.clone();
            campo.connect_activate(move |e| c(Some(e.text().to_string())));
        }
        let tasti = gtk::EventControllerKey::new();
        {
            let c = conferma.clone();
            tasti.connect_key_pressed(move |_, tasto, _, _| {
                if tasto == gtk::gdk::Key::Escape {
                    c(None);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
        }
        campo.add_controller(tasti);
        let fuoco = gtk::EventControllerFocus::new();
        {
            let (c, e) = (conferma.clone(), campo.clone());
            fuoco.connect_leave(move |_| c(Some(e.text().to_string())));
        }
        campo.add_controller(fuoco);
    }

    fn selezione_cambiata(&self) {
        if self.aggiornando.get() {
            return;
        }
        self.mostra_selezione();
        self.aggiorna_istantanee();
        self.aggiorna_registri();
        self.aggiorna_risorse();
    }

    /// Si sta guardando questa scheda?
    fn scheda_aperta(&self, id: &str) -> bool {
        *self.strumento.borrow() == "macchine" && self.w().schede.visible_child_name().as_deref() == Some(id)
    }

    fn scheda_istantanee(&self) -> bool {
        self.scheda_aperta("istantanee")
    }

    fn da_guardare(v: &Vm) -> super::risorse::Macchina {
        let accesa = !matches!(v.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata | StatoVm::Inaccessibile);
        super::risorse::Macchina { uuid: v.uuid.clone(), nome: v.nome.clone(), cpu: v.sistema.cpu, accesa }
    }

    /// Grafici delle macchine scelte e strumento Risorse.
    fn aggiorna_risorse(&self) {
        let w = self.w();
        let qui = self.scheda_aperta("risorse");
        if qui {
            w.risorse.imposta(self.bersagli().iter().filter(|(_, v)| v.stato != StatoVm::Inaccessibile).map(|(_, v)| Self::da_guardare(v)).collect());
            w.btn_macchine.iter().for_each(|b| b.set_visible(false));
        }
        w.btn_risorse.iter().for_each(|b| b.set_visible(qui));
        w.risorse.attiva(qui);
    }

    /// Un giro di misure, solo se qualcuno le sta guardando.
    fn batti_risorse(self: &Rc<Self>) {
        let (scheda, strumento) = (self.scheda_aperta("risorse"), *self.strumento.borrow() == "risorse");
        if !(scheda || strumento) || !self.w().finestra.is_visible() {
            return;
        }
        let macchine: Vec<_> = self.vm.borrow().iter().filter(|(_, v)| v.stato != StatoVm::Inaccessibile).map(|(_, v)| Self::da_guardare(v)).collect();
        let accese: Vec<_> = macchine.iter().filter(|m| m.accesa).cloned().collect();
        if let Some(s) = self.risorse.get().filter(|_| strumento) {
            s.imposta(macchine);
            s.batti(self.glob.borrow().cartella_macchine.clone());
            s.aggiorna();
        }
        let d = Rc::downgrade(self);
        let poi: Rc<dyn Fn()> = Rc::new(move || {
            let Some(g) = d.upgrade() else { return };
            if g.scheda_aperta("risorse") {
                g.w().risorse.aggiorna();
            } else if let Some(s) = g.risorse.get() {
                s.aggiorna();
            }
        });
        self.w().misure.batti(&accese, &poi);
    }

    /// Registri di tutte le macchine scelte, coi loro pulsanti e le loro azioni.
    fn aggiorna_registri(&self) {
        let w = self.w();
        let qui = self.scheda_aperta("registri");
        if qui {
            w.registri.imposta(
                self.bersagli().iter().filter(|(_, v)| v.stato != StatoVm::Inaccessibile).filter_map(|(p, v)| Some((esecuzione::file_registro(p).parent()?.to_path_buf(), v.nome.clone()))).collect(),
            );
            w.btn_macchine.iter().for_each(|b| b.set_visible(false));
        }
        w.btn_registri.iter().for_each(|b| b.set_visible(qui));
        w.registri.attiva(qui);
    }

    /// Scheda, pulsanti e azioni delle istantanee seguono la macchina scelta.
    fn aggiorna_istantanee(&self) {
        let w = self.w();
        let qui = self.scheda_istantanee();
        if qui {
            w.istantanee.imposta(self.selezionata_vm().filter(|(_, v)| v.stato != StatoVm::Inaccessibile));
        }
        w.btn_macchine.iter().for_each(|b| b.set_visible(!qui));
        w.btn_istantanee.iter().for_each(|b| b.set_visible(qui));
        w.btn_ist_clona.set_visible(qui && self.vista().azione("ist-clona"));
        // fuori dalla scheda le sue scorciatoie non devono agire
        let puo = if qui { w.istantanee.puo() } else { Default::default() };
        self.abilita(&["ist-crea"], puo.crea);
        self.abilita(&["ist-elimina"], puo.elimina);
        self.abilita(&["ist-ripristina"], puo.ripristina);
        self.abilita(&["ist-clona"], puo.clona);
        self.abilita(&["ist-proprieta"], qui);
        if puo.elimina {
            // come VirtualBox: valgono per la macchina com'è adesso
            self.abilita(&["impostazioni", "scarta", "avvia", "avvia-normale"], false);
            w.btn_avvia_menu.set_sensitive(false);
        }
    }

    fn mostra_selezione(&self) {
        let w = self.w();
        svuota(&w.contenuto_dettagli);
        self.aggiorna_gestore_file();
        self.aggiorna_contatori();
        let gruppo = self.gruppo_selezionato();
        let inaccessibile = self.selezionata_vm().is_some_and(|(_, v)| v.stato == StatoVm::Inaccessibile);
        let piu_righe = self.voci_selezionate().len() > 1;
        w.btn_impostazioni.set_visible(gruppo.is_none() && !inaccessibile);
        for b in [w.btn_scarta.upcast_ref::<gtk::Widget>(), w.btn_avvia.upcast_ref(), w.btn_avvia_menu.upcast_ref()] {
            b.set_visible(!inaccessibile);
        }
        w.btn_aggiorna.set_visible(inaccessibile);
        for (b, _) in &w.pulsanti_scheda {
            // la sensibilità la decide già l'azione del pulsante
            b.set_can_target(!inaccessibile);
            b.set_can_focus(!inaccessibile);
            if inaccessibile { b.add_css_class("spenta") } else { b.remove_css_class("spenta") }
        }
        if inaccessibile {
            let _ = WidgetExt::activate_action(&w.finestra, "win.scheda", Some(&"dettagli".to_variant()));
        }
        self.abilita(&["rinomina-gruppo", "separa-gruppo"], gruppo.is_some());
        self.abilita(&["nuovo-gruppo", "sposta-in-gruppo"], {
            let m = self.macchine_selezionate();
            !m.is_empty() && m.iter().all(|(_, v)| v.stato != StatoVm::Inaccessibile)
        });
        if gruppo.is_some() || piu_righe {
            let bersagli = self.bersagli();
            let vms: Vec<&Vm> = bersagli.iter().map(|(_, v)| v).filter(|v| v.stato != StatoVm::Inaccessibile).collect();
            // come VirtualBox: con una sola macchina i Dettagli completi
            if vms.len() == 1 {
                w.contenuto_dettagli.append(&dettagli::costruisci(vms[0], &self.glob.borrow()));
            } else {
                w.contenuto_dettagli.append(&dettagli::gruppo(&vms));
            }
            let ferma = vms.iter().any(|v| matches!(v.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata));
            let in_corso = vms.iter().any(|v| matches!(v.stato, StatoVm::InEsecuzione | StatoVm::InPausa));
            self.abilita(&["impostazioni", "clona", "sposta"], false);
            // come VirtualBox: basta che una delle macchine lo permetta
            self.abilita(&["rimuovi"], piu_righe && bersagli.iter().any(|(_, v)| rimovibile(v)));
            self.abilita(&["scarta"], vms.iter().any(|v| v.stato == StatoVm::Salvata));
            // come VirtualBox: serve solo se qualche macchina è inaccessibile
            self.abilita(&["aggiorna"], vms.len() < bersagli.len());
            self.abilita(&["mostra-cartella", "scorciatoia"], !vms.is_empty());
            self.abilita(&["avvia"], ferma);
            self.pulsante_avvia(ferma, vms.iter().filter(|v| esecuzione::finestra_apribile(&v.uuid)).count() > 0);
            self.abilita(&["pausa", "reset", "salva-stato", "spegnimento-acpi", "spegni"], in_corso);
            w.btn_avvia_menu.set_sensitive(ferma);
            self.aggiorna_menu();
            return;
        }
        let sel = self.selezionata();
        let vms = self.vm.borrow();
        match sel.and_then(|i| vms.get(i)) {
            Some((percorso, vm)) if vm.stato == StatoVm::Inaccessibile => {
                w.contenuto_dettagli.append(&dettagli::inaccessibile(percorso, &vm.descrizione));
                self.pulsante_avvia(false, false);
                self.abilita(
                    &["impostazioni", "clona", "sposta", "mostra-cartella", "scorciatoia", "scarta", "avvia-normale", "avvia",
                      "pausa", "reset", "salva-stato", "spegnimento-acpi", "spegni", "nuovo-gruppo", "sposta-in-gruppo"],
                    false,
                );
                self.abilita(&["rimuovi", "aggiorna"], true);
            }
            Some((_, vm)) => {
                w.contenuto_dettagli.append(&dettagli::costruisci(vm, &self.glob.borrow()));
                let ferma = matches!(vm.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata);
                let in_corso = matches!(vm.stato, StatoVm::InEsecuzione | StatoVm::InPausa);
                self.abilita(&["impostazioni", "clona", "sposta", "mostra-cartella", "scorciatoia"], true);
                self.abilita(&["aggiorna"], false);
                // come VirtualBox: una macchina accesa non si può rimuovere
                self.abilita(&["rimuovi"], ferma);
                self.abilita(&["scarta"], vm.stato == StatoVm::Salvata);
                self.abilita(&["avvia"], ferma);
                self.pulsante_avvia(ferma, !ferma && esecuzione::finestra_apribile(&vm.uuid));
                self.abilita(&["pausa", "reset", "salva-stato", "spegnimento-acpi", "spegni"], in_corso);
                w.btn_avvia_menu.set_sensitive(ferma);
            }
            None => {
                w.contenuto_dettagli.append(&dettagli::vuoto());
                self.pulsante_avvia(false, false);
                self.abilita(
                    &["impostazioni", "clona", "sposta", "rimuovi", "mostra-cartella", "scorciatoia", "scarta", "avvia-normale",
                      "avvia", "pausa", "reset", "salva-stato", "spegnimento-acpi", "spegni", "aggiorna"],
                    false,
                );
                w.btn_avvia_menu.set_sensitive(false);
            }
        }
        drop(vms);
        self.aggiorna_menu();
    }

    /// «Avvia», che con una macchina accesa diventa «Mostra» come in VirtualBox.
    fn pulsante_avvia(&self, avviabile: bool, mostrabile: bool) {
        self.abilita(&["avvia-normale"], avviabile || mostrabile);
        let (icona, testo) = if mostrabile && !avviabile { ("mostra", "Mostra") } else { ("avvia", "Avvia") };
        let b = &self.w().btn_avvia;
        if b.tooltip_text().as_deref() != Some(tr(testo).as_str()) {
            b.set_tooltip_text(Some(&tr(testo)));
            b.set_child(Some(&contenuto_pulsante(icona, testo)));
        }
    }

    /// Abilita o disabilita le azioni: pulsanti e voci di menu le seguono da soli.
    fn abilita(&self, azioni: &[&str], si: bool) {
        let vista = self.vista();
        for nome in azioni {
            if let Some(a) = self.w().finestra.lookup_action(nome).and_then(|a| a.downcast::<gio::SimpleAction>().ok()) {
                a.set_enabled(si && vista.azione(nome));
            }
        }
    }

    /// Come VirtualBox: i contatori compaiono sul gruppo selezionato e sui
    /// gruppi che contengono la riga selezionata; bianchi sulla riga selezionata.
    fn aggiorna_contatori(&self) {
        let sel: Vec<usize> = self.w().elenco.selected_rows().iter().map(|r| r.index() as usize).collect();
        let percorsi: Vec<String> = self
            .voci_selezionate()
            .into_iter()
            .filter_map(|v| match v {
                Voce::Gruppo { percorso, .. } => Some(percorso),
                Voce::Macchina { indice, .. } => self.vm.borrow().get(indice).map(|(_, v)| gruppi::normalizza(&v.gruppo)),
            })
            .collect();
        let righe = self.righe.borrow();
        for (i, c) in self.contatori.borrow().iter().enumerate() {
            let (Some(c), Some(Voce::Gruppo { percorso, .. })) = (c, righe.get(i)) else { continue };
            let mostra = percorsi.iter().any(|p| p != "/" && gruppi::dentro(p, percorso));
            c.set_visible(mostra);
            let bianco = sel.contains(&i);
            let mut figlio = c.first_child();
            while let Some(f) = figlio {
                if let Ok(img) = f.clone().downcast::<gtk::Image>() {
                    let nome = img.widget_name().to_string();
                    let file = if bianco { format!("{nome}-b") } else { nome };
                    img.set_paintable(icone::immagine(&file, 16).paintable().as_ref());
                }
                figlio = f.next_sibling();
            }
        }
    }

    fn aggiorna_menu(&self) {
        let modello = menu::barra(&self.strumento.borrow(), &self.selezione_menu(), self.vista());
        self.w().barra_menu.set_menu_model(Some(&modello));
        icone_menu::vesti(&self.w().barra_menu);
    }

    fn vista(&self) -> menu::Vista {
        menu::Vista { esperto: self.glob.borrow().modalita == Modalita::Esperto, macchine: !self.vm.borrow().is_empty(), istantanee: self.w.get().is_some() && self.scheda_istantanee(), registri: self.w.get().is_some() && self.scheda_aperta("registri"), risorse: self.w.get().is_some() && self.scheda_aperta("risorse") }
    }

    /// Mostra solo gli strumenti, le schede e le voci della modalità attuale.
    fn applica_vista(&self) {
        let (w, vista) = (self.w(), self.vista());
        for (i, (id, _, _)) in STRUMENTI.iter().enumerate() {
            if let Some(r) = w.strumenti.row_at_index(i as i32) {
                r.set_visible(vista.strumento(id));
            }
        }
        for ((id, _, _), (b, _)) in SCHEDE.iter().zip(&w.pulsanti_scheda) {
            b.set_visible(vista.scheda(id));
        }
        w.scelta_modalita.set_visible(self.glob.borrow().modalita == Modalita::NonScelta);
        // se quello che si stava guardando è sparito
        let strumento = self.strumento.borrow().clone();
        if !vista.strumento(&strumento) {
            self.mostra_strumento("home");
        }
        if w.schede.visible_child_name().is_some_and(|s| !vista.scheda(&s)) {
            let _ = WidgetExt::activate_action(&w.finestra, "win.scheda", Some(&"dettagli".to_variant()));
        }
    }

    fn mostra_strumento(&self, id: &str) {
        // le scorciatoie di uno strumento nascosto non fanno niente
        if !self.vista().strumento(id) {
            return;
        }
        let w = self.w();
        w.pagine.set_visible_child_name(id);
        *self.strumento.borrow_mut() = id.to_string();
        match self.rete.get() {
            Some(r) if id == "rete" => r.ricarica(None),
            // fuori dallo strumento le sue scorciatoie non devono agire
            Some(_) => azioni_rete(&w.finestra, false, false, false),
            None => {}
        }
        if let Some(s) = self.supporti.get() {
            s.apri(id == "supporti");
        }
        if let Some(e) = self.estensioni.get() {
            e.apri(id == "estensioni");
        }
        if let Some(pos) = STRUMENTI.iter().position(|(s, _, _)| *s == id) {
            let riga = w.strumenti.row_at_index(pos as i32);
            if w.strumenti.selected_row() != riga {
                w.strumenti.select_row(riga.as_ref());
            }
        }
        if let Some(a) = w.finestra.lookup_action("strumento") {
            a.change_state(&id.to_variant());
        }
        self.selezione_cambiata();
    }

    fn mostra_scheda(&self, id: &str) {
        let inaccessibile = self.selezionata_vm().is_some_and(|(_, v)| v.stato == StatoVm::Inaccessibile);
        if !self.vista().scheda(id) || (inaccessibile && id != "dettagli") {
            return;
        }
        let w = self.w();
        // la linguetta accesa la decide lo stato dell'azione, anche quando ci si arriva da un comando
        if let Some(a) = w.finestra.lookup_action("scheda").and_downcast::<gio::SimpleAction>() {
            a.set_state(&id.to_variant());
        }
        let altra = w.schede.visible_child_name().as_deref() != Some(id);
        w.schede.set_visible_child_name(id);
        for ((sid, _, _), (btn, lab)) in SCHEDE.iter().zip(&w.pulsanti_scheda) {
            let attiva = *sid == id;
            if btn.is_active() != attiva {
                btn.set_active(attiva);
            }
            lab.set_visible(attiva);
        }
        if altra {
            self.selezione_cambiata();
        }
    }

    /// Apre la finestra Impostazioni della VM selezionata (ricaricata dal disco).
    fn apri_impostazioni(self: &Rc<Self>, sezione: Option<&str>) {
        let Some(i) = self.selezionata() else { return };
        let Some((percorso, attuale)) = self.vm.borrow().get(i).cloned() else { return };
        let accesso = Accesso::di(attuale.stato);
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
            accesso,
            Globale::carica(),
            sezione,
            Rc::new(move || g.ricarica()),
        );
    }

    /// Cambia la macchina selezionata da un editor rapido dei Dettagli: come le
    /// Impostazioni, a macchina accesa solo quello che si può; il nome nuovo rinomina anche
    /// cartella e file.
    fn modifica_selezionata(self: &Rc<Self>, f: Box<dyn FnOnce(&mut Vm, &mut Globale)>) {
        let Some(i) = self.selezionata() else { return };
        let Some((percorso, attuale)) = self.vm.borrow().get(i).cloned() else { return };
        let accesso = Accesso::di(attuale.stato);
        let mut vm = match crate::config::carica_vm(&percorso) {
            Ok(vm) => vm,
            Err(e) => {
                self.messaggio(gtk::MessageType::Error, &format!("{} ({e})", percorso.display()));
                return;
            }
        };
        let vecchio = vm.nome.clone();
        let mut g = Globale::carica();
        let disco = vm.clone();
        f(&mut vm, &mut g);
        if !accesso.pieno() {
            let foto = |v: &Vm| serde_json::to_string(v).unwrap_or_default();
            vm = caldo::fondi(&disco, &vm, accesso);
            if foto(&vm) == foto(&disco) {
                return self.messaggio(
                    gtk::MessageType::Info,
                    "Questa impostazione si può cambiare solo con la macchina spenta.\n\nSpegni la macchina oppure, se ha uno stato salvato, scartalo.",
                );
            }
        }
        let esito = crate::config::rinomina_vm(&mut g, &percorso, &mut vm, &vecchio)
            .and_then(|nuovo| crate::config::salva_vm(&vm, &nuovo))
            .and_then(|_| g.salva());
        if let Err(e) = esito {
            self.messaggio(
                gtk::MessageType::Error,
                &format!("{}\n\n{e}", tr("Impossibile salvare le impostazioni della macchina virtuale.")),
            );
        } else if accesso.accesa() {
            let mut cartelle = vm.cartelle_condivise.clone();
            cartelle.extend(caldo::cartelle(&vm).into_iter().filter(|c| c.di_passaggio));
            super::impostazioni::applica_subito(Some(self.finestra().upcast()), disco, vm, cartelle, percorso);
        }
        self.ricarica();
    }

    fn mostra_cartella_vm(&self) {
        for (percorso, _) in self.bersagli() {
            let Some(dir) = percorso.parent() else { continue };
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

pub(super) fn contenuto_pulsante(icona: &str, testo: &str) -> gtk::Box {
    let v = gtk::Box::new(gtk::Orientation::Vertical, 1);
    v.append(&icone::immagine(icona, 32));
    v.append(&gtk::Label::new(Some(&tr(testo))));
    v
}

pub(super) fn pulsante_grande(icona: &str, testo: &str, azione: Option<&str>) -> gtk::Button {
    let b = gtk::Button::new();
    b.add_css_class("pulsante-grande");
    b.set_child(Some(&contenuto_pulsante(icona, testo)));
    b.set_tooltip_text(Some(&tr(testo)));
    if let Some(a) = azione {
        b.set_action_name(Some(a));
    }
    b
}

fn separatore() -> gtk::Separator {
    gtk::Separator::new(gtk::Orientation::Vertical)
}

pub(super) fn barra_pulsanti() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    b.add_css_class("barra-pulsanti");
    b
}

/// Cambia solo il gruppo nel file della macchina.
fn cambia_gruppo_vm(percorso: &Path, gruppo: &str) -> std::io::Result<()> {
    let mut vm = config::carica_vm(percorso)?;
    vm.gruppo = gruppo.to_string();
    config::salva_vm(&vm, percorso)
}

/// Una macchina accesa non si può togliere dall'elenco.
fn rimovibile(vm: &Vm) -> bool {
    matches!(vm.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata | StatoVm::Inaccessibile)
}

/// L'immagine delle righe selezionate, una sotto l'altra.
fn immagine_righe(elenco: &gtk::ListBox) -> Option<gtk::gdk::Paintable> {
    let mut righe = elenco.selected_rows();
    righe.sort_by_key(|r| r.index());
    let (mut alto, mut largo) = (0, 0);
    let s = gtk::Snapshot::new();
    for r in &righe {
        // width() e height() non contano i margini interni: la misura intera è quella dell'immagine
        let foto = gtk::WidgetPaintable::new(Some(r)).current_image();
        let (l, a) = (foto.intrinsic_width(), foto.intrinsic_height());
        foto.snapshot(&s, l as f64, a as f64);
        s.translate(&gtk::graphene::Point::new(0.0, a as f32));
        alto += a;
        largo = largo.max(l);
    }
    s.to_paintable(Some(&gtk::graphene::Size::new(largo as f32, alto as f32)))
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

/// Intestazione di un gruppo: freccia, nome in grassetto e, a destra, i
/// contatori dei sottogruppi e delle macchine (visibili solo quando serve).
fn riga_gruppo(percorso: &str, livello: usize, aperto: bool, sottogruppi: usize, macchine: usize) -> (gtk::ListBoxRow, gtk::Box) {
    let riga = gtk::ListBoxRow::new();
    riga.add_css_class("riga-gruppo");
    if livello > 0 {
        riga.add_css_class("sottogruppo");
    }
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    h.set_margin_start(RIENTRO * livello as i32);
    let freccia = gtk::Image::from_icon_name(if aperto { "pan-down-symbolic" } else { "pan-end-symbolic" });
    freccia.add_css_class("freccia-gruppo");
    h.append(&freccia);
    let nome = etichetta_markup(&format!("<b>{}</b>", glib::markup_escape_text(gruppi::nome(percorso))));
    nome.set_hexpand(true);
    nome.set_xalign(0.0);
    nome.set_ellipsize(gtk::pango::EllipsizeMode::End);
    h.append(&nome);
    let contatori = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    contatori.add_css_class("contatori-gruppo");
    for (icona, n) in [("conta-gruppi", sottogruppi), ("conta-macchine", macchine)] {
        if n == 0 {
            continue;
        }
        let img = icone::immagine(icona, 16);
        img.set_widget_name(icona);
        contatori.append(&img);
        contatori.append(&gtk::Label::new(Some(&n.to_string())));
    }
    contatori.set_visible(false);
    h.append(&contatori);
    riga.set_child(Some(&h));
    (riga, contatori)
}

/// Home, in basso finché non si sceglie: «Base» o «Esperto», come VirtualBox.
fn scelta_modalita() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    b.set_margin_start(9);
    b.set_margin_end(10);
    b.set_margin_top(24);
    b.set_margin_bottom(12);
    let testi = gtk::Box::new(gtk::Orientation::Vertical, 12);
    testi.set_hexpand(true);
    let titolo = etichetta(&tr("Scegli la modalità!"));
    titolo.add_css_class("titolo-home");
    testi.append(&titolo);
    for t in [
        "All'inizio Bisarca VM nasconde alcune opzioni e alcuni strumenti e semplifica le procedure guidate.",
        "La <b>modalità di base</b> è per chi non ha bisogno delle funzioni avanzate e preferisce un'interfaccia più semplice e pulita.",
        "La <b>modalità esperta</b> è per chi vuole usare tutte le funzioni di Bisarca VM.",
        "Scegli con i pulsanti a destra. Puoi sempre cambiare idea nelle Preferenze o nelle Impostazioni di una macchina.",
    ] {
        let l = etichetta_markup(&tr(t));
        l.set_wrap(true);
        testi.append(&l);
    }
    b.append(&testi);
    let pulsanti = gtk::Box::new(gtk::Orientation::Vertical, 4);
    pulsanti.set_size_request(200, -1);
    for (t, esperto) in [("Modalità di base", false), ("Modalità esperta", true)] {
        let p = gtk::Button::with_label(&tr(t));
        p.connect_clicked(move |_| super::modalita::imposta(esperto));
        pulsanti.append(&p);
    }
    b.append(&pulsanti);
    b
}

/// La pagina e il riquadro con la scelta della modalità.
fn pagina_home() -> (gtk::Box, gtk::Box) {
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
    // i link «azione:…» eseguono un comando del programma (come in VirtualBox)
    let collega = |l: &gtk::Label| {
        l.connect_activate_link(|l, uri| {
            if let Some(azione) = uri.strip_prefix("azione:") {
                let nome = if matches!(azione, "preferenze" | "importa" | "guida" | "sito") { format!("app.{azione}") } else { format!("win.{azione}") };
                let _ = l.activate_action(&nome, None);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    };
    for (testo, link) in [
        ("Configura Bisarca VM per funzionare con il tuo computer", "azione:preferenze"),
        ("Crea una nuova macchina virtuale (VM)", "azione:nuova"),
        ("Apri una VM Bisarca salvata", "azione:apri"),
        ("Importa una VM da VirtualBox o da formati di virtualizzazione aperti", "azione:importa"),
    ] {
        let l = etichetta_markup(&format!("<a href=\"{link}\">{}</a>", glib::markup_escape_text(&tr(testo))));
        collega(&l);
        testi.append(&super::util::sottolinea_link(&l));
    }
    for riga in [
        "Fai riferimento alla <a href=\"azione:guida\">documentazione di Bisarca VM</a> o premi F1 per assistenza.",
        "Visita il <a href=\"azione:sito\">sito di Bisarca VM</a> per scaricare le nuove versioni, accedere al codice sorgente e altro ancora.",
    ] {
        let l = etichetta_markup(&tr(riga));
        collega(&l);
        testi.append(&super::util::sottolinea_link(&l));
    }
    corpo.append(&testi);
    let illustrazione = icone::immagine("home-illustrazione", 200);
    illustrazione.set_valign(gtk::Align::Start);
    // come VirtualBox 7.2: staccata di ~10 px dal bordo destro, in alto a ~70 px dalla barra
    illustrazione.set_margin_top(91);
    illustrazione.set_margin_end(10);
    corpo.append(&illustrazione);
    pagina.append(&corpo);
    let scelta = scelta_modalita();
    pagina.append(&scelta);
    (pagina, scelta)
}

fn azioni_rete(finestra: &gtk::ApplicationWindow, crea: bool, rimuovi: bool, proprieta: bool) {
    for (nome, si) in [("rete-crea", crea), ("rete-rimuovi", rimuovi), ("rete-proprieta", proprieta)] {
        if let Some(a) = finestra.lookup_action(nome).and_downcast::<gio::SimpleAction>() {
            a.set_enabled(si);
        }
    }
}

/// Lo strumento Rete legge e salva la configurazione attraverso il gestore.
struct CustodeRete(gtk::ApplicationWindow);

impl super::strumento_rete::Custode for CustodeRete {
    fn leggi(&self) -> Globale {
        Globale::carica()
    }

    fn cambia(&self, f: &mut dyn FnMut(&mut Globale)) -> Result<(), String> {
        // si rilegge dal disco: altre finestre possono aver salvato nel frattempo
        let mut g = Globale::carica();
        f(&mut g);
        g.salva().map_err(|e| e.to_string())
    }

    fn finestra(&self) -> gtk::Window {
        self.0.clone().upcast()
    }

    fn azioni(&self, crea: bool, rimuovi: bool) {
        azioni_rete(&self.0, crea, rimuovi, true);
    }
}

fn installa_istantanee(g: &Rc<Gestore>) {
    let con = |f: fn(&Rc<Gestore>)| {
        let d = Rc::downgrade(g);
        move || {
            if let Some(g) = d.upgrade() {
                f(&g);
            }
        }
    };
    let s = &g.w().istantanee;
    s.quando_cambia(Rc::new(con(|g| g.selezione_cambiata())), Rc::new(con(|g| g.ricarica())));
    let win = &g.w().finestra;
    let comandi: [(&str, fn(&Rc<Gestore>)); 4] = [
        ("ist-crea", |g| g.w().istantanee.crea()),
        ("ist-elimina", |g| g.w().istantanee.elimina()),
        ("ist-ripristina", |g| g.w().istantanee.ripristina()),
        ("ist-clona", |g| g.clona(g.w().istantanee.scelta())),
    ];
    for (nome, f) in comandi {
        let a = gio::SimpleAction::new(nome, None);
        let f = con(f);
        a.connect_activate(move |_, _| f());
        a.set_enabled(false);
        win.add_action(&a);
    }
    let a = gio::SimpleAction::new_stateful("ist-proprieta", None, &Globale::carica().istantanee_proprieta.to_variant());
    let s = s.clone();
    a.connect_change_state(move |a, v| {
        if let Some(v) = v {
            a.set_state(v);
            s.mostra_proprieta(v.get().unwrap_or(false));
        }
    });
    a.set_enabled(false);
    win.add_action(&a);
}

fn installa_risorse(g: &Rc<Gestore>) {
    let r = &g.w().risorse;
    let win = &g.w().finestra;
    let d = Rc::downgrade(g);
    r.azione_risorse().connect_activate(move |_, _| {
        if let Some(g) = d.upgrade() {
            g.mostra_strumento("risorse");
            g.batti_risorse();
        }
    });
    let d = Rc::downgrade(g);
    let s = super::risorse::Strumento::nuovo(
        g.w().misure.clone(),
        Box::new(move |uuid| {
            if let Some(g) = d.upgrade() {
                g.mostra_strumento("macchine");
                g.mostra_e_seleziona(vec![Chiave::Vm(uuid.into())]);
                g.mostra_scheda("risorse");
            }
        }),
    );
    r.azioni.iter().chain(&s.azioni).for_each(|a| win.add_action(a));
    g.w().pagine.add_named(&s.radice, Some("risorse"));
    let _ = g.risorse.set(s);
}

fn installa_registri(g: &Rc<Gestore>) {
    let r = &g.w().registri;
    r.azioni.iter().for_each(|a| g.w().finestra.add_action(a));
    let d = Rc::downgrade(g);
    r.sgancia.connect_clicked(move |_| {
        let Some(g) = d.upgrade() else { return };
        let r = &g.w().registri;
        let d = Rc::downgrade(&g);
        let incorpora = move || {
            if let Some(g) = d.upgrade() {
                g.w().finestra.present();
                g.mostra_scheda("registri");
            }
        };
        super::registri::finestra(g.w().finestra.upcast_ref(), r.macchine(), r.aperto(), Some(Box::new(incorpora)));
        g.mostra_scheda("dettagli");
    });
}

fn installa_strumento_rete(g: &Rc<Gestore>) {
    let win = g.w().finestra.clone();
    let s = StrumentoRete::nuovo(Rc::new(CustodeRete(win.clone())));
    let crea = gio::SimpleAction::new("rete-crea", None);
    let rimuovi = gio::SimpleAction::new("rete-rimuovi", None);
    let proprieta = gio::SimpleAction::new_stateful("rete-proprieta", None, &false.to_variant());
    {
        let s = s.clone();
        crea.connect_activate(move |_, _| s.crea());
    }
    {
        let s = s.clone();
        rimuovi.connect_activate(move |_, _| s.rimuovi());
    }
    {
        let s = s.clone();
        proprieta.connect_change_state(move |a, v| {
            if let Some(v) = v {
                a.set_state(v);
                s.proprieta(v.get().unwrap_or(false));
            }
        });
    }
    for a in [&crea, &rimuovi, &proprieta] {
        a.set_enabled(false);
        win.add_action(a);
    }
    let pagina = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let barra = barra_pulsanti();
    barra.append(&pulsante_grande("rete-crea", "Crea", Some("win.rete-crea")));
    barra.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    barra.append(&pulsante_grande("rete-rimuovi", "Rimuovi", Some("win.rete-rimuovi")));
    let p = gtk::ToggleButton::new();
    p.add_css_class("pulsante-grande");
    p.set_child(Some(&contenuto_pulsante("rete-proprieta", "Proprietà")));
    p.set_tooltip_text(Some(&tr("Proprietà")));
    p.set_action_name(Some("win.rete-proprieta"));
    barra.append(&p);
    pagina.append(&barra);
    pagina.append(&s.radice);
    g.w().pagine.add_named(&pagina, Some("rete"));
    let _ = g.rete.set(s);
}

thread_local! {
    /// Il gestore, per la riga di comando (`--startvm`).
    static GESTORE: RefCell<std::rc::Weak<Gestore>> = RefCell::new(std::rc::Weak::new());
}

/// La modalità Base/Esperto è cambiata (da questa o da un'altra finestra).
pub fn modalita_cambiata() {
    let Some(g) = GESTORE.with(|g| g.borrow().upgrade()) else { return };
    let nuova = Globale::carica().modalita;
    if g.glob.borrow().modalita != nuova {
        g.glob.borrow_mut().modalita = nuova;
        g.applica_vista();
        g.selezione_cambiata();
    }
}

/// Mostra il gestore, creandolo se non c'è ancora.
pub fn mostra(app: &gtk::Application) {
    match GESTORE.with(|g| g.borrow().upgrade()) {
        Some(g) => g.finestra().present(),
        None => {
            costruisci(app, true);
        }
    }
}

/// Apre la procedura Importa, con un file già scelto se arriva dalla riga di
/// comando o dal gestore dei file.
pub fn importa_file(app: &gtk::Application, file: Option<PathBuf>) {
    let g = match GESTORE.with(|g| g.borrow().upgrade()) {
        Some(g) => g,
        None => costruisci(app, true),
    };
    let g2 = g.clone();
    super::importa::apri(&g.finestra(), file, Rc::new(move |uuid| g2.ricarica_e_seleziona(&uuid)));
}

/// `bisarca --startvm <uuid o nome>`: avvia la macchina. Con il gestore già
/// aperto la avvia lui; altrimenti il gestore resta nascosto (come
/// VirtualBoxVM, che apre solo la macchina) e il programma finisce quando la
/// macchina si spegne.
pub fn avvia_da_riga(app: &gtk::Application, chiave: &str) {
    let g = match GESTORE.with(|g| g.borrow().upgrade()) {
        Some(g) => g,
        None => costruisci(app, false),
    };
    let chiave_min = chiave.to_lowercase();
    let trovata = {
        let vms = g.vm.borrow();
        vms.iter().find(|(_, v)| v.uuid.to_lowercase() == chiave_min).or_else(|| vms.iter().find(|(_, v)| v.nome == chiave)).cloned()
    };
    match trovata {
        Some((percorso, vm)) => {
            if !matches!(vm.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata) || g.sessioni.borrow().contains_key(&vm.uuid) {
                // già accesa: se è nostra, basta portarla davanti (finestra di QEMU)
                return;
            }
            g.avvia_vm(&percorso, Schermata::Finestra, true);
        }
        None => g.messaggio(gtk::MessageType::Error, &format!("{} «{chiave}».", tr("Non esiste nessuna macchina virtuale registrata con questo nome o UUID:"))),
    }
}

pub fn costruisci(app: &gtk::Application, mostra: bool) -> Rc<Gestore> {
    let g = Rc::new(Gestore {
        glob: RefCell::new(Globale::carica()),
        vm: RefCell::new(Vec::new()),
        sessioni: RefCell::new(HashMap::new()),
        strumento: RefCell::new("home".into()),
        w: std::cell::OnceCell::new(),
        rete: std::cell::OnceCell::new(),
        supporti: std::cell::OnceCell::new(),
        risorse: std::cell::OnceCell::new(),
        estensioni: std::cell::OnceCell::new(),
        sorveglia: std::cell::OnceCell::new(),
        aggiornando: Cell::new(false),
        righe: RefCell::new(Vec::new()),
        contatori: RefCell::new(Vec::new()),
        da_selezionare: RefCell::default(),
        trascinate: RefCell::default(),
        scorri_trascinando: Cell::new(0.0),
        trovate: RefCell::new(Vec::new()),
        trovata: Cell::new(0),
        usb_passati: Default::default(),
        montatori: RefCell::new(HashMap::new()),
        file_visti: Default::default(),
    });

    let finestra = gtk::ApplicationWindow::builder()
        .application(app)
        .title(tr("Bisarca VM Gestore"))
        .default_width(1180)
        .default_height(760)
        .build();
    finestra.add_css_class("bisarca");

    let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let barra_menu = gtk::PopoverMenuBar::from_model(Some(&menu::barra("home", &menu::Selezione::Niente, g.vista())));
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
    let (home, scelta_modalita) = pagina_home();
    pagine.add_named(&home, Some("home"));

    let macchine = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let barra = barra_pulsanti();
    let btn_macchine: Vec<gtk::Widget> = vec![pulsante_grande("nuova", "Nuova", Some("win.nuova")).upcast(), pulsante_grande("apri", "Apri", Some("win.apri")).upcast()];
    let ist_proprieta = gtk::ToggleButton::new();
    ist_proprieta.add_css_class("pulsante-grande");
    ist_proprieta.set_child(Some(&contenuto_pulsante("istantanea-proprieta", "Proprietà")));
    ist_proprieta.set_tooltip_text(Some(&tr("Proprietà")));
    ist_proprieta.set_action_name(Some("win.ist-proprieta"));
    let btn_istantanee: Vec<gtk::Widget> = vec![
        pulsante_grande("istantanea-crea", "Crea", Some("win.ist-crea")).upcast(),
        pulsante_grande("istantanea-elimina", "Elimina", Some("win.ist-elimina")).upcast(),
        pulsante_grande("istantanea-ripristina", "Ripristina", Some("win.ist-ripristina")).upcast(),
        ist_proprieta.upcast(),
    ];
    let btn_ist_clona = pulsante_grande("clona", "Clona", Some("win.ist-clona"));
    let btn_registri = super::registri::pulsanti();
    let btn_risorse = super::risorse::pulsanti();
    btn_macchine.iter().chain(&btn_istantanee).chain(&btn_registri).chain(&btn_risorse).for_each(|b| barra.append(b));
    barra.append(&btn_ist_clona);
    barra.append(&separatore());
    let btn_impostazioni = pulsante_grande("impostazioni", "Impostazioni", Some("win.impostazioni"));
    barra.append(&btn_impostazioni);
    let btn_impostazioni_w = btn_impostazioni.clone();
    let btn_scarta = pulsante_grande("scarta", "Scarta", Some("win.scarta"));
    barra.append(&btn_scarta);
    let btn_aggiorna = pulsante_grande("pref-aggiornamento", "Aggiorna", Some("win.aggiorna"));
    btn_aggiorna.set_visible(false);
    barra.append(&btn_aggiorna);
    let btn_avvia = pulsante_grande("avvia", "Avvia", Some("win.avvia-normale"));
    barra.append(&btn_avvia);
    let btn_avvia_menu = gtk::MenuButton::new();
    btn_avvia_menu.add_css_class("freccia");
    btn_avvia_menu.set_icon_name("pan-down-symbolic");
    btn_avvia_menu.set_valign(gtk::Align::Center);
    let menu_avvia = gio::Menu::new();
    menu_avvia.append_item(&icone_menu::voce(&tr("Avvio normale"), "win.avvia::normale"));
    menu_avvia.append_item(&icone_menu::voce(&tr("Avvio senza interfaccia"), "win.avvia::senza-interfaccia"));
    menu_avvia.append_item(&icone_menu::voce(&tr("Avvio sganciabile"), "win.avvia::sganciabile"));
    btn_avvia_menu.set_menu_model(Some(&menu_avvia));
    barra.append(&btn_avvia_menu);
    macchine.append(&barra);

    let divisore = gtk::Paned::new(gtk::Orientation::Horizontal);
    divisore.set_vexpand(true);
    divisore.set_position(630);
    let elenco = gtk::ListBox::new();
    elenco.add_css_class("elenco-macchine");
    elenco.set_selection_mode(gtk::SelectionMode::Multiple);
    // tasto destro su una macchina: la seleziona (se non lo è già) e apre il menu della macchina
    // (sull'area vuota niente, come in VirtualBox)
    {
        let clic = gtk::GestureClick::new();
        clic.set_button(3);
        let el = elenco.clone();
        let debole = Rc::downgrade(&g);
        clic.connect_pressed(move |gesto, _, x, y| {
            let Some(riga) = el.row_at_y(y as i32) else { return };
            let Some(gestore) = debole.upgrade() else { return };
            gesto.set_state(gtk::EventSequenceState::Claimed);
            if !riga.is_selected() {
                gestore.seleziona_riga(Some(&riga));
            }
            // agganciato alla finestra (non all'elenco, che può essere basso):
            // così il menu ha tutto lo spazio della finestra
            let Some(radice) = el.root() else { return };
            let radice: gtk::Widget = radice.upcast();
            let (rx, ry) = el.translate_coordinates(&radice, x, y).unwrap_or((x, y));
            icone_menu::contestuale(&radice, rx, ry, &gestore.menu_contestuale());
        });
        elenco.add_controller(clic);
    }
    let scorri_elenco = gtk::ScrolledWindow::new();
    scorri_elenco.set_hscrollbar_policy(gtk::PolicyType::Never);
    scorri_elenco.add_css_class("contenitore-elenco");
    let contenitore_elenco = gtk::Box::new(gtk::Orientation::Vertical, 0);
    contenitore_elenco.append(&elenco);
    scorri_elenco.set_child(Some(&contenitore_elenco));
    scorri_elenco.set_vexpand(true);
    let sinistra = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sinistra.append(&scorri_elenco);
    // barra «Cerca» (Ctrl+F) in fondo all'elenco, come VirtualBox 7.2
    let barra_cerca = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    barra_cerca.add_css_class("barra-cerca");
    let chiudi_cerca = gtk::Button::new();
    chiudi_cerca.set_child(Some(&icone::immagine("cerca-chiudi", 16)));
    chiudi_cerca.set_tooltip_text(Some(&tr("Chiudi la ricerca")));
    chiudi_cerca.add_css_class("flat");
    let campo_cerca = gtk::Entry::new();
    campo_cerca.set_hexpand(true);
    let conta_cerca = gtk::Label::new(None);
    conta_cerca.add_css_class("conta-cerca");
    let sovrapposto = gtk::Overlay::new();
    sovrapposto.set_child(Some(&campo_cerca));
    conta_cerca.set_halign(gtk::Align::End);
    conta_cerca.set_margin_end(8);
    conta_cerca.set_can_target(false);
    sovrapposto.add_overlay(&conta_cerca);
    sovrapposto.set_hexpand(true);
    let precedente = gtk::Button::new();
    precedente.set_child(Some(&icone::immagine("cerca-precedente", 16)));
    precedente.set_tooltip_text(Some(&tr("Vai alla corrispondenza precedente")));
    precedente.add_css_class("flat");
    let successivo = gtk::Button::new();
    successivo.set_child(Some(&icone::immagine("cerca-successivo", 16)));
    successivo.set_tooltip_text(Some(&tr("Vai alla corrispondenza successiva")));
    successivo.add_css_class("flat");
    barra_cerca.append(&chiudi_cerca);
    barra_cerca.append(&sovrapposto);
    barra_cerca.append(&precedente);
    barra_cerca.append(&successivo);
    barra_cerca.set_visible(false);
    sinistra.append(&barra_cerca);
    divisore.set_start_child(Some(&sinistra));
    divisore.set_resize_start_child(false);
    divisore.set_shrink_start_child(false);

    let destra = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let barra_schede = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    barra_schede.add_css_class("schede-vm");
    let schede = gtk::Stack::new();
    schede.set_vexpand(true);
    let contenuto_dettagli = gtk::Box::new(gtk::Orientation::Vertical, 0);
    contenuto_dettagli.set_vexpand(true);
    let gestore_file = super::gestore_file::GestoreFile::nuovo();
    let istantanee = super::istantanee::Scheda::nuova();
    let registri = super::registri::Registri::nuovo();
    let misure = Rc::<super::risorse::Misure>::default();
    let risorse = super::risorse::Scheda::nuova(misure.clone());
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
        let pagina: gtk::Widget = match *id {
            "dettagli" => contenuto_dettagli.clone().upcast(),
            "istantanee" => istantanee.radice.clone().upcast(),
            "registri" => registri.radice.clone().upcast(),
            "risorse" => risorse.radice.clone().upcast(),
            _ => gestore_file.radice.clone().upcast(),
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
        scelta_modalita,
        finestra: finestra.clone(),
        barra_menu,
        pagine,
        strumenti: strumenti.clone(),
        etichette_strumenti,
        elenco: elenco.clone(),
        contenuto_dettagli,
        schede,
        gestore_file,
        istantanee,
        registri,
        btn_registri,
        risorse,
        btn_risorse,
        misure,
        btn_macchine,
        btn_istantanee,
        btn_ist_clona,
        pulsanti_scheda,
        btn_avvia,
        btn_avvia_menu,
        btn_impostazioni: btn_impostazioni_w,
        btn_scarta,
        btn_aggiorna,
        barra_cerca: barra_cerca.clone(),
        campo_cerca: campo_cerca.clone(),
        conta_cerca,
    });
    super::util::proteggi_campo(&campo_cerca);
    {
        let g = g.clone();
        campo_cerca.connect_changed(move |_| g.cerca_cambiata());
    }
    {
        let g = g.clone();
        campo_cerca.connect_activate(move |_| g.vai_a_trovata(1));
    }
    {
        let g = g.clone();
        successivo.connect_clicked(move |_| g.vai_a_trovata(1));
    }
    {
        let g = g.clone();
        precedente.connect_clicked(move |_| g.vai_a_trovata(-1));
    }
    {
        let g = g.clone();
        chiudi_cerca.connect_clicked(move |_| g.chiudi_cerca());
    }
    {
        let tasti = gtk::EventControllerKey::new();
        let g = g.clone();
        tasti.connect_key_pressed(move |_, tasto, _, _| {
            if tasto == gtk::gdk::Key::Escape {
                g.chiudi_cerca();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        campo_cerca.add_controller(tasti);
    }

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
        // Ctrl+clic sull'unica riga selezionata: come VirtualBox, resta selezionata
        let ultima = Cell::new(0);
        elenco.connect_selected_rows_changed(move |el| {
            if g.aggiornando.get() {
                return;
            }
            match el.selected_rows().first() {
                Some(r) => {
                    ultima.set(r.index());
                    g.selezione_cambiata();
                }
                None => el.select_row(el.row_at_index(ultima.get()).as_ref()),
            }
        });
    }
    {
        // doppio clic su una VM = Avvia, come in VirtualBox (GTK attiva al clic singolo se non lo si toglie)
        elenco.set_activate_on_single_click(false);
        let g2 = g.clone();
        elenco.connect_row_activated(move |_, riga| {
            // doppio clic su un gruppo = apri/chiudi, come in VirtualBox
            let voce = g2.righe.borrow().get(riga.index() as usize).cloned();
            match voce {
                Some(Voce::Gruppo { percorso, aperto, .. }) => g2.apri_chiudi(&percorso, !aperto),
                _ => {
                    let _ = WidgetExt::activate_action(&g2.w().finestra, "win.avvia-normale", None);
                }
            }
        });
    }
    {
        // clic sulla freccia di un gruppo
        let clic = gtk::GestureClick::new();
        clic.set_button(1);
        // la riga si seleziona già quando si preme, come in VirtualBox
        let (g2, el) = (g.clone(), elenco.clone());
        clic.connect_pressed(move |gesto, _, _, y| {
            let con_tasti = gesto.current_event_state().intersects(gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK);
            if let Some(riga) = el.row_at_y(y as i32).filter(|r| !con_tasti && !r.is_selected()) {
                g2.seleziona_riga(Some(&riga));
            }
        });
        let (g2, el) = (g.clone(), elenco.clone());
        clic.connect_released(move |gesto, n, x, y| {
            let con_tasti = gesto.current_event_state().intersects(gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK);
            if n != 1 || con_tasti {
                return;
            }
            let Some(riga) = el.row_at_y(y as i32) else { return };
            let voce = g2.righe.borrow().get(riga.index() as usize).cloned();
            if let Some(Voce::Gruppo { percorso, livello, aperto, .. }) = voce {
                let fine_freccia = 14.0 + (RIENTRO * livello as i32) as f64 + 22.0;
                if x < fine_freccia {
                    g2.apri_chiudi(&percorso, !aperto);
                }
            }
        });
        elenco.add_controller(clic);
    }
    {
        // → apre il gruppo, ← lo chiude o risale al gruppo che contiene la riga
        let tasti = gtk::EventControllerKey::new();
        let g2 = g.clone();
        tasti.connect_key_pressed(move |_, tasto, _, _| {
            let voce = g2.voce_selezionata();
            match (tasto, voce) {
                (gtk::gdk::Key::Right, Some(Voce::Gruppo { percorso, aperto: false, .. })) => g2.apri_chiudi(&percorso, true),
                (gtk::gdk::Key::Left, Some(Voce::Gruppo { percorso, aperto: true, .. })) => g2.apri_chiudi(&percorso, false),
                (gtk::gdk::Key::Left, Some(v)) => {
                    let padre = match v {
                        Voce::Gruppo { percorso, .. } => gruppi::genitore(&percorso),
                        Voce::Macchina { indice, .. } => g2.gruppi_vm()[indice].clone(),
                    };
                    if padre == "/" {
                        return glib::Propagation::Proceed;
                    }
                    if let Some(i) = g2.posizione(&Chiave::Gruppo(padre)) {
                        g2.seleziona_riga(g2.w().elenco.row_at_index(i as i32).as_ref());
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        elenco.add_controller(tasti);
    }

    g.installa_trascinamento(&scorri_elenco);
    installa_azioni(&g);
    // le voci di un menu nascono quando ci sono le loro azioni
    if let Some(p) = g.w().btn_avvia_menu.popover() {
        icone_menu::vesti(&p);
    }
    installa_strumento_rete(&g);
    {
        let d = Rc::downgrade(&g);
        let s = StrumentoSupporti::nuovo(&g.w().finestra, Rc::new(move || {
            if let Some(g) = d.upgrade() {
                g.ricarica();
            }
        }));
        g.w().pagine.add_named(&s.radice, Some("supporti"));
        let _ = g.supporti.set(s);
    }
    installa_istantanee(&g);
    installa_registri(&g);
    installa_risorse(&g);
    {
        let e = super::strumento_estensioni::Estensioni::nuovo();
        e.azioni.iter().for_each(|a| g.w().finestra.add_action(a));
        g.w().pagine.add_named(&e.radice, Some("estensioni"));
        g.w().pagine.add_named(&super::strumento_estensioni::pagina_cloud(), Some("cloud"));
        let _ = g.estensioni.set(e);
    }
    g.ricarica();
    g.ricollega_sessioni();
    {
        // Ogni secondo: VM uscite, in pausa, riprese (anche dalla finestra di QEMU).
        let debole = Rc::downgrade(&g);
        glib::timeout_add_local(std::time::Duration::from_millis(1000), move || match debole.upgrade() {
            Some(g) => {
                g.controlla_sessioni();
                g.batti_risorse();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }
    // All'avvio VirtualBox mostra "Macchine" se ci sono VM, altrimenti "Home".
    let iniziale = if g.vm.borrow().is_empty() { "home" } else { "macchine" };
    g.mostra_strumento(iniziale);
    g.mostra_scheda("dettagli");
    GESTORE.with(|x| *x.borrow_mut() = Rc::downgrade(&g));
    // le finestre delle macchine sono altri processi: anche da lì si apre Preferenze
    if let Ok(m) = config::file_globale().monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
        m.connect_changed(|_, _, _, _| modalita_cambiata());
        let _ = g.sorveglia.set(m);
    }
    if mostra {
        super::aggiornamenti::periodico(finestra.upcast_ref());
        finestra.present();
    }
    g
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
            if let Some(id) = p.and_then(|v| v.get::<String>()).filter(|id| g.vista().scheda(id)) {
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
                // come VirtualBox: con un gruppo selezionato la macchina nasce lì
                let gruppo = g2.gruppo_selezionato();
                super::nuova_vm::apri(
                    &g2.finestra(),
                    Rc::new(move |uuid| {
                        if let Some(gr) = &gruppo {
                            g3.metti_nel_gruppo(&uuid, gr);
                        }
                        g3.ricarica_e_seleziona(&uuid);
                        // come VirtualBox: con l'installazione non presidiata la macchina parte subito
                        let da_installare = g3.vm.borrow().iter().find(|(_, v)| v.uuid == uuid).filter(|(_, v)| v.non_presidiata.is_some()).map(|(p, _)| p.clone());
                        if let Some(p) = da_installare {
                            g3.avvia_vm(&p, Schermata::Finestra, false);
                        }
                    }),
                );
            }),
        );
    }
    {
        let g = g.clone();
        semplice("nuovo-gruppo", Box::new(move || g.nuovo_gruppo()));
    }
    {
        let g = g.clone();
        semplice("rinomina-gruppo", Box::new(move || g.rinomina_gruppo()));
    }
    {
        let g = g.clone();
        semplice("separa-gruppo", Box::new(move || g.separa_gruppo()));
    }
    let sposta_gruppo = gio::SimpleAction::new("sposta-in-gruppo", Some(glib::VariantTy::STRING));
    {
        let g = g.clone();
        sposta_gruppo.connect_activate(move |_, p| {
            let Some(dest) = p.and_then(|v| v.get::<String>()) else { return };
            g.sposta_in_gruppo(&dest);
        });
    }
    win.add_action(&sposta_gruppo);
    {
        let g = g.clone();
        semplice("ordina", Box::new(move || g.ordina()));
    }
    {
        let g = g.clone();
        semplice("cerca", Box::new(move || g.apri_cerca()));
    }
    {
        let g = g.clone();
        semplice("scorciatoia", Box::new(move || g.crea_scorciatoie()));
    }

    // editor rapidi dei Dettagli: la modifica si salva come dalle Impostazioni
    {
        let g = g.clone();
        dettagli::imposta_modifica(Rc::new(move |f| g.modifica_selezionata(f)));
    }

    // clic sul titolo di una sezione nei Dettagli
    let sezione = gio::SimpleAction::new("impostazioni-sezione", Some(glib::VariantTy::STRING));
    {
        let g = g.clone();
        sezione.connect_activate(move |_, p| {
            let id = p.and_then(|v| v.get::<String>()).unwrap_or_default();
            g.apri_impostazioni(Some(&id));
        });
    }
    win.add_action(&sezione);

    let avvia = gio::SimpleAction::new("avvia", Some(glib::VariantTy::STRING));
    {
        let g = g.clone();
        avvia.connect_activate(move |_, p| {
            let modo = p.and_then(|v| v.get::<String>()).unwrap_or_default();
            // "sganciabile" funziona come "senza interfaccia" finché non c'è la finestra della VM (tappa 2)
            let schermata = if modo == "normale" { Schermata::Finestra } else { Schermata::Nessuna };
            g.avvia_selezionata(schermata);
        });
    }
    win.add_action(&avvia);
    {
        let g = g.clone();
        semplice("avvia-normale", Box::new(move || g.avvia_selezionata(Schermata::Finestra)));
    }
    {
        let g = g.clone();
        semplice("pausa", Box::new(move || g.pausa()));
    }
    {
        let g = g.clone();
        semplice("rimuovi", Box::new(move || g.rimuovi()));
    }
    {
        let g = g.clone();
        semplice("clona", Box::new(move || g.clona(None)));
    }
    {
        let g = g.clone();
        semplice("sposta", Box::new(move || g.sposta()));
    }
    {
        let g = g.clone();
        semplice("apri", Box::new(move || g.apri()));
    }
    {
        let g = g.clone();
        semplice("reset", Box::new(move || g.chiedi("Vuoi davvero reimpostare la macchina virtuale?\n\nLe applicazioni aperte e i dati non salvati della macchina andranno persi.", "Reset", "system_reset", "confirmResetMachine")));
    }
    {
        let g = g.clone();
        semplice("spegnimento-acpi", Box::new(move || g.chiedi("Vuoi inviare il segnale di arresto ACPI alla macchina virtuale?", "Spegnimento ACPI", "system_powerdown", "confirmACPIShutdownMachine")));
    }
    {
        let g = g.clone();
        semplice("spegni", Box::new(move || g.chiedi("Vuoi davvero spegnere la macchina virtuale?\n\nÈ come staccare la spina: i dati non salvati della macchina andranno persi.", "Spegni", "quit", "confirmPowerOffMachine")));
    }
    {
        let g = g.clone();
        semplice("salva-stato", Box::new(move || g.salva_stato()));
    }
    {
        let g = g.clone();
        semplice("scarta", Box::new(move || g.scarta_stato()));
    }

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

/// Indirizzi del progetto (menu Aiuto, Home, Informazioni).
pub const SITO: &str = "https://redrider21.github.io/bisarca-vm/";
pub const SITO_GUIDA: &str = "https://redrider21.github.io/bisarca-vm/guida.html";
const SITO_BUG: &str = "https://github.com/RedRider21/bisarca-vm/issues";
const SITO_DISCUSSIONI: &str = "https://github.com/RedRider21/bisarca-vm/discussions";

/// Apre un indirizzo nel browser predefinito (Linux e Windows).
fn apri_indirizzo(finestra: Option<&gtk::Window>, uri: &str) {
    if let Err(e) = gio::AppInfo::launch_default_for_uri(uri, None::<&gio::AppLaunchContext>) {
        let d = gtk::MessageDialog::new(finestra, gtk::DialogFlags::MODAL, gtk::MessageType::Error, gtk::ButtonsType::Ok, &format!("{} {uri}\n\n{e}", tr("Impossibile aprire")));
        d.connect_response(|d, _| d.close());
        d.present();
    }
}

/// Aiuto → Contenuto (F1): la guida che sta accanto al programma (zip
/// portatile: guida.html), così funziona anche senza Internet; altrimenti
/// quella in linea.
fn indirizzo_guida() -> String {
    let vicino = crate::motore::bisarca().ok().and_then(|e| e.parent().map(|p| p.join("guida.html")));
    // in sviluppo: target/release/bisarca → docs/guida.html del progetto
    let progetto = crate::motore::bisarca().ok().and_then(|e| e.ancestors().nth(3).map(|p| p.join("docs/guida.html")));
    for f in [vicino, progetto].into_iter().flatten() {
        if f.is_file() {
            return gio::File::for_path(&f).uri().to_string();
        }
    }
    SITO_GUIDA.to_string()
}

/// Pulsante Aiuto di una finestra: la guida aperta sul suo argomento
/// (l'`id` di un titolo di docs/guida.html), come VirtualBox.
pub fn apri_guida(finestra: &gtk::Window, argomento: &str) {
    apri_indirizzo(Some(finestra), &format!("{}#{argomento}", indirizzo_guida()));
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
                .website(SITO)
                .website_label(tr("Sito web di Bisarca VM"))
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

    let importa = gio::SimpleAction::new("importa", None);
    {
        let app = app.clone();
        importa.connect_activate(move |_, _| importa_file(&app, None));
    }
    app.add_action(&importa);

    let esporta = gio::SimpleAction::new("esporta", None);
    esporta.connect_activate(|_, _| {
        let Some(g) = GESTORE.with(|g| g.borrow().upgrade()) else { return };
        let scelte: Vec<String> = g.selezionata_vm().map(|(_, vm)| vm.uuid).into_iter().collect();
        super::esporta::apri(&g.finestra(), &scelte);
    });
    app.add_action(&esporta);

    let ripristina = gio::SimpleAction::new("ripristina-avvisi", None);
    {
        let app = app.clone();
        ripristina.connect_activate(move |_, _| super::avvisi::ripristina_tutti(finestra_attiva(&app).as_ref()));
    }
    app.add_action(&ripristina);

    let agg = gio::SimpleAction::new("aggiornamenti", None);
    {
        let app = app.clone();
        agg.connect_activate(move |_, _| super::aggiornamenti::controlla(finestra_attiva(&app)));
    }
    app.add_action(&agg);

    // Aiuto: guida, documentazione in linea, sito, segnalazioni, discussioni
    for (nome, indirizzo) in [
        ("guida", None),
        ("documentazione", Some(SITO_GUIDA)),
        ("sito", Some(SITO)),
        ("bug", Some(SITO_BUG)),
        ("discussioni", Some(SITO_DISCUSSIONI)),
    ] {
        let a = gio::SimpleAction::new(nome, None);
        let app2 = app.clone();
        a.connect_activate(move |_, _| {
            let uri = indirizzo.map(str::to_string).unwrap_or_else(indirizzo_guida);
            apri_indirizzo(finestra_attiva(&app2).as_ref(), &uri);
        });
        app.add_action(&a);
    }

    // File → Preferenze (Ctrl+G)
    let pref = gio::SimpleAction::new("preferenze", None);
    {
        let app2 = app.clone();
        pref.connect_activate(move |_, _| {
            let padre = finestra_attiva(&app2);
            super::preferenze::apri(&app2, padre.as_ref(), None, Rc::new(|| {}));
        });
    }
    app.add_action(&pref);

    // Scorciatoie da tastiera: quelle di VirtualBox 7.2 (File → Preferenze →
    // Input) o quelle scelte dall'utente; caratteri ridimensionati.
    super::preferenze::applica_all_avvio(app);
}

// ------------------------------------------------------------------ esecuzione

impl Gestore {
    fn messaggio(&self, tipo: gtk::MessageType, testo: &str) {
        let d = gtk::MessageDialog::new(Some(&self.finestra()), gtk::DialogFlags::MODAL, tipo, gtk::ButtonsType::Ok, &tr(testo));
        d.connect_response(|d, _| d.close());
        d.present();
    }

    /// Macchina → Sposta: scelta della cartella di destinazione, poi
    /// spostamento in un thread con la barra di avanzamento.
    fn sposta(self: &Rc<Self>) {
        let Some((percorso, vm)) = self.selezionata_vm() else { return };
        if !matches!(vm.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata) {
            self.messaggio(gtk::MessageType::Info, "La macchina deve essere spenta per spostarla.");
            return;
        }
        let fc = gtk::FileChooserNative::new(
            Some(&tr("Seleziona una cartella di destinazione per spostare la macchina virtuale selezionata")),
            Some(&self.finestra()),
            gtk::FileChooserAction::SelectFolder,
            Some(&tr("_Scegli")),
            Some(&tr("_Annulla")),
        );
        if let Some(sopra) = percorso.parent().and_then(|d| d.parent()) {
            let _ = fc.set_current_folder(Some(&gio::File::for_path(sopra)));
        }
        let tieni = Rc::new(RefCell::new(None::<gtk::FileChooserNative>));
        let (t2, g) = (tieni.clone(), self.clone());
        fc.connect_response(move |fc, r| {
            let scelta = if r == gtk::ResponseType::Accept { fc.file().and_then(|f| f.path()) } else { None };
            t2.borrow_mut().take();
            let Some(dest) = scelta else { return };
            if let Err(e) = crate::spostamento::verifica(&vm, &percorso, &dest) {
                g.messaggio(gtk::MessageType::Error, &e);
                return;
            }
            g.esegui_spostamento(percorso.clone(), vm.clone(), dest);
        });
        fc.show();
        *tieni.borrow_mut() = Some(fc);
    }

    fn esegui_spostamento(self: &Rc<Self>, percorso: PathBuf, vm: Vm, dest: PathBuf) {
        let attesa = gtk::Window::builder()
            .title(tr("Sposta macchina virtuale"))
            .transient_for(&self.finestra())
            .modal(true)
            .deletable(false)
            .resizable(false)
            .default_width(420)
            .build();
        attesa.add_css_class("bisarca");
        let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
        b.set_margin_top(16);
        b.set_margin_bottom(16);
        b.set_margin_start(16);
        b.set_margin_end(16);
        let testo = gtk::Label::new(Some(&format!("{} «{}»...", tr("Spostamento della macchina virtuale"), vm.nome)));
        testo.set_xalign(0.0);
        let barra = gtk::ProgressBar::new();
        b.append(&testo);
        b.append(&barra);
        attesa.set_child(Some(&b));
        attesa.present();
        let avanzamento = std::sync::Arc::new(std::sync::Mutex::new(0.0f64));
        {
            let (a, barra, w) = (avanzamento.clone(), barra.clone(), attesa.downgrade());
            glib::timeout_add_local(std::time::Duration::from_millis(150), move || {
                let Some(_) = w.upgrade() else { return glib::ControlFlow::Break };
                barra.set_fraction(*a.lock().unwrap());
                glib::ControlFlow::Continue
            });
        }
        let g = self.clone();
        glib::spawn_future_local(async move {
            let a = avanzamento.clone();
            let r = gio::spawn_blocking(move || {
                let mut glob = Globale::carica();
                let r = crate::spostamento::sposta(&mut glob, &percorso, &dest, &move |x| *a.lock().unwrap() = x);
                // il registro va salvato anche se qualche percorso non si è aggiornato
                let salvato = glob.salva().map_err(|e| e.to_string());
                r.and_then(|p| salvato.map(|_| p))
            })
            .await
            .unwrap_or_else(|_| Err("errore interno".into()));
            attesa.close();
            g.ricarica_e_seleziona(&vm.uuid);
            if let Err(e) = r {
                g.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile spostare la macchina virtuale.")));
            }
        });
    }

    /// Macchina → Clona (Ctrl+O).
    fn clona(self: &Rc<Self>, istantanea: Option<String>) {
        let Some((percorso, vm)) = self.selezionata_vm() else { return };
        let g = self.clone();
        super::clona::apri(&self.finestra(), percorso, vm, istantanea, Rc::new(move |uuid| g.ricarica_e_seleziona(&uuid)));
    }

    /// La scheda «Gestore file» segue la macchina scelta e il suo stato.
    fn aggiorna_gestore_file(&self) {
        let m = self.selezionata_vm().map(|(_, vm)| {
            let accesa = matches!(vm.stato, StatoVm::InEsecuzione | StatoVm::InPausa);
            let qga = crate::esecuzione::cartella_run(&vm.uuid).join("qga.sock");
            (vm.uuid, accesa.then_some(qga))
        });
        self.w().gestore_file.imposta_macchina(m);
    }

    fn selezionata_vm(&self) -> Option<(PathBuf, Vm)> {
        let i = self.selezionata()?;
        self.vm.borrow().get(i).cloned()
    }

    /// Scrive il nuovo stato nel file della VM e aggiorna elenco e dettagli.
    fn imposta_stato(&self, percorso: &Path, stato: StatoVm) {
        if let Ok(mut vm) = config::carica_vm(percorso) {
            if vm.stato != stato {
                // da accesa scrive sui dischi: non è più com'era nell'istantanea
                vm.dischi_modificati |= vm.istantanee.is_some() && stato == StatoVm::InEsecuzione;
                vm.stato = stato;
                let _ = config::salva_vm(&vm, percorso);
                self.ricarica();
            }
        }
    }

    /// All'apertura: VM lasciate accese → ricollegate; VM "accese" il cui QEMU non c'è più → Interrotta.
    fn ricollega_sessioni(&self) {
        let vms = self.vm.borrow().clone();
        for (percorso, vm) in vms {
            if matches!(vm.stato, StatoVm::InEsecuzione | StatoVm::InPausa) {
                match esecuzione::ricollega(&vm, &percorso) {
                    Some(s) => {
                        self.sessioni.borrow_mut().insert(vm.uuid.clone(), s);
                    }
                    None => self.imposta_stato(&percorso, StatoVm::Interrotta),
                }
            }
        }
    }

    /// Con un gruppo selezionato si avviano tutte le sue macchine ferme.
    fn avvia_selezionata(self: &Rc<Self>, schermata: Schermata) {
        let avviabile = |vm: &Vm| matches!(vm.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata);
        let bersagli = self.bersagli();
        let nomi: Vec<String> = bersagli.iter().filter(|(_, v)| avviabile(v)).map(|(_, v)| v.nome.clone()).collect();
        if nomi.len() < 2 {
            return self.avvia_tutte(bersagli, schermata);
        }
        let testo = format!(
            "{}\n\n<b>{}</b>\n\n{}",
            tr("Stai per avviare tutte le seguenti macchine virtuali:"),
            glib::markup_escape_text(&nomi.join(", ")),
            tr("Questa operazione potrebbe richiedere del tempo e consumare molte risorse del computer. Vuoi continuare?")
        );
        let g = self.clone();
        super::avvisi::conferma(&self.finestra(), "confirmStartMultipleMachines", &testo, "Annulla", "Avvia", move |si| {
            if si {
                g.avvia_tutte(bersagli, schermata);
            }
        });
    }

    fn avvia_tutte(self: &Rc<Self>, bersagli: Vec<(PathBuf, Vm)>, schermata: Schermata) {
        for (percorso, vm) in bersagli {
            if matches!(vm.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Salvata) {
                self.avvia_vm(&percorso, schermata, true);
            } else if schermata == Schermata::Finestra && esecuzione::finestra_apribile(&vm.uuid) {
                esecuzione::apri_finestra(&percorso);
            }
        }
    }

    /// Mette nel gruppo la macchina appena creata o aperta (registrata ma
    /// forse non ancora nell'elenco).
    fn metti_nel_gruppo(&self, uuid: &str, gruppo: &str) {
        let Some(percorso) = Globale::carica().macchine.into_iter().find(|m| m.uuid == uuid).map(|m| m.percorso) else { return };
        let esito = config::carica_vm(&percorso).and_then(|mut vm| {
            vm.gruppo = gruppi::normalizza(gruppo);
            config::salva_vm(&vm, &percorso)
        });
        if let Err(e) = esito {
            eprintln!("bisarca: impossibile mettere la macchina nel gruppo: {e}");
        }
    }

    /// Avvia la VM del file `percorso`. `chiedi` = domandare se ripetere
    /// un'installazione non presidiata rimasta a metà.
    fn avvia_vm(self: &Rc<Self>, percorso: &Path, schermata: Schermata, chiedi: bool) {
        self.avvia_vm_con(percorso, schermata, chiedi, None);
    }

    /// `chiavi` = password dei dischi cifrati, già verificate (None = da chiedere).
    fn avvia_vm_con(self: &Rc<Self>, percorso: &Path, schermata: Schermata, chiedi: bool, chiavi: Option<crate::cifratura::Chiavi>) {
        let percorso = percorso.to_path_buf();
        let vm = match config::carica_vm(&percorso) {
            Ok(v) => v,
            Err(e) => return self.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", percorso.display())),
        };
        if self.sessioni.borrow().contains_key(&vm.uuid) {
            return;
        }
        if chiedi && vm.non_presidiata.is_some() && vm.stato != StatoVm::Salvata && crate::non_presidiata::gia_avviata(&percorso) {
            let d = gtk::MessageDialog::new(Some(&self.finestra()), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, "");
            d.set_markup(&format!(
                "{} <b>{}</b> {}\n\n{}",
                glib::markup_escape_text(&tr("L'installazione non presidiata di")),
                glib::markup_escape_text(&vm.nome),
                glib::markup_escape_text(&tr("era già partita ma non risulta conclusa.")),
                glib::markup_escape_text(&tr("Se la ripeti, il disco della macchina viene cancellato e il sistema reinstallato da capo. Se il sistema è già installato, avvia la macchina senza ripeterla."))
            ));
            d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
            d.add_button(&tr("Avvia senza ripetere"), gtk::ResponseType::Other(1));
            d.add_button(&tr("Ripeti l'installazione"), gtk::ResponseType::Other(2));
            d.set_default_response(gtk::ResponseType::Other(1));
            let g = self.clone();
            d.connect_response(move |d, r| {
                d.close();
                match r {
                    gtk::ResponseType::Other(1) => {
                        if let Err(e) = crate::non_presidiata::concludi(&percorso) {
                            return g.messaggio(gtk::MessageType::Error, &e);
                        }
                        g.ricarica();
                        g.avvia_vm(&percorso, schermata, false);
                    }
                    gtk::ResponseType::Other(2) => g.avvia_vm(&percorso, schermata, false),
                    _ => {}
                }
            });
            d.present();
            return;
        }
        if crate::rete_host::versione_richiesta(&vm.rete).is_some_and(crate::rete_host::permesso_mancante) {
            return self.chiedi_permesso_rete(percorso, schermata);
        }
        // come esecuzione::avvia: conta il file, non l'etichetta
        let ripristino = esecuzione::file_stato(&percorso).exists();
        let cifrati = crate::cifratura::cifrati(&vm);
        if chiavi.is_none() && !cifrati.is_empty() {
            let g = self.clone();
            return super::password::chiedi(&self.finestra(), &vm.nome, cifrati, move |c| g.avvia_vm_con(&percorso, schermata, false, Some(c)));
        }
        let mut chiavi = chiavi.unwrap_or_default();
        let vm = match crate::istantanee::proteggi_dischi(&percorso, &chiavi) {
            Ok(false) => vm,
            Ok(true) => {
                let Ok(nuova) = config::carica_vm(&percorso) else { return };
                // il differenziale ha la password del disco da cui nasce
                for d in crate::cifratura::cifrati(&nuova) {
                    let pw = crate::supporti::strati(&d).iter().find_map(|s| chiavi.get(s).cloned());
                    if let Some(pw) = pw {
                        chiavi.insert(d, pw);
                    }
                }
                nuova
            }
            Err(e) => return self.messaggio(gtk::MessageType::Error, &format!("{} «{}».\n\n{e}", tr("Impossibile avviare la macchina virtuale"), vm.nome)),
        };
        match esecuzione::avvia(&vm, &percorso, schermata, &chiavi) {
            Err(e) => self.messaggio(gtk::MessageType::Error, &format!("{} «{}».\n\n{e}", tr("Impossibile avviare la macchina virtuale"), vm.nome)),
            Ok((sessione, avvisi)) => {
                let qmp = sessione.qmp.clone();
                self.sessioni.borrow_mut().insert(vm.uuid.clone(), sessione);
                self.imposta_stato(&percorso, StatoVm::InEsecuzione);
                // collegamento QMP: cavi di rete scollegati, ripristino dello stato salvato
                let (vm2, file_stato, percorso2) = (vm.clone(), esecuzione::file_stato(&percorso), percorso.clone());
                let g = self.clone();
                glib::spawn_future_local(async move {
                    let esito = gio::spawn_blocking(move || {
                        let inizio = std::time::Instant::now();
                        while !qmp.exists() && inizio.elapsed() < std::time::Duration::from_secs(10) {
                            std::thread::sleep(std::time::Duration::from_millis(50));
                        }
                        // prima di riprendere: un microfono escluso non deve aprirsi
                        let audio = esecuzione::applica_audio(&qmp, &vm2);
                        if ripristino {
                            esecuzione::completa_ripristino(&qmp, &file_stato)?;
                            // cartelle cambiate mentre lo stato era salvato
                            let mut cartelle = vm2.cartelle_condivise.clone();
                            cartelle.extend(caldo::cartelle(&vm2).into_iter().filter(|c| c.di_passaggio));
                            let avvisi = caldo::applica(&vm2, &vm2, &cartelle, &percorso2);
                            if !avvisi.is_empty() {
                                return Err(avvisi.join("\n\n"));
                            }
                        }
                        esecuzione::applica_cavi(&qmp, &vm2);
                        esecuzione::applica_limite_cpu(&qmp, &vm2)?;
                        audio?;
                        Ok::<(), String>(())
                    })
                    .await
                    .unwrap_or_else(|_| Err("errore interno".into()));
                    if let Err(e) = esito {
                        g.messaggio(gtk::MessageType::Error, &e);
                    }
                });
                super::avvisi::all_avvio(&self.finestra(), &vm.nome, &avvisi);
            }
        }
    }

    /// Bridge e solo host la prima volta: propone di installare il programma di
    /// rete (password di amministratore), poi avvia la macchina.
    fn chiedi_permesso_rete(self: &Rc<Self>, percorso: PathBuf, schermata: Schermata) {
        let d = gtk::MessageDialog::new(Some(&self.finestra()), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, "");
        d.set_markup(&format!(
            "<b>{}</b>\n\n{}",
            glib::markup_escape_text(&tr("Questa macchina usa la rete con bridge o solo host.")),
            glib::markup_escape_text(&tr("Per collegarla alla rete del computer Bisarca VM deve installare, una volta sola, un piccolo programma di sistema: serve la password di amministratore. Potranno usarlo solo gli utenti autorizzati, a cominciare da te."))
        ));
        d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
        d.add_button(&tr("Installa e avvia"), gtk::ResponseType::Accept);
        d.set_default_response(gtk::ResponseType::Accept);
        let g = self.clone();
        d.connect_response(move |d, r| {
            d.close();
            if r != gtk::ResponseType::Accept {
                return;
            }
            let (g, percorso) = (g.clone(), percorso.clone());
            glib::spawn_future_local(async move {
                match gio::spawn_blocking(crate::rete_host::concedi_permesso).await.unwrap_or_else(|_| Err("errore interno".into())) {
                    Ok(()) => g.avvia_vm(&percorso, schermata, false),
                    Err(e) => g.messaggio(gtk::MessageType::Error, &format!("{} {e}", tr("Permesso non concesso:"))),
                }
            });
        });
        d.present();
    }

    /// Ogni secondo: aggiorna lo stato delle VM in esecuzione.
    /// Filtri USB a macchina accesa, come VirtualBox: un dispositivo inserito
    /// che corrisponde ai filtri passa alla macchina, uno tolto sparisce.
    fn sincronizza_usb(&self) {
        let sessioni: Vec<(String, PathBuf)> = self.sessioni.borrow().iter().map(|(u, s)| (u.clone(), s.qmp.clone())).collect();
        let mut passati = self.usb_passati.lock().unwrap();
        passati.retain(|u, _| sessioni.iter().any(|(x, _)| x == u));
        let vms = self.vm.borrow();
        let interessate: Vec<_> = sessioni
            .into_iter()
            .filter_map(|(u, qmp)| vms.iter().find(|(_, v)| v.uuid == u).map(|(_, v)| (u, qmp, v.clone())))
            // anche quelle che hanno appena spento o tolto i filtri: i
            // dispositivi già passati vanno restituiti al computer
            // e, una volta, ogni macchina vista per la prima volta (gestore
            // riaperto con la macchina accesa)
            .filter(|(u, _, v)| (v.usb.abilitato && v.usb.filtri.iter().any(|f| f.attivo)) || passati.get(u).is_none_or(|x| !x.is_empty()))
            .collect();
        if interessate.is_empty() {
            return;
        }
        let disp = crate::usb::collegati();
        for (uuid, qmp, vm) in interessate {
            let voluti: Vec<&crate::usb::Dispositivo> = if vm.usb.abilitato {
                crate::usb::scelti(&vm.usb.filtri, &disp).into_iter().filter(|d| d.accessibile).collect()
            } else {
                Vec::new()
            };
            let mut id: Vec<String> = voluti.iter().map(|d| d.id_qemu()).collect();
            id.sort();
            if passati.get(&uuid) == Some(&id) {
                continue;
            }
            passati.insert(uuid.clone(), id);
            let da_aggiungere: Vec<(String, u32, u32)> = voluti.iter().map(|d| (d.id_qemu(), d.bus, d.indirizzo)).collect();
            let porte = if crate::caldo::accesa(&uuid).is_some_and(|a| a.porte_usb) { crate::qemu::porte_host_usb(&vm) } else { Vec::new() };
            let registro = std::sync::Arc::clone(&self.usb_passati);
            std::thread::spawn(move || {
                let esito = esecuzione::allinea_usb(&qmp, &da_aggiungere, &porte);
                if let Err(e) = esito {
                    // si riprova al prossimo giro (QMP occupato o macchina che parte)
                    eprintln!("bisarca: USB a caldo: {e}");
                    registro.lock().unwrap().remove(&uuid);
                }
            });
        }
    }

    /// Cartelle condivise con «Montaggio automatico»: come le Guest Additions
    /// di VirtualBox, appena l'ospite risponde (QEMU Guest Agent) le monta in
    /// /media/sf_NOME (in Windows da Z: a scendere) o nel punto scelto, e le rimonta
    /// dopo un riavvio.
    fn sincronizza_cartelle(&self) {
        use std::sync::atomic::{AtomicBool, Ordering};
        let sessioni: Vec<(String, PathBuf)> = self.sessioni.borrow().iter().map(|(u, s)| (u.clone(), s.qmp.clone())).collect();
        let mut montatori = self.montatori.borrow_mut();
        montatori.retain(|u, (_, ferma)| {
            let viva = sessioni.iter().any(|(x, _)| x == u);
            if !viva {
                ferma.store(true, Ordering::Relaxed);
            }
            viva
        });
        let vms = self.vm.borrow();
        for (uuid, qmp) in sessioni {
            let trovato = vms.iter().find(|(_, v)| v.uuid == uuid).and_then(|(_, v)| {
                let c = caldo::cartelle(v);
                let quante = c.iter().filter(|c| c.montaggio_automatico).count();
                if v.tipo().famiglia == "Microsoft Windows" {
                    esecuzione::script_montaggio_windows(&c).map(|s| (s, Some(quante)))
                } else {
                    esecuzione::script_montaggio(&c).map(|s| (s, None))
                }
            });
            let Some((script, windows)) = trovato else {
                if let Some((_, ferma)) = montatori.remove(&uuid) {
                    ferma.store(true, Ordering::Relaxed);
                }
                continue;
            };
            match montatori.get(&uuid) {
                Some((s, _)) if *s == script => continue,
                // cartelle cambiate a macchina accesa
                Some((_, ferma)) => ferma.store(true, Ordering::Relaxed),
                None => {}
            }
            let qga = qmp.with_file_name("qga.sock");
            let ferma = std::sync::Arc::new(AtomicBool::new(false));
            montatori.insert(uuid, (script.clone(), ferma.clone()));
            std::thread::spawn(move || {
                // si ferma solo con la sessione: il socket dell'agente può non
                // esistere ancora (QEMU appena partito, ripresa da stato salvato)
                while !ferma.load(Ordering::Relaxed) {
                    if qga.exists() {
                        match windows {
                            Some(n) => esecuzione::monta_cartelle_windows(&qga, &script, n),
                            None => esecuzione::monta_cartelle(&qga, &script),
                        };
                    }
                    for _ in 0..15 {
                        if ferma.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_secs(1));
                    }
                }
            });
        }
    }

    /// Impostazioni cambiate dalla finestra della macchina.
    fn segui_i_file(&self) {
        // anche le spente: la finestra di una macchina può ripristinare un'istantanea dopo averla spenta
        let seguite: Vec<PathBuf> = self.vm.borrow().iter().filter(|(_, v)| v.stato != StatoVm::Inaccessibile).map(|(p, _)| p.clone()).collect();
        let mut visti = self.file_visti.borrow_mut();
        visti.retain(|p, _| seguite.contains(p));
        let mut diversa = false;
        for p in seguite {
            if caldo::file_cambiato(&p, visti.entry(p.clone()).or_default()) {
                if let Ok(v) = config::carica_vm(&p) {
                    diversa |= self.vm.borrow().iter().any(|(q, x)| *q == p && (x.stato != v.stato || !caldo::stesse_impostazioni(x, &v)));
                }
            }
        }
        drop(visti);
        if diversa {
            self.ricarica();
        }
    }

    fn controlla_sessioni(self: &Rc<Self>) {
        self.segui_i_file();
        self.sincronizza_usb();
        self.sincronizza_cartelle();
        self.aggiorna_gestore_file();
        // avviata da una scorciatoia (gestore nascosto): finita la macchina e
        // chiusi i messaggi, il programma termina
        if !self.finestra().is_visible() && self.sessioni.borrow().is_empty() && !gtk::Window::list_toplevels().iter().any(|w| w.is_visible()) {
            if let Some(app) = self.finestra().application() {
                app.quit();
            }
        }
        let uuid: Vec<String> = self.sessioni.borrow().keys().cloned().collect();
        for u in uuid {
            let mut sessioni = self.sessioni.borrow_mut();
            let Some(s) = sessioni.get_mut(&u) else { continue };
            let percorso = s.percorso_vm.clone();
            if s.viva() {
                let qmp = s.qmp.clone();
                // Windows ha copiato sul disco i file e il file di risposta: al
                // primo riavvio l'installazione non ha più bisogno di noi
                let riavviata = s.eventi.lock().map(|e| e.iter().any(|x| x == "RESET:guest-reset")).unwrap_or(false);
                if s.installazione == Some(crate::non_presidiata::Metodo::Windows) && riavviata {
                    s.installazione = None;
                    let _ = crate::non_presidiata::concludi(&percorso);
                }
                drop(sessioni);
                if s_stato_pronto(&qmp) {
                    match esecuzione::stato(&qmp).as_deref() {
                        Some("paused") => self.imposta_stato(&percorso, StatoVm::InPausa),
                        Some("running") => self.imposta_stato(&percorso, StatoVm::InEsecuzione),
                        _ => {}
                    }
                }
                continue;
            }
            // QEMU è uscito
            let codice = s.uscita();
            // Linux: con -no-reboot il riavvio finale dell'installatore chiude QEMU
            let installata = s.installazione.is_some_and(|m| m != crate::non_presidiata::Metodo::Windows)
                && s.eventi.lock().map(|e| e.iter().any(|x| x == "SHUTDOWN:guest-reset")).unwrap_or(false);
            let schermata_prima = s.schermata;
            let breve = s.avviata.elapsed() < std::time::Duration::from_secs(15);
            // salvata da qui o dalla finestra della macchina
            let salvata = (s.salvataggio || s.qmp.with_file_name("salvataggio").exists()) && esecuzione::file_stato(&percorso).exists();
            s.chiudi();
            sessioni.remove(&u);
            drop(sessioni);
            let finale = if salvata {
                StatoVm::Salvata
            } else if codice.map(|c| c != 0).unwrap_or(false) {
                StatoVm::Interrotta
            } else {
                StatoVm::Spenta
            };
            self.imposta_stato(&percorso, finale);
            if installata {
                match crate::non_presidiata::concludi(&percorso) {
                    Ok(_) => {
                        self.ricarica();
                        // riparte dal disco con il sistema appena installato
                        self.avvia_vm(&percorso, schermata_prima, false);
                    }
                    Err(e) => self.messaggio(gtk::MessageType::Error, &e),
                }
                continue;
            }
            if finale == StatoVm::Interrotta && breve {
                let coda = esecuzione::coda_registro(&percorso, 8);
                self.messaggio(
                    gtk::MessageType::Error,
                    &format!("{}\n\n{coda}\n\n{} {}", tr("La macchina virtuale si è chiusa con un errore:"), tr("Registro completo:"), esecuzione::file_registro(&percorso).display()),
                );
            }
        }
    }

    /// Sessioni (file della macchina, socket QMP) delle macchine selezionate
    /// in esecuzione: una, o tutte quelle del gruppo selezionato.
    fn sessioni_selezionate(&self) -> Vec<(PathBuf, PathBuf)> {
        let sessioni = self.sessioni.borrow();
        self.bersagli().into_iter().filter_map(|(p, vm)| sessioni.get(&vm.uuid).map(|s| (p, s.qmp.clone()))).collect()
    }

    fn qmp_selezionata(&self, comando: &str) {
        let mut errori = Vec::new();
        for (_, qmp) in self.sessioni_selezionate() {
            if let Err(e) = esecuzione::comando(&qmp, comando, serde_json::json!({})) {
                errori.push(e);
            }
        }
        if !errori.is_empty() {
            self.messaggio(gtk::MessageType::Error, &errori.join("\n"));
        }
    }

    /// Se dopo «Spegni» QEMU è ancora vivo dopo 10 secondi (succede a volte se
    /// il firmware sta parlando con il TPM), lo termina: è comunque «staccare
    /// la spina». Vale solo per quel processo: la macchina può essere già
    /// stata riavviata nel frattempo.
    fn termina_se_bloccata(self: &Rc<Self>) {
        let processi: Vec<(String, u32)> = {
            let sessioni = self.sessioni.borrow();
            self.bersagli().into_iter().filter_map(|(_, vm)| sessioni.get(&vm.uuid).map(|s| (vm.uuid, s.pid))).collect()
        };
        let debole = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_secs(10), move || {
            if let Some(g) = debole.upgrade() {
                for (u, pid) in &processi {
                    if let Some(s) = g.sessioni.borrow_mut().get_mut(u) {
                        if s.pid == *pid && s.viva() {
                            s.termina();
                        }
                    }
                }
            }
        });
    }

    /// Pausa / riprendi. Per un gruppo: se sono tutte in pausa riprendono,
    /// altrimenti si mettono in pausa quelle in esecuzione.
    fn pausa(&self) {
        let sessioni = self.sessioni_selezionate();
        if sessioni.is_empty() {
            return;
        }
        let riprendi = sessioni.iter().all(|(_, q)| esecuzione::stato(q).as_deref() == Some("paused"));
        for (percorso, qmp) in sessioni {
            let in_pausa = esecuzione::stato(&qmp).as_deref() == Some("paused");
            if in_pausa != riprendi {
                continue;
            }
            match esecuzione::comando(&qmp, if riprendi { "cont" } else { "stop" }, serde_json::json!({})) {
                Ok(_) => self.imposta_stato(&percorso, if riprendi { StatoVm::InEsecuzione } else { StatoVm::InPausa }),
                Err(e) => self.messaggio(gtk::MessageType::Error, &e),
            }
        }
    }

    /// Conferma (come VirtualBox) e poi comando QMP.
    fn chiedi(self: &Rc<Self>, domanda: &str, pulsante: &str, comando: &'static str, avviso: &'static str) {
        let accese: Vec<String> = {
            let sessioni = self.sessioni.borrow();
            self.bersagli().into_iter().filter(|(_, v)| sessioni.contains_key(&v.uuid)).map(|(_, v)| v.nome).collect()
        };
        if accese.is_empty() {
            return;
        }
        // per un gruppo: plurale e nomi delle macchine coinvolte
        let testo = if accese.len() > 1 {
            let plurale = tr(domanda).replacen("la macchina virtuale?", "le macchine virtuali selezionate?", 1).replace("della macchina", "delle macchine");
            format!("{plurale}\n\n{}", accese.join(", "))
        } else {
            tr(domanda)
        };
        let g = self.clone();
        super::avvisi::conferma(&self.finestra(), avviso, &glib::markup_escape_text(&testo), "Annulla", pulsante, move |si| {
            if si {
                g.qmp_selezionata(comando);
                if comando == "quit" {
                    g.termina_se_bloccata();
                }
            }
        });
    }

    fn salva_stato(self: &Rc<Self>) {
        for (percorso, vm) in self.bersagli() {
            self.salva_stato_di(percorso, vm);
        }
    }

    fn salva_stato_di(self: &Rc<Self>, percorso: PathBuf, vm: Vm) {
        let Some(qmp) = self.sessioni.borrow_mut().get_mut(&vm.uuid).map(|s| {
            s.salvataggio = true;
            s.qmp.clone()
        }) else {
            return;
        };
        let file = esecuzione::file_stato(&percorso);
        let g = self.clone();
        let uuid = vm.uuid.clone();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                super::anteprima::fotografa(&vm, &qmp, &percorso);
                esecuzione::salva_stato(&qmp, &file)
            }).await.unwrap_or_else(|_| Err("errore interno".into()));
            if let Err(e) = r {
                if let Some(s) = g.sessioni.borrow_mut().get_mut(&uuid) {
                    s.salvataggio = false;
                }
                g.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile salvare lo stato della macchina.")));
            }
        });
    }

    fn scarta_stato(self: &Rc<Self>) {
        let salvate: Vec<(PathBuf, Vm)> = self.bersagli().into_iter().filter(|(_, v)| v.stato == StatoVm::Salvata).collect();
        if salvate.is_empty() {
            return;
        }
        let nomi: Vec<&str> = salvate.iter().map(|(_, v)| v.nome.as_str()).collect();
        let (domanda, effetto) = if nomi.len() == 1 {
            ("Vuoi davvero scartare lo stato salvato della macchina virtuale",
             "È come spegnerla: le applicazioni aperte e i dati non salvati della macchina andranno persi.")
        } else {
            ("Vuoi davvero scartare lo stato salvato delle macchine virtuali",
             "È come spegnerle: le applicazioni aperte e i dati non salvati delle macchine andranno persi.")
        };
        let d = gtk::MessageDialog::new(
            Some(&self.finestra()),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Question,
            gtk::ButtonsType::None,
            &format!("{} «{}»?\n\n{}", tr(domanda), nomi.join("», «"), tr(effetto)),
        );
        d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
        d.add_button(&tr("Scarta"), gtk::ResponseType::Accept);
        let g = self.clone();
        d.connect_response(move |d, r| {
            d.close();
            if r == gtk::ResponseType::Accept {
                for (percorso, _) in &salvate {
                    esecuzione::togli_stato(&esecuzione::file_stato(percorso));
                    g.imposta_stato(percorso, StatoVm::Spenta);
                }
            }
        });
        d.present();
    }
}

// ------------------------------------------------------------- rimuovi / apri

thread_local! {
    /// Il selettore di file nativo va tenuto in vita finché è aperto.
    static SELETTORE: RefCell<Option<gtk::FileChooserNative>> = const { RefCell::new(None) };
}

impl Gestore {
    /// Macchina → Rimuovi: stesso dialogo di VirtualBox 7.2.
    fn rimuovi(self: &Rc<Self>) {
        let macchine: Vec<(PathBuf, Vm)> = {
            let sessioni = self.sessioni.borrow();
            self.bersagli().into_iter().filter(|(_, v)| rimovibile(v) && !sessioni.contains_key(&v.uuid)).collect()
        };
        match macchine.as_slice() {
            [] => return,
            [(_, vm)] if vm.stato == StatoVm::Inaccessibile => return self.rimuovi_inaccessibile(vm),
            _ => {}
        }
        let (domanda, file) = if macchine.len() == 1 {
            ("Stai per rimuovere la seguente macchina virtuale dall'elenco delle macchine:",
             "Vuoi eliminare anche dal disco i file che contengono la macchina virtuale? In questo modo saranno eliminati anche i file dei suoi dischi fissi virtuali, se non sono usati da un'altra macchina.")
        } else {
            ("Stai per rimuovere le seguenti macchine virtuali dall'elenco delle macchine:",
             "Vuoi eliminare anche dal disco i file che contengono le macchine virtuali? In questo modo saranno eliminati anche i file dei loro dischi fissi virtuali, se non sono usati da un'altra macchina.")
        };
        let nomi: Vec<&str> = macchine.iter().map(|(_, v)| v.nome.as_str()).collect();
        let d = gtk::MessageDialog::new(
            Some(&self.finestra()),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Question,
            gtk::ButtonsType::None,
            "",
        );
        d.set_markup(&format!(
            "{}\n\n<b>{}</b>\n\n{}",
            glib::markup_escape_text(&tr(domanda)),
            glib::markup_escape_text(&nomi.join(", ")),
            glib::markup_escape_text(&tr(file))
        ));
        d.add_button(&tr("Elimina tutti i file"), gtk::ResponseType::Other(1));
        d.add_button(&tr("Rimuovi solo"), gtk::ResponseType::Other(2));
        d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
        d.set_default_response(gtk::ResponseType::Cancel);
        let g = self.clone();
        d.connect_response(move |d, r| {
            d.close();
            let mut glob = Globale::carica();
            if !matches!(r, gtk::ResponseType::Other(1 | 2)) {
                return;
            }
            let mut errori = Vec::new();
            for (percorso, vm) in &macchine {
                // di una macchina che non si legge non si sa quali file eliminare
                if r == gtk::ResponseType::Other(1) && vm.stato != StatoVm::Inaccessibile {
                    errori.extend(config::elimina_vm(&mut glob, percorso, vm));
                } else {
                    config::rimuovi_dall_elenco(&mut glob, &vm.uuid);
                }
            }
            if let Err(e) = glob.salva() {
                g.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile salvare l'elenco delle macchine.")));
            }
            g.ricarica();
            if !errori.is_empty() {
                let elenco: Vec<String> = errori.iter().map(|(f, e)| format!("{}: {e}", f.display())).collect();
                g.messaggio(gtk::MessageType::Warning, &format!("{}\n\n{}", tr("Alcuni file non sono stati eliminati:"), elenco.join("\n")));
            }
        });
        d.present();
    }

    /// Una macchina che non si legge si toglie solo dall'elenco: i suoi file
    /// non si toccano (come VirtualBox).
    fn rimuovi_inaccessibile(self: &Rc<Self>, vm: &Vm) {
        let testo = format!(
            "{}\n\n<b>{}</b>",
            glib::markup_escape_text(&tr("Vuoi rimuovere questa macchina virtuale dall'elenco delle macchine?")),
            glib::markup_escape_text(&vm.nome)
        );
        let d = gtk::MessageDialog::new(Some(&self.finestra()), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, "");
        d.set_markup(&testo);
        d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
        d.add_button(&tr("Rimuovi"), gtk::ResponseType::Accept);
        d.set_default_response(gtk::ResponseType::Cancel);
        let (g, uuid) = (self.clone(), vm.uuid.clone());
        d.connect_response(move |d, r| {
            d.close();
            if r != gtk::ResponseType::Accept {
                return;
            }
            let mut glob = Globale::carica();
            config::rimuovi_dall_elenco(&mut glob, &uuid);
            if let Err(e) = glob.salva() {
                g.messaggio(gtk::MessageType::Error, &format!("{}\n\n{e}", tr("Impossibile salvare l'elenco delle macchine.")));
            }
            g.ricarica();
        });
        d.present();
    }

    /// Macchina → Apri (Aggiungi): registra una macchina che esiste già su disco.
    fn apri(self: &Rc<Self>) {
        let d = gtk::FileChooserNative::new(
            Some(&tr("Seleziona un file di macchina virtuale")),
            Some(&self.finestra()),
            gtk::FileChooserAction::Open,
            Some(&tr("_Apri")),
            Some(&tr("_Annulla")),
        );
        let filtro = gtk::FileFilter::new();
        filtro.set_name(Some(&tr("File di macchine virtuali (*.bvm, *.vbox)")));
        filtro.add_pattern("*.bvm");
        filtro.add_pattern("*.vbox");
        d.add_filter(&filtro);
        let cartella = self.glob.borrow().cartella_macchine.clone();
        if cartella.is_dir() {
            let _ = d.set_current_folder(Some(&gio::File::for_path(&cartella)));
        }
        let g = self.clone();
        let gruppo = self.gruppo_selezionato();
        d.connect_response(move |d, r| {
            let scelto = if r == gtk::ResponseType::Accept { d.file().and_then(|f| f.path()) } else { None };
            SELETTORE.with(|s| s.borrow_mut().take());
            let Some(percorso) = scelto else { return };
            // quelle di VirtualBox si importano, non si usano sul posto
            if percorso.extension().is_some_and(|e| e.eq_ignore_ascii_case("vbox")) {
                let g2 = g.clone();
                return super::importa::apri(&g.finestra(), Some(percorso), Rc::new(move |uuid| g2.ricarica_e_seleziona(&uuid)));
            }
            let mut glob = Globale::carica();
            match config::aggiungi_vm(&mut glob, &percorso) {
                Err(e) => g.messaggio(gtk::MessageType::Error, &e),
                Ok(vm) => {
                    // i suoi dischi e immagini entrano nel gestore dei supporti
                    crate::media::completa(&mut glob, &[(percorso.clone(), vm.clone())]);
                    match glob.salva() {
                        Ok(()) => {
                            if let Some(gr) = &gruppo {
                                g.metti_nel_gruppo(&vm.uuid, gr);
                            }
                            g.ricarica_e_seleziona(&vm.uuid)
                        }
                        Err(e) => g.messaggio(gtk::MessageType::Error, &e.to_string()),
                    }
                }
            }
        });
        d.show();
        SELETTORE.with(|s| *s.borrow_mut() = Some(d));
    }
}

/// Il socket QMP esiste (QEMU ha finito di avviarsi)?
fn s_stato_pronto(qmp: &Path) -> bool {
    qmp.exists()
}
