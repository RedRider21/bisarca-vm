// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Esportazione delle macchine in un'applicazione virtuale: OVF 0.9, 1.0 e
//! 2.0, in una cartella (.ovf) o in un archivio unico (.ova). La descrizione è
//! scritta come quella di VirtualBox 7.2, compresa la configurazione completa
//! della macchina, così VirtualBox la riprende per intero e gli altri
//! programmi leggono la parte standard.
//!
//! I dischi si scrivono compressi direttamente al loro posto nell'archivio.
//! Tutto nasce in una cartella provvisoria accanto alla destinazione: se
//! qualcosa va storto (o si annulla) non resta niente.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use gtk::glib;

use crate::cifratura::{self, Chiavi};
use crate::vm::*;
use crate::{ovf, supporti};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Formato {
    Ovf09,
    Ovf10,
    Ovf20,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CriterioMac {
    Nessuno,
    SoloNat,
    Tutti,
}

/// Una macchina e quello che si scrive di lei nella descrizione.
#[derive(Clone, Debug, Default)]
pub struct Macchina {
    pub vm: Vm,
    pub percorso: PathBuf,
    pub nome: String,
    pub prodotto: String,
    pub indirizzo_prodotto: String,
    pub venditore: String,
    pub indirizzo_venditore: String,
    pub versione: String,
    pub descrizione: String,
    pub licenza: String,
}

#[derive(Clone, Debug)]
pub struct Opzioni {
    /// .ova o .ovf
    pub file: PathBuf,
    pub formato: Formato,
    pub mac: CriterioMac,
    pub manifesto: bool,
    pub iso: bool,
}

/// Un disco o un'immagine da mettere nel pacchetto.
#[derive(Clone, Debug)]
struct Supporto {
    da: String,
    nome: String,
    ottico: bool,
    capacita: u64,
    uuid: String,
    id: String,
}

#[derive(Debug)]
pub struct Piano {
    op: Opzioni,
    descrizione: String,
    supporti: Vec<Supporto>,
    pub avvisi: Vec<String>,
}

// ------------------------------------------------------------------------ XML

fn protetto(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' | '\t' => o.push(c),
            // gli altri caratteri di controllo in XML non esistono
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => o.push(c),
        }
    }
    o
}

#[derive(Default)]
struct Xml {
    testo: String,
    aperti: Vec<String>,
}

type Attributi<'a> = &'a [(&'a str, &'a str)];

impl Xml {
    fn testa(&mut self, nome: &str, a: Attributi) {
        self.testo.push_str(&"  ".repeat(self.aperti.len()));
        self.testo.push('<');
        self.testo.push_str(nome);
        for (k, v) in a {
            // in un attributo l'andata a capo diventerebbe uno spazio
            self.testo.push_str(&format!(" {k}=\"{}\"", protetto(v).replace('\n', "&#10;").replace('\t', "&#9;")));
        }
    }
    fn apri(&mut self, nome: &str, a: Attributi) {
        self.testa(nome, a);
        self.testo.push_str(">\n");
        self.aperti.push(nome.into());
    }
    fn chiudi(&mut self) {
        if let Some(n) = self.aperti.pop() {
            self.testo.push_str(&format!("{}</{n}>\n", "  ".repeat(self.aperti.len())));
        }
    }
    fn vuoto(&mut self, nome: &str, a: Attributi) {
        self.testa(nome, a);
        self.testo.push_str("/>\n");
    }
    fn foglia(&mut self, nome: &str, a: Attributi, testo: &str) {
        self.testa(nome, a);
        self.testo.push_str(&format!(">{}</{nome}>\n", protetto(testo)));
    }
    /// Sezione di OVF, anche come la scriveva la versione 0.9.
    fn sezione(&mut self, f: Formato, nome: &str, a: Attributi, info: &str) {
        if f == Formato::Ovf09 {
            let tipo = format!("ovf:{nome}_Type");
            let mut v = vec![("xsi:type", tipo.as_str())];
            v.extend_from_slice(a);
            self.apri(if nome == "VirtualSystem" { "Content" } else { "Section" }, &v);
        } else {
            self.apri(nome, a);
        }
        self.foglia("Info", &[], info);
    }
}

fn si(v: bool) -> &'static str {
    if v { "true" } else { "false" }
}

// ------------------------------------------------------------- corrispondenze

/// Codice CIM e nome generico del sistema, come li scrive VirtualBox 7.2.
fn codice_so(id: &str) -> (u32, &'static str) {
    let b64 = id.ends_with("_64");
    let base = id.trim_end_matches("_64");
    let inizia = |v: &[&str]| v.iter().any(|x| base.starts_with(x));
    let generico = match () {
        _ if inizia(&["Fedora", "ArchLinux", "Gentoo", "Xandros"]) => "Linux26",
        _ if inizia(&["Lubuntu", "Xubuntu"]) => "Ubuntu",
        _ if base == "Linux" => return (36, "Linux"),
        _ if inizia(&["MacOS"]) => return (2, "MacOS_64"),
        _ if inizia(&["Windows10", "Windows11"]) && b64 => return (120, "Windows10_64"),
        _ if inizia(&["Windows2019", "Windows2022", "Windows2025"]) => return (118, "Windows2016_64"),
        _ if inizia(&["Windows7"]) => return (105, "Windows7_64"),
        _ if inizia(&["WindowsNT"]) => return (18, "WindowsNT4"),
        _ => base,
    };
    ovf::CIM
        .iter()
        .filter(|(_, n)| n.ends_with("_64") == b64 && generico.starts_with(n.trim_end_matches("_64")))
        .max_by_key(|(_, n)| n.len())
        .copied()
        .unwrap_or(if b64 { (102, "Other_64") } else { (1, "Other") })
}

/// (type del file .vbox, ResourceSubType di OVF, nome del controller, ResourceType)
fn controller(c: &Controller) -> (&'static str, &'static str, &'static str, &'static str) {
    match c.bus {
        TipoBus::Ide => match c.modello.as_str() {
            "PIIX3" => ("PIIX3", "PIIX3", "ideController", "5"),
            // OVF non ha un nome per ICH6
            "ICH6" => ("ICH6", "PIIX4", "ideController", "5"),
            _ => ("PIIX4", "PIIX4", "ideController", "5"),
        },
        TipoBus::Sata => ("AHCI", "AHCI", "sataController", "20"),
        TipoBus::Scsi if c.modello == "BusLogic" => ("BusLogic", "buslogic", "scsiController", "6"),
        TipoBus::Scsi => ("LsiLogic", "lsilogic", "scsiController", "6"),
        TipoBus::Sas => ("LsiLogicSas", "lsilogicsas", "scsiController", "6"),
        TipoBus::Nvme => ("NVMe", "NVMe", "nvmeController", "20"),
        TipoBus::VirtioScsi => ("VirtioSCSI", "VirtioSCSI", "virtioSCSIController", "20"),
        TipoBus::Floppy => ("I82078", "", "", ""),
        TipoBus::Usb => ("USB", "", "", ""),
    }
}

/// (type del file .vbox, ResourceSubType di OVF)
fn scheda(m: ModelloScheda) -> (&'static str, Option<&'static str>) {
    match m {
        ModelloScheda::PcnetPci => ("Am79C970A", Some("PCNet32")),
        ModelloScheda::PcnetFast => ("Am79C973", Some("PCNet32")),
        ModelloScheda::E1000T => ("82543GC", Some("E1000")),
        ModelloScheda::E1000Server => ("82545EM", Some("E1000")),
        ModelloScheda::Virtio => ("virtio", None),
        ModelloScheda::Usb => ("usbnet", None),
        // VirtualBox non ha queste due: la scheda che ha di suo
        ModelloScheda::E1000 | ModelloScheda::E1000e | ModelloScheda::Rtl8139 => ("82540EM", Some("E1000")),
    }
}

fn rete_ovf(c: Connessione) -> &'static str {
    match c {
        Connessione::Nat => "NAT",
        Connessione::Bridge => "Bridged",
        Connessione::ReteInterna => "Internal",
        Connessione::SoloHost => "HostOnly",
        Connessione::Generico => "Generic",
        Connessione::ReteNat => "NATNetwork",
        Connessione::ReteCloud => "Cloud",
        Connessione::NonConnessa => "Null",
    }
}

fn condivisione(v: &str) -> Option<&'static str> {
    match v {
        "Da host a guest" => Some("HostToGuest"),
        "Da guest a host" => Some("GuestToHost"),
        "Bidirezionale" => Some("Bidirectional"),
        _ => None,
    }
}

