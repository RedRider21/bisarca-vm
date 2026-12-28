// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Importazione delle applicazioni virtuali: OVF 0.9, 1.0 e 2.0, in una
//! cartella (.ovf) o in un archivio unico (.ova, che è un tar). Capisce le
//! aggiunte di VirtualBox (la configurazione completa della macchina) e quelle
//! di VMware (sistema, firmware).
//!
//! I dischi si convertono leggendoli direttamente dentro l'archivio, senza
//! estrarli prima. Un'applicazione virtuale arriva spesso da sconosciuti:
//! i nomi dei file non possono uscire dalla sua cartella, un disco non può
//! richiamare altri file del computer, e le impostazioni che agiscono sul
//! computer (cartelle condivise, seriali su file...) non si importano.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use gtk::glib;

use crate::clonazione::CriterioMac;
use crate::config::{self, Globale};
use crate::vm::*;
use crate::xml::{self, Nodo};
use crate::vbox_file::{self, Firmati};
use crate::{media, so, strati, supporti, vbox};

/// Un disco non ancora importato: «ovf:N», N posto nell'elenco `dischi`.
pub const PREFISSO: &str = "ovf:";
/// Un OVF è un testo: oltre questa misura non lo è.
const MASSIMO_OVF: u64 = 32 << 20;

// ------------------------------------------------------------------ archivio

#[derive(Clone, Debug, PartialEq)]
pub struct Voce {
    pub nome: String,
    pub inizio: u64,
    pub lungo: u64,
}

fn numero_tar(b: &[u8]) -> Option<u64> {
    if b[0] & 0x80 != 0 {
        // misure oltre 8 GB: binario invece che ottale
        return b.iter().enumerate().try_fold(0u64, |n, (i, x)| n.checked_mul(256)?.checked_add(if i == 0 { x & 0x7f } else { *x } as u64));
    }
    let s = std::str::from_utf8(b).ok()?.trim_matches([' ', '\0']);
    if s.is_empty() { Some(0) } else { u64::from_str_radix(s, 8).ok() }
}

/// Elenca i file di un archivio tar (ustar, GNU e pax), senza leggerli.
pub fn voci_tar(f: &mut File) -> Result<Vec<Voce>, String> {
    let rotto = || "l'archivio è danneggiato o non è un file OVA".to_string();
    let totale = f.metadata().map_err(|e| e.to_string())?.len();
    let mut v: Vec<Voce> = Vec::new();
    let (mut pos, mut nome_lungo, mut misura) = (0u64, None::<String>, None::<u64>);
    let mut b = [0u8; 512];
    while pos + 512 <= totale {
        f.seek(SeekFrom::Start(pos)).and_then(|_| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
        if b.iter().all(|x| *x == 0) {
            break;
        }
        let somma: u64 = b.iter().enumerate().map(|(i, x)| if (148..156).contains(&i) { 32 } else { *x as u64 }).sum();
        if numero_tar(&b[148..156]) != Some(somma) {
            return Err(rotto());
        }
        let testo = |b: &[u8]| String::from_utf8_lossy(b.split(|x| *x == 0).next().unwrap_or(b)).into_owned();
        let tipo = b[156];
        let speciale = matches!(tipo, b'L' | b'K' | b'x' | b'g');
        let lungo = if speciale { None } else { misura.take() }.or_else(|| numero_tar(&b[124..136])).ok_or_else(rotto)?;
        let inizio = pos + 512;
        let fine = inizio.checked_add(lungo).filter(|x| *x <= totale).ok_or("l'archivio è incompleto: forse lo scaricamento si è interrotto")?;
        if speciale {
            if lungo > 1 << 20 {
                return Err(rotto());
            }
            let mut d = vec![0u8; lungo as usize];
            f.read_exact(&mut d).map_err(|e| e.to_string())?;
            match tipo {
                b'L' => nome_lungo = Some(testo(&d)),
                b'x' => {
                    // righe «lunghezza chiave=valore\n»
                    let mut r = &d[..];
                    while let Some(sp) = r.iter().position(|c| *c == b' ') {
                        let n: usize = std::str::from_utf8(&r[..sp]).ok().and_then(|s| s.parse().ok()).filter(|n| *n > sp && *n <= r.len()).ok_or_else(rotto)?;
                        let riga = String::from_utf8_lossy(&r[sp + 1..n]).into_owned();
                        match riga.trim_end_matches('\n').split_once('=') {
                            Some(("path", p)) => nome_lungo = Some(p.into()),
                            Some(("size", s)) => misura = s.parse().ok(),
                            _ => {}
                        }
                        r = &r[n..];
                    }
                }
                _ => {}
            }
        } else {
            let mut nome = testo(&b[..100]);
            if &b[257..263] == b"ustar\0" && b[345] != 0 {
                nome = format!("{}/{nome}", testo(&b[345..500]));
            }
            let nome = nome_lungo.take().unwrap_or(nome);
            // solo i file normali: collegamenti e cartelle non servono
            if matches!(tipo, b'0' | 0 | b'7') {
                v.push(Voce { nome: nome.trim_start_matches("./").into(), inizio, lungo });
            }
        }
        pos = fine.div_ceil(512) * 512;
    }
    if v.is_empty() {
        return Err(rotto());
    }
    Ok(v)
}

/// Da dove si leggono i file dell'applicazione.
#[derive(Clone, Debug)]
pub enum Fonte {
    Archivio { file: PathBuf, voci: Vec<Voce> },
    Cartella(PathBuf),
}

/// Un pezzo di file del computer.
#[derive(Clone, Debug)]
struct Pezzo {
    file: PathBuf,
    inizio: u64,
    lungo: u64,
}

impl Pezzo {
    fn apri(&self) -> Result<std::io::Take<File>, String> {
        let mut f = File::open(&self.file).map_err(|e| format!("{}: {e}", self.file.display()))?;
        f.seek(SeekFrom::Start(self.inizio)).map_err(|e| e.to_string())?;
        Ok(f.take(self.lungo))
    }
    fn leggi(&self, da: u64, n: usize) -> Vec<u8> {
        let mut v = Vec::new();
        if let Ok(mut f) = File::open(&self.file) {
            if f.seek(SeekFrom::Start(self.inizio + da)).is_ok() {
                let _ = f.take((n as u64).min(self.lungo.saturating_sub(da))).read_to_end(&mut v);
            }
        }
        v
    }
}

/// «%20» → spazio: alcuni programmi scrivono i nomi come indirizzi.
fn decodifica(s: &str) -> String {
    glib::Uri::unescape_string(s, None::<&str>).map(|g| g.to_string()).unwrap_or_else(|| s.to_string())
}

impl Fonte {
    fn pezzo(&self, href: &str) -> Result<Pezzo, String> {
        if href.contains("://") {
            return Err(format!("il file «{href}» sta in rete: scarica l'applicazione virtuale completa"));
        }
        let manca = || format!("nell'applicazione virtuale manca il file «{href}»");
        for n in [href.to_string(), decodifica(href)] {
            let n = n.trim_start_matches("./");
            match self {
                Fonte::Archivio { file, voci } => {
                    if let Some(v) = voci.iter().find(|v| v.nome == n) {
                        return Ok(Pezzo { file: file.clone(), inizio: v.inizio, lungo: v.lungo });
                    }
                }
                Fonte::Cartella(d) => {
                    let p = Path::new(n);
                    if !p.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
                        return Err(format!("il nome «{href}» esce dalla cartella dell'applicazione virtuale"));
                    }
                    let file = d.join(p);
                    if let Some(m) = fs::metadata(&file).ok().filter(|m| m.is_file()) {
                        return Ok(Pezzo { file, inizio: 0, lungo: m.len() });
                    }
                }
            }
        }
        Err(manca())
    }
}

// --------------------------------------------------------------------- dischi

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disco {
    pub id: String,
    /// Nome nel pacchetto; None = disco vuoto da creare.
    pub file: Option<String>,
    /// Il file è diviso in pezzi «nome.000000000», «nome.000000001»...
    pub a_pezzi: bool,
    pub capacita: u64,
    pub uuid: String,
    /// Macchine di VirtualBox: il file sta già sul computer.
    pub percorso: Option<PathBuf>,
    /// Differenziale: posto della sua base in elenco, sempre prima di lui.
    pub padre: Option<usize>,
    /// Uno di `media::TIPI`; vuoto = normale.
    pub tipo: String,
}

/// Che cosa c'è in un file, guardando l'inizio e la fine.
fn formato(p: &Pezzo) -> Result<&'static str, String> {
    let testa = p.leggi(0, 1024);
    let e = |m: &[u8]| testa.starts_with(m);
    Ok(if e(b"\x1f\x8b") {
        "gzip"
    } else if e(b"KDMV") {
        // capacità zero: la descrizione dentro il disco rimanda ad altri file
        if testa.get(12..20).is_none_or(|c| c == [0; 8]) {
            return Err("il disco rimanda ad altri file e non si può importare".into());
        }
        "vmdk"
    } else if e(b"COWD") {
        "vmdk"
    } else if e(b"# Disk DescriptorFile") {
        "descrizione"
    } else if testa.get(0x40..0x44) == Some(&[0x7f, 0x10, 0xda, 0xbe]) {
        "vdi"
    } else if e(b"conectix") || p.leggi(p.lungo.saturating_sub(512), 8) == b"conectix" {
        "vpc"
    } else if e(b"vhdxfile") {
        "vhdx"
    } else if e(b"QFI\xfb") {
        // caratteristica «file di dati esterno»
        if testa.get(4..8) == Some(&[0, 0, 0, 3]) && testa.get(79).is_some_and(|b| b & 4 != 0) {
            return Err("il disco rimanda ad altri file e non si può importare".into());
        }
        "qcow2"
    } else if p.leggi(32769, 5) == b"CD001" {
        "iso"
    } else {
        "raw"
    })
}

/// I file citati dalla descrizione di un VMDK diviso: devono stare accanto.
fn controlla_descrizione(p: &Pezzo) -> Result<(), String> {
    if p.inizio != 0 {
        return Err("il disco rimanda ad altri file e non si può importare".into());
    }
    let t = String::from_utf8_lossy(&p.leggi(0, 1 << 20)).into_owned();
    for riga in t.lines().map(str::trim).filter(|r| ["RW ", "RDONLY ", "NOACCESS "].iter().any(|x| r.starts_with(x))) {
        let nome = riga.split('"').nth(1).unwrap_or("");
        if nome.is_empty() || nome.contains(['/', '\\']) || nome == ".." {
            return Err(format!("il disco richiama un file fuori dalla sua cartella («{nome}»)"));
        }
    }
    Ok(())
}

