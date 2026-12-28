// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Sezione "Archiviazione": albero controller/dispositivi a sinistra,
//! attributi e informazioni dell'elemento selezionato a destra.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use super::campi::*;
use crate::caldo::Accesso;
use crate::config::Globale;
use crate::supporti;
use crate::ui::icone;
use crate::ui::util::{dimensione, svuota, tr};
use crate::vm::{Collegamento, Controller, TipoBus, TipoDispositivo};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Selezione {
    Nessuna,
    Controller(usize),
    Dispositivo(usize, usize),
}

/// I modelli di controller di VirtualBox 7.2, nell'ordine del suo menu
/// «Aggiungi controller»: (modello salvato, voce del menu, bus).
const MODELLI: [(&str, &str, TipoBus); 11] = [
    ("AHCI", "AHCI (SATA)", TipoBus::Sata),
    ("PIIX4", "PIIX4 (IDE predefinito)", TipoBus::Ide),
    ("PIIX3", "PIIX3 (IDE)", TipoBus::Ide),
    ("ICH6", "ICH6 (IDE)", TipoBus::Ide),
    ("LsiLogic", "LsiLogic (SCSI predefinito)", TipoBus::Scsi),
    ("BusLogic", "BusLogic (SCSI)", TipoBus::Scsi),
    ("I82078", "I82078 (Floppy)", TipoBus::Floppy),
    ("LsiLogic SAS", "LsiLogic SAS (SAS)", TipoBus::Sas),
    ("USB", "USB", TipoBus::Usb),
    ("NVMe", "NVMe (PCIe)", TipoBus::Nvme),
    ("VirtIO", "virtio-scsi", TipoBus::VirtioScsi),
];

fn bus_del_modello(modello: &str) -> Option<TipoBus> {
    MODELLI.iter().find(|m| m.0 == modello).map(|m| m.2)
}

/// Voci del menu «Tipo» di un controller, come VirtualBox 7.2: prima i
/// modelli dello stesso bus, poi tutti gli altri (il cambio converte il
/// controller); il floppy ha solo I82078. Un modello di versioni vecchie che
/// VirtualBox non ha (MegaRAID SAS) resta in cima finché non si cambia.
fn voci_tipo(c: &Controller) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    if bus_del_modello(&c.modello).is_none() && c.modello == "MegaRAID SAS" {
        v.push("MegaRAID SAS");
    }
    if c.bus == TipoBus::Floppy {
        return vec!["I82078"];
    }
    v.extend(MODELLI.iter().filter(|m| m.2 == c.bus).map(|m| m.0));
    v.extend(MODELLI.iter().filter(|m| m.2 != c.bus && m.2 != TipoBus::Floppy).map(|m| m.0));
    v
}

/// Testo mostrato nel menu «Tipo» (VirtualBox scrive «virtio-scsi»).
fn testo_tipo(modello: &str) -> &str {
    if modello == "VirtIO" {
        "virtio-scsi"
    } else {
        modello
    }
}

/// Converte il controller in un altro bus, come il menu «Tipo» di VirtualBox:
/// i dispositivi restano, nelle prime posizioni libere del nuovo bus.
fn converti(c: &Controller, bus: TipoBus, modello: &str) -> Result<Controller, String> {
    let mut n = nuovo_controller_modello(bus, modello);
    n.nome = c.nome.clone();
    n.cache_host = c.cache_host;
    let mut ordine = c.dispositivi.clone();
    ordine.sort_by_key(|d| (d.porta, d.dispositivo));
    if bus != TipoBus::Ide && bus != TipoBus::Floppy {
        n.porte = n.porte.max(ordine.len() as u32);
    }
    let posti = posizioni(&n);
    if ordine.len() > posti.len() {
        return Err(format!("Il controller {} ha {} posizioni: non bastano per i {} dispositivi collegati.", testo_tipo(modello), posti.len(), ordine.len()));
    }
    for (d, (p, u)) in ordine.into_iter().zip(posti) {
        n.dispositivi.push(Collegamento { porta: p, dispositivo: u, ..d });
    }
    Ok(n)
}

/// Tutte le posizioni (porta, dispositivo) di un controller.
fn posizioni(c: &Controller) -> Vec<(u32, u32)> {
    match c.bus {
        TipoBus::Ide => vec![(0, 0), (0, 1), (1, 0), (1, 1)],
        TipoBus::Floppy => vec![(0, 0), (0, 1)],
        _ => (0..c.porte.max(1)).map(|p| (p, 0)).collect(),
    }
}

/// Un controller SATA ha almeno le porte dei dispositivi collegati.
fn allarga(c: &mut Controller) {
    if c.bus == TipoBus::Sata {
        c.porte = c.dispositivi.iter().map(|d| d.porta + 1).chain([c.porte]).max().unwrap_or(1);
    }
}

fn prima_libera(c: &Controller) -> Option<(u32, u32)> {
    posizioni(c).into_iter().find(|(p, d)| !c.dispositivi.iter().any(|x| x.porta == *p && x.dispositivo == *d))
}