// ----------------------------------------------------- configurazione completa

fn configurazione(x: &mut Xml, m: &Macchina, dischi: &[(usize, usize, usize)], supporti: &[Supporto], mac: CriterioMac) {
    let vm = &m.vm;
    let s = &vm.sistema;
    let adesso = glib::DateTime::now_utc().and_then(|d| d.format("%Y-%m-%dT%H:%M:%SZ")).map(|s| s.to_string()).unwrap_or_default();
    let uuid = format!("{{{}}}", vm.uuid);
    x.apri("vbox:Machine", &[("ovf:required", "false"), ("version", "1.19-linux"), ("uuid", &uuid), ("name", &m.nome), ("OSType", vm.tipo().id), ("snapshotFolder", "Snapshots"), ("lastStateChange", &adesso)]);
    x.foglia("ovf:Info", &[], "Complete VirtualBox machine configuration in VirtualBox format");
    if !m.descrizione.is_empty() {
        x.foglia("Description", &[], &m.descrizione);
    }

    // ---- impostazioni della finestra, e quello che VirtualBox non ha ----
    let i = &vm.interfaccia;
    let mut extra: Vec<(String, String)> = Vec::new();
    match i.aspetto.as_str() {
        "Schermo intero" => extra.push(("GUI/Fullscreen".into(), "true".into())),
        "Scalata" => extra.push(("GUI/Scale".into(), "true".into())),
        _ => {}
    }
    for (k, v) in [("GUI/ShowMiniToolBar", i.mini_barra_schermo_intero), ("GUI/MenuBar/Enabled", i.barra_menu), ("GUI/StatusBar/Enabled", i.barra_stato)] {
        if !v {
            extra.push((k.into(), "false".into()));
        }
    }
    if i.mini_barra_in_alto {
        extra.push(("GUI/MiniToolBarAlignment".into(), "Top".into()));
    }
    if vm.schermo.fattore_scala != 100 {
        extra.push(("GUI/ScaleFactor".into(), format!("{}", vm.schermo.fattore_scala as f64 / 100.0)));
    }
    let nome_di = |v: serde_json::Result<serde_json::Value>| v.ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    if matches!(vm.schermo.scheda, SchedaGrafica::VirtioGpu | SchedaGrafica::Qxl | SchedaGrafica::Cirrus) {
        extra.push((crate::vbox::EXTRA_SCHERMO.into(), nome_di(serde_json::to_value(vm.schermo.scheda))));
    }
    for (n, r) in vm.rete.iter().enumerate() {
        if matches!(r.modello, ModelloScheda::E1000e | ModelloScheda::Rtl8139) {
            extra.push((format!("{}{n}", crate::vbox::EXTRA_RETE), nome_di(serde_json::to_value(r.modello))));
        }
    }
    if !extra.is_empty() {
        x.apri("ExtraData", &[]);
        for (k, v) in &extra {
            x.vuoto("ExtraDataItem", &[("name", k), ("value", v)]);
        }
        x.chiudi();
    }

    let uh = format!("{{{}}}", vm.uuid_hardware);
    let a = [("uuid", uh.as_str())];
    x.apri("Hardware", if vm.uuid_hardware.is_empty() { &[] } else { &a });
    x.vuoto("Memory", &[("RAMSize", &s.memoria_mb.to_string())]);
    x.vuoto("HID", &[("Pointing", match s.puntamento.as_str() {
        "Tavoletta USB" => "USBTablet",
        "Tavoletta USB multitocco" => "USBMultiTouch",
        "TouchScreen e TouchPad Multi-Touch USB" => "USBMTScreenPlusPad",
        _ => "PS2Mouse",
    })]);
    let para = match s.paravirtualizzazione.as_str() {
        "KVM" => Some("KVM"),
        "Hyper-V" => Some("HyperV"),
        "Minimale" => Some("Minimal"),
        "Vecchia generazione" => Some("Legacy"),
        "Nessuna" => Some("None"),
        _ => None,
    };
    if let Some(p) = para {
        x.vuoto("Paravirt", &[("provider", p)]);
    }
    x.apri("Boot", &[]);
    let mut ordine = s.ordine_avvio.iter().filter(|o| o.1).map(|o| match o.0 {
        DispositivoAvvio::Floppy => "Floppy",
        DispositivoAvvio::Ottico => "DVD",
        DispositivoAvvio::DiscoFisso => "HardDisk",
        DispositivoAvvio::Rete => "Network",
    });
    for n in 1..=4 {
        x.vuoto("Order", &[("position", &n.to_string()), ("device", ordine.next().unwrap_or("None"))]);
    }
    x.chiudi();
    let windows = vm.tipo().famiglia == "Microsoft Windows";
    let grafica = match vm.schermo.scheda {
        SchedaGrafica::Nessuna => "None",
        SchedaGrafica::VgaStandard | SchedaGrafica::Cirrus if !windows => "VBoxVGA",
        // quella che VirtualBox dà a Windows
        _ if windows => "VBoxSVGA",
        _ => "VMSVGA",
    };
    x.vuoto("Display", &[
        ("controller", grafica),
        ("VRAMSize", &vm.schermo.memoria_video_mb.clamp(1, 256).to_string()),
        ("monitorCount", &vm.schermo.monitor.clamp(1, 8).to_string()),
        ("accelerate3D", si(vm.schermo.accelerazione_3d)),
    ]);
    x.vuoto("RemoteDisplay", &[("enabled", si(vm.schermo.desktop_remoto))]);
    x.vuoto("Firmware", &[("type", if s.firmware == Firmware::Efi { "EFI" } else { "BIOS" })]);
    x.apri("BIOS", &[]);
    x.vuoto("IOAPIC", &[("enabled", si(s.io_apic || s.cpu > 1))]);
    x.vuoto("SmbiosUuidLittleEndian", &[("enabled", "true")]);
    x.vuoto("AutoSerialNumGen", &[("enabled", "true")]);
    x.chiudi();
    match s.tpm.as_str() {
        "1.2" => x.vuoto("TrustedPlatformModule", &[("type", "v1_2"), ("location", "")]),
        "2.0" => x.vuoto("TrustedPlatformModule", &[("type", "v2_0"), ("location", "")]),
        _ => {}
    }

    // ---- USB ----
    if vm.usb.abilitato || !vm.usb.filtri.is_empty() {
        x.apri("USB", &[]);
        if vm.usb.abilitato {
            x.apri("Controllers", &[]);
            let v: &[(&str, &str)] = match vm.usb.controller {
                ControllerUsb::Ohci => &[("OHCI", "OHCI")],
                ControllerUsb::Ehci => &[("OHCI", "OHCI"), ("EHCI", "EHCI")],
                ControllerUsb::Xhci => &[("xHCI", "XHCI")],
            };
            for (n, t) in v {
                x.vuoto("Controller", &[("name", n), ("type", t)]);
            }
            x.chiudi();
        }
        if !vm.usb.filtri.is_empty() {
            x.apri("DeviceFilters", &[]);
            for f in &vm.usb.filtri {
                let mut a = vec![("name", f.nome.as_str()), ("active", si(f.attivo))];
                for (k, v) in [("vendorId", &f.id_produttore), ("productId", &f.id_prodotto), ("revision", &f.revisione), ("manufacturer", &f.produttore), ("product", &f.prodotto), ("serialNumber", &f.numero_serie), ("port", &f.porta)] {
                    if !v.is_empty() {
                        a.push((k, v));
                    }
                }
                match f.remoto.as_str() {
                    "Sì" => a.push(("remote", "1")),
                    "No" => a.push(("remote", "0")),
                    _ => {}
                }
                x.vuoto("DeviceFilter", &a);
            }
            x.chiudi();
        }
        x.chiudi();
    }

    // ---- rete ----
    x.apri("Network", &[]);
    for (n, r) in vm.rete.iter().enumerate() {
        let n = n.to_string();
        let mut a = vec![("slot", n.as_str()), ("enabled", si(r.abilitata))];
        let tieni = match mac {
            CriterioMac::Tutti => true,
            CriterioMac::SoloNat => r.connessione == Connessione::Nat,
            CriterioMac::Nessuno => false,
        };
        if tieni && !r.mac.is_empty() {
            a.push(("MACAddress", &r.mac));
        }
        a.push(("cable", si(r.cavo_collegato)));
        match r.modalita_promiscua.as_str() {
            "Permetti MV" => a.push(("promiscuousModePolicy", "AllowNetwork")),
            "Permetti tutto" => a.push(("promiscuousModePolicy", "AllowAll")),
            _ => {}
        }
        a.push(("type", scheda(r.modello).0));
        x.apri("Adapter", &a);
        let nome = [("name", r.nome.as_str())];
        match r.connessione {
            Connessione::Nat => {
                x.apri("NAT", &[]);
                for (k, p) in r.inoltro_porte.iter().enumerate() {
                    let (ph, po) = (p.porta_host.to_string(), p.porta_ospite.to_string());
                    let nome = if p.nome.is_empty() { format!("Rule {}", k + 1) } else { p.nome.clone() };
                    let mut a = vec![("name", nome.as_str()), ("proto", if p.protocollo == "UDP" { "0" } else { "1" })];
                    if !p.ip_host.is_empty() {
                        a.push(("hostip", &p.ip_host));
                    }
                    a.push(("hostport", &ph));
                    if !p.ip_ospite.is_empty() {
                        a.push(("guestip", &p.ip_ospite));
                    }
                    a.push(("guestport", &po));
                    x.vuoto("Forwarding", &a);
                }
                x.chiudi();
            }
            Connessione::ReteNat => x.vuoto("NATNetwork", &nome),
            Connessione::ReteCloud => x.vuoto("CloudNetwork", &nome),
            Connessione::Bridge => x.vuoto("BridgedInterface", &nome),
            Connessione::ReteInterna => x.vuoto("InternalNetwork", &nome),
            Connessione::SoloHost => x.vuoto("HostOnlyInterface", &nome),
            Connessione::Generico => x.vuoto("GenericInterface", &[("driver", &r.nome)]),
            Connessione::NonConnessa => {}
        }
        x.chiudi();
    }
    x.chiudi();

    // le porte seriali: l'hardware, senza i file e le pipe di questo computer
    if vm.porte_seriali.iter().any(|p| p.abilitata) {
        x.apri("UART", &[]);
        for (n, p) in vm.porte_seriali.iter().enumerate().filter(|(_, p)| p.abilitata) {
            x.vuoto("Port", &[("slot", &n.to_string()), ("enabled", "true"), ("IOBase", &p.porta_io.to_lowercase()), ("IRQ", &p.irq), ("hostMode", "Disconnected")]);
        }
        x.chiudi();
    }
    let a = &vm.audio;
    let mut v = vec![("controller", match a.controller {
        ControllerAudio::IntelHda => "HDA",
        ControllerAudio::Ac97 => "AC97",
        ControllerAudio::Sb16 => "SB16",
    })];
    if a.driver == "Audio Null" {
        v.push(("driver", "Null"));
    } else {
        v.push(("useDefault", "true"));
    }
    v.extend([("enabled", si(a.abilitato)), ("enabledIn", si(a.ingresso)), ("enabledOut", si(a.uscita))]);
    x.vuoto("AudioAdapter", &v);
    if let Some(m) = condivisione(&vm.appunti_condivisi) {
        x.vuoto("Clipboard", &[("mode", m)]);
    }
    if let Some(m) = condivisione(&vm.trascinamento) {
        x.vuoto("DragAndDrop", &[("mode", m)]);
    }

    // ---- archiviazione ----
    x.apri("StorageControllers", &[]);
    for (ci, c) in vm.archiviazione.iter().enumerate() {
        let porte = if c.bus == TipoBus::Ide { 2 } else { c.porte.max(1) };
        x.apri("StorageController", &[("name", &c.nome), ("type", controller(c).0), ("PortCount", &porte.to_string()), ("useHostIOCache", si(c.cache_host)), ("Bootable", "true")]);
        for (di, d) in c.dispositivi.iter().enumerate() {
            let (porta, disp) = (d.porta.to_string(), d.dispositivo.to_string());
            let mut a = Vec::new();
            match d.tipo {
                TipoDispositivo::LettoreOttico => a.extend([("passthrough", "false"), ("type", "DVD")]),
                TipoDispositivo::LettoreFloppy => a.push(("type", "Floppy")),
                TipoDispositivo::DiscoFisso => {
                    a.push(("type", "HardDisk"));
                    if d.ssd {
                        a.push(("nonrotational", "true"));
                    }
                }
            }
            if d.live_cd && d.tipo == TipoDispositivo::LettoreOttico {
                a.push(("tempeject", "true"));
            }
            a.extend([("hotpluggable", si(d.collegabile_a_caldo)), ("port", &porta), ("device", &disp)]);
            match dischi.iter().find(|x| (x.0, x.1) == (ci, di)) {
                Some((_, _, i)) => {
                    x.apri("AttachedDevice", &a);
                    x.vuoto("Image", &[("uuid", &format!("{{{}}}", supporti[*i].uuid))]);
                    x.chiudi();
                }
                None => x.vuoto("AttachedDevice", &a),
            }
        }
        x.chiudi();
    }
    x.chiudi();
    x.vuoto("RTC", &[("localOrUTC", if s.orologio_utc { "UTC" } else { "local" })]);
    x.vuoto("Chipset", &[("type", if s.chipset == "ICH9" { "ICH9" } else { "PIIX3" })]);
    x.apri("CPU", &[("count", &s.cpu.to_string()), ("executionCap", &s.cap_esecuzione.clamp(1, 100).to_string())]);
    if !s.paginazione_nidificata {
        x.vuoto("HardwareVirtExNestedPaging", &[("enabled", "false")]);
    }
    x.vuoto("PAE", &[("enabled", si(s.pae_nx))]);
    if s.vt_nidificata {
        x.vuoto("NestedHWVirt", &[("enabled", "true")]);
    }
    x.vuoto("LongMode", &[("enabled", si(vm.tipo().id.ends_with("_64")))]);
    x.chiudi();
    x.chiudi();
    x.chiudi();
}