/// Un disco che arriva da fuori: non deve richiamare altri file del computer.
pub fn controlla_disco(file: &Path) -> Result<(), String> {
    let lungo = fs::metadata(file).map_err(|e| format!("{}: {e}", file.display()))?.len();
    let p = Pezzo { file: file.into(), inizio: 0, lungo };
    let r = match formato(&p) {
        Ok("descrizione") => controlla_descrizione(&p),
        Ok("raw" | "gzip" | "iso") => Err("il formato del disco non è riconosciuto".into()),
        r => r.map(|_| ()),
    };
    r.map_err(|e| format!("{}: {e}", file.display()))
}

/// Il disco come lo vuole qemu-img: il pezzo di archivio, senza basi.
fn per_qemu(p: &Pezzo, formato: &str) -> String {
    let file = serde_json::json!({ "driver": "file", "filename": p.file.to_string_lossy() });
    let intero = p.inizio == 0 && fs::metadata(&p.file).is_ok_and(|m| m.len() == p.lungo);
    let mut j = if intero {
        serde_json::json!({ "driver": formato, "file": file })
    } else {
        serde_json::json!({ "driver": formato, "file": { "driver": "raw", "offset": p.inizio, "size": p.lungo, "file": file } })
    };
    if matches!(formato, "vmdk" | "qcow2") {
        j["backing"] = serde_json::Value::Null;
    }
    format!("json:{j}")
}

// ----------------------------------------------------------------- descrizione

#[derive(Clone, Debug)]
pub struct Macchina {
    pub vm: Vm,
    pub prodotto: String,
    pub indirizzo_prodotto: String,
    pub venditore: String,
    pub indirizzo_venditore: String,
    pub versione: String,
    pub licenza: String,
    /// Cartella in cui nascerà la cartella della macchina.
    pub cartella: PathBuf,
    /// Configurazione di VirtualBox, se c'è.
    pub vbox: Option<Nodo>,
    /// Variabili UEFI e TPM (solo dalle macchine di VirtualBox: gli OVF non li hanno).
    pub firmati: Vec<Firmati>,
}

#[derive(Clone, Debug)]
pub struct Applicazione {
    pub fonte: Fonte,
    pub dischi: Vec<Disco>,
    pub macchine: Vec<Macchina>,
    /// (file, algoritmo, impronta) dal manifesto.
    pub manifesto: Vec<(String, glib::ChecksumType, String)>,
    pub firmata: bool,
    pub avvisi: Vec<String>,
    /// Viene da un file .vbox, non da un'applicazione virtuale.
    pub virtualbox: bool,
}

/// Unità di misura di OVF ("byte * 2^20", "MegaBytes", "GB"...) in byte.
fn unita(s: &str) -> Option<u64> {
    let s = s.to_lowercase().replace(' ', "");
    if let Some(e) = s.split("2^").nth(1) {
        return 1u64.checked_shl(e.parse().ok()?);
    }
    Some(match s.as_str() {
        "byte" | "bytes" | "" => 1,
        "kilobytes" | "kb" => 1 << 10,
        "megabytes" | "mb" => 1 << 20,
        "gigabytes" | "gb" => 1 << 30,
        _ => return None,
    })
}

/// Una sezione, col nome di OVF 1 e 2 o come le scriveva la 0.9
/// (`<Section xsi:type="ovf:DiskSection_Type">`).
fn sezione<'a>(n: &'a Nodo, nome: &str) -> Option<&'a Nodo> {
    let vecchio = format!("{nome}_Type");
    n.figli.iter().find(|f| f.nome == nome || (f.nome == "Section" && f.attr("type").is_some_and(|t| t.ends_with(&vecchio))))
}

fn sistemi<'a>(n: &'a Nodo, v: &mut Vec<&'a Nodo>) {
    for f in &n.figli {
        let tipo = if f.nome == "Content" { f.attr("type").unwrap_or("") } else { &f.nome };
        if tipo.ends_with("VirtualSystemCollection") || tipo.ends_with("VirtualSystemCollection_Type") {
            sistemi(f, v);
        } else if tipo.ends_with("VirtualSystem") || tipo.ends_with("VirtualSystem_Type") {
            v.push(f);
        }
    }
}

/// Codici CIM dei sistemi operativi, come li scrive VirtualBox 7.2.
pub const CIM: [(u32, &str); 54] = [
    (2, "MacOS_64"), (12, "OS2"), (14, "DOS"), (15, "Windows31"), (16, "Windows95"), (17, "Windows98"), (18, "WindowsNT4"),
    (21, "Netware"), (29, "Solaris"), (36, "Linux"), (42, "FreeBSD"), (43, "NetBSD"), (48, "QNX"), (58, "Windows2000"),
    (63, "WindowsMe"), (65, "OpenBSD"), (67, "WindowsXP"), (69, "Windows2003"), (70, "Windows2003_64"), (71, "WindowsXP_64"),
    (73, "WindowsVista"), (74, "WindowsVista_64"), (76, "Windows2008"), (77, "Windows2008_64"), (78, "FreeBSD_64"), (79, "RedHat"),
    (80, "RedHat_64"), (81, "Solaris_64"), (82, "OpenSUSE"), (83, "OpenSUSE_64"), (84, "SUSE_LE"), (85, "SUSE_LE_64"),
    (89, "Mandriva"), (90, "Mandriva_64"), (91, "Turbolinux"), (92, "Turbolinux_64"), (93, "Ubuntu"), (94, "Ubuntu_64"),
    (95, "Debian"), (96, "Debian_64"), (97, "Linux24"), (98, "Linux24_64"), (99, "Linux26"), (100, "Linux26_64"),
    (105, "Windows7_64"), (108, "Oracle"), (109, "Oracle_64"), (112, "Windows2012_64"), (113, "Windows8"), (114, "Windows8_64"),
    (116, "Windows81"), (117, "Windows81_64"), (118, "Windows2016_64"), (119, "Windows10"),
];

/// Tipo di sistema dal nome che usa VMware («windows9_64Guest»).
fn tipo_vmware(s: &str) -> Option<&'static str> {
    let s = s.strip_suffix("Guest").unwrap_or(s);
    let l = s.to_lowercase();
    let bit64 = l.contains("64");
    let esatti: [(&str, &str); 19] = [
        ("windows9server64", "Windows2016_64"), ("windows2019srvnext", "Windows2022_64"), ("windows2022srvnext", "Windows2025_64"),
        ("windows2019srv", "Windows2019_64"), ("windows8server64", "Windows2012_64"), ("windows7server64", "Windows2008_64"),
        ("windows11", "Windows11_64"), ("windows12", "Windows11_64"), ("windows9", "Windows10"), ("windows8", "Windows8"), ("windows7", "Windows7"),
        ("winlonghorn", "Windows2008"), ("winvista", "WindowsVista"), ("winnet", "Windows2003"), ("winxp", "WindowsXP"),
        ("win2000", "Windows2000"), ("win98", "Windows98"), ("win95", "Windows95"), ("dos", "DOS"),
    ];
    let famiglie: [(&str, &str); 17] = [
        ("ubuntu", "Ubuntu"), ("debian", "Debian"), ("rhel", "RedHat"), ("centos", "RedHat"), ("rockylinux", "RedHat"), ("almalinux", "RedHat"),
        ("oraclelinux", "Oracle"), ("fedora", "Fedora"), ("opensuse", "OpenSUSE"), ("sles", "SUSE_LE"), ("suse", "OpenSUSE"),
        ("mandriva", "Mandriva"), ("freebsd", "FreeBSD"), ("solaris", "Solaris"), ("darwin", "MacOS"), ("coreos", "Linux"), ("vmwarephoton", "Linux"),
    ];
    let (inizio, base) = esatti.iter().chain(&famiglie).find(|(p, _)| l.starts_with(p)).copied().or_else(|| l.contains("linux").then_some(("", "Linux")))?;
    // la versione, quando il catalogo la conosce: «debian12_64» → Debian12_64
    let n: String = l[inizio.len()..].chars().take_while(char::is_ascii_digit).collect();
    let preciso = format!("{base}{n}{}", if bit64 { "_64" } else { "" });
    if let Some(t) = so::CATALOGO.iter().find(|t| !n.is_empty() && t.id == preciso) {
        return Some(t.id);
    }
    let con = if bit64 && !base.ends_with("_64") { format!("{base}_64") } else { base.to_string() };
    so::CATALOGO.iter().find(|t| t.id == con).or_else(|| so::CATALOGO.iter().find(|t| t.id == base)).map(|t| t.id)
}

fn tipo_so(sistema: &Nodo, nome: &str) -> &'static str {
    let s = sezione(sistema, "OperatingSystemSection");
    let noto = |id: &str| so::CATALOGO.iter().find(|t| t.id.eq_ignore_ascii_case(id)).map(|t| t.id);
    let descrizione = s.and_then(|s| s.testo_di("Description")).unwrap_or("");
    s.and_then(|s| s.testo_di("OSType"))
        .and_then(noto)
        .or_else(|| s.and_then(|s| s.attr("osType")).and_then(tipo_vmware))
        .or_else(|| noto(descrizione))
        .or_else(|| {
            let id: u32 = s?.numero("id")?;
            if id == 120 { Some("Windows10_64") } else { CIM.iter().find(|c| c.0 == id).map(|c| c.1) }
        })
        .or_else(|| (!descrizione.is_empty()).then(|| so::dal_nome(descrizione)).flatten().map(|t| t.id))
        .or_else(|| so::dal_nome(nome).map(|t| t.id))
        .unwrap_or("Other_64")
}

/// Il posto nell'elenco dei dischi di «ovf:/disk/vmdisk1» o «ovf:/file/file1».
fn disco_di(risorsa: &str, dischi: &mut Vec<Disco>, file: &[(String, String)]) -> Option<usize> {
    let r = risorsa.trim().trim_start_matches("ovf:").trim_start_matches('/');
    if let Some(id) = r.strip_prefix("disk/") {
        return dischi.iter().position(|d| d.id == id);
    }
    let id = r.strip_prefix("file/")?;
    let href = file.iter().find(|f| f.0 == id)?.1.clone();
    if let Some(i) = dischi.iter().position(|d| d.file.as_ref() == Some(&href)) {
        return Some(i);
    }
    dischi.push(Disco { id: format!("file:{id}"), file: Some(href), ..Default::default() });
    Some(dischi.len() - 1)
}