/// Controller nuovo dal menu «Aggiungi controller»: VirtualBox 7.2 gli dà
/// il nome del modello (PIIX4, AHCI, BusLogic...), tranne Floppy e VirtIO.
fn nuovo_controller_modello(bus: TipoBus, modello: &str) -> Controller {
    let mut c = nuovo_controller(bus);
    c.modello = modello.to_string();
    c.nome = match modello {
        "I82078" => "Floppy".into(),
        m => m.into(),
    };
    c
}

fn nuovo_controller(bus: TipoBus) -> Controller {
    let (porte, cache) = match bus {
        TipoBus::Ide => (2, true),
        TipoBus::Sata => (30, false),
        TipoBus::Scsi => (16, false),
        TipoBus::Sas => (8, false),
        TipoBus::Nvme => (1, false),
        TipoBus::VirtioScsi => (30, false),
        TipoBus::Floppy => (1, true),
        TipoBus::Usb => (8, false),
    };
    let modello = MODELLI.iter().find(|m| m.2 == bus).map(|m| m.0).unwrap_or("");
    Controller { nome: bus.etichetta().to_string(), bus, modello: modello.to_string(), porte, cache_host: cache, dispositivi: vec![] }
}

/// Che cosa si può collegare a un controller (provato con VirtualBox 7.2.24).
fn accettati(bus: TipoBus) -> &'static [TipoDispositivo] {
    match bus {
        TipoBus::Floppy => &[TipoDispositivo::LettoreFloppy],
        TipoBus::Nvme => &[TipoDispositivo::DiscoFisso],
        _ => &[TipoDispositivo::DiscoFisso, TipoDispositivo::LettoreOttico],
    }
}

fn icona_dispositivo(t: TipoDispositivo) -> &'static str {
    match t {
        TipoDispositivo::DiscoFisso => "disco",
        TipoDispositivo::LettoreOttico => "cd",
        TipoDispositivo::LettoreFloppy => "floppy",
    }
}

thread_local! {
    // Le finestre native di scelta file vanno tenute in vita fino alla risposta.
    static SCELTA: RefCell<Option<gtk::FileChooserNative>> = const { RefCell::new(None) };
}

/// Apre la finestra di scelta di un file di supporto e chiama `fatto` con il percorso.
pub fn scegli_file(padre: Option<&gtk::Window>, titolo: &str, tipo: TipoDispositivo, fatto: impl Fn(PathBuf) + 'static) {
    let d = gtk::FileChooserNative::new(Some(&tr(titolo)), padre, gtk::FileChooserAction::Open, Some(&tr("_Apri")), Some(&tr("_Annulla")));
    let filtro = gtk::FileFilter::new();
    let (nome, schemi): (&str, &[&str]) = match tipo {
        TipoDispositivo::DiscoFisso => ("File di disco fisso virtuale", &["*.vdi", "*.vmdk", "*.vhd", "*.vhdx", "*.qcow2", "*.qcow", "*.img", "*.raw"]),
        TipoDispositivo::LettoreOttico => ("File di disco ottico virtuale", &["*.iso", "*.ISO", "*.dmg", "*.cdr"]),
        TipoDispositivo::LettoreFloppy => ("File di disco floppy virtuale", &["*.img", "*.ima", "*.flp", "*.dsk"]),
    };
    filtro.set_name(Some(&tr(nome)));
    for s in schemi {
        filtro.add_pattern(s);
    }
    d.add_filter(&filtro);
    let tutti = gtk::FileFilter::new();
    tutti.set_name(Some(&tr("Tutti i file")));
    tutti.add_pattern("*");
    d.add_filter(&tutti);
    d.connect_response(move |d, r| {
        if r == gtk::ResponseType::Accept {
            if let Some(p) = d.file().and_then(|f| f.path()) {
                fatto(p);
            }
        }
        SCELTA.with(|s| s.borrow_mut().take());
    });
    d.show();
    SCELTA.with(|s| *s.borrow_mut() = Some(d));
}

/// Registra il file tra i supporti conosciuti (come il Gestore supporti).
pub fn registra_supporto(glob: &Rc<RefCell<Globale>>, p: &Path) {
    let mut g = glob.borrow_mut();
    if g.supporti.iter().any(|s| s.percorso == p) {
        return;
    }
    crate::media::aggiungi(&mut g, p, None);
}

struct Stato {
    m: Modello,
    accesso: Accesso,
    /// Dispositivi che la macchina ha già: (controller, porta, dispositivo).
    presenti: Vec<(usize, u32, u32)>,
    glob: Rc<RefCell<Globale>>,
    finestra: Rc<RefCell<Option<gtk::Window>>>,
    sel: Cell<Selezione>,
    albero: gtk::ListBox,
    attributi: gtk::Box,
    btn_rimuovi_ctl: gtk::Button,
    btn_agg_disp: gtk::MenuButton,
    menu_disp: gio::Menu,
    btn_rimuovi_disp: gtk::Button,
    righe: RefCell<Vec<Selezione>>,
    blocco: Cell<bool>,
    azioni_ctl: RefCell<Vec<(TipoBus, gio::SimpleAction)>>,
}