// ------------------------------------------------------------ hardware standard

struct Hardware<'a> {
    x: &'a mut Xml,
    formato: Formato,
    n: u32,
}

impl Hardware<'_> {
    /// Un pezzo di hardware; i campi vanno in ordine alfabetico. Rende il suo numero.
    fn voce(&mut self, tag: &str, didascalia: &str, descrizione: &str, prima: &[(&str, &str)], dopo: &[(&str, &str)]) -> u32 {
        self.n += 1;
        let (tag, p) = match (self.formato, tag) {
            (Formato::Ovf20, "StorageItem") => ("StorageItem", "sasd"),
            (Formato::Ovf20, "EthernetPortItem") => ("EthernetPortItem", "epasd"),
            _ => ("Item", "rasd"),
        };
        self.x.apri(tag, &[]);
        let n = self.n.to_string();
        let mut f = |k: &str, v: &str| self.x.foglia(&format!("{p}:{k}"), &[], v);
        let (sinistra, destra): (Vec<&(&str, &str)>, Vec<&(&str, &str)>) = prima.iter().partition(|c| c.0 < "Caption");
        sinistra.iter().for_each(|c| f(c.0, c.1));
        f("Caption", didascalia);
        destra.iter().for_each(|c| f(c.0, c.1));
        f("Description", descrizione);
        if self.formato == Formato::Ovf10 {
            f("ElementName", didascalia);
        }
        dopo.iter().filter(|c| c.0 < "InstanceID").for_each(|c| f(c.0, c.1));
        f(if self.formato == Formato::Ovf09 { "InstanceId" } else { "InstanceID" }, &n);
        dopo.iter().filter(|c| c.0 > "InstanceID").for_each(|c| f(c.0, c.1));
        self.x.chiudi();
        self.n
    }
}