fn nuovo_controller(bus: TipoBus, modello: &str, porte: u32, n: usize) -> Controller {
    let nome = if n == 0 { bus.etichetta().to_string() } else { format!("{} {}", bus.etichetta(), n + 1) };
    Controller { nome, bus, modello: modello.into(), porte, cache_host: false, dispositivi: Vec::new() }
}

/// Costruisce la macchina dall'elenco standard dell'hardware (senza la
/// configurazione di VirtualBox).
fn da_hardware(sistema: &Nodo, nome: &str, tipo: &str, configurazione: Option<&str>, dischi: &mut Vec<Disco>, file: &[(String, String)], avvisi: &mut Vec<String>) -> Vm {
    let vuoto = Nodo::default();
    let hw = sezione(sistema, "VirtualHardwareSection").unwrap_or(&vuoto);
    let voci: Vec<&Nodo> = hw
        .figli
        .iter()
        .filter(|f| matches!(f.nome.as_str(), "Item" | "StorageItem" | "EthernetPortItem"))
        // gli intervalli ammessi non sono hardware
        .filter(|f| !matches!(f.attr("bound"), Some("min" | "max")))
        .filter(|f| f.attr("configuration").is_none_or(|c| configurazione.is_some_and(|k| c.split_whitespace().any(|x| x == k))))
        .collect();
    let numero = |n: &Nodo, k: &str| n.testo_di(k).and_then(|t| t.parse::<u64>().ok());
    let id = |n: &Nodo| n.testo_di("InstanceID").or_else(|| n.testo_di("InstanceId")).unwrap_or("").to_string();
    let sotto = |n: &Nodo| n.testo_di("ResourceSubType").unwrap_or("").to_lowercase();
    let config = |k: &str| {
        hw.figli.iter().chain(voci.iter().flat_map(|v| &v.figli)).find(|f| f.nome == "Config" && f.attr("key") == Some(k)).and_then(|f| f.attr("value"))
    };
    let t = so::cerca(tipo);
    let linux = t.famiglia == "Linux";
    // l'ultima voce vale: quella della configurazione scelta segue le generali
    let ultima = |tipo: u64| voci.iter().rev().find(|v| numero(v, "ResourceType") == Some(tipo));
    let cpu = ultima(3).and_then(|v| numero(v, "VirtualQuantity")).unwrap_or(1).clamp(1, 255) as u32;
    let ram = ultima(4)
        .and_then(|v| numero(v, "VirtualQuantity")?.checked_mul(unita(v.testo_di("AllocationUnits").unwrap_or("MB")).unwrap_or(1 << 20)))
        .map(|b| (b >> 20).clamp(4, 1 << 22) as u32)
        .unwrap_or(t.ram_mb);
    let efi = config("firmware").is_some_and(|v| v.eq_ignore_ascii_case("efi"));
    let mut vm = Vm::nuova(nome, tipo, ram, cpu, efi, None, None);
    vm.sistema.secure_boot = efi && config("bootOptions.efiSecureBootEnabled").is_some_and(|v| v == "true");
    vm.archiviazione.clear();
    vm.rete.iter_mut().for_each(|s| s.abilitata = false);
    vm.usb.abilitato = false;
    vm.audio.abilitato = false;

    // identificativo OVF → (controller, porta da cui cominciano i suoi dispositivi)
    let mut posti: Vec<(String, usize, u32)> = Vec::new();
    let mut n_ide = 0;
    for v in &voci {
        let s = sotto(v);
        let (bus, modello, porte) = match numero(v, "ResourceType") {
            Some(5) => {
                // ogni canale IDE è un controller a sé: qui stanno insieme, a due a due
                let i = match vm.archiviazione.iter().rposition(|c| c.bus == TipoBus::Ide).filter(|_| n_ide % 2 == 1) {
                    Some(i) => i,
                    None => {
                        let n = vm.archiviazione.iter().filter(|c| c.bus == TipoBus::Ide).count();
                        let m = if s.contains("piix3") { "PIIX3" } else if s.contains("ich6") { "ICH6" } else { "PIIX4" };
                        vm.archiviazione.push(nuovo_controller(TipoBus::Ide, m, 2, n));
                        vm.archiviazione.len() - 1
                    }
                };
                posti.push((id(v), i, n_ide % 2));
                n_ide += 1;
                continue;
            }
            Some(6) if s.contains("lsilogicsas") => (TipoBus::Sas, "LsiLogic SAS", 8),
            Some(6) if s.contains("buslogic") => (TipoBus::Scsi, "BusLogic", 16),
            Some(6) if s.contains("virtualscsi") || s.contains("pvscsi") => {
                avvisi.push(format!("«{nome}»: il controller PVSCSI di VMware non c'è e diventa SATA."));
                (TipoBus::Sata, "AHCI", 1)
            }
            Some(6 | 20) if s.contains("virtio") => (TipoBus::VirtioScsi, "VirtIO", 8),
            Some(6) => (TipoBus::Scsi, "LsiLogic", 16),
            Some(20) if s.contains("nvme") => (TipoBus::Nvme, "NVMe", 1),
            Some(20) => (TipoBus::Sata, "AHCI", 1),
            _ => continue,
        };
        let n = vm.archiviazione.iter().filter(|c| c.bus == bus).count();
        vm.archiviazione.push(nuovo_controller(bus, modello, porte, n));
        posti.push((id(v), vm.archiviazione.len() - 1, 0));
    }
    for v in &voci {
        let tipo = match numero(v, "ResourceType") {
            Some(17) => TipoDispositivo::DiscoFisso,
            Some(15 | 16) => TipoDispositivo::LettoreOttico,
            Some(14) => TipoDispositivo::LettoreFloppy,
            _ => continue,
        };
        let supporto = v.testo_di("HostResource").and_then(|r| disco_di(r, dischi, file)).map(|i| format!("{PREFISSO}{i}"));
        if tipo == TipoDispositivo::DiscoFisso && supporto.is_none() {
            avvisi.push(format!("«{nome}»: un disco non ha un file nell'applicazione virtuale e non viene importato."));
            continue;
        }
        let genitore = v.testo_di("Parent").and_then(|p| posti.iter().find(|x| x.0 == p)).cloned();
        let (i, canale) = match genitore {
            _ if tipo == TipoDispositivo::LettoreFloppy => {
                let i = vm.archiviazione.iter().position(|c| c.bus == TipoBus::Floppy).unwrap_or_else(|| {
                    vm.archiviazione.push(nuovo_controller(TipoBus::Floppy, "I82078", 1, 0));
                    vm.archiviazione.len() - 1
                });
                (i, 0)
            }
            Some((_, i, c)) => (i, c),
            None => {
                let i = vm.archiviazione.iter().position(|c| c.bus == TipoBus::Sata).unwrap_or_else(|| {
                    vm.archiviazione.push(nuovo_controller(TipoBus::Sata, "AHCI", 1, 0));
                    vm.archiviazione.len() - 1
                });
                (i, 0)
            }
        };
        let c = &mut vm.archiviazione[i];
        let a = numero(v, "AddressOnParent").unwrap_or(0).min(255) as u32;
        let coppie = matches!(c.bus, TipoBus::Ide);
        let mut posto = if coppie { (canale + a / 2, a % 2) } else if c.bus == TipoBus::Floppy { (0, a.min(1)) } else { (a, 0) };
        // due voci sullo stesso posto: la seconda va nel primo libero
        while c.dispositivi.iter().any(|d| (d.porta, d.dispositivo) == posto) || (coppie && posto.0 > 1) {
            posto = if !coppie { (posto.0 + 1, 0) } else if posto.0 > 1 { (0, 0) } else if posto.1 == 0 { (posto.0, 1) } else { (posto.0 + 1, 0) };
            if coppie && c.dispositivi.len() >= 4 {
                break;
            }
        }
        if coppie && c.dispositivi.len() >= 4 {
            avvisi.push(format!("«{nome}»: troppi dispositivi sul controller IDE, uno non viene importato."));
            continue;
        }
        c.porte = c.porte.max(posto.0 + 1);
        c.dispositivi.push(Collegamento { porta: posto.0, dispositivo: posto.1, tipo, supporto, ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false });
    }

    for (n, v) in voci.iter().filter(|v| numero(v, "ResourceType") == Some(10)).enumerate() {
        if n >= vm.rete.len() {
            vm.rete.push(SchedaRete::default());
        }
        let s = sotto(v);
        let c = v.testo_di("Connection").unwrap_or("").to_lowercase();
        let r = &mut vm.rete[n];
        r.abilitata = true;
        r.connessione = if c.starts_with("bridged") {
            Connessione::Bridge
        } else if c.starts_with("internal") {
            r.nome = "intnet".into();
            Connessione::ReteInterna
        } else if c.replace(['-', ' '], "").starts_with("hostonly") {
            Connessione::SoloHost
        } else {
            Connessione::Nat
        };
        r.modello = match s.as_str() {
            "pcnet32" | "pcnet" => ModelloScheda::PcnetFast,
            "e1000e" => ModelloScheda::E1000e,
            x if x.contains("virtio") => ModelloScheda::Virtio,
            x if x.contains("vmxnet") && linux => ModelloScheda::Virtio,
            _ => ModelloScheda::E1000,
        };
        if let Some(m) = v.testo_di("Address").and_then(vbox::mac) {
            r.mac = m;
        }
    }
    for v in &voci {
        let s = sotto(v);
        match numero(v, "ResourceType") {
            Some(23) => {
                vm.usb.abilitato = true;
                if s.contains("ehci") && !voci.iter().any(|x| sotto(x).contains("xhci")) {
                    vm.usb.controller = ControllerUsb::Ehci;
                }
            }
            Some(35) => {
                vm.audio.abilitato = true;
                vm.audio.controller = if s.contains("hd") { ControllerAudio::IntelHda } else if s.contains("sb16") { ControllerAudio::Sb16 } else { ControllerAudio::Ac97 };
            }
            _ => {}
        }
    }
    vm
}