impl Stato {
    fn ridisegna(self: &Rc<Self>) {
        self.blocco.set(true);
        while let Some(r) = self.albero.row_at_index(0) {
            self.albero.remove(&r);
        }
        let mut righe = Vec::new();
        let vm = self.m.borrow();
        for (ci, c) in vm.archiviazione.iter().enumerate() {
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            h.append(&icone::immagine("controller", 16));
            h.append(&gtk::Label::new(Some(&format!("{} {}", tr("Controller:"), c.nome))));
            self.albero.append(&h);
            righe.push(Selezione::Controller(ci));
            let mut ordine: Vec<usize> = (0..c.dispositivi.len()).collect();
            ordine.sort_by_key(|&i| (c.dispositivi[i].porta, c.dispositivi[i].dispositivo));
            for di in ordine {
                let d = &c.dispositivi[di];
                let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                h.set_margin_start(22);
                h.append(&icone::immagine(icona_dispositivo(d.tipo), 16));
                let nome = if d.tipo == TipoDispositivo::DiscoFisso { supporti::nome_mostrato } else { crate::host::nome_supporto };
                let testo = d.supporto.as_deref().map(nome).unwrap_or_else(|| tr("Vuoto"));
                h.append(&gtk::Label::new(Some(&testo)));
                self.albero.append(&h);
                righe.push(Selezione::Dispositivo(ci, di));
            }
        }
        drop(vm);
        self.aggiorna_menu_controller();
        let sel = self.sel.get();
        let indice = righe.iter().position(|r| *r == sel).or(if righe.is_empty() { None } else { Some(0) });
        *self.righe.borrow_mut() = righe;
        if let Some(i) = indice {
            self.albero.select_row(self.albero.row_at_index(i as i32).as_ref());
            self.sel.set(self.righe.borrow()[i]);
        } else {
            self.sel.set(Selezione::Nessuna);
        }
        self.blocco.set(false);
        self.mostra_attributi();
    }

    fn controller_corrente(&self) -> Option<usize> {
        match self.sel.get() {
            Selezione::Controller(c) | Selezione::Dispositivo(c, _) => Some(c),
            Selezione::Nessuna => None,
        }
    }

    /// Non ancora nella macchina: aggiunto adesso, si può ancora cambiare tutto.
    fn nuovo(&self, ci: usize, d: &Collegamento) -> bool {
        self.accesso.pieno() || !self.presenti.contains(&(ci, d.porta, d.dispositivo))
    }

    fn caldo(&self, ci: usize) -> bool {
        let vm = self.m.borrow();
        crate::caldo::bus_a_caldo(&vm.uuid, vm.archiviazione[ci].bus)
    }

    /// Il controller con tutte le porte che può avere: come VirtualBox, un
    /// controller SATA cresce da solo quando servono altre porte; a macchina
    /// accesa valgono quelle con cui è partita.
    fn con_tutte_le_porte(&self, ci: usize) -> Controller {
        let vm = self.m.borrow();
        let mut c = vm.archiviazione[ci].clone();
        if c.bus == TipoBus::Sata {
            c.porte = if self.accesso.pieno() { 30 } else { crate::caldo::porte_sata(&vm.uuid).max(1) };
        }
        c
    }

    /// Il controller accetta dispositivi con la macchina accesa.
    fn a_caldo(&self, ci: usize) -> bool {
        self.accesso.pieno() || (self.accesso.accesa() && self.caldo(ci))
    }

    fn mostra_attributi(self: &Rc<Self>) {
        svuota(&self.attributi);
        let sel = self.sel.get();
        let pieno = self.accesso.pieno();
        self.btn_rimuovi_ctl.set_sensitive(pieno && matches!(sel, Selezione::Controller(_)));
        self.btn_rimuovi_disp.set_sensitive(match sel {
            Selezione::Dispositivo(ci, di) => {
                let d = self.m.borrow().archiviazione[ci].dispositivi[di].clone();
                pieno || (self.a_caldo(ci) && (d.collegabile_a_caldo || self.nuovo(ci, &d)))
            }
            _ => false,
        });
        let corrente = self.controller_corrente();
        let aggiungibile = corrente.is_some_and(|ci| self.a_caldo(ci));
        self.btn_agg_disp.set_sensitive(aggiungibile);
        // solo quello che il controller accetta, come VirtualBox
        self.menu_disp.remove_all();
        if let Some(bus) = corrente.map(|ci| self.m.borrow().archiviazione[ci].bus) {
            for t in accettati(bus) {
                let (testo, azione) = match t {
                    TipoDispositivo::DiscoFisso => ("Disco fisso...", "arch-sez.dispositivo::disco"),
                    TipoDispositivo::LettoreOttico => ("Lettore ottico", "arch-sez.dispositivo::ottico"),
                    TipoDispositivo::LettoreFloppy => ("Lettore floppy", "arch-sez.dispositivo::floppy"),
                };
                self.menu_disp.append(Some(&tr(testo)), Some(azione));
            }
        }
        self.btn_agg_disp.set_tooltip_text(Some(&tr(if self.accesso.accesa() && corrente.is_some() && !aggiungibile {
            "Con la macchina accesa si collegano nuovi dischi solo ai controller SATA, USB e virtio-scsi"
        } else {
            "Aggiungi collegamento"
        })));
        match sel {
            Selezione::Nessuna => {
                self.attributi.append(&nota(
                    "L'albero di archiviazione può contenere numerosi controller di diverso tipo. \
                     Attualmente questa macchina non ha controller di archiviazione.",
                ));
            }
            Selezione::Controller(ci) => self.attributi_controller(ci),
            Selezione::Dispositivo(ci, di) => self.attributi_dispositivo(ci, di),
        }
    }