fn hardware(x: &mut Xml, m: &Macchina, dischi: &[(usize, usize, usize)], supporti: &[Supporto], formato: Formato) {
    let vm = &m.vm;
    x.sezione(formato, "VirtualHardwareSection", &[], "Virtual hardware requirements for a virtual machine");
    x.apri("System", &[]);
    x.foglia("vssd:ElementName", &[], "Virtual Hardware Family");
    x.foglia(if formato == Formato::Ovf09 { "vssd:InstanceId" } else { "vssd:InstanceID" }, &[], "0");
    x.foglia("vssd:VirtualSystemIdentifier", &[], &m.nome);
    x.foglia("vssd:VirtualSystemType", &[], if formato == Formato::Ovf09 { "vmx-6" } else { "virtualbox-2.2" });
    x.chiudi();
    let mut h = Hardware { x, formato, n: 0 };
    let (cpu, ram) = (vm.sistema.cpu.to_string(), vm.sistema.memoria_mb.to_string());
    h.voce("Item", &format!("{cpu} virtual CPU{}", if vm.sistema.cpu == 1 { "" } else { "s" }), "Number of virtual CPUs", &[], &[("ResourceType", "3"), ("VirtualQuantity", &cpu)]);
    h.voce("Item", &format!("{ram} MB of memory"), "Memory Size", &[("AllocationUnits", "MegaBytes")], &[("ResourceType", "4"), ("VirtualQuantity", &ram)]);
    // (controller, canale IDE) → numero nella descrizione
    let mut numeri: Vec<(usize, u32, u32)> = Vec::new();
    for (ci, c) in vm.archiviazione.iter().enumerate() {
        let (_, modello, nome, tipo) = controller(c);
        if tipo.is_empty() {
            continue;
        }
        for canale in 0..if c.bus == TipoBus::Ide { 2 } else { 1 } {
            let k = canale.to_string();
            let mut prima = vec![("Address", k.as_str())];
            if formato == Formato::Ovf09 {
                prima.push(("BusNumber", &k));
            }
            let n = h.voce("Item", &format!("{nome}{canale}"), &format!("{} Controller", c.bus.etichetta()), &prima, &[("ResourceSubType", modello), ("ResourceType", tipo)]);
            numeri.push((ci, canale, n));
        }
    }
    if vm.audio.abilitato {
        h.voce("Item", "sound", "Sound Card", &[("AddressOnParent", "3"), ("AutomaticAllocation", "false")], &[("ResourceSubType", "ensoniq1371"), ("ResourceType", "35")]);
    }
    let (mut nd, mut nc) = (0, 0);
    for (ci, c) in vm.archiviazione.iter().enumerate() {
        for (di, d) in c.dispositivi.iter().enumerate() {
            let canale = if c.bus == TipoBus::Ide { d.porta } else { 0 };
            let Some(padre) = numeri.iter().find(|n| (n.0, n.1) == (ci, canale)).map(|n| n.2.to_string()) else { continue };
            let posto = if c.bus == TipoBus::Ide { d.dispositivo } else { d.porta }.to_string();
            let risorsa = dischi.iter().find(|x| (x.0, x.1) == (ci, di)).map(|x| format!("ovf:/disk/{}", supporti[x.2].id));
            let mut dopo: Vec<(&str, &str)> = risorsa.iter().map(|r| ("HostResource", r.as_str())).collect();
            dopo.push(("Parent", &padre));
            if d.tipo == TipoDispositivo::LettoreOttico {
                nc += 1;
                dopo.push(("ResourceType", "15"));
                h.voce("StorageItem", &format!("cdrom{nc}"), "CD-ROM Drive", &[("AddressOnParent", &posto), ("AutomaticAllocation", "true")], &dopo);
            } else if risorsa.is_some() {
                nd += 1;
                dopo.push(("ResourceType", "17"));
                h.voce("StorageItem", &format!("disk{nd}"), "Disk Image", &[("AddressOnParent", &posto)], &dopo);
            }
        }
    }
    for r in vm.rete.iter().filter(|r| r.abilitata) {
        let rete = rete_ovf(r.connessione);
        let mut dopo: Vec<(&str, &str)> = scheda(r.modello).1.map(|t| ("ResourceSubType", t)).into_iter().collect();
        dopo.push(("ResourceType", "10"));
        h.voce("EthernetPortItem", &format!("Ethernet adapter on '{rete}'"), "", &[("AutomaticAllocation", "true"), ("Connection", rete)], &dopo);
    }
    if vm.usb.abilitato {
        h.voce("Item", "usb", "USB Controller", &[("Address", "0")], &[("ResourceType", "23")]);
    }
    x.chiudi();
}

fn descrizione(macchine: &[(Macchina, Vec<(usize, usize, usize)>)], supporti: &[Supporto], op: &Opzioni) -> String {
    let f = op.formato;
    let mut x = Xml { testo: "<?xml version=\"1.0\"?>\n".into(), aperti: Vec::new() };
    let (versione, spazio) = match f {
        Formato::Ovf09 => ("0.9", "http://www.vmware.com/schema/ovf/1/envelope"),
        Formato::Ovf10 => ("1.0", "http://schemas.dmtf.org/ovf/envelope/1"),
        Formato::Ovf20 => ("2.0", "http://schemas.dmtf.org/ovf/envelope/2"),
    };
    const CIM2: &str = "http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/";
    let (rasd, vssd) = (format!("{CIM2}CIM_ResourceAllocationSettingData"), format!("{CIM2}CIM_VirtualSystemSettingData"));
    let (epasd, sasd) = (format!("{CIM2}CIM_EthernetPortAllocationSettingData.xsd"), format!("{CIM2}CIM_StorageAllocationSettingData.xsd"));
    let mut a = vec![
        ("ovf:version", versione), ("xml:lang", "en-US"), ("xmlns", spazio), ("xmlns:ovf", spazio), ("xmlns:rasd", &rasd), ("xmlns:vssd", &vssd),
        ("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance"), ("xmlns:vbox", "http://www.virtualbox.org/ovf/machine"),
    ];
    if f == Formato::Ovf20 {
        a.extend([("xmlns:epasd", epasd.as_str()), ("xmlns:sasd", &sasd)]);
    }
    x.apri("Envelope", &a);
    let vuota = supporti.is_empty();
    if vuota { x.vuoto("References", &[]) } else { x.apri("References", &[]) }
    for (i, s) in supporti.iter().enumerate() {
        x.vuoto("File", &[("ovf:id", &format!("file{}", i + 1)), ("ovf:href", &s.nome)]);
    }
    if !vuota {
        x.chiudi();
    }
    x.sezione(f, "DiskSection", &[], "List of the virtual disks used in the package");
    for (i, s) in supporti.iter().enumerate() {
        let formato = match (s.ottico, f) {
            (true, _) => "http://www.ecma-international.org/publications/standards/Ecma-119.htm",
            (_, Formato::Ovf09) => "http://www.vmware.com/specifications/vmdk.html#sparse",
            _ => "http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized",
        };
        x.vuoto("Disk", &[("ovf:capacity", &s.capacita.to_string()), ("ovf:diskId", &s.id), ("ovf:fileRef", &format!("file{}", i + 1)), ("ovf:format", formato), ("vbox:uuid", &s.uuid)]);
    }
    x.chiudi();
    let mut reti: Vec<&str> = macchine.iter().flat_map(|m| &m.0.vm.rete).filter(|r| r.abilitata).map(|r| rete_ovf(r.connessione)).collect();
    reti.sort_unstable();
    reti.dedup();
    x.sezione(f, "NetworkSection", &[], "Logical networks used in the package");
    for r in reti {
        x.apri("Network", &[("ovf:name", r)]);
        x.foglia("Description", &[], "Logical network used by this appliance.");
        x.chiudi();
    }
    x.chiudi();
    let raccolta = macchine.len() > 1;
    if raccolta {
        if f == Formato::Ovf09 {
            x.apri("Content", &[("xsi:type", "ovf:VirtualSystemCollection_Type"), ("ovf:id", "VirtualBox")]);
        } else {
            x.apri("VirtualSystemCollection", &[("ovf:id", "VirtualBox")]);
        }
        x.foglia("Info", &[], "A collection of virtual machines");
    }
    for (m, dischi) in macchine {
        x.sezione(f, "VirtualSystem", &[("ovf:id", &m.nome)], "A virtual machine");
        let campi = [("Product", &m.prodotto), ("Vendor", &m.venditore), ("Version", &m.versione), ("ProductUrl", &m.indirizzo_prodotto), ("VendorUrl", &m.indirizzo_venditore)];
        if campi.iter().any(|c| !c.1.is_empty()) {
            x.sezione(f, "ProductSection", &[], "Meta-information about the installed software");
            for (k, v) in campi.iter().filter(|c| !c.1.is_empty()) {
                x.foglia(k, &[], v);
            }
            x.chiudi();
        }
        if !m.descrizione.is_empty() {
            x.sezione(f, "AnnotationSection", &[], "A human-readable annotation");
            x.foglia("Annotation", &[], &m.descrizione);
            x.chiudi();
        }
        if !m.licenza.is_empty() {
            x.sezione(f, "EulaSection", &[], "License agreement for the virtual system");
            x.foglia("License", &[], &m.licenza);
            x.chiudi();
        }
        let id = m.vm.tipo().id;
        let (codice, generico) = codice_so(id);
        x.sezione(f, "OperatingSystemSection", &[("ovf:id", &codice.to_string())], "The kind of installed guest operating system");
        x.foglia("Description", &[], generico);
        x.foglia("vbox:OSType", &[("ovf:required", "false")], id);
        x.chiudi();
        hardware(&mut x, m, dischi, supporti, f);
        configurazione(&mut x, m, dischi, supporti, op.mac);
        x.chiudi();
    }
    while !x.aperti.is_empty() {
        x.chiudi();
    }
    x.testo
}