/// Collega i dischi «uuid:…» della configurazione di VirtualBox a quelli del
/// pacchetto. I lettori restano vuoti se la loro immagine non c'è.
fn risolvi_uuid(vm: &mut Vm, dischi: &[Disco], usati: &[usize], avvisi: &mut Vec<String>) {
    let mut liberi: Vec<usize> = usati.to_vec();
    for d in vm.archiviazione.iter().flat_map(|c| &c.dispositivi) {
        if let Some(i) = d.supporto.as_deref().and_then(|s| s.strip_prefix(vbox::PREFISSO_UUID)).and_then(|u| dischi.iter().position(|x| x.uuid == u)) {
            liberi.retain(|x| *x != i);
        }
    }
    let nome = vm.nome.clone();
    for c in &mut vm.archiviazione {
        c.dispositivi.retain_mut(|d| {
            let fisso = d.tipo == TipoDispositivo::DiscoFisso;
            let trovato = d.supporto.as_deref().and_then(|s| s.strip_prefix(vbox::PREFISSO_UUID)).and_then(|u| dischi.iter().position(|x| x.uuid == u));
            // l'UUID può essere cambiato: vale l'ordine dell'elenco dell'hardware
            let i = trovato.or_else(|| (fisso && !liberi.is_empty()).then(|| liberi.remove(0)));
            d.supporto = i.map(|i| format!("{PREFISSO}{i}"));
            if fisso && d.supporto.is_none() {
                avvisi.push(format!("«{nome}»: il disco sulla {} non è nell'applicazione virtuale e non viene importato.", if c.bus == TipoBus::Ide { "posizione IDE" } else { "porta" }.to_string() + &format!(" {}", d.porta)));
            }
            !fisso || d.supporto.is_some()
        });
    }
}

/// Toglie dalla macchina ciò che agirebbe sul computer di chi importa.
pub fn rendi_portabile(vm: &mut Vm, avvisi: &mut Vec<String>) {
    let mut tolti: Vec<&str> = Vec::new();
    if !vm.cartelle_condivise.is_empty() {
        vm.cartelle_condivise.clear();
        tolti.push("le cartelle condivise");
    }
    if vm.usb.filtri.iter().any(|f| f.attivo) {
        vm.usb.filtri.iter_mut().for_each(|f| f.attivo = false);
        tolti.push("i filtri USB attivi (restano nell'elenco, spenti)");
    }
    for p in vm.porte_seriali.iter_mut().filter(|p| p.modalita != "Non connessa") {
        p.modalita = "Non connessa".into();
        p.percorso.clear();
        tolti.push("i collegamenti delle porte seriali");
    }
    if vm.schermo.desktop_remoto {
        vm.schermo.desktop_remoto = false;
        tolti.push("il server di desktop remoto");
    }
    for r in vm.rete.iter_mut().filter(|r| matches!(r.connessione, Connessione::Generico | Connessione::ReteCloud)) {
        r.connessione = Connessione::NonConnessa;
        if r.abilitata {
            tolti.push("i collegamenti di rete generici o cloud");
        }
    }
    tolti.dedup();
    if !tolti.is_empty() {
        avvisi.push(format!("«{}»: per sicurezza non si importano: {}.", vm.nome, tolti.join(", ")));
    }
}

/// Le reti del computer di partenza possono non esistere qui.
pub fn adatta_reti(vm: &mut Vm, glob: &Globale, interfacce: &[String], avvisi: &mut Vec<String>) {
    let nome = vm.nome.clone();
    for (i, r) in vm.rete.iter_mut().enumerate().filter(|(_, r)| r.abilitata) {
        let nomi: Vec<String> = match r.connessione {
            Connessione::Bridge => interfacce.to_vec(),
            Connessione::ReteNat => glob.reti_nat.iter().map(|n| n.nome.clone()).collect(),
            Connessione::SoloHost => glob.reti_solo_host.iter().map(|n| n.nome.clone()).collect(),
            _ => continue,
        };
        if nomi.contains(&r.nome) {
            continue;
        }
        let prima = if r.nome.is_empty() { String::new() } else { format!(" («{}» qui non c'è)", r.nome) };
        match nomi.first() {
            Some(n) => {
                avvisi.push(format!("«{nome}», scheda di rete {}: collegata a «{n}»{prima}.", i + 1));
                r.nome = n.clone();
            }
            None => avvisi.push(format!("«{nome}», scheda di rete {}: scegli tu a che cosa collegarla{prima}.", i + 1)),
        }
    }
}

/// «SHA1 (disco.vmdk) = 5a24…», anche SHA256 e SHA512.
fn leggi_manifesto(t: &str) -> Vec<(String, glib::ChecksumType, String)> {
    t.lines()
        .filter_map(|r| {
            let (sx, impronta) = r.trim().rsplit_once('=')?;
            let sx = sx.trim().strip_suffix(')')?;
            let (alg, file) = sx.split_once('(')?;
            let alg = match alg.trim().to_ascii_uppercase().replace('-', "").as_str() {
                "SHA1" => glib::ChecksumType::Sha1,
                "SHA256" => glib::ChecksumType::Sha256,
                "SHA384" => glib::ChecksumType::Sha384,
                "SHA512" => glib::ChecksumType::Sha512,
                _ => return None,
            };
            Some((file.to_string(), alg, impronta.trim().to_lowercase()))
        })
        .collect()
}

/// Nome che può diventare una cartella.
pub fn nome_pulito(n: &str) -> String {
    let n: String = n.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let n = n.trim().trim_matches('.').trim().to_string();
    if n.is_empty() { "Macchina importata".into() } else { n }
}

/// Il nome proposto; se c'è già, con un numero in fondo come VirtualBox.
pub fn nome_libero(nome: &str, cartella: &Path, usati: &[String]) -> String {
    let nome = nome_pulito(nome);
    let libero = |n: &String| !usati.iter().any(|u| u.eq_ignore_ascii_case(n)) && !cartella.join(n).exists();
    std::iter::once(nome.clone()).chain((1..).map(|k| format!("{nome} {k}"))).find(libero).unwrap()
}

/// Nomi delle macchine già registrate.
pub fn nomi_usati(glob: &Globale) -> Vec<String> {
    glob.macchine.iter().filter_map(|m| m.percorso.file_stem()).map(|s| s.to_string_lossy().into_owned()).collect()
}

/// Legge la descrizione di un file .ova, .ovf o .vbox. Non scrive niente.
pub fn leggi(file: &Path, glob: &Globale) -> Result<Applicazione, String> {
    if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("vbox")) {
        return crate::vbox_file::leggi(file, glob);
    }
    let mut f = File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut testa = [0u8; 512];
    let n = f.read(&mut testa).map_err(|e| e.to_string())?;
    if testa.starts_with(b"\x1f\x8b") {
        return Err("Il file è compresso: estrailo e importa il file .ova o .ovf che contiene.".into());
    }
    let (fonte, ovf, nome_ovf) = if n == 512 && (&testa[257..262] == b"ustar" || file.extension().is_some_and(|e| e.eq_ignore_ascii_case("ova"))) {
        let voci = voci_tar(&mut f)?;
        let v = voci.iter().find(|v| v.nome.to_lowercase().ends_with(".ovf")).cloned().ok_or("Nell'archivio manca la descrizione della macchina (file .ovf).")?;
        let p = Pezzo { file: file.into(), inizio: v.inizio, lungo: v.lungo };
        (Fonte::Archivio { file: file.into(), voci }, p, v.nome)
    } else {
        let lungo = f.metadata().map_err(|e| e.to_string())?.len();
        let dir = file.parent().unwrap_or(Path::new(".")).to_path_buf();
        (Fonte::Cartella(dir), Pezzo { file: file.into(), inizio: 0, lungo }, file.file_name().unwrap_or_default().to_string_lossy().into_owned())
    };
    drop(f);
    if ovf.lungo > MASSIMO_OVF {
        return Err("Il file non è una descrizione OVF.".into());
    }
    let radice = xml::leggi(&ovf.leggi(0, MASSIMO_OVF as usize)).map_err(|e| format!("Il file non è una descrizione OVF valida: {e}."))?;
    if radice.nome != "Envelope" {
        return Err("Il file non è una descrizione OVF.".into());
    }
    let accanto = |est: &str| {
        let n = Path::new(&nome_ovf).with_extension(est).to_string_lossy().into_owned();
        fonte.pezzo(&n).ok()
    };
    let manifesto = accanto("mf").map(|p| leggi_manifesto(&String::from_utf8_lossy(&p.leggi(0, 1 << 20)))).unwrap_or_default();
    let firmata = accanto("cert").is_some();

    // ---- file e dischi ----
    let mut file_ovf: Vec<(String, String)> = Vec::new();
    let mut a_pezzi: Vec<String> = Vec::new();
    for x in radice.figlio("References").iter().flat_map(|r| r.tutti("File")) {
        let (id, href) = (x.attr("id").unwrap_or("").to_string(), x.attr("href").unwrap_or("").to_string());
        if x.attr("chunkSize").is_some() {
            a_pezzi.push(id.clone());
        }
        file_ovf.push((id, href));
    }
    let mut dischi: Vec<Disco> = Vec::new();
    for d in sezione(&radice, "DiskSection").iter().flat_map(|s| s.tutti("Disk")) {
        if d.attr("parentRef").is_some() {
            return Err("L'applicazione virtuale contiene un disco differenziale (parentRef), che non si può importare.".into());
        }
        let id = d.attr("fileRef").unwrap_or("");
        let u = d.attr("capacityAllocationUnits").and_then(unita).unwrap_or(1);
        dischi.push(Disco {
            id: d.attr("diskId").unwrap_or("").into(),
            file: file_ovf.iter().find(|f| f.0 == id && !id.is_empty()).map(|f| f.1.clone()),
            a_pezzi: a_pezzi.iter().any(|p| p == id),
            capacita: d.numero::<u64>("capacity").and_then(|c| c.checked_mul(u)).unwrap_or(0),
            uuid: d.attr("uuid").map(vbox::uuid).unwrap_or_default(),
            ..Default::default()
        });
    }
    let configurazioni: Vec<&Nodo> = sezione(&radice, "DeploymentOptionSection").iter().flat_map(|s| s.tutti("Configuration")).collect();
    let scelta = configurazioni.iter().find(|c| c.si("default") == Some(true)).or(configurazioni.first()).and_then(|c| c.attr("id"));

    // ---- macchine ----
    let mut nodi = Vec::new();
    sistemi(&radice, &mut nodi);
    if nodi.is_empty() {
        return Err("Il file OVF non descrive nessuna macchina virtuale.".into());
    }
    let mut avvisi = Vec::new();
    let mut usati = nomi_usati(glob);
    let interfacce = crate::host::interfacce_rete();
    let mut macchine = Vec::new();
    for s in nodi {
        let nome_ovf = s.testo_di("Name").or_else(|| s.attr("id")).unwrap_or("");
        let config = s.figlio("Machine");
        let tipo = tipo_so(s, nome_ovf);
        let mut avvisi_hw = Vec::new();
        let mut hw = da_hardware(s, nome_ovf, tipo, scelta, &mut dischi, &file_ovf, &mut avvisi_hw);
        let mut vm = match config {
            Some(m) => {
                let usati: Vec<usize> = hw.archiviazione.iter().flat_map(|c| &c.dispositivi).filter(|d| d.tipo == TipoDispositivo::DiscoFisso).filter_map(|d| indice(d.supporto.as_deref())).collect();
                let mut vm = vbox::macchina(m);
                risolvi_uuid(&mut vm, &dischi, &usati, &mut avvisi);
                rendi_portabile(&mut vm, &mut avvisi);
                vm
            }
            None => {
                avvisi.append(&mut avvisi_hw);
                std::mem::take(&mut hw)
            }
        };
        adatta_reti(&mut vm, glob, &interfacce, &mut avvisi);
        vm.nome = nome_libero(if vm.nome.is_empty() { nome_ovf } else { &vm.nome }, &glob.cartella_macchine, &usati);
        usati.push(vm.nome.clone());
        if vm.descrizione.is_empty() {
            vm.descrizione = sezione(s, "AnnotationSection").and_then(|a| a.testo_di("Annotation")).unwrap_or("").into();
        }
        let vuoto = Nodo::default();
        let p = sezione(s, "ProductSection").unwrap_or(&vuoto);
        let t = |k: &str| p.testo_di(k).unwrap_or("").to_string();
        macchine.push(Macchina {
            vm,
            prodotto: t("Product"),
            indirizzo_prodotto: t("ProductUrl"),
            venditore: t("Vendor"),
            indirizzo_venditore: t("VendorUrl"),
            versione: p.testo_di("FullVersion").map(str::to_string).unwrap_or_else(|| t("Version")),
            licenza: sezione(s, "EulaSection").and_then(|e| e.testo_di("License")).unwrap_or("").into(),
            cartella: glob.cartella_macchine.clone(),
            vbox: config.cloned(),
            firmati: Vec::new(),
        });
    }
    let app = Applicazione { fonte, dischi, macchine, manifesto, firmata, avvisi, virtualbox: false };
    // meglio saperlo subito che a metà importazione
    for i in app.macchine.iter().flat_map(|m| app.dischi_di(&m.vm)) {
        app.pezzi(i)?;
    }
    Ok(app)
}