    fn attributi_controller(self: &Rc<Self>, ci: usize) {
        let c = self.m.borrow().archiviazione[ci].clone();
        let g = griglia();
        let nome = campo_testo(&c.nome);
        riga(&g, 0, "_Nome", &nome);
        let voci = voci_tipo(&c);
        let testi: Vec<&str> = voci.iter().map(|v| testo_tipo(v)).collect();
        let tipo = tendina_valore(&testi, testo_tipo(&c.modello));
        tipo.set_sensitive(voci.len() > 1);
        riga(&g, 1, "_Tipo", &tipo);
        let mut r = 2;
        if matches!(c.bus, TipoBus::Sata | TipoBus::VirtioScsi | TipoBus::Nvme | TipoBus::Sas) {
            let massimo = match c.bus {
                TipoBus::Nvme | TipoBus::Sas => 255.0,
                _ => 30.0,
            };
            let adj = gtk::Adjustment::new(c.porte as f64, 1.0, massimo, 1.0, 5.0, 0.0);
            let porte = gtk::SpinButton::new(Some(&adj), 1.0, 0);
            porte.set_halign(gtk::Align::Start);
            riga(&g, r, "Numero _porte", &porte);
            let m = self.m.clone();
            adj.connect_value_changed(move |a| {
                let mut vm = m.borrow_mut();
                let c = &mut vm.archiviazione[ci];
                // non si scende sotto la porta più alta già occupata
                let minimo = c.dispositivi.iter().map(|d| d.porta + 1).max().unwrap_or(1);
                c.porte = (a.value() as u32).max(minimo);
            });
            r += 1;
        }
        let cache = casella("Usa _cache I/O dell'host", c.cache_host);
        g.attach(&cache, 1, r, 1, 1);
        {
            let s = self.clone();
            nome.connect_changed(move |e| {
                let t = e.text().trim().to_string();
                if !t.is_empty() {
                    s.m.borrow_mut().archiviazione[ci].nome = t.clone();
                    // aggiorna il testo della riga nell'albero senza ridisegnare
                    if let Some(r) = s.albero.selected_row() {
                        if let Some(l) = r.child().and_then(|h| h.last_child()).and_then(|l| l.downcast::<gtk::Label>().ok()) {
                            l.set_text(&format!("{} {t}", tr("Controller:")));
                        }
                    }
                }
            });
        }
        {
            let s = self.clone();
            tipo.connect_selected_notify(move |d| {
                let Some(&modello) = voci.get(d.selected() as usize) else { return };
                s.cambia_tipo(ci, modello);
            });
        }
        {
            let m = self.m.clone();
            cache.connect_toggled(move |c| m.borrow_mut().archiviazione[ci].cache_host = c.is_active());
        }
        blocca_righe(&g, |_| !self.accesso.pieno());
        self.attributi.append(&titolo_riquadro("Attributi"));
        self.attributi.append(&g);
    }