// ------------------------------------------------------------------ preparazione

/// OVF non ha i dischi USB, e VirtualBox non riprende una macchina con SCSI e
/// SAS insieme (rifiuta anche quella esportata da lui): passano al controller
/// SATA, dove il sistema li ritrova come dischi normali.
fn sposta_su_sata(vm: &mut Vm, nome: &str, avvisi: &mut Vec<String>) {
    let scsi = vm.archiviazione.iter().any(|c| c.bus == TipoBus::Scsi);
    for (bus, si, perche) in [(TipoBus::Usb, true, "il formato OVF non li prevede"), (TipoBus::Sas, scsi, "VirtualBox non importa SCSI e SAS insieme")] {
        if !si {
            continue;
        }
        let mut spostati = Vec::new();
        for c in vm.archiviazione.iter_mut().filter(|c| c.bus == bus) {
            spostati.append(&mut c.dispositivi);
        }
        vm.archiviazione.retain(|c| c.bus != bus);
        if spostati.is_empty() {
            continue;
        }
        avvisi.push(format!("«{nome}»: i dispositivi del controller {} passano al controller SATA, perché {perche}.", bus.etichetta()));
        if !vm.archiviazione.iter().any(|c| c.bus == TipoBus::Sata) {
            vm.archiviazione.push(Controller { nome: "SATA".into(), bus: TipoBus::Sata, modello: "AHCI".into(), porte: 1, cache_host: false, dispositivi: Vec::new() });
        }
        let c = vm.archiviazione.iter_mut().find(|c| c.bus == TipoBus::Sata).unwrap();
        for mut d in spostati {
            // in fondo: molti BIOS avviano solo il primo disco, che resta il suo
            let ultima = c.dispositivi.iter().map(|x| x.porta + 1).max().unwrap_or(0);
            d.porta = if ultima < 30 { ultima } else { (0..).find(|p| !c.dispositivi.iter().any(|x| x.porta == *p)).unwrap() };
            d.dispositivo = 0;
            c.porte = c.porte.max(d.porta + 1);
            c.dispositivi.push(d);
        }
    }
}

/// Un nome che sta nei 100 caratteri dell'intestazione di un archivio.
fn nome_corto(n: &str) -> String {
    let mut n = ovf::nome_pulito(n);
    while n.len() > 80 {
        n.pop();
    }
    n.trim_end().to_string()
}

fn archivio(p: &Path) -> Result<bool, String> {
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("ova") => Ok(true),
        Some("ovf") => Ok(false),
        _ => Err("Il file deve finire con .ova o con .ovf.".into()),
    }
}

/// Controlla tutto e scrive la descrizione, senza toccare il disco.
pub fn prepara(macchine: &[Macchina], op: &Opzioni) -> Result<Piano, String> {
    if macchine.is_empty() {
        return Err("Scegli almeno una macchina virtuale da esportare.".into());
    }
    let ova = archivio(&op.file)?;
    let dir = op.file.parent().filter(|d| d.is_dir()).ok_or("La cartella di destinazione non esiste.")?;
    let (mut supporti, mut avvisi, mut pronte) = (Vec::<Supporto>::new(), Vec::new(), Vec::new());
    let mut nomi: Vec<String> = Vec::new();
    for m in macchine {
        let mut m = m.clone();
        m.nome = m.nome.trim().to_string();
        if m.nome.is_empty() {
            return Err("Il nome della macchina virtuale è vuoto.".into());
        }
        if nomi.contains(&m.nome) {
            return Err(format!("Due macchine hanno lo stesso nome, «{}»: cambiane uno.", m.nome));
        }
        nomi.push(m.nome.clone());
        match m.vm.stato {
            StatoVm::InEsecuzione | StatoVm::InPausa => return Err(format!("La macchina «{}» è accesa: spegnila prima di esportarla.", m.nome)),
            StatoVm::Inaccessibile => return Err(format!("La macchina «{}» non è accessibile.", m.nome)),
            _ => {}
        }
        sposta_su_sata(&mut m.vm, &m.nome, &mut avvisi);
        if m.vm.sistema.tpm != "Nessuno" {
            avvisi.push(format!("«{}»: il contenuto del TPM non entra nell'applicazione virtuale, come in VirtualBox. Se il sistema usa BitLocker servirà la chiave di ripristino.", m.nome));
        }
        let mut dischi = Vec::new();
        for (ci, c) in m.vm.archiviazione.iter().enumerate() {
            for (di, d) in c.dispositivi.iter().enumerate() {
                let Some(da) = d.supporto.clone().filter(|s| !s.is_empty() && unita_host(s).is_none()) else { continue };
                let ottico = match d.tipo {
                    TipoDispositivo::DiscoFisso => false,
                    TipoDispositivo::LettoreOttico if op.iso => true,
                    _ => continue,
                };
                if !Path::new(&da).is_file() {
                    if ottico {
                        avvisi.push(format!("«{}»: l'immagine «{da}» non c'è più, il lettore ottico sarà vuoto.", m.nome));
                        continue;
                    }
                    return Err(format!("Il disco «{da}» non c'è."));
                }
                let n = supporti.len() + 1;
                let capacita = if ottico { fs::metadata(&da).map(|m| m.len()).unwrap_or(0) } else { supporti::info(Path::new(&da)).dimensione_virtuale };
                dischi.push((ci, di, supporti.len()));
                supporti.push(Supporto {
                    nome: format!("{}-disk{n:03}.{}", nome_corto(&m.nome), if ottico { "iso" } else { "vmdk" }),
                    ottico,
                    capacita,
                    uuid: glib::uuid_string_random().to_string(),
                    id: format!("{}{n}", if ottico { "iso" } else { "vmdisk" }),
                    da,
                });
            }
        }
        pronte.push((m, dischi));
    }
    if !ova {
        // mai scrivere sopra i dischi di qualcun altro
        if let Some(s) = supporti.iter().find(|s| dir.join(&s.nome).exists()) {
            return Err(format!("Nella cartella c'è già il file «{}»: scegli un'altra cartella o un altro nome.", s.nome));
        }
    }
    Ok(Piano { descrizione: descrizione(&pronte, &supporti, op), op: op.clone(), supporti, avvisi })
}

/// Dischi cifrati di cui serve la password.
pub fn da_aprire(macchine: &[Macchina]) -> Vec<String> {
    macchine.iter().flat_map(|m| cifratura::dischi(&m.vm)).flat_map(|d| supporti::strati(&d)).filter(|s| cifratura::cifrato(Path::new(s))).fold(Vec::new(), |mut v, s| {
        if !v.contains(&s) {
            v.push(s);
        }
        v
    })
}

// -------------------------------------------------------------------- scrittura

/// Intestazione ustar; oltre 8 GB la misura è binaria, come fa VirtualBox.
fn intestazione(nome: &str, lungo: u64) -> [u8; 512] {
    let mut b = [0u8; 512];
    b[..nome.len()].copy_from_slice(nome.as_bytes());
    b[100..108].copy_from_slice(b"0000640\0");
    b[108..116].copy_from_slice(b"0000000\0");
    b[116..124].copy_from_slice(b"0000000\0");
    if lungo < 1 << 33 {
        b[124..136].copy_from_slice(format!("{lungo:011o}\0").as_bytes());
    } else {
        b[128..136].copy_from_slice(&lungo.to_be_bytes());
        b[124] = 0x80;
    }
    let ora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    b[136..148].copy_from_slice(format!("{ora:011o}\0").as_bytes());
    b[148..156].fill(b' ');
    b[156] = b'0';
    b[257..265].copy_from_slice(b"ustar\x0000");
    b[265..272].copy_from_slice(b"bisarca");
    b[297..304].copy_from_slice(b"bisarca");
    let somma: u32 = b.iter().map(|x| *x as u32).sum();
    b[148..156].copy_from_slice(format!("{somma:06o}\0 ").as_bytes());
    b
}

/// Cartella provvisoria, tolta comunque vada.
struct Provvisoria(PathBuf);