/// N di «ovf:N».
pub fn indice(supporto: Option<&str>) -> Option<usize> {
    supporto?.strip_prefix(PREFISSO)?.parse().ok()
}

// -------------------------------------------------------------- importazione

#[derive(Clone, Debug)]
pub struct Opzioni {
    pub mac: CriterioMac,
    /// «Importa i dischi fissi come QCOW2»; altrimenti nel formato in cui arrivano.
    pub qcow2: bool,
    pub dati_aggiuntivi: bool,
    /// Tiene l'albero delle istantanee (macchine di VirtualBox); altrimenti i
    /// differenziali si uniscono alla loro base.
    pub istantanee: bool,
}

#[derive(Clone, Debug)]
pub struct Piano {
    pub percorso_vm: PathBuf,
    pub vm: Vm,
    /// (disco dell'applicazione, file da creare).
    pub copie: Vec<(usize, PathBuf)>,
    /// I differenziali restano tali.
    strati: bool,
    firmati: Vec<Firmati>,
}

impl Applicazione {
    fn dischi_di(&self, vm: &Vm) -> Vec<usize> {
        let mut v: Vec<usize> = vm.tutte().iter().flat_map(|v| &v.archiviazione).flat_map(|c| &c.dispositivi).filter_map(|d| indice(d.supporto.as_deref())).collect();
        v.sort();
        v.dedup();
        v
    }

    /// Il disco e le sue basi, dal più vicino al più lontano.
    fn catena(&self, i: usize) -> Vec<usize> {
        std::iter::successors(Some(i), |i| self.dischi[*i].padre).collect()
    }

    pub fn ha_istantanee(&self) -> bool {
        self.macchine.iter().any(|m| m.vm.istantanee.is_some())
    }

    /// I pezzi del file di un disco (di solito uno); vuoto = disco da creare.
    fn pezzi(&self, i: usize) -> Result<Vec<Pezzo>, String> {
        let d = &self.dischi[i];
        if let Some(p) = &d.percorso {
            return Ok(vec![Pezzo { file: p.clone(), inizio: 0, lungo: d.capacita }]);
        }
        let Some(href) = &d.file else { return Ok(Vec::new()) };
        if !d.a_pezzi {
            return Ok(vec![self.fonte.pezzo(href)?]);
        }
        let mut v = Vec::new();
        while let Ok(p) = self.fonte.pezzo(&format!("{href}.{:09}", v.len())) {
            v.push(p);
        }
        if v.is_empty() { Ok(vec![self.fonte.pezzo(href)?]) } else { Ok(v) }
    }

    /// Nome del file di un disco come sta nel pacchetto.
    pub fn nome_disco(&self, i: usize) -> String {
        // di un differenziale, come VirtualBox, il disco da cui è nato
        let d = &self.dischi[*self.catena(i).last().unwrap()];
        if let Some(p) = &d.percorso {
            return nome_pulito(&p.file_name().unwrap_or_default().to_string_lossy());
        }
        let n = d.file.as_deref().map(decodifica).unwrap_or_else(|| format!("{}.vmdk", if d.id.is_empty() { "disco" } else { &d.id }));
        let n = n.strip_suffix(".gz").unwrap_or(&n);
        nome_pulito(n.rsplit('/').next().unwrap_or(n))
    }

    /// Prepara le macchine come sono state corrette nella finestra. Non scrive.
    pub fn prepara(&self, macchine: &[Macchina], nomi: &[(usize, usize, String)], op: &Opzioni, glob: &Globale) -> Result<Vec<Piano>, String> {
        let mut usati = nomi_usati(glob);
        let mut piani = Vec::new();
        for (k, m) in macchine.iter().enumerate() {
            let mut vm = m.vm.clone();
            vm.nome = vm.nome.trim().into();
            if usati.iter().any(|u| u.eq_ignore_ascii_case(&vm.nome)) {
                return Err(format!("Esiste già una macchina virtuale di nome «{}».", vm.nome));
            }
            if let Some(e) = crate::clonazione::errore_nome(&vm.nome, &m.cartella) {
                return Err(e);
            }
            usati.push(vm.nome.clone());
            vm.uuid = glib::uuid_string_random().to_string();
            vm.stato = StatoVm::Spenta;
            vm.gruppo = crate::gruppi::normalizza(&vm.gruppo);
            if !op.istantanee {
                (vm.istantanee, vm.istantanea_corrente, vm.dischi_modificati) = (None, None, false);
            }
            // la stessa scheda ha lo stesso indirizzo anche nelle istantanee
            let mut nuovi: Vec<(String, String)> = Vec::new();
            let (nome, uuid) = (vm.nome.clone(), vm.uuid.clone());
            vm.per_ogni(&mut |v| {
                (v.nome, v.uuid) = (nome.clone(), uuid.clone());
                for r in &mut v.rete {
                    if match op.mac {
                        CriterioMac::Tutti => false,
                        CriterioMac::SoloNat => r.connessione != Connessione::Nat,
                        CriterioMac::Nuovi => true,
                    } {
                        if !nuovi.iter().any(|n| n.0 == r.mac) {
                            nuovi.push((r.mac.clone(), genera_mac()));
                        }
                        r.mac = nuovi.iter().find(|n| n.0 == r.mac).unwrap().1.clone();
                    }
                }
            });
            vm.separa_mac();
            if let Some(n) = m.vbox.as_ref().filter(|_| op.dati_aggiuntivi) {
                vbox::dati_aggiuntivi(n, &mut vm);
            }
            let percorso_vm = config::percorso_nuova_vm(&m.cartella, &vm.nome);
            let dir = percorso_vm.parent().unwrap().to_path_buf();
            let mut copie: Vec<(usize, PathBuf)> = Vec::new();
            let mut servono = self.dischi_di(&vm);
            // Invariabile e Collegamento multiplo lavorano sempre su un differenziale
            let speciale = |i: &usize| matches!(self.dischi[*self.catena(*i).last().unwrap()].tipo.as_str(), media::INVARIABILE | media::MULTIPLO);
            let strati = vm.istantanee.is_some() || servono.iter().any(speciale);
            if strati {
                servono = servono.iter().flat_map(|i| self.catena(*i)).collect();
                servono.sort();
                servono.dedup();
            }
            for i in servono {
                if strati && self.dischi[i].padre.is_some() {
                    copie.push((i, dir.join(&vm.cartella_istantanee).join(format!("{{{}}}.qcow2", glib::uuid_string_random()))));
                    continue;
                }
                // il nome si può scegliere sulla riga di uno qualunque dei suoi differenziali
                let radice = *self.catena(i).last().unwrap();
                let scelto = nomi.iter().find(|n| n.0 == k && *self.catena(n.1).last().unwrap() == radice).map(|n| n.2.clone()).unwrap_or_else(|| self.nome_disco(i));
                let ottico = vm.archiviazione.iter().flat_map(|c| &c.dispositivi).any(|d| d.tipo != TipoDispositivo::DiscoFisso && indice(d.supporto.as_deref()) == Some(i));
                let nome = nome_pulito(&scelto);
                let fusto = Path::new(&nome).file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let est = if ottico {
                    Path::new(&nome).extension().unwrap_or_default().to_string_lossy().into_owned()
                } else if op.qcow2 {
                    "qcow2".into()
                } else {
                    match self.dischi[radice].percorso.as_deref().map(supporti::formato_qemu).as_deref() {
                        Some("vdi") => "vdi".into(),
                        Some("vpc") => "vhd".into(),
                        Some("raw") => "img".into(),
                        Some("vmdk") | None => "vmdk".into(),
                        // formati che QEMU sa solo leggere (Parallels...)
                        Some(_) => "qcow2".into(),
                    }
                };
                let est = if est.is_empty() { "iso".to_string() } else { est };
                let a = std::iter::once(dir.join(format!("{fusto}.{est}")))
                    .chain((1..).map(|n| dir.join(format!("{fusto}-{n}.{est}"))))
                    .find(|p| !copie.iter().any(|c| c.1 == *p))
                    .unwrap();
                copie.push((i, a));
            }
            vm.per_ogni(&mut |v| {
                for d in v.archiviazione.iter_mut().flat_map(|c| &mut c.dispositivi) {
                    if let Some(i) = indice(d.supporto.as_deref()) {
                        d.supporto = copie.iter().find(|c| c.0 == i).map(|c| c.1.to_string_lossy().into_owned());
                    }
                }
            });
            let firmati = m.firmati.iter().filter(|f| f.istantanea.is_none() || vm.istantanee.is_some()).cloned().collect();
            piani.push(Piano { percorso_vm, vm, copie, strati, firmati });
        }
        Ok(piani)
    }