    fn attributi_dispositivo(self: &Rc<Self>, ci: usize, di: usize) {
        let (c, d) = {
            let vm = self.m.borrow();
            (vm.archiviazione[ci].clone(), vm.archiviazione[ci].dispositivi[di].clone())
        };
        let g = griglia();
        // Posizione: tutte quelle libere più quella attuale.
        let libere: Vec<(u32, u32)> = posizioni(&self.con_tutte_le_porte(ci))
            .into_iter()
            .filter(|(p, x)| (*p == d.porta && *x == d.dispositivo) || !c.dispositivi.iter().any(|y| y.porta == *p && y.dispositivo == *x))
            .collect();
        let nomi: Vec<String> = libere.iter().map(|(p, x)| c.nome_posizione(*p, *x)).collect();
        let rif: Vec<&str> = nomi.iter().map(|s| s.as_str()).collect();
        let pos = gtk::DropDown::from_strings(&rif);
        pos.set_selected(libere.iter().position(|v| *v == (d.porta, d.dispositivo)).unwrap_or(0) as u32);
        let scelta = gtk::MenuButton::new();
        scelta.set_child(Some(&icone::immagine(icona_dispositivo(d.tipo), 16)));
        scelta.set_tooltip_text(Some(&tr("Scegli il file del supporto")));
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        pos.set_hexpand(true);
        h.append(&pos);
        h.append(&scelta);
        let et = riga(&g, 0, &tr(d.tipo.etichetta()), &h);
        let nuovo = self.nuovo(ci, &d);
        let ottico = d.tipo != TipoDispositivo::DiscoFisso;
        pos.set_sensitive(nuovo);
        // il disco nel lettore si cambia sempre, un disco fisso no
        scelta.set_sensitive(nuovo || ottico);
        et.set_sensitive(nuovo || ottico);
        {
            let s = self.clone();
            pos.connect_selected_notify(move |dd| {
                if let Some((p, x)) = libere.get(dd.selected() as usize) {
                    let mut vm = s.m.borrow_mut();
                    let c = &mut vm.archiviazione[ci];
                    c.dispositivi[di].porta = *p;
                    c.dispositivi[di].dispositivo = *x;
                    allarga(c);
                }
            });
        }
        // Menu del pulsante: scegli file / svuota.
        let menu = gio::Menu::new();
        menu.append(Some(&tr("Scegli un file di disco...")), Some("arch.scegli"));
        // i lettori ottici del computer, come in VirtualBox
        if d.tipo == TipoDispositivo::LettoreOttico {
            for u in crate::host::unita_ottiche() {
                let voce = gio::MenuItem::new(Some(&u.etichetta()), None);
                voce.set_action_and_target_value(Some("arch.host"), Some(&u.dispositivo.to_variant()));
                menu.append_item(&voce);
            }
        }
        if d.tipo != TipoDispositivo::DiscoFisso {
            menu.append(Some(&tr("Rimuovi disco dal lettore virtuale")), Some("arch.svuota"));
        }
        scelta.set_menu_model(Some(&menu));
        let gruppo_azioni = gio::SimpleActionGroup::new();
        let a = gio::SimpleAction::new("scegli", None);
        {
            let s = self.clone();
            let tipo = d.tipo;
            a.connect_activate(move |_, _| {
                let s2 = s.clone();
                let padre = s.finestra.borrow().clone();
                scegli_file(padre.as_ref(), "Scegli un file di disco virtuale", tipo, move |p| {
                    registra_supporto(&s2.glob, &p);
                    s2.m.borrow_mut().archiviazione[ci].dispositivi[di].supporto = Some(p.to_string_lossy().into_owned());
                    s2.ridisegna();
                });
            });
        }
        gruppo_azioni.add_action(&a);
        let a = gio::SimpleAction::new("host", Some(glib::VariantTy::STRING));
        {
            let s = self.clone();
            a.connect_activate(move |_, p| {
                if let Some(dev) = p.and_then(|v| v.get::<String>()) {
                    s.m.borrow_mut().archiviazione[ci].dispositivi[di].supporto = Some(format!("{}{dev}", crate::vm::PREFISSO_UNITA_HOST));
                    s.ridisegna();
                }
            });
        }
        gruppo_azioni.add_action(&a);
        let a = gio::SimpleAction::new("svuota", None);
        {
            let s = self.clone();
            a.connect_activate(move |_, _| {
                s.m.borrow_mut().archiviazione[ci].dispositivi[di].supporto = None;
                s.ridisegna();
            });
        }
        gruppo_azioni.add_action(&a);
        scelta.insert_action_group("arch", Some(&gruppo_azioni));

        let mut r = 1;
        match d.tipo {
            TipoDispositivo::DiscoFisso => {
                let ssd = casella("Disco a _stato solido", d.ssd);
                ssd.set_sensitive(nuovo);
                g.attach(&ssd, 1, r, 1, 1);
                r += 1;
                let m = self.m.clone();
                ssd.connect_toggled(move |c| m.borrow_mut().archiviazione[ci].dispositivi[di].ssd = c.is_active());
            }
            TipoDispositivo::LettoreOttico => {
                // «Passthrough» vale solo per un lettore del computer
                let passa = casella("_Passthrough", d.passthrough);
                passa.set_sensitive(self.accesso.pieno() && d.supporto.as_deref().and_then(crate::vm::unita_host).is_some());
                passa.set_tooltip_text(Some(&tr(
                    "Consenti al guest di inviare comandi ATAPI direttamente all'unità host, consentendo l'utilizzo di masterizzatori CD/DVD collegati all'host all'interno della MV. Si noti che la scrittura di CD audio all'interno della MV non è ancora supportata.",
                )));
                g.attach(&passa, 1, r, 1, 1);
                r += 1;
                let m = self.m.clone();
                passa.connect_toggled(move |c| m.borrow_mut().archiviazione[ci].dispositivi[di].passthrough = c.is_active());
                let live = casella("_Live CD/DVD", d.live_cd);
                g.attach(&live, 1, r, 1, 1);
                r += 1;
                let m = self.m.clone();
                live.connect_toggled(move |c| m.borrow_mut().archiviazione[ci].dispositivi[di].live_cd = c.is_active());
            }
            TipoDispositivo::LettoreFloppy => {}
        }
        if matches!(c.bus, TipoBus::Sata | TipoBus::Usb | TipoBus::VirtioScsi) {
            let caldo = casella("Collegabile a _caldo", d.collegabile_a_caldo);
            caldo.set_sensitive(nuovo);
            g.attach(&caldo, 1, r, 1, 1);
            let m = self.m.clone();
            caldo.connect_toggled(move |c| m.borrow_mut().archiviazione[ci].dispositivi[di].collegabile_a_caldo = c.is_active());
        }
        self.attributi.append(&titolo_riquadro("Attributi"));
        self.attributi.append(&g);

        // Informazioni sul file
        self.attributi.append(&titolo_riquadro("Informazioni"));
        let gi = griglia();
        let nome_vm = self.m.borrow().nome.clone();
        let righe: Vec<(&str, String)> = match &d.supporto {
            None => vec![("Tipo", "--".into()), ("Dimensione", "--".into()), ("Posizione", "--".into()), ("Collegato a", "--".into())],
            Some(p) if crate::vm::unita_host(p).is_some() => vec![
                ("Tipo", tr("Unità dell'host")),
                ("Dimensione", "--".into()),
                ("Posizione", crate::vm::unita_host(p).unwrap_or_default().to_string()),
                ("Collegato a", nome_vm),
            ],
            Some(p) => {
                let info = supporti::info(Path::new(p));
                if d.tipo == TipoDispositivo::DiscoFisso {
                    vec![
                        ("Tipo (Formato)", format!("{} ({})", tr("Normale"), info.formato)),
                        ("Dimensione virtuale", dimensione(info.dimensione_virtuale)),
                        ("Dimensione effettiva", dimensione(info.dimensione_effettiva)),
                        ("Dettagli di archiviazione", info.allocazione.unwrap_or_else(|| "--".into())),
                        ("Posizione", p.clone()),
                        ("Collegato a", nome_vm),
                    ]
                } else {
                    vec![
                        ("Tipo", tr("Immagine")),
                        ("Dimensione", dimensione(info.dimensione_effettiva)),
                        ("Posizione", p.clone()),
                        ("Collegato a", nome_vm),
                    ]
                }
            }
        };
        for (i, (k, v)) in righe.iter().enumerate() {
            let l = gtk::Label::new(Some(&format!("{}:", tr(k))));
            l.set_xalign(1.0);
            gi.attach(&l, 0, i as i32, 1, 1);
            let val = gtk::Label::new(Some(v));
            val.set_xalign(0.0);
            val.set_selectable(true);
            val.set_wrap(true);
            val.set_wrap_mode(gtk::pango::WrapMode::Char);
            val.set_hexpand(true);
            gi.attach(&val, 1, i as i32, 1, 1);
        }
        self.attributi.append(&gi);
    }