impl Drop for Provvisoria {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn riga_manifesto(f: Formato, nome: &str, c: glib::Checksum) -> String {
    format!("{} ({nome}) = {}\n", if f == Formato::Ovf20 { "SHA256" } else { "SHA1" }, c.string().unwrap_or_default())
}

impl Piano {
    fn somma(&self) -> Result<glib::Checksum, String> {
        glib::Checksum::new(if self.op.formato == Formato::Ovf20 { glib::ChecksumType::Sha256 } else { glib::ChecksumType::Sha1 }).ok_or_else(|| "algoritmo del manifesto non disponibile".into())
    }

    /// Crea l'applicazione virtuale. `avanzamento` va da 0 a 1.
    pub fn esegui(&self, chiavi: &Chiavi, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
        self.scrivi(chiavi, avanzamento, annulla).map_err(|e| {
            if e.contains("No space left") || e.contains("os error 28") { "Lo spazio sul disco di destinazione è finito.".into() } else { e }
        })
    }

    fn scrivi(&self, chiavi: &Chiavi, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
        let e = |x: std::io::Error| x.to_string();
        let ova = archivio(&self.op.file)?;
        let dir = self.op.file.parent().unwrap_or(Path::new("."));
        let finale = self.op.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let fusto = nome_corto(&self.op.file.file_stem().unwrap_or_default().to_string_lossy());
        let tmp = Provvisoria(dir.join(format!(".bisarca-{}.parziale", glib::uuid_string_random())));
        fs::create_dir(&tmp.0).map_err(|x| format!("{}: {x}", dir.display()))?;
        let mut manifesto = String::new();
        if self.op.manifesto {
            let mut c = self.somma()?;
            c.update(self.descrizione.as_bytes());
            manifesto = riga_manifesto(self.op.formato, &format!("{fusto}.ovf"), c);
        }
        let mut f = if ova {
            let mut f = File::options().read(true).write(true).create_new(true).open(tmp.0.join("ova")).map_err(e)?;
            aggiungi(&mut f, &format!("{fusto}.ovf"), self.descrizione.as_bytes())?;
            Some(f)
        } else {
            fs::write(tmp.0.join("ovf"), &self.descrizione).map_err(e)?;
            None
        };
        let pesi: Vec<f64> = self.supporti.iter().map(|s| supporti::strati(&s.da).iter().map(|d| fs::metadata(d).map(|m| m.len()).unwrap_or(0)).sum::<u64>().max(1) as f64).collect();
        let totale: f64 = pesi.iter().sum::<f64>().max(1.0);
        let mut fatto = 0.0;
        for (s, peso) in self.supporti.iter().zip(&pesi) {
            // la conversione è quasi tutto il lavoro, poi si rilegge per l'impronta
            let quota = if self.op.manifesto { 0.9 } else { 1.0 };
            let parte = |da: f64, a: f64, x: f64| avanzamento(((fatto + peso * (da + (a - da) * x.clamp(0.0, 1.0))) / totale).min(1.0));
            let (file, posto) = match f.as_mut() {
                Some(f) => (tmp.0.join("ova"), f.seek(SeekFrom::End(0)).map_err(e)? + 512),
                None => (tmp.0.join(&s.nome), 0),
            };
            if let Some(f) = f.as_mut() {
                f.write_all(&[0; 512]).map_err(e)?;
            }
            if s.ottico {
                copia(&s.da, &file, posto, s.capacita, &|x| parte(0.0, quota, x), annulla)?;
            } else {
                self.disco(s, &file, posto, &tmp.0, chiavi, &|x| parte(0.0, quota, x), annulla)?;
            }
            let lungo = fs::metadata(&file).map_err(e)?.len() - posto;
            if self.op.manifesto {
                let mut c = self.somma()?;
                let mut l = File::open(&file).map_err(e)?;
                l.seek(SeekFrom::Start(posto)).map_err(e)?;
                a_blocchi(&mut l, lungo, &|x| parte(quota, 1.0, x), annulla, &mut |b| {
                    c.update(b);
                    Ok(())
                })?;
                manifesto.push_str(&riga_manifesto(self.op.formato, &s.nome, c));
            }
            if let Some(f) = f.as_mut() {
                f.seek(SeekFrom::Start(posto - 512)).map_err(e)?;
                f.write_all(&intestazione(&s.nome, lungo)).map_err(e)?;
                f.set_len(posto + lungo.div_ceil(512) * 512).map_err(e)?;
            }
            fatto += peso;
        }
        if annulla.load(Ordering::Relaxed) {
            return Err("Operazione annullata.".into());
        }
        let sposta = |da: &str, a: PathBuf| fs::rename(tmp.0.join(da), &a).map_err(|x| format!("{}: {x}", a.display()));
        if let Some(mut f) = f {
            if self.op.manifesto {
                f.seek(SeekFrom::End(0)).map_err(e)?;
                aggiungi(&mut f, &format!("{fusto}.mf"), manifesto.as_bytes())?;
            }
            let fine = f.metadata().map_err(e)?.len();
            f.set_len(fine + 1024).map_err(e)?;
            f.sync_all().map_err(e)?;
            return sposta("ova", dir.join(finale));
        }
        for (i, s) in self.supporti.iter().enumerate() {
            let a = dir.join(&s.nome);
            // comparso mentre si lavorava, o un guasto: si torna indietro
            let r = if a.exists() { Err(format!("Nella cartella c'è già il file «{}»: scegli un'altra cartella o un altro nome.", s.nome)) } else { sposta(&s.nome, a) };
            if let Err(e) = r {
                self.supporti[..i].iter().for_each(|s| drop(fs::remove_file(dir.join(&s.nome))));
                return Err(e);
            }
        }
        let mf = self.op.file.with_extension("mf");
        if self.op.manifesto {
            fs::write(tmp.0.join("mf"), manifesto).map_err(e)?;
            sposta("mf", mf)?;
        } else if self.op.file.exists() {
            // quello dell'esportazione che si sta sostituendo non vale più
            let _ = fs::remove_file(mf);
        }
        sposta("ovf", dir.join(finale))
    }

    /// Scrive un disco come VMDK compresso a partire da `posto` dentro `file`.
    #[allow(clippy::too_many_arguments)]
    fn disco(&self, s: &Supporto, file: &Path, posto: u64, tmp: &Path, chiavi: &Chiavi, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
        let vuoti = tmp.join("vuoto");
        fs::create_dir_all(&vuoti).map_err(|e| e.to_string())?;
        // il nome del file finisce scritto dentro il disco
        let v = vuoti.join(&s.nome);
        let o = Command::new(supporti::qemu_img())
            .args(["create", "-q", "-f", "vmdk", "-o", "subformat=streamOptimized,adapter_type=lsilogic"])
            .arg(&v)
            .arg(s.capacita.to_string())
            .output()
            .map_err(|e| format!("{}: {e}", supporti::qemu_img()))?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
        }
        let testa = fs::read(&v).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&v);
        let mut f = File::options().write(true).create(true).truncate(false).open(file).map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(posto)).and_then(|_| f.write_all(&testa)).map_err(|e| e.to_string())?;
        drop(f);
        let a = format!("driver=vmdk,file.driver=raw,file.offset={posto},file.file.driver=file,file.file.filename={}", file.to_string_lossy().replace(',', ",,"));
        cifratura::converti_in(&s.da, &supporti::formato_qemu(Path::new(&s.da)), chiavi, &a, avanzamento, annulla)
    }
}

/// Aggiunge in fondo all'archivio un file già in memoria.
fn aggiungi(f: &mut File, nome: &str, b: &[u8]) -> Result<(), String> {
    let mut v = intestazione(nome, b.len() as u64).to_vec();
    v.extend_from_slice(b);
    v.resize(v.len().div_ceil(512) * 512, 0);
    f.write_all(&v).map_err(|e| e.to_string())
}

fn a_blocchi(da: &mut File, lungo: u64, avanzamento: &dyn Fn(f64), annulla: &AtomicBool, usa: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let mut b = vec![0u8; 1 << 20];
    let mut fatto = 0u64;
    while fatto < lungo {
        if annulla.load(Ordering::Relaxed) {
            return Err("Operazione annullata.".into());
        }
        let n = b.len().min((lungo - fatto) as usize);
        da.read_exact(&mut b[..n]).map_err(|e| e.to_string())?;
        usa(&b[..n])?;
        fatto += n as u64;
        avanzamento(fatto as f64 / lungo as f64);
    }
    Ok(())
}