    /// Controlla le impronte del manifesto, poi crea dischi e macchine. Se
    /// qualcosa va storto (o si annulla) toglie tutto quello che ha creato.
    pub fn importa(&self, piani: &[Piano], avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
        let uno = |i: usize| self.pezzi(i).map(|v| v.iter().map(|p| p.lungo).sum::<u64>().max(1));
        let peso = |i: usize, strati: bool| if strati { uno(i) } else { self.catena(i).into_iter().map(uno).sum() };
        // la conversione costa circa il triplo della verifica
        let mut verifiche = Vec::new();
        for (nome, alg, impronta) in &self.manifesto {
            verifiche.push((self.fonte.pezzo(nome)?, *alg, impronta, nome));
        }
        let mut totale: u64 = verifiche.iter().map(|v| v.0.lungo).sum();
        for p in piani {
            for (i, _) in &p.copie {
                totale += 3 * peso(*i, p.strati)?;
            }
        }
        let totale = totale.max(1) as f64;
        let mut fatto = 0u64;
        let mut buf = vec![0u8; 1 << 20];
        for (p, alg, impronta, nome) in verifiche {
            let mut c = glib::Checksum::new(alg).ok_or("algoritmo del manifesto non disponibile")?;
            let mut f = p.apri()?;
            loop {
                if annulla.load(Ordering::Relaxed) {
                    return Err("Operazione annullata.".into());
                }
                let n = f.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                c.update(&buf[..n]);
                fatto += n as u64;
                avanzamento(fatto as f64 / totale);
            }
            if c.string().as_deref() != Some(impronta.as_str()) {
                return Err(format!("Il file «{nome}» non corrisponde all'impronta scritta nel manifesto: l'applicazione virtuale è danneggiata o è stata modificata."));
            }
        }
        let mut cartelle: Vec<&Path> = Vec::new();
        let r = (|| {
            for p in piani {
                let dir = p.percorso_vm.parent().unwrap();
                if let Some(su) = dir.parent() {
                    fs::create_dir_all(su).map_err(|e| format!("{}: {e}", su.display()))?;
                }
                // dev'essere nuova: in caso di errore si cancella tutta
                fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                cartelle.push(dir);
                for (i, a) in &p.copie {
                    let x = peso(*i, p.strati)?;
                    let av = |f: f64| avanzamento((fatto as f64 + 3.0 * x as f64 * f) / totale);
                    let base = self.dischi[*i].padre.filter(|_| p.strati).and_then(|b| p.copie.iter().find(|c| c.0 == b));
                    let r = match (base, self.dischi[*i].padre) {
                        (Some((_, b)), _) => self.copia_strato(*i, a, b, &supporti::formato_qemu(b), &av, annulla),
                        (None, Some(_)) => self.unisci(*i, a, &av, annulla),
                        _ => self.copia(*i, a, &av, annulla),
                    };
                    r.map_err(|e| format!("{}: {e}", self.nome_disco(*i)))?;
                    fatto += 3 * x;
                }
                if !p.firmati.is_empty() {
                    let modello = crate::qemu::Ovmf::cerca().and_then(|o| fs::read(o.variabili).ok());
                    vbox_file::scrivi_firmati(&p.vm, &p.percorso_vm, &p.firmati, modello.as_deref())?;
                }
                config::salva_vm(&p.vm, &p.percorso_vm).map_err(|e| e.to_string())?;
            }
            Ok(())
        })();
        if r.is_err() {
            for d in cartelle {
                let _ = fs::remove_dir_all(d);
            }
        }
        r
    }

    /// Un differenziale resta tale, sopra la base già importata.
    fn copia_strato(&self, i: usize, a: &Path, base: &Path, formato: &str, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
        let da = self.dischi[i].percorso.as_deref().ok_or("disco differenziale senza file")?;
        if let Some(d) = a.parent() {
            fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        strati::in_qcow2(da, a, base, formato, avanzamento, annulla)
    }

    /// Il disco com'è adesso, senza istantanee: tutti gli strati in un file solo.
    fn unisci(&self, i: usize, a: &Path, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
        let mut catena = self.catena(i);
        catena.reverse();
        let origine = self.dischi[catena[0]].percorso.clone().ok_or("disco differenziale senza file")?;
        let (mut base, mut formato) = (origine.clone(), supporti::formato_qemu(&origine));
        let mut provvisori: Vec<PathBuf> = Vec::new();
        let passi = catena.len() as f64;
        let r = (|| {
            for (n, d) in catena.iter().enumerate().skip(1) {
                let p = a.with_extension(format!("parziale{n}"));
                provvisori.push(p.clone());
                self.copia_strato(*d, &p, &base, &formato, &|f| avanzamento((n as f64 - 1.0 + f) / passi / 2.0), annulla)?;
                (base, formato) = (p, "qcow2".into());
            }
            let mut c = Command::new(supporti::qemu_img());
            c.args(["convert", "-p", "-U", "-f", "qcow2", "-O", uscita_di(a)]).arg(&base).arg(a);
            crate::clonazione::con_avanzamento(c, &|f| avanzamento(0.5 + f / 2.0), Some(annulla))
        })();
        provvisori.iter().for_each(|p| {
            let _ = fs::remove_file(p);
        });
        r
    }

    fn copia(&self, i: usize, a: &Path, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
        let uscita = uscita_di(a);
        if let Some(da) = &self.dischi[i].percorso {
            let mut c = Command::new(supporti::qemu_img());
            c.args(["convert", "-p", "-U", "-f", &supporti::formato_qemu(da), "-O", uscita]).arg(da).arg(a);
            return crate::clonazione::con_avanzamento(c, avanzamento, Some(annulla));
        }
        let mut pezzi = self.pezzi(i)?;
        if pezzi.is_empty() {
            return supporti::crea_disco(a, uscita, self.dischi[i].capacita.max(1 << 20), false, false);
        }
        // compresso o a pezzi: si ricompone in un file provvisorio
        let provvisorio = a.with_extension("parziale");
        let compresso = formato(&pezzi[0])? == "gzip";
        let (inizio, resto) = if pezzi.len() > 1 || compresso { (0.5, 0.5) } else { (0.0, 1.0) };
        if inizio > 0.0 {
            ricomponi(&pezzi, compresso, &provvisorio, &|f| avanzamento(f * inizio), annulla)?;
            let lungo = fs::metadata(&provvisorio).map_err(|e| e.to_string())?.len();
            pezzi = vec![Pezzo { file: provvisorio.clone(), inizio: 0, lungo }];
        }
        let p = &pezzi[0];
        let mut f = formato(p)?;
        if f == "gzip" {
            return Err("il file è compresso più volte".into());
        }
        if f == "descrizione" {
            controlla_descrizione(p)?;
            f = "vmdk";
        }
        let avanti = |x: f64| avanzamento(inizio + x * resto);
        let ottico = !matches!(a.extension().and_then(|e| e.to_str()), Some("vmdk" | "qcow2"));
        if ottico {
            // immagini di CD e floppy: così come sono
            let r = ricomponi(&pezzi, false, a, &avanti, annulla);
            let _ = fs::remove_file(&provvisorio);
            return r;
        }
        if f == "iso" {
            f = "raw";
        }
        if f == "raw" && p.lungo % 512 != 0 {
            return Err("il formato del disco non è riconosciuto".into());
        }
        let mut c = Command::new(supporti::qemu_img());
        c.args(["convert", "-p", "-O", uscita]).arg(per_qemu(p, f)).arg(a);
        crate::clonazione::con_avanzamento(c, &avanti, Some(annulla))?;
        let _ = fs::remove_file(&provvisorio);
        Ok(())
    }
}

/// Formato di QEMU per il file da creare.
fn uscita_di(a: &Path) -> &'static str {
    match a.extension().and_then(|e| e.to_str()) {
        Some("vmdk") => "vmdk",
        Some("vdi") => "vdi",
        Some("vhd") => "vpc",
        Some("img") => "raw",
        _ => "qcow2",
    }
}

/// Scrive in `a` i pezzi uno dopo l'altro, decompressi se serve.
fn ricomponi(pezzi: &[Pezzo], compresso: bool, a: &Path, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
    use gtk::gio::prelude::*;
    use gtk::gio;
    let totale = pezzi.iter().map(|p| p.lungo).sum::<u64>().max(1) as f64;
    let mut uscita = File::create(a).map_err(|e| format!("{}: {e}", a.display()))?;
    let gz = compresso.then(|| gio::ZlibDecompressor::new(gio::ZlibCompressorFormat::Gzip));
    let (mut dentro, mut fuori) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    let mut letto = 0u64;
    let mut finito = false;
    // con gzip un pezzo può finire a metà: i byte avanzati si tengono
    let mut pieni = 0;
    for (n, p) in pezzi.iter().enumerate() {
        let mut f = p.apri()?;
        loop {
            if annulla.load(Ordering::Relaxed) {
                return Err("Operazione annullata.".into());
            }
            let k = f.read(&mut dentro[pieni..]).map_err(|e| e.to_string())?;
            letto += k as u64;
            avanzamento(letto as f64 / totale);
            let Some(gz) = &gz else {
                if k == 0 {
                    break;
                }
                uscita.write_all(&dentro[..k]).map_err(|e| e.to_string())?;
                continue;
            };
            let ultimo = k == 0 && n + 1 == pezzi.len();
            pieni += k;
            let mut usati = 0;
            while !finito && (usati < pieni || ultimo) {
                let modo = if ultimo { gio::ConverterFlags::INPUT_AT_END } else { gio::ConverterFlags::NONE };
                match gz.convert(&dentro[usati..pieni], &mut fuori, modo) {
                    Ok((r, l, s)) => {
                        usati += l;
                        uscita.write_all(&fuori[..s]).map_err(|e| e.to_string())?;
                        finito = r == gio::ConverterResult::Finished;
                    }
                    Err(e) if e.matches(gio::IOErrorEnum::PartialInput) && !ultimo => break,
                    Err(e) => return Err(format!("il file compresso è danneggiato ({e})")),
                }
            }
            dentro.copy_within(usati..pieni, 0);
            pieni -= usati;
            if k == 0 || finito {
                break;
            }
        }
    }
    uscita.flush().map_err(|e| e.to_string())
}