    /// Menu «Tipo»: stesso bus = cambia solo il modello; altro bus = il
    /// controller viene convertito (un solo controller per bus).
    fn cambia_tipo(self: &Rc<Self>, ci: usize, modello: &str) {
        let Some(bus) = bus_del_modello(modello) else { return };
        let esito = {
            let mut vm = self.m.borrow_mut();
            let c = vm.archiviazione[ci].clone();
            if c.modello == modello {
                return;
            }
            if bus == c.bus {
                vm.archiviazione[ci].modello = modello.to_string();
                return;
            }
            if vm.archiviazione.iter().enumerate().any(|(i, x)| i != ci && x.bus == bus) {
                Err(format!("La macchina ha già un controller {}.", bus.etichetta()))
            } else {
                converti(&c, bus, modello).map(|n| vm.archiviazione[ci] = n)
            }
        };
        if let Err(e) = esito {
            avviso(self.finestra.borrow().as_ref(), &e);
        }
        // l'icona, le porte e le voci cambiano: si ridisegna fuori dal segnale
        let s = self.clone();
        glib::idle_add_local_once(move || s.ridisegna());
    }

    /// Le voci di «Aggiungi controller» di un bus già presente sono grigie,
    /// come in VirtualBox (un controller per bus).
    fn aggiorna_menu_controller(&self) {
        let vm = self.m.borrow();
        for (bus, a) in self.azioni_ctl.borrow().iter() {
            a.set_enabled(self.accesso.pieno() && !vm.archiviazione.iter().any(|c| c.bus == *bus));
        }
    }

    fn aggiungi_controller(self: &Rc<Self>, modello: &str) {
        let Some(bus) = bus_del_modello(modello) else { return };
        let mut vm = self.m.borrow_mut();
        if vm.archiviazione.iter().any(|c| c.bus == bus) {
            return; // un solo controller per tipo, come VirtualBox
        }
        vm.archiviazione.push(nuovo_controller_modello(bus, modello));
        let i = vm.archiviazione.len() - 1;
        drop(vm);
        self.sel.set(Selezione::Controller(i));
        self.ridisegna();
    }

    fn aggiungi_dispositivo(self: &Rc<Self>, tipo: TipoDispositivo) {
        let Some(ci) = self.controller_corrente() else { return };
        let (libera, bus) = {
            let c = self.con_tutte_le_porte(ci);
            (prima_libera(&c), c.bus)
        };
        let Some((p, d)) = libera else {
            avviso(self.finestra.borrow().as_ref(), "Il controller non ha più porte libere.");
            return;
        };
        if !accettati(bus).contains(&tipo) {
            return;
        }
        let inserisci = {
            let s = self.clone();
            move |supporto: Option<String>| {
                let mut vm = s.m.borrow_mut();
                vm.archiviazione[ci].dispositivi.push(Collegamento {
                    porta: p,
                    dispositivo: d,
                    tipo,
                    supporto,
                    ssd: false,
                    // aggiunto a macchina accesa: si potrà anche togliere
                    collegabile_a_caldo: s.accesso.accesa(),
                    live_cd: false,
                    passthrough: false,
                });
                allarga(&mut vm.archiviazione[ci]);
                let di = vm.archiviazione[ci].dispositivi.len() - 1;
                drop(vm);
                s.sel.set(Selezione::Dispositivo(ci, di));
                s.ridisegna();
            }
        };
        if tipo == TipoDispositivo::DiscoFisso {
            let s = self.clone();
            let padre = self.finestra.borrow().clone();
            scegli_file(padre.as_ref(), "Scegli un file di disco fisso virtuale", tipo, move |p| {
                registra_supporto(&s.glob, &p);
                inserisci(Some(p.to_string_lossy().into_owned()));
            });
        } else {
            inserisci(None);
        }
    }