fn copia(da: &str, a: &Path, posto: u64, lungo: u64, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
    let mut l = File::open(da).map_err(|e| format!("{da}: {e}"))?;
    let mut s = File::options().write(true).create(true).truncate(false).open(a).map_err(|e| e.to_string())?;
    s.seek(SeekFrom::Start(posto)).map_err(|e| e.to_string())?;
    a_blocchi(&mut l, lungo, avanzamento, annulla, &mut |b| s.write_all(b).map_err(|e| e.to_string()))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::ovf::test::{cartella, dischi, globale, qemu_img};

    fn completa(d: &Path) -> Macchina {
        let (_, vmdk) = dischi(d);
        fs::write(d.join("uno.vmdk"), vmdk).unwrap();
        let p = |n: &str| Some(d.join(n).to_string_lossy().into_owned());
        // un differenziale: nel pacchetto deve finire il contenuto completo
        qemu_img(&["convert", "-O", "qcow2", &p("d.raw").unwrap(), &p("base.qcow2").unwrap()]);
        qemu_img(&["create", "-q", "-f", "qcow2", "-b", &p("base.qcow2").unwrap(), "-F", "qcow2", &p("sopra, con virgola.qcow2").unwrap()]);
        fs::write(d.join("cd.iso"), [vec![0u8; 32769], b"CD001".to_vec(), vec![7u8; 5000]].concat()).unwrap();
        let c = |porta, dispositivo, tipo, supporto| Collegamento { porta, dispositivo, tipo, supporto, ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false };
        let k = |nome: &str, bus, modello: &str, porte, dispositivi| Controller { nome: nome.into(), bus, modello: modello.into(), porte, cache_host: false, dispositivi };
        let mut vm = Vm { uuid: glib::uuid_string_random().into(), nome: "Prova & <altro>".into(), tipo_so: "Ubuntu_64".into(), ..Default::default() };
        vm.sistema = Sistema { memoria_mb: 1500, cpu: 3, cap_esecuzione: 70, chipset: "ICH9".into(), firmware: Firmware::Efi, puntamento: "Mouse PS/2".into(), orologio_utc: false, pae_nx: false, vt_nidificata: true, paravirtualizzazione: "KVM".into(), ..Default::default() };
        vm.sistema.ordine_avvio = vec![(DispositivoAvvio::DiscoFisso, true), (DispositivoAvvio::Rete, true), (DispositivoAvvio::Floppy, false), (DispositivoAvvio::Ottico, false)];
        vm.schermo.scheda = SchedaGrafica::VirtioGpu;
        vm.schermo.monitor = 2;
        vm.interfaccia.barra_stato = false;
        vm.archiviazione = vec![
            k("IDE", TipoBus::Ide, "PIIX4", 2, vec![c(1, 0, TipoDispositivo::LettoreOttico, p("cd.iso")), c(1, 1, TipoDispositivo::LettoreOttico, None)]),
            k("SATA", TipoBus::Sata, "AHCI", 4, vec![Collegamento { ssd: true, ..c(2, 0, TipoDispositivo::DiscoFisso, p("sopra, con virgola.qcow2")) }]),
            k("SAS", TipoBus::Sas, "LsiLogic SAS", 1, vec![c(0, 0, TipoDispositivo::DiscoFisso, p("uno.vmdk"))]),
            k("USB", TipoBus::Usb, "USB", 1, vec![c(0, 0, TipoDispositivo::DiscoFisso, p("uno.vmdk"))]),
            k("Floppy", TipoBus::Floppy, "I82078", 1, vec![c(0, 0, TipoDispositivo::LettoreFloppy, None)]),
        ];
        vm.rete[0].abilitata = true;
        vm.rete[0].mac = "080027AABB01".into();
        vm.rete[0].inoltro_porte.push(InoltroPorta { nome: "ssh".into(), protocollo: "TCP".into(), ip_host: "127.0.0.1".into(), porta_host: 2222, ip_ospite: String::new(), porta_ospite: 22 });
        vm.rete[1] = SchedaRete { abilitata: true, connessione: Connessione::ReteInterna, nome: "lan".into(), modello: ModelloScheda::Rtl8139, mac: "080027AABB02".into(), cavo_collegato: false, ..Default::default() };
        vm.audio.controller = ControllerAudio::Ac97;
        vm.usb = Usb { abilitato: true, controller: ControllerUsb::Ehci, filtri: vec![FiltroUsb { nome: "F".into(), attivo: false, id_produttore: "046d".into(), remoto: "No".into(), ..Default::default() }] };
        vm.appunti_condivisi = "Bidirezionale".into();
        vm.cartelle_condivise.push(CartellaCondivisa { nome: "c".into(), percorso: "/home/segreto".into(), ..Default::default() });
        Macchina { nome: vm.nome.clone(), percorso: d.join("x.bvm"), prodotto: "P".into(), versione: "2".into(), indirizzo_venditore: "http://v".into(), descrizione: "due\nrighe \"così\"".into(), licenza: "Licenza".into(), vm, ..Default::default() }
    }

    #[test]
    fn andata_e_ritorno() {
        let d = cartella("esporta");
        let m = completa(&d);
        let mut altra = Macchina { nome: "Vuota".into(), ..Default::default() };
        altra.vm.tipo_so = "Windows11_64".into();
        for (n, (est, formato, mac, manifesto, iso, due)) in [
            ("ova", Formato::Ovf10, CriterioMac::SoloNat, true, true, false),
            ("ovf", Formato::Ovf20, CriterioMac::Tutti, true, true, true),
            ("ova", Formato::Ovf09, CriterioMac::Nessuno, false, false, true),
            ("ovf", Formato::Ovf09, CriterioMac::Tutti, false, true, false),
        ].into_iter().enumerate() {
            let u = d.join(format!("fuori{n}"));
            fs::create_dir(&u).unwrap();
            let op = Opzioni { file: u.join(format!("Città.{est}")), formato, mac, manifesto, iso };
            let elenco = if due { vec![m.clone(), altra.clone()] } else { vec![m.clone()] };
            let piano = prepara(&elenco, &op).unwrap();
            assert!(piano.avvisi[0].contains("USB") && !piano.descrizione.contains("segreto"), "{:?}", piano.avvisi);
            let visto = std::cell::Cell::new(0.0f64);
            piano.esegui(&Chiavi::new(), &|f| { assert!(f >= visto.get() - 1e-9, "{f}"); visto.set(f) }, &AtomicBool::new(false)).unwrap();
            assert!(visto.get() > 0.99);
            // niente di provvisorio
            assert_eq!(fs::read_dir(&u).unwrap().count(), if est == "ova" { 1 } else { 1 + manifesto as usize + 3 + iso as usize });

            let mut glob = globale(&d);
            glob.cartella_macchine = d.join(format!("VM{n}"));
            let app = ovf::leggi(&op.file, &glob).unwrap();
            assert_eq!((app.macchine.len(), app.manifesto.len()), (elenco.len(), if manifesto { 4 + iso as usize } else { 0 }));
            let r = &app.macchine[0];
            assert_eq!((r.prodotto.as_str(), r.versione.as_str(), r.indirizzo_venditore.as_str(), r.licenza.as_str(), r.vm.descrizione.as_str()), ("P", "2", "http://v", "Licenza", "due\nrighe \"così\""));
            let j = |s: &dyn Fn(&Vm) -> serde_json::Value| (s(&r.vm), s(&m.vm));
            let (a, b) = j(&|v| serde_json::to_value(&v.sistema).unwrap());
            assert_eq!(a, b);
            let (a, b) = j(&|v| serde_json::to_value((&v.usb, &v.audio, &v.appunti_condivisi, v.schermo.scheda, v.schermo.monitor, &v.tipo_so)).unwrap());
            assert_eq!(a, b);
            for (k, (x, y)) in r.vm.rete.iter().zip(&m.vm.rete).enumerate() {
                assert_eq!((x.abilitata, x.connessione, &x.nome, x.modello, x.cavo_collegato, &x.inoltro_porte), (y.abilitata, y.connessione, &y.nome, y.modello, y.cavo_collegato, &y.inoltro_porte));
                if k < 2 {
                    assert_eq!(x.mac == y.mac, mac == CriterioMac::Tutti || (mac == CriterioMac::SoloNat && k == 0), "{k}");
                }
            }
            let ar = &r.vm.archiviazione;
            assert_eq!(ar.iter().map(|c| (c.bus, c.modello.as_str(), c.dispositivi.len())).collect::<Vec<_>>(), [(TipoBus::Ide, "PIIX4", 2), (TipoBus::Sata, "AHCI", 2), (TipoBus::Sas, "LsiLogic SAS", 1), (TipoBus::Floppy, "I82078", 1)]);
            assert!(ar[1].dispositivi[0].ssd && ar[1].dispositivi[1].porta == 3);
            if due {
                assert_eq!(app.macchine[1].vm.tipo_so, "Windows11_64");
            }
            let op = ovf::Opzioni { mac: crate::clonazione::CriterioMac::Tutti, qcow2: true, dati_aggiuntivi: true, istantanee: false };
            let piani = app.prepara(&app.macchine, &[], &op, &glob).unwrap();
            assert!(!piani[0].vm.interfaccia.barra_stato);
            app.importa(&piani, &|_| {}, &AtomicBool::new(false)).unwrap();
            for (_, f) in &piani[0].copie {
                if f.extension().unwrap() == "iso" {
                    assert_eq!(fs::read(f).unwrap(), fs::read(d.join("cd.iso")).unwrap());
                } else {
                    qemu_img(&["compare", "-f", "raw", "-F", "qcow2", &d.join("d.raw").to_string_lossy(), &f.to_string_lossy()]);
                }
            }
            assert_eq!(piani[0].copie.len(), 3 + iso as usize);
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn errori_e_annullamento() {
        let d = cartella("esporta-no");
        let m = completa(&d);
        let op = |f: &str| Opzioni { file: d.join(f), formato: Formato::Ovf10, mac: CriterioMac::SoloNat, manifesto: true, iso: true };
        let errore = |m: &[Macchina], f: &str| prepara(m, &op(f)).unwrap_err();
        assert!(errore(&[], "a.ova").contains("almeno una"));
        assert!(errore(std::slice::from_ref(&m), "a.zip").contains(".ova"));
        assert!(errore(std::slice::from_ref(&m), "manca/a.ova").contains("non esiste"));
        assert!(errore(&[m.clone(), m.clone()], "a.ova").contains("stesso nome"));
        let mut accesa = m.clone();
        accesa.vm.stato = StatoVm::InPausa;
        assert!(errore(&[accesa], "a.ova").contains("accesa"));
        let prima = fs::read_dir(&d).unwrap().count();
        fs::write(d.join("a.ova"), "vecchio").unwrap();
        let p = prepara(std::slice::from_ref(&m), &op("a.ova")).unwrap();
        assert!(p.esegui(&Chiavi::new(), &|_| {}, &AtomicBool::new(true)).unwrap_err().contains("annullata"));
        // annullata: il file di prima resta, e nient'altro
        assert_eq!((fs::read(d.join("a.ova")).unwrap(), fs::read_dir(&d).unwrap().count()), (b"vecchio".to_vec(), prima + 1));
        // un disco altrui con lo stesso nome non si tocca
        let altrui = prepara(std::slice::from_ref(&m), &op("a.ovf")).unwrap().supporti[1].nome.clone();
        fs::write(d.join(&altrui), "mio").unwrap();
        assert!(errore(std::slice::from_ref(&m), "a.ovf").contains("c'è già"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn disco_cifrato() {
        let d = cartella("esporta-cifrato");
        dischi(&d);
        let p = |n: &str| d.join(n).to_string_lossy().into_owned();
        qemu_img(&["convert", "--object", "secret,id=a,data=segreta", "-O", "qcow2", "-o", "encrypt.format=luks,encrypt.key-secret=a,encrypt.iter-time=10", &p("d.raw"), &p("c.qcow2")]);
        // un differenziale in chiaro sopra una base cifrata
        qemu_img(&["create", "-q", "-u", "-f", "qcow2", "-b", &p("c.qcow2"), "-F", "qcow2", &p("s.qcow2"), "4M"]);
        let disco = Collegamento { porta: 0, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: Some(p("s.qcow2")), ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false };
        let vm = Vm { archiviazione: vec![Controller { nome: "S".into(), bus: TipoBus::Sata, modello: "AHCI".into(), porte: 1, cache_host: false, dispositivi: vec![disco] }], ..Default::default() };
        let m = [Macchina { nome: "c".into(), vm, ..Default::default() }];
        assert_eq!(da_aprire(&m), [p("c.qcow2")]);
        let piano = prepara(&m, &Opzioni { file: d.join("x.ovf"), formato: Formato::Ovf10, mac: CriterioMac::Tutti, manifesto: false, iso: false }).unwrap();
        let no = AtomicBool::new(false);
        assert!(piano.esegui(&Chiavi::new(), &|_| {}, &no).unwrap_err().contains("password"));
        assert!(!d.join("x.ovf").exists());
        piano.esegui(&Chiavi::from([(p("c.qcow2"), "segreta".to_string())]), &|_| {}, &no).unwrap();
        qemu_img(&["compare", "-f", "raw", "-F", "vmdk", &p("d.raw"), &p("c-disk001.vmdk")]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn scsi_e_sas_insieme() {
        let k = |bus, n| Controller { nome: "x".into(), bus, modello: String::new(), porte: 1, cache_host: false, dispositivi: (0..n).map(|porta| Collegamento { porta, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: None, ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false }).collect() };
        let mut vm = Vm { archiviazione: vec![k(TipoBus::Scsi, 1), k(TipoBus::Sas, 2)], ..Default::default() };
        let mut avvisi = Vec::new();
        sposta_su_sata(&mut vm, "x", &mut avvisi);
        assert_eq!(vm.archiviazione.iter().map(|c| (c.bus, c.porte, c.dispositivi.len())).collect::<Vec<_>>(), [(TipoBus::Scsi, 1, 1), (TipoBus::Sata, 2, 2)]);
        assert!(avvisi.len() == 1 && avvisi[0].contains("SAS"));
    }

    #[test]
    fn codici_e_archivio() {
        for (id, n) in [("Debian12_64", 96), ("Debian12", 95), ("Fedora_64", 100), ("ArchLinux_64", 100), ("Windows11_64", 120), ("Windows10", 119), ("Windows81_64", 117), ("Windows8_64", 114), ("Windows2022_64", 118), ("Windows2012_64", 112), ("Windows7", 105), ("WindowsNT3x", 18), ("Lubuntu24_LTS_64", 94), ("Other", 1), ("Other_64", 102), ("Linux26_64", 100), ("Linux_64", 36), ("RedHat9_64", 80), ("MacOS1013_64", 2), ("Oracle_64", 109), ("OS2Warp4", 12), ("DOS", 14)] {
            assert_eq!(codice_so(id).0, n, "{id}");
        }
        // misure oltre 8 GB, rilette dal nostro lettore
        let d = cartella("tar");
        let f = d.join("x");
        let mut s = File::create(&f).unwrap();
        s.write_all(&intestazione("grande", 9 << 30)).unwrap();
        s.set_len(512 + (9 << 30) + 1024).unwrap();
        assert_eq!(ovf::voci_tar(&mut File::open(&f).unwrap()).unwrap()[0].lungo, 9 << 30);
        fs::remove_dir_all(d).unwrap();
    }

    /// Con macchine vere: BISARCA_BVM=<file.bvm>[:<file.bvm>] BISARCA_FUORI=<file>
    /// [BISARCA_OVF=0.9|2.0].
    #[test]
    #[ignore]
    fn esporta_vera() {
        let v: Vec<Macchina> = std::env::var("BISARCA_BVM").expect("BISARCA_BVM").split(':').map(|p| {
            let vm = crate::config::carica_vm(Path::new(p)).unwrap();
            Macchina { nome: vm.nome.clone(), descrizione: vm.descrizione.clone(), percorso: p.into(), vm, ..Default::default() }
        }).collect();
        let formato = match std::env::var("BISARCA_OVF").as_deref() {
            Ok("0.9") => Formato::Ovf09,
            Ok("2.0") => Formato::Ovf20,
            _ => Formato::Ovf10,
        };
        let op = Opzioni { file: std::env::var("BISARCA_FUORI").expect("BISARCA_FUORI").into(), formato, mac: CriterioMac::Tutti, manifesto: true, iso: true };
        let p = prepara(&v, &op).unwrap();
        println!("avvisi: {:#?}", p.avvisi);
        let t = std::time::Instant::now();
        p.esegui(&Chiavi::new(), &|_| {}, &AtomicBool::new(false)).unwrap();
        println!("esportata in {:?}", t.elapsed());
    }
}