/// Dopo l'importazione: macchine e dischi nel registro globale.
pub fn registra(glob: &mut Globale, piani: &[Piano], app: &Applicazione) {
    for p in piani {
        glob.registra(&p.vm, &p.percorso_vm);
        for (i, a) in &p.copie {
            media::aggiungi(glob, a, None);
            // di un disco unito alla sua base il tipo non conta più
            let tipo = &app.dischi[*i].tipo;
            if !tipo.is_empty() && app.dischi[*i].padre.is_none() {
                glob.supporti.iter_mut().filter(|s| s.percorso == *a).for_each(|s| s.tipo = tipo.clone());
            }
        }
    }
}

#[cfg(test)]
pub mod test {
    use super::*;

    /// Archivio tar minimo; `lungo` = nome messo con l'estensione GNU.
    fn tar(file: &[(&str, &[u8])], lungo: bool) -> Vec<u8> {
        let mut t = Vec::new();
        let mut voce = |nome: &str, tipo: u8, dati: &[u8]| {
            let mut b = [0u8; 512];
            let n = &nome.as_bytes()[..nome.len().min(100)];
            b[..n.len()].copy_from_slice(n);
            b[124..135].copy_from_slice(format!("{:011o}", dati.len()).as_bytes());
            b[156] = tipo;
            b[257..263].copy_from_slice(b"ustar\0");
            b[148..156].fill(b' ');
            let s: u32 = b.iter().map(|x| *x as u32).sum();
            b[148..155].copy_from_slice(format!("{s:06o}\0").as_bytes());
            t.extend_from_slice(&b);
            t.extend_from_slice(dati);
            t.resize(t.len().div_ceil(512) * 512, 0);
        };
        for (n, d) in file {
            if lungo {
                voce("././@LongLink", b'L', format!("{n}\0").as_bytes());
                voce("troncato", b'0', d);
            } else {
                voce(n, b'0', d);
            }
        }
        t.resize(t.len() + 1024, 0);
        t
    }