    fn rimuovi(self: &Rc<Self>) {
        match self.sel.get() {
            Selezione::Controller(ci) => {
                self.m.borrow_mut().archiviazione.remove(ci);
                self.sel.set(Selezione::Nessuna);
            }
            Selezione::Dispositivo(ci, di) => {
                self.m.borrow_mut().archiviazione[ci].dispositivi.remove(di);
                self.sel.set(Selezione::Controller(ci));
            }
            Selezione::Nessuna => {}
        }
        self.ridisegna();
    }
}

fn titolo_riquadro(t: &str) -> gtk::Label {
    let l = gtk::Label::with_mnemonic(&tr(t));
    l.set_xalign(0.0);
    l.add_css_class("titolo-riquadro");
    l
}

fn avviso(padre: Option<&gtk::Window>, testo: &str) {
    let d = gtk::MessageDialog::new(padre, gtk::DialogFlags::MODAL, gtk::MessageType::Warning, gtk::ButtonsType::Ok, &tr(testo));
    d.connect_response(|d, _| d.close());
    d.present();
}

fn pulsante_icona(icona: &str, suggerimento: &str) -> gtk::Button {
    let b = gtk::Button::new();
    b.set_child(Some(&icone::immagine(icona, 16)));
    b.set_tooltip_text(Some(&tr(suggerimento)));
    b.add_css_class("flat");
    b
}

pub fn archiviazione(m: &Modello, glob: Rc<RefCell<Globale>>, finestra: Rc<RefCell<Option<gtk::Window>>>, accesso: Accesso) -> Sezione {
    let corpo = gtk::Paned::new(gtk::Orientation::Horizontal);
    corpo.set_position(420);
    corpo.set_margin_start(6);
    corpo.set_margin_end(6);
    corpo.set_margin_bottom(6);

    let sinistra = gtk::Box::new(gtk::Orientation::Vertical, 4);
    sinistra.append(&titolo_riquadro("_Dispositivi"));
    let albero = gtk::ListBox::new();
    albero.add_css_class("albero-archiviazione");
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_child(Some(&albero));
    scorri.set_min_content_height(220);
    scorri.set_vexpand(true);
    scorri.add_css_class("riquadro");
    sinistra.append(&scorri);

    let pulsanti = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    pulsanti.set_halign(gtk::Align::End);
    let agg_ctl = gtk::MenuButton::new();
    agg_ctl.set_child(Some(&icone::immagine("aggiungi-controller", 16)));
    agg_ctl.set_tooltip_text(Some(&tr("Aggiungi controller")));
    agg_ctl.add_css_class("flat");
    let menu_ctl = gio::Menu::new();
    for (modello, testo, bus) in MODELLI {
        let voce = gio::MenuItem::new(Some(&tr(testo)), None);
        voce.set_action_and_target_value(Some(&format!("arch-sez.controller-{}", bus.etichetta().to_lowercase())), Some(&modello.to_variant()));
        menu_ctl.append_item(&voce);
    }
    agg_ctl.set_menu_model(Some(&menu_ctl));
    let rim_ctl = pulsante_icona("rimuovi-controller", "Rimuovi controller");
    let agg_disp = gtk::MenuButton::new();
    agg_disp.set_child(Some(&icone::immagine("aggiungi-collegamento", 16)));
    agg_disp.set_tooltip_text(Some(&tr("Aggiungi collegamento")));
    agg_disp.add_css_class("flat");
    let menu_disp = gio::Menu::new();
    agg_disp.set_menu_model(Some(&menu_disp));
    let rim_disp = pulsante_icona("rimuovi-collegamento", "Rimuovi collegamento");
    pulsanti.append(&agg_ctl);
    pulsanti.append(&rim_ctl);
    pulsanti.append(&agg_disp);
    pulsanti.append(&rim_disp);
    sinistra.append(&pulsanti);
    corpo.set_start_child(Some(&sinistra));

    let attributi = gtk::Box::new(gtk::Orientation::Vertical, 2);
    attributi.set_margin_start(8);
    corpo.set_end_child(Some(&attributi));

    let presenti = m
        .borrow()
        .archiviazione
        .iter()
        .enumerate()
        .flat_map(|(i, c)| c.dispositivi.iter().map(move |d| (i, d.porta, d.dispositivo)))
        .collect();
    agg_ctl.set_sensitive(accesso.pieno());
    let stato = Rc::new(Stato {
        m: m.clone(),
        accesso,
        presenti,
        glob,
        finestra,
        sel: Cell::new(Selezione::Nessuna),
        albero: albero.clone(),
        attributi,
        btn_rimuovi_ctl: rim_ctl.clone(),
        btn_agg_disp: agg_disp.clone(),
        menu_disp,
        btn_rimuovi_disp: rim_disp.clone(),
        righe: RefCell::new(Vec::new()),
        blocco: Cell::new(false),
        azioni_ctl: RefCell::new(Vec::new()),
    });

    let azioni = gio::SimpleActionGroup::new();
    // un'azione per bus: le voci dei bus già presenti diventano grigie
    for (_, _, bus) in MODELLI {
        if stato.azioni_ctl.borrow().iter().any(|(b, _)| *b == bus) {
            continue;
        }
        let a = gio::SimpleAction::new(&format!("controller-{}", bus.etichetta().to_lowercase()), Some(glib::VariantTy::STRING));
        let s = stato.clone();
        a.connect_activate(move |_, p| {
            if let Some(m) = p.and_then(|v| v.get::<String>()) {
                s.aggiungi_controller(&m);
            }
        });
        azioni.add_action(&a);
        stato.azioni_ctl.borrow_mut().push((bus, a));
    }
    let a = gio::SimpleAction::new("dispositivo", Some(glib::VariantTy::STRING));
    {
        let s = stato.clone();
        a.connect_activate(move |_, p| {
            let t = match p.and_then(|v| v.get::<String>()).as_deref() {
                Some("disco") => TipoDispositivo::DiscoFisso,
                Some("ottico") => TipoDispositivo::LettoreOttico,
                _ => TipoDispositivo::LettoreFloppy,
            };
            s.aggiungi_dispositivo(t);
        });
    }
    azioni.add_action(&a);
    corpo.insert_action_group("arch-sez", Some(&azioni));

    {
        let s = stato.clone();
        rim_ctl.connect_clicked(move |_| s.rimuovi());
    }
    {
        let s = stato.clone();
        rim_disp.connect_clicked(move |_| s.rimuovi());
    }
    {
        let s = stato.clone();
        albero.connect_row_selected(move |_, r| {
            if s.blocco.get() {
                return;
            }
            if let Some(r) = r {
                let sel = s.righe.borrow().get(r.index() as usize).copied().unwrap_or(Selezione::Nessuna);
                s.sel.set(sel);
                s.mostra_attributi();
            }
        });
    }
    stato.ridisegna();

    Sezione { id: "archiviazione", titolo: "Archiviazione", icona: "sez-archiviazione", corpo: gruppo("Archiviazione", &corpo).upcast(), esperto: vec![], solo_esperto: false }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn posizioni_libere() {
        let mut c = nuovo_controller(TipoBus::Ide);
        assert_eq!(prima_libera(&c), Some((0, 0)));
        c.dispositivi.push(Collegamento { porta: 0, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: None, ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false });
        assert_eq!(prima_libera(&c), Some((0, 1)));
        let s = nuovo_controller(TipoBus::Sata);
        assert_eq!(posizioni(&s).len(), 30);
    }

    #[test]
    fn tipi_come_virtualbox() {
        let ide = nuovo_controller_modello(TipoBus::Ide, "PIIX4");
        assert_eq!(ide.nome, "PIIX4");
        assert_eq!(voci_tipo(&ide), ["PIIX4", "PIIX3", "ICH6", "AHCI", "LsiLogic", "BusLogic", "LsiLogic SAS", "USB", "NVMe", "VirtIO"]);
        let bl = nuovo_controller_modello(TipoBus::Scsi, "BusLogic");
        assert_eq!(voci_tipo(&bl), ["LsiLogic", "BusLogic", "AHCI", "PIIX4", "PIIX3", "ICH6", "LsiLogic SAS", "USB", "NVMe", "VirtIO"]);
        let sas = nuovo_controller_modello(TipoBus::Sas, "LsiLogic SAS");
        assert_eq!(voci_tipo(&sas)[..2], ["LsiLogic SAS", "AHCI"]);
        assert_eq!(sas.porte, 8);
        assert_eq!(voci_tipo(&nuovo_controller_modello(TipoBus::Floppy, "I82078")), ["I82078"]);
        assert_eq!(nuovo_controller_modello(TipoBus::Floppy, "I82078").nome, "Floppy");
        assert_eq!(nuovo_controller_modello(TipoBus::VirtioScsi, "VirtIO").nome, "VirtIO");
        // conversione: i dispositivi passano nelle prime posizioni del nuovo bus
        let mut s = nuovo_controller_modello(TipoBus::Sata, "AHCI");
        for p in [3, 7] {
            s.dispositivi.push(Collegamento { porta: p, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: None, ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false });
        }
        let i = converti(&s, TipoBus::Ide, "PIIX4").unwrap();
        assert_eq!(i.nome, "AHCI");
        assert_eq!(i.dispositivi.iter().map(|d| (d.porta, d.dispositivo)).collect::<Vec<_>>(), [(0, 0), (0, 1)]);
        for p in 0..3 {
            s.dispositivi.push(Collegamento { porta: 10 + p, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: None, ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false });
        }
        assert!(converti(&s, TipoBus::Ide, "PIIX4").is_err(), "IDE ha 4 posizioni");
    }
}