    pub fn cartella(nome: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bisarca-ovf-{nome}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    pub fn globale(d: &Path) -> Globale {
        Globale { cartella_macchine: d.join("VM"), ..Default::default() }
    }

    pub fn qemu_img(a: &[&str]) {
        let o = Command::new(supporti::qemu_img()).args(a).output().unwrap();
        assert!(o.status.success(), "{a:?}: {}", String::from_utf8_lossy(&o.stderr));
    }

    /// Un disco grezzo con dati riconoscibili e lo stesso in VMDK compresso.
    pub fn dischi(d: &Path) -> (PathBuf, Vec<u8>) {
        let grezzo = d.join("d.raw");
        let mut b = vec![0u8; 4 << 20];
        for (i, x) in b.iter_mut().enumerate().take(300_000) {
            *x = (i * 7 + i / 256) as u8;
        }
        b[3 << 20..(3 << 20) + 5].copy_from_slice(b"fine!");
        fs::write(&grezzo, b).unwrap();
        let v = d.join("d.vmdk");
        qemu_img(&["convert", "-O", "vmdk", "-o", "subformat=streamOptimized", &grezzo.to_string_lossy(), &v.to_string_lossy()]);
        let b = fs::read(v).unwrap();
        (grezzo, b)
    }

    const VMWARE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Envelope xmlns="http://schemas.dmtf.org/ovf/envelope/1" xmlns:ovf="u" xmlns:rasd="r" xmlns:vmw="v">
<References><File ovf:id="f1" ovf:href="mio%20disco.vmdk"/><File ovf:id="f2" ovf:href="cd.iso"/></References>
<DiskSection><Disk ovf:capacity="4" ovf:capacityAllocationUnits="byte * 2^20" ovf:diskId="d1" ovf:fileRef="f1"/>
 <Disk ovf:capacity="2" ovf:capacityAllocationUnits="byte * 2^30" ovf:diskId="d2"/></DiskSection>
<DeploymentOptionSection><Configuration ovf:id="piccola"/><Configuration ovf:id="grande" ovf:default="true"/></DeploymentOptionSection>
<VirtualSystem ovf:id="vm"><Name>Server/Web</Name>
<OperatingSystemSection ovf:id="1" vmw:osType="debian12_64Guest"><Description>Debian</Description></OperatingSystemSection>
<ProductSection><Product>P</Product><FullVersion>2.1 build 3</FullVersion></ProductSection>
<VirtualHardwareSection>
<Item><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>1</rasd:VirtualQuantity></Item>
<Item ovf:configuration="grande"><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>4</rasd:VirtualQuantity></Item>
<Item ovf:configuration="piccola"><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>9</rasd:VirtualQuantity></Item>
<Item ovf:bound="max"><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>64</rasd:VirtualQuantity></Item>
<Item><rasd:AllocationUnits>byte * 2^30</rasd:AllocationUnits><rasd:InstanceID>2</rasd:InstanceID><rasd:ResourceType>4</rasd:ResourceType><rasd:VirtualQuantity>3</rasd:VirtualQuantity></Item>
<Item><rasd:InstanceID>3</rasd:InstanceID><rasd:ResourceSubType>VirtualSCSI</rasd:ResourceSubType><rasd:ResourceType>6</rasd:ResourceType></Item>
<Item><rasd:InstanceID>4</rasd:InstanceID><rasd:Address>1</rasd:Address><rasd:ResourceType>5</rasd:ResourceType></Item>
<Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:HostResource>ovf:/disk/d1</rasd:HostResource><rasd:InstanceID>5</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
<Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:HostResource>ovf:/disk/d2</rasd:HostResource><rasd:InstanceID>6</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
<Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:HostResource>ovf:/file/f2</rasd:HostResource><rasd:InstanceID>7</rasd:InstanceID><rasd:Parent>4</rasd:Parent><rasd:ResourceType>15</rasd:ResourceType></Item>
<Item><rasd:Connection>VM Network</rasd:Connection><rasd:InstanceID>8</rasd:InstanceID><rasd:ResourceSubType>VmxNet3</rasd:ResourceSubType><rasd:ResourceType>10</rasd:ResourceType></Item>
<vmw:Config ovf:required="false" vmw:key="firmware" vmw:value="efi"/>
</VirtualHardwareSection></VirtualSystem></Envelope>"#;

    #[test]
    fn ova_di_vmware() {
        let d = cartella("vmware");
        let (grezzo, vmdk) = dischi(&d);
        let iso = [vec![0u8; 32769], b"CD001".to_vec(), vec![7u8; 5000]].concat();
        let somma = |b: &[u8]| glib::compute_checksum_for_data(glib::ChecksumType::Sha256, b).unwrap().to_string();
        let mf = format!("SHA256(x.ovf)= {}\nSHA256(mio disco.vmdk)= {}\n", somma(VMWARE.as_bytes()), somma(&vmdk));
        let ova = d.join("x.ova");
        for lungo in [false, true] {
            fs::write(&ova, tar(&[("x.ovf", VMWARE.as_bytes()), ("x.mf", mf.as_bytes()), ("mio disco.vmdk", &vmdk), ("cd.iso", &iso)], lungo)).unwrap();
            let glob = globale(&d);
            let app = leggi(&ova, &glob).unwrap();
            let m = &app.macchine[0];
            assert_eq!((m.vm.nome.as_str(), m.vm.tipo_so.as_str(), m.prodotto.as_str(), m.versione.as_str()), ("Server_Web", "Debian12_64", "P", "2.1 build 3"));
            assert_eq!((m.vm.sistema.cpu, m.vm.sistema.memoria_mb, m.vm.sistema.firmware), (4, 3072, Firmware::Efi));
            let a = &m.vm.archiviazione;
            assert_eq!((a[0].bus, a[0].dispositivi.len(), a[0].dispositivi[1].porta), (TipoBus::Sata, 2, 1));
            assert_eq!((a[1].bus, a[1].dispositivi[0].tipo), (TipoBus::Ide, TipoDispositivo::LettoreOttico));
            assert_eq!((m.vm.rete[0].modello, m.vm.rete[0].connessione, m.vm.rete[1].abilitata), (ModelloScheda::Virtio, Connessione::Nat, false));
            assert!(!app.firmata && app.avvisi.iter().any(|a| a.contains("PVSCSI")));
            let op = Opzioni { mac: CriterioMac::Nuovi, qcow2: !lungo, dati_aggiuntivi: false, istantanee: true };
            let piani = app.prepara(&app.macchine, &[(0, 0, "scelto.vmdk".into())], &op, &glob).unwrap();
            let visto = std::cell::Cell::new(0.0f64);
            app.importa(&piani, &|f| { assert!(f >= visto.get() - 1e-9 && f <= 1.0 + 1e-9, "{f}"); visto.set(f) }, &AtomicBool::new(false)).unwrap();
            let v = config::carica_vm(&piani[0].percorso_vm).unwrap();
            let s: Vec<PathBuf> = v.archiviazione.iter().flat_map(|c| &c.dispositivi).map(|x| PathBuf::from(x.supporto.clone().unwrap())).collect();
            let est = if lungo { "vmdk" } else { "qcow2" };
            assert_eq!(s[0], glob.cartella_macchine.join("Server_Web").join(format!("scelto.{est}")));
            qemu_img(&["compare", "-f", "raw", "-F", est, &grezzo.to_string_lossy(), &s[0].to_string_lossy()]);
            assert_eq!(supporti::info(&s[1]).dimensione_virtuale, 2 << 30);
            assert_eq!(fs::read(&s[2]).unwrap(), iso);
            assert_eq!(fs::read_dir(piani[0].percorso_vm.parent().unwrap()).unwrap().count(), 4);
            fs::remove_dir_all(&glob.cartella_macchine).unwrap();
        }
        // un disco cambiato dopo la firma del manifesto
        let mut falso = vmdk.clone();
        *falso.last_mut().unwrap() ^= 1;
        fs::write(&ova, tar(&[("x.ovf", VMWARE.as_bytes()), ("x.mf", mf.as_bytes()), ("mio disco.vmdk", &falso), ("cd.iso", &iso)], false)).unwrap();
        let glob = globale(&d);
        let app = leggi(&ova, &glob).unwrap();
        let op = Opzioni { mac: CriterioMac::Nuovi, qcow2: true, dati_aggiuntivi: false, istantanee: true };
        let piani = app.prepara(&app.macchine, &[], &op, &glob).unwrap();
        assert!(app.importa(&piani, &|_| {}, &AtomicBool::new(false)).unwrap_err().contains("manifesto"));
        assert!(!glob.cartella_macchine.exists());
        fs::remove_dir_all(d).unwrap();
    }

    fn piccolo(href: &str, altro: &str) -> String {
        format!(r#"<Envelope><References><File id="f" href="{href}" {altro}/></References><DiskSection><Disk diskId="d" fileRef="f" capacity="4194304"/></DiskSection>
<VirtualSystem id="Piccola"><VirtualHardwareSection><Item><InstanceID>1</InstanceID><ResourceType>17</ResourceType><HostResource>ovf:/disk/d</HostResource></Item></VirtualHardwareSection></VirtualSystem></Envelope>"#)
    }

    fn importa_cartella(d: &Path, ferma: bool) -> Result<PathBuf, String> {
        let glob = globale(d);
        let app = leggi(&d.join("x.ovf"), &glob)?;
        let piani = app.prepara(&app.macchine, &[], &Opzioni { mac: CriterioMac::Tutti, qcow2: true, dati_aggiuntivi: false, istantanee: true }, &glob)?;
        app.importa(&piani, &|_| {}, &AtomicBool::new(ferma))?;
        Ok(piani[0].copie[0].1.clone())
    }

    #[test]
    fn ovf_in_una_cartella() {
        let d = cartella("cartella");
        let (grezzo, vmdk) = dischi(&d);
        let vm = d.join("VM");
        // compresso con gzip e diviso in pezzi
        let o = Command::new("gzip").args(["-c"]).arg(d.join("d.vmdk")).output().unwrap().stdout;
        fs::write(d.join("z.vmdk.gz"), &o).unwrap();
        fs::write(d.join("p.vmdk.000000000"), &vmdk[..70_000]).unwrap();
        fs::write(d.join("p.vmdk.000000001"), &vmdk[70_000..]).unwrap();
        for (href, altro) in [("d.vmdk", ""), ("z.vmdk.gz", "compression='gzip'"), ("p.vmdk", "chunkSize='70000'"), ("d.raw", "")] {
            fs::write(d.join("x.ovf"), piccolo(href, altro)).unwrap();
            let f = importa_cartella(&d, false).unwrap();
            qemu_img(&["compare", "-f", "raw", "-F", "qcow2", &grezzo.to_string_lossy(), &f.to_string_lossy()]);
            assert_eq!(fs::read_dir(f.parent().unwrap()).unwrap().count(), 2, "{href}");
            assert_eq!(f.parent().unwrap(), vm.join("Piccola"));
            fs::remove_dir_all(&vm).unwrap();
        }
        // annullata: non resta niente
        fs::write(d.join("x.ovf"), piccolo("p.vmdk", "chunkSize='70000'")).unwrap();
        assert!(importa_cartella(&d, true).is_err());
        assert_eq!(fs::read_dir(&vm).unwrap().count(), 0);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn applicazioni_malevole() {
        let d = cartella("male");
        fs::write(d.join("segreto.txt"), "segreto").unwrap();
        let prova = |href: &str, disco: Option<&[u8]>| {
            fs::write(d.join("x.ovf"), piccolo(href, "")).unwrap();
            if let Some(b) = disco {
                fs::write(d.join(href), b).unwrap();
            }
            let e = importa_cartella(&d, false).unwrap_err();
            assert!(!d.join("VM/Piccola").exists());
            e
        };
        assert!(prova("../../etc/passwd", None).contains("esce dalla cartella"));
        assert!(prova("/etc/passwd", None).contains("esce dalla cartella"));
        assert!(prova("%2e%2e/x", None).contains("esce dalla cartella"));
        assert!(prova("http://x/y.vmdk", None).contains("sta in rete"));
        assert!(prova("manca.vmdk", None).contains("manca il file"));
        assert!(prova("a.vmdk", Some(b"# Disk DescriptorFile\nversion=1\nRW 8 FLAT \"/etc/passwd\" 0\n")).contains("fuori dalla sua cartella"));
        let mut testa = vec![0u8; 1024];
        testa[..4].copy_from_slice(b"KDMV");
        assert!(prova("b.vmdk", Some(&testa)).contains("rimanda ad altri file"));
        assert!(prova("c.vmdk", Some(b"testo qualsiasi")).contains("non è riconosciuto"));
        // un disco con una base: la base non si legge
        qemu_img(&["create", "-q", "-f", "raw", &d.join("base.raw").to_string_lossy(), "4M"]);
        fs::write(d.join("base.raw"), vec![9u8; 4 << 20]).unwrap();
        for (n, f) in [("e.qcow2", "qcow2"), ("e.vmdk", "vmdk")] {
            let b = d.join(if f == "vmdk" { "base.vmdk" } else { "base.raw" });
            if f == "vmdk" {
                qemu_img(&["convert", "-O", "vmdk", &d.join("base.raw").to_string_lossy(), &b.to_string_lossy()]);
            }
            qemu_img(&["create", "-q", "-f", f, "-b", &b.to_string_lossy(), "-F", if f == "vmdk" { "vmdk" } else { "raw" }, &d.join(n).to_string_lossy()]);
            fs::write(d.join("x.ovf"), piccolo(n, "")).unwrap();
            let nuovo = importa_cartella(&d, false).unwrap();
            qemu_img(&["convert", "-O", "raw", &nuovo.to_string_lossy(), &d.join("letto").to_string_lossy()]);
            assert!(fs::read(d.join("letto")).unwrap().iter().all(|x| *x == 0), "{n}");
            fs::remove_dir_all(d.join("VM")).unwrap();
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn archivi_rotti() {
        let d = cartella("rotti");
        let f = d.join("x.ova");
        let buono = tar(&[("x.ovf", piccolo("d", "").as_bytes())], false);
        let mut sporco = buono.clone();
        sporco[0] = b'y';
        for (b, atteso) in [
            (buono[..700].to_vec(), "incompleto"),
            (sporco, "danneggiato"),
            (vec![0u8; 2048], "danneggiato"),
            (tar(&[("a.txt", b"x")], false), "manca la descrizione"),
            (buono, "manca il file"),
            (b"\x1f\x8b123".to_vec(), "compresso"),
        ] {
            fs::write(&f, b).unwrap();
            let e = leggi(&f, &globale(&d)).unwrap_err();
            assert!(e.contains(atteso), "{e}");
        }
        fs::write(d.join("y.ovf"), "ciao").unwrap();
        assert!(leggi(&d.join("y.ovf"), &globale(&d)).unwrap_err().contains("OVF"));
        assert_eq!(numero_tar(b"\x80\0\0\0\0\0\0\x03\0\0\0\0"), Some(3 << 32));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn tipi_e_nomi() {
        for (a, b) in [("windows9_64Guest", "Windows10_64"), ("windows9Guest", "Windows10"), ("windows9Server64Guest", "Windows2016_64"), ("windows11_64Guest", "Windows11_64"), ("centos7_64Guest", "RedHat7_64"), ("ubuntu64Guest", "Ubuntu_64"), ("ubuntuGuest", "Ubuntu"), ("other5xLinux64Guest", "Linux_64"), ("otherLinuxGuest", "Linux"), ("winXPProGuest", "WindowsXP"), ("freebsd13_64Guest", "FreeBSD_64")] {
            assert_eq!(tipo_vmware(a), Some(b), "{a}");
        }
        assert_eq!(tipo_vmware("vmkernel7Guest"), None);
        for (_, id) in CIM {
            assert!(so::CATALOGO.iter().any(|t| t.id == id), "{id}");
        }
        assert_eq!((unita("byte * 2^20"), unita("GigaBytes"), unita("byte*2^99"), unita("mele")), (Some(1 << 20), Some(1 << 30), None, None));
        let d = Path::new("/inesistente");
        assert_eq!(nome_libero("a/b", d, &["A_B".into(), "a_b 1".into()]), "a_b 2");
        assert_eq!(nome_libero("..", d, &[]), "Macchina importata");
        assert_eq!(leggi_manifesto("SHA1 (a (1).vmdk) = AB\nboh\nSHA256(b)= cd").len(), 2);
        assert_eq!(leggi_manifesto("SHA1 (a (1).vmdk) = AB")[0].0, "a (1).vmdk");
    }

    /// Con applicazioni vere: BISARCA_OVA=<file> [BISARCA_OVA_GREZZO=<disco 1>].
    #[test]
    #[ignore]
    fn ova_vera() {
        let d = cartella("vera");
        let glob = globale(&d);
        let app = leggi(Path::new(&std::env::var("BISARCA_OVA").expect("BISARCA_OVA")), &glob).unwrap();
        println!("avvisi: {:#?}\nfirmata: {}", app.avvisi, app.firmata);
        for m in &app.macchine {
            println!("{} | {} | {} | {} | {}\n{}", m.prodotto, m.venditore, m.versione, m.licenza, m.vm.descrizione, serde_json::to_string(&m.vm).unwrap());
        }
        let piani = app.prepara(&app.macchine, &[], &Opzioni { mac: CriterioMac::SoloNat, qcow2: true, dati_aggiuntivi: true, istantanee: true }, &glob).unwrap();
        let t = std::time::Instant::now();
        app.importa(&piani, &|_| {}, &AtomicBool::new(false)).unwrap();
        println!("importata in {:?}", t.elapsed());
        for (_, f) in piani.iter().flat_map(|p| &p.copie) {
            println!("{}", f.display());
        }
        if let Ok(g) = std::env::var("BISARCA_OVA_GREZZO") {
            qemu_img(&["compare", "-f", "raw", "-F", "qcow2", &g, &piani[0].copie[0].1.to_string_lossy()]);
        }
        fs::remove_dir_all(d).unwrap();
    }
}
