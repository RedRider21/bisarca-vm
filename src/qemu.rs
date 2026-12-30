// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Traduzione delle impostazioni di una VM nella riga di comando di QEMU.
//!
//! È una funzione pura (nessun processo avviato, nessun file toccato), così
//! ogni impostazione si può verificare con i test. Le impostazioni che QEMU
//! non sa riprodurre non vengono ignorate in silenzio: finiscono negli
//! `avvisi`, che la finestra mostra all'avvio.

use crate::appunti::Canale;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::rete::Tipo;
use crate::vm::{
    Acceleratore, ControllerAudio, ControllerUsb, Connessione, DispositivoAvvio, Firmware, ModelloScheda, SchedaGrafica, TipoBus,
    TipoDispositivo, Vm,
};

/// Cosa offre il computer su cui gira Bisarca VM.
#[derive(Clone, Debug, Default)]
pub struct Ambiente {
    /// /dev/kvm utilizzabile.
    pub kvm: bool,
    /// Bisarca VM gira su Windows (WHPX, DirectSound).
    pub windows: bool,
    pub ovmf: Option<Ovmf>,
    /// Dispositivi USB collegati al computer (per i filtri USB).
    pub usb: Vec<crate::usb::Dispositivo>,
}

/// File del firmware UEFI (OVMF).
#[derive(Clone, Debug)]
pub struct Ovmf {
    pub codice: PathBuf,
    pub codice_secure_boot: PathBuf,
    pub variabili: PathBuf,
    /// Variabili con le chiavi Microsoft già registrate (per Secure Boot).
    pub variabili_ms: PathBuf,
}

impl Ambiente {
    /// Rileva l'ambiente del computer.
    pub fn rileva() -> Ambiente {
        let kvm = cfg!(target_os = "linux")
            && std::fs::OpenOptions::new().read(true).write(true).open("/dev/kvm").is_ok();
        Ambiente { kvm, windows: cfg!(windows), ovmf: Ovmf::cerca(), usb: crate::usb::collegati() }
    }
}

impl Ovmf {
    pub fn cerca() -> Option<Ovmf> {
        // prima il firmware del motore incluso nel pacchetto
        let mut cartelle: Vec<PathBuf> = crate::motore::cartella_ovmf().into_iter().collect();
        cartelle.extend(["/usr/share/OVMF", "/usr/share/edk2/ovmf", "/usr/share/edk2/x64", "/usr/share/qemu"].map(PathBuf::from));
        for c in &cartelle {
            let c = c.as_path();
            let scegli = |nomi: &[&str]| nomi.iter().map(|n| c.join(n)).find(|p| p.is_file());
            if let (Some(codice), Some(variabili)) =
                (scegli(&["OVMF_CODE_4M.fd", "OVMF_CODE.4m.fd", "OVMF_CODE.fd", "ovmf-x86_64-4m-code.bin"]), scegli(&["OVMF_VARS_4M.fd", "OVMF_VARS.4m.fd", "OVMF_VARS.fd", "ovmf-x86_64-4m-vars.bin"]))
            {
                let quattro = codice.to_string_lossy().contains("_4M");
                let (sb, ms) = if quattro {
                    (scegli(&["OVMF_CODE_4M.secboot.fd"]), scegli(&["OVMF_VARS_4M.ms.fd"]))
                } else {
                    (scegli(&["OVMF_CODE.secboot.fd"]), scegli(&["OVMF_VARS.ms.fd"]))
                };
                return Some(Ovmf {
                    codice_secure_boot: sb.unwrap_or_else(|| codice.clone()),
                    variabili_ms: ms.unwrap_or_else(|| variabili.clone()),
                    codice,
                    variabili,
                });
            }
        }
        None
    }
}

/// Schermi che la macchina ha davvero: solo VirtIO GPU e QXL ne danno più di uno.
pub fn schermi(vm: &Vm) -> u32 {
    match vm.schermo.scheda {
        SchedaGrafica::Nessuna | SchedaGrafica::VgaStandard | SchedaGrafica::Cirrus => 1,
        _ => vm.schermo.monitor.max(1),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schermata {
    /// Finestra di QEMU (in attesa della finestra della VM di Bisarca, tappa 2).
    Finestra,
    /// Senza interfaccia (VM in background).
    Nessuna,
}

/// File e socket di questa esecuzione.
#[derive(Clone, Debug)]
pub struct Avvio {
    pub schermata: Schermata,
    pub qmp: PathBuf,
    /// Copia delle variabili UEFI della VM (obbligatoria con firmware EFI).
    pub nvram: Option<PathBuf>,
    /// Socket di swtpm (obbligatorio con TPM).
    pub tpm: Option<PathBuf>,
    /// Stato salvato da ripristinare.
    pub stato_salvato: Option<PathBuf>,
    /// Installazione non presidiata in corso.
    pub installazione: Option<Installazione>,
    /// Secondo socket QMP solo per leggere gli eventi (riavvii dell'ospite).
    pub qmp_eventi: Option<PathBuf>,
    /// Registro degli eventi scritto da QEMU stesso: file e comandi iniziali.
    pub registro_eventi: Option<(PathBuf, PathBuf)>,
    /// Socket del QEMU Guest Agent.
    pub qga: Option<PathBuf>,
    /// virtiofsd (Rust) è disponibile: serve alle cartelle condivise degli
    /// ospiti Windows, che non leggono virtio-9p.
    pub virtiofsd: bool,
    /// Il sistema permette io_uring: I/O dei dischi più veloce (misurato:
    /// scritture +20-35% rispetto ad aio=threads).
    pub io_uring: bool,
    /// Processore senza APIC (`senza_apic`); no per gli stati salvati prima della 0.8.0.
    pub senza_apic: bool,
    /// Uscita e ingresso audio si spengono col comando «bisarca-audio»: la scheda
    /// li ha sempre tutti e due, così si cambiano a macchina accesa.
    pub audio_vivo: bool,
    /// Il QEMU in uso ha il comando «bisarca-limite-cpu» (motore incluso).
    pub limite_cpu: bool,
    /// Il QEMU in uso ha virtio-multitouch-pci (dalla 8.0).
    pub multitocco: bool,
    /// …e anche con Windows (modifica di Bisarca).
    pub multitocco_windows: bool,
    /// Audio del computer che funziona davvero (`motore::audio`); None = quello delle Impostazioni.
    pub audio: Option<String>,
    /// Il QEMU in uso ha la scheda QXL.
    pub qxl: bool,
    pub appunti: Canale,
    /// File con la password VNC, scritto all'avvio e leggibile solo dall'utente.
    pub password_vnc: Option<PathBuf>,
    /// File con la password di ogni disco cifrato.
    pub chiavi: std::collections::HashMap<String, PathBuf>,
    /// Lo schermo va alla finestra di Bisarca (`-display dbus`).
    pub dbus: bool,
    /// Cartella con i socket dei due server VNC locali (`registra.sock` e
    /// `remoto.sock`): sempre pronti, così registrazione e schermo remoto si
    /// possono accendere anche a macchina avviata.
    pub vnc: Option<PathBuf>,
    /// Posti per le cartelle condivise a caldo (cartella con i collegamenti);
    /// None con uno stato salvato da una versione che non li aveva.
    pub posti: Option<PathBuf>,
    /// Porte di ogni controller SATA; 0 se il QEMU in uso, o la macchina dello
    /// stato salvato, non ha la modifica per il SATA a caldo.
    pub porte_sata: u32,
    /// Porte USB fisse; no con uno stato salvato da una versione che non le aveva.
    pub porte_usb: bool,
    /// Lo stato salvato aveva la memoria condivisa per virtiofs.
    pub memoria_condivisa: bool,
    /// Cartella dei socket delle reti condivise; None se il QEMU in uso è
    /// troppo vecchio per collegarvisi.
    pub reti: Option<PathBuf>,
}

/// Cosa aggiunge l'installazione non presidiata (vedi `non_presidiata.rs`).
#[derive(Debug, Default, Clone)]
pub struct Installazione {
    /// Kernel e initrd presi dalla ISO, avviati direttamente con `append`.
    pub kernel: Option<PathBuf>,
    pub initrd: Option<PathBuf>,
    pub append: String,
    /// CD in più: file di risposta, driver.
    pub cd: Vec<PathBuf>,
    /// Al riavvio dell'ospite QEMU esce: l'installatore di Linux ha finito.
    pub no_reboot: bool,
    /// Secure Boot: (ISO originale, strato qcow2 col grub.cfg ritoccato) da
    /// mettere nel lettore al posto della ISO.
    pub iso_ritoccata: Option<(String, PathBuf)>,
}

#[derive(Debug, Default)]
pub struct Comando {
    pub argomenti: Vec<String>,
    pub avvisi: Vec<String>,
    /// Cartelle condivise via virtiofs: virtiofsd va avviato prima di QEMU,
    /// uno per cartella (socket, cartella, sola lettura).
    pub virtiofs: Vec<(PathBuf, String, bool)>,
    /// Reti condivise fra macchine, da avviare prima di QEMU.
    pub reti: Vec<(Tipo, String, Option<crate::rete::Scheda>)>,
}

/// UUID nel formato 8-4-4-4-12 (QEMU rifiuta gli altri).
fn uuid_valido(u: &str) -> bool {
    let parti: Vec<&str> = u.split('-').collect();
    parti.len() == 5
        && parti.iter().zip([8, 4, 4, 4, 12]).all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Le virgole nei valori delle opzioni di QEMU vanno raddoppiate.
pub fn esc(s: &str) -> String {
    s.replace(',', ",,")
}

/// Quante cartelle condivise si possono aggiungere o togliere a macchina accesa.
pub const POSTI: usize = 8;


/// Un disco di tipo Condivisibile si apre anche mentre lo usa un'altra macchina.
pub fn condiviso(d: &crate::vm::Collegamento) -> &'static str {
    let si = d.tipo == TipoDispositivo::DiscoFisso && d.supporto.as_deref().is_some_and(|s| crate::media::tipo(s) == crate::media::CONDIVISIBILE);
    if si { ",share-rw=on" } else { "" }
}

/// Nome in QEMU del disco o lettore: dipende dal posto, non dall'ordine, così
/// resta lo stesso quando a macchina accesa se ne aggiungono o tolgono altri.
pub fn nome_unita(controller: usize, d: &crate::vm::Collegamento) -> String {
    format!("d{controller}_{}_{}", d.porta, d.dispositivo)
}

/// La porta di questo disco SATA è segnata come rimovibile (Windows lo mostra
/// in «Rimozione sicura dell'hardware»), come fa VirtualBox.
pub const SATA_REMOVIBILE: &str = ",bisarca-hotplug=on";

/// I bus che ogni QEMU sa collegare e scollegare a macchina accesa (per il
/// SATA serve la modifica di Bisarca: `caldo::bus_a_caldo`).
pub fn bus_a_caldo(bus: TipoBus) -> bool {
    matches!(bus, TipoBus::Usb | TipoBus::VirtioScsi)
}

/// Il controller USB che la macchina avrà davvero: senza quello delle
/// Impostazioni, chi ne ha bisogno (tavoletta, dischi, rete) usa un xHCI.
fn controller_usb(vm: &Vm) -> ControllerUsb {
    if vm.usb.abilitato { vm.usb.controller } else { ControllerUsb::Xhci }
}

/// Porte USB fisse. Se le sceglie QEMU dipendono dall'ordine di collegamento e
/// dalla quinta in poi compare un hub: uno stato salvato dopo aver tolto o
/// aggiunto un dispositivo a macchina accesa non si riaprirebbe.
///
/// xHCI e OHCI (15 porte): 1 tavoletta, 2-9 dischi, 10-15 rete e dispositivi
/// del computer. EHCI ne ha 6 e basta: 1 tavoletta, 2-4 rete e dispositivi del
/// computer; i dischi stanno su un secondo EHCI (`usb2`), gli ultimi due su 5 e 6.
pub const PORTA_TAVOLETTA: &str = "bus=usb.0,port=1";

/// Dove si collega il disco o lettore della porta `porta` del controller `ci`.
pub fn porta_disco_usb(vm: &Vm, ci: usize, porta: u32, fisse: bool) -> String {
    let primo = vm.archiviazione.iter().position(|c| c.bus == TipoBus::Usb) == Some(ci);
    match controller_usb(vm) {
        _ if !fisse || !primo || porta > 7 => "bus=usb.0".into(),
        ControllerUsb::Ehci if porta < 6 => format!("bus=usb2.0,port={}", porta + 1),
        ControllerUsb::Ehci => format!("bus=usb.0,port={}", porta - 1),
        _ => format!("bus=usb.0,port={}", porta + 2),
    }
}

/// La porta della scheda di rete USB `i`; None se finiscono (sceglie QEMU).
fn porta_rete_usb(vm: &Vm, i: usize) -> Option<usize> {
    let (prima, quante) = if controller_usb(vm) == ControllerUsb::Ehci { (2, 3) } else { (10, 6) };
    let k = vm.rete.iter().take(i).filter(|n| n.abilitata && n.modello == ModelloScheda::Usb).count();
    (k < quante).then_some(prima + k)
}

/// Le porte per i dispositivi del computer: dall'ultima, saltando la rete.
pub fn porte_host_usb(vm: &Vm) -> Vec<usize> {
    let tutte = if controller_usb(vm) == ControllerUsb::Ehci { 2..=4 } else { 10..=15 };
    let rete: Vec<usize> = (0..vm.rete.len()).filter(|&i| vm.rete[i].abilitata && vm.rete[i].modello == ModelloScheda::Usb).filter_map(|i| porta_rete_usb(vm, i)).collect();
    tutte.rev().filter(|p| !rete.contains(p)).collect()
}

/// Porte del controller SATA di un QEMU senza la modifica di Bisarca.
const PORTE_SATA_QEMU: u32 = 6;

/// Quante porte SATA dare alla macchina: quelle delle Impostazioni, almeno 6
/// (così c'è posto per i dischi a caldo), al massimo le 30 di VirtualBox.
pub fn porte_sata(vm: &Vm) -> u32 {
    let sata = vm.archiviazione.iter().filter(|c| c.bus == TipoBus::Sata);
    sata.flat_map(|c| c.dispositivi.iter().map(|d| d.porta + 1).chain([c.porte])).max().unwrap_or(0).clamp(PORTE_SATA_QEMU, 30)
}

/// Dove sta la cartella condivisa del posto `k` sul bus PCI della macchina.
pub fn bus_del_posto(q35: bool, k: usize) -> String {
    if q35 {
        format!("bus=posto{k}")
    } else {
        format!("bus=pci.0,addr=0x{:x}", 0x15 + k)
    }
}

/// Virgolette per la shell (usata da `-incoming exec:`).
fn shell(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Formato di QEMU dedotto dall'estensione del file.
pub fn formato(p: &str) -> &'static str {
    match Path::new(p).extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("qcow2") | Some("qcow") => "qcow2",
        Some("vdi") => "vdi",
        Some("vmdk") => "vmdk",
        Some("vhd") => "vpc",
        Some("vhdx") => "vhdx",
        _ => "raw",
    }
}

/// Dimensione della memoria video accettata dai dispositivi: potenza di 2.
fn memoria_video(mb: u32, max: u32) -> u32 {
    mb.clamp(1, max).next_power_of_two().min(max)
}

/// Porta multicast della rete interna: stessa rete → stessa porta.
fn porta_rete_interna(nome: &str) -> u16 {
    let h = nome.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    20000 + (h % 20000) as u16
}

fn mac(m: &str) -> String {
    let m: String = m.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if m.len() != 12 {
        return String::new();
    }
    (0..6).map(|i| &m[i * 2..i * 2 + 2]).collect::<Vec<_>>().join(":").to_lowercase()
}

/// WWN (formato NAA 5, 64 bit) di un disco SAS: sempre lo stesso per la
/// stessa macchina, lo stesso controller e la stessa porta.
fn wwn(uuid: &str, controller: usize, porta: u32) -> String {
    // FNV-1a: semplice e uguale su tutti i sistemi
    let mut h: u64 = 0xcbf29ce484222325;
    for b in uuid.bytes().chain((controller as u32).to_le_bytes()).chain(porta.to_le_bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("0x5{:015x}", h & 0x0fff_ffff_ffff_ffff)
}

/// Chipset q35, scelto o richiesto da Secure Boot.
pub fn usa_q35(vm: &Vm) -> bool {
    vm.sistema.chipset == "ICH9" || (vm.sistema.secure_boot && vm.sistema.firmware == Firmware::Efi)
}

/// L'I/O APIC serve comunque con ICH9 o con più processori: come VirtualBox,
/// che in quei casi la riaccende da solo.
pub fn apic_necessaria(vm: &Vm) -> bool {
    usa_q35(vm) || vm.sistema.cpu > 1
}

/// Numero di serie di un disco USB. Quello che QEMU inventa contiene «:» e
/// PowerShell, in Windows, non trova più il disco.
pub fn serie_usb(controller: usize, porta: u32) -> String {
    format!("BISARCA{controller:02}{porta:02}")
}

/// Puntatore scelto: uno dei due multitocco?
pub fn multitocco(vm: &Vm) -> bool {
    let p = vm.sistema.puntamento.to_lowercase();
    p.contains("multito") || p.contains("multi-touch")
}

/// La macchina parte senza APIC, con il vecchio controller degli interrupt (PIC).
/// Su Windows (WHPX) resta accesa, e così con l'USB 3.0 se a QEMU manca la nostra
/// correzione (`usb3` = `motore::xhci_senza_apic`): cadrebbe alla ripresa di uno stato.
pub fn senza_apic(vm: &Vm, usb3: bool) -> bool {
    !vm.sistema.io_apic && !apic_necessaria(vm) && !cfg!(windows) && (usb3 || !usa_usb(vm) || controller_usb(vm) != ControllerUsb::Xhci)
}

/// Il controller USB c'è: scelto, o richiesto da un dispositivo.
fn usa_usb(vm: &Vm) -> bool {
    vm.usb.abilitato
        || vm.sistema.puntamento != "Mouse PS/2"
        || vm.archiviazione.iter().any(|c| c.bus == TipoBus::Usb && !c.dispositivi.is_empty())
        || vm.rete.iter().any(|n| n.abilitata && n.modello == ModelloScheda::Usb)
}

/// Il computer usa la paginazione nidificata: con KVM è una scelta del modulo
/// del kernel, uguale per tutte le macchine.
fn paginazione_dell_host() -> bool {
    !["kvm_intel/parameters/ept", "kvm_amd/parameters/npt"]
        .iter()
        .filter_map(|p| std::fs::read_to_string(Path::new("/sys/module").join(p)).ok())
        .any(|v| matches!(v.trim(), "N" | "0"))
}

/// Regola di inoltro come la vuole QEMU: «tcp:ip:porta-ip:porta».
pub fn regola_inoltro(r: &crate::vm::InoltroPorta) -> String {
    format!("{}-{}:{}", inoltro_host(r), r.ip_ospite.trim(), r.porta_ospite)
}

/// La parte del computer di una regola, che basta a toglierla.
pub fn inoltro_host(r: &crate::vm::InoltroPorta) -> String {
    let proto = if r.protocollo.eq_ignore_ascii_case("UDP") { "udp" } else { "tcp" };
    format!("{proto}:{}:{}", r.ip_host.trim(), r.porta_host)
}

pub const SENZA_PASSWORD: &str = "Lo schermo remoto richiede una password, ma non è stata impostata: scrivila in Impostazioni → Schermo → Schermo remoto.";

/// Porta TCP dello schermo remoto.
pub fn porta_remota(vm: &Vm) -> Result<u16, String> {
    let t = vm.schermo.porta_remota.trim();
    let porta: u32 = if t.is_empty() { 5900 } else { t.parse().unwrap_or(0) };
    if !(5900..=65535).contains(&porta) {
        return Err(format!("Porta dello schermo remoto «{t}» non valida: per VNC servono porte da 5900 in su."));
    }
    Ok(porta as u16)
}

type RetiDaAvviare = Vec<(Tipo, String, Option<crate::rete::Scheda>)>;

/// A cosa si collega la scheda `i` (argomento di `-netdev`, con id `net{i}`);
/// None = non connessa. In `reti` le reti condivise da avviare prima.
pub fn collegamento_rete(n: &crate::vm::SchedaRete, i: usize, cartella: Option<&Path>, reti: &mut RetiDaAvviare, avvisi: &mut Vec<String>) -> Result<Option<String>, String> {
    let id = format!("net{i}");
    Ok(match n.connessione {
        Connessione::NonConnessa => None,
        Connessione::Nat => {
            let mut s = format!("user,id={id}");
            for r in &n.inoltro_porte {
                s.push_str(&format!(",hostfwd={}", regola_inoltro(r)));
            }
            Some(s)
        }
        Connessione::ReteNat | Connessione::ReteInterna | Connessione::Bridge | Connessione::SoloHost => {
            let tipo = match n.connessione {
                Connessione::ReteNat => Tipo::Nat,
                Connessione::ReteInterna => Tipo::Interna,
                Connessione::Bridge => Tipo::Bridge,
                _ => Tipo::SoloHost,
            };
            if tipo == Tipo::Bridge && n.nome.trim().is_empty() {
                return Err(format!("Scheda {}: scegli l'interfaccia per la rete con bridge.", i + 1));
            }
            // «vboxnet0» e «bisarca0» sono la stessa rete
            let interfaccia = crate::rete_host::interfaccia_solo_host(&n.nome);
            let nome = match n.nome.trim() {
                _ if tipo == Tipo::SoloHost => &interfaccia,
                "" => tipo.nome_predefinito(),
                x => x,
            };
            match cartella {
                Some(dir) => {
                    let sock = crate::rete::socket(dir, tipo, nome);
                    let scheda = crate::rete::Scheda::nuova(&mac(&n.mac), crate::rete::Promiscua::da_testo(&n.modalita_promiscua));
                    let sock = scheda.map_or(sock.clone(), |s| s.socket(&sock));
                    reti.push((tipo, nome.to_string(), scheda));
                    // se lo switch si ferma e riparte la macchina si ricollega
                    Some(format!("stream,id={id},server=off,addr.type=unix,addr.path={},reconnect-ms=1000", esc(&sock.to_string_lossy())))
                }
                None if tipo == Tipo::Nat => {
                    avvisi.push(format!("Scheda {}: la «Rete con NAT» condivisa richiede QEMU 9.2 o successivo (quello incluso nel pacchetto); la scheda usa il NAT semplice.", i + 1));
                    Some(format!("user,id={id}"))
                }
                None if tipo != Tipo::Interna => {
                    return Err(format!("Scheda {}: «{}» richiede QEMU 9.2 o successivo (quello incluso nel pacchetto).", i + 1, n.connessione.etichetta()));
                }
                // solo sull'interfaccia locale: la rete interna non deve uscire dal computer
                None => Some(format!("socket,id={id},mcast=230.0.0.1:{},localaddr=127.0.0.1", porta_rete_interna(nome))),
            }
        }
        Connessione::ReteCloud => return Err(format!("Scheda {}: nessuna rete cloud configurata. Scegli un altro tipo di connessione.", i + 1)),
        Connessione::Generico => {
            let spec = n.nome.trim();
            if spec.is_empty() || !spec.contains(',') {
                return Err(format!(
                    "Scheda {}: per il driver generico scrivi nel campo Nome la configurazione QEMU della rete, ad esempio «vde,sock=/tmp/switch».",
                    i + 1
                ));
            }
            Some(format!("{spec},id={id}"))
        }
    })
}

/// Lato della scheda e lato della rete stanno su un hub di QEMU: così a
/// macchina accesa si cambia la rete senza toccare la scheda (misurato:
/// stessa velocità del collegamento diretto).
pub fn porta_hub(i: usize) -> String {
    format!("hubport,id=hub{i},hubid={i},netdev=net{i}")
}

pub fn comando(vm: &Vm, amb: &Ambiente, avvio: &Avvio) -> Result<Comando, String> {
    let mut a: Vec<String> = Vec::new();
    let mut avvisi: Vec<String> = Vec::new();
    let s = &vm.sistema;
    let mut arg = |x: &[&str]| a.extend(x.iter().map(|s| s.to_string()));

    // ---------------- Generale ----------------
    arg(&["-nodefaults", "-no-user-config"]);
    arg(&["-name", &format!("{},process=bisarca-vm", esc(&vm.nome))]);
    if uuid_valido(vm.uuid_hw()) {
        arg(&["-uuid", vm.uuid_hw()]);
    }

    // ---------------- Sistema: acceleratore e processore ----------------
    let acceleratore = match s.acceleratore {
        Acceleratore::Automatico if amb.kvm => "kvm",
        Acceleratore::Automatico if amb.windows => "whpx",
        Acceleratore::Automatico => "tcg",
        Acceleratore::Kvm if !amb.kvm => {
            return Err("KVM non è disponibile su questo computer: controlla che la virtualizzazione sia attiva \
                        nel BIOS e di avere accesso a /dev/kvm, oppure scegli «Automatico» in Sistema → Accelerazione."
                .into())
        }
        Acceleratore::Kvm => "kvm",
        Acceleratore::Whpx => "whpx",
        Acceleratore::Tcg => "tcg",
    };
    if acceleratore == "tcg" && s.acceleratore == Acceleratore::Automatico {
        avvisi.push("Virtualizzazione hardware non disponibile: la macchina viene emulata (TCG) e sarà molto più lenta.".into());
    }
    let mut secure_boot = s.secure_boot && s.firmware == Firmware::Efi;
    let q35 = usa_q35(vm);
    if secure_boot && s.chipset != "ICH9" {
        avvisi.push("Secure Boot richiede il chipset ICH9: per questa esecuzione viene usato ICH9 (q35).".into());
    }
    let mut macchina = if q35 { "q35".to_string() } else { "pc".to_string() };
    if secure_boot {
        macchina.push_str(",smm=on");
    }
    // Ospiti Windows: cartelle condivise con virtiofs (virtio-9p non ha un
    // driver Windows); virtiofs vuole la memoria dell'ospite condivisa.
    let windows_ospite = vm.tipo().famiglia == "Microsoft Windows";
    let usa_virtiofs = windows_ospite && (!vm.cartelle_condivise.is_empty() || avvio.memoria_condivisa) && avvio.virtiofsd && !amb.windows;
    let posti = avvio.posti.as_ref().filter(|_| !windows_ospite || usa_virtiofs);
    if usa_virtiofs {
        macchina.push_str(",memory-backend=mem");
    }
    arg(&["-machine", &macchina]);
    arg(&["-accel", acceleratore]);
    if acceleratore == "whpx" {
        // ripiego automatico sull'emulazione se Hyper-V non è attivo
        arg(&["-accel", "tcg"]);
    }

    let mut cpu = if acceleratore == "kvm" { "host".to_string() } else { "max".to_string() };
    if acceleratore == "kvm" {
        if !s.vt_nidificata {
            cpu.push_str(",-vmx,-svm");
        }
        match vm.paravirtualizzazione_effettiva().as_deref() {
            None => cpu.push_str(",kvm=off"),
            Some("Hyper-V") => {
                cpu.push_str(",hv_relaxed,hv_spinlocks=0x1fff,hv_time");
                if !avvio.senza_apic {
                    cpu.push_str(",hv_vapic");
                }
            }
            _ => {}
        }
    } else if s.vt_nidificata {
        avvisi.push("VT-x/AMD-V nidificata richiede KVM.".into());
    }
    // come VirtualBox: a 64 bit NX è obbligatorio e l'opzione non conta (nei .vbox è quasi
    // sempre spenta); lo vuole anche il firmware UEFI, che senza si blocca prima di partire
    if !s.pae_nx && !vm.tipo().bit64 && s.firmware != Firmware::Efi {
        cpu.push_str(",-nx");
    }
    if avvio.senza_apic {
        // l'ospite trova «No local APIC» e usa il PIC, come in VirtualBox con I/O APIC spento
        cpu.push_str(",-apic,-x2apic");
    }
    arg(&["-cpu", &cpu]);
    arg(&["-m", &format!("{}M", s.memoria_mb.max(4))]);
    if usa_virtiofs {
        arg(&["-object", &format!("memory-backend-memfd,id=mem,size={}M,share=on", s.memoria_mb.max(4))]);
    }
    arg(&["-smp", &s.cpu.max(1).to_string()]);
    // il limite si applica via QMP appena la macchina parte (applica_limite_cpu)
    if s.cap_esecuzione < 100 && !avvio.limite_cpu {
        avvisi.push(format!("Il limite di esecuzione del processore ({}%) richiede il QEMU incluso nel pacchetto di Bisarca: con quello del sistema la CPU viene usata senza limite.", s.cap_esecuzione));
    }
    if !s.io_apic && !apic_necessaria(vm) && !avvio.senza_apic && avvio.stato_salvato.is_none() {
        avvisi.push(if amb.windows {
            "Su Windows l'I/O APIC resta sempre attivo.".into()
        } else {
            "L'I/O APIC resta attivo: con l'USB 3.0 si spegne solo con il QEMU incluso nel pacchetto di Bisarca. Con quello del sistema abilita il controller USB e scegli USB 1.1 o 2.0.".into()
        });
    }
    if !s.paginazione_nidificata && acceleratore == "kvm" && paginazione_dell_host() {
        avvisi.push("La paginazione nidificata resta attiva: con KVM vale per tutto il computer e non si può spegnere per una sola macchina.".into());
    }
    arg(&["-rtc", if s.orologio_utc { "base=utc" } else { "base=localtime" }]);

    // ---------------- Posti per le cartelle condivise a caldo ----------------
    if posti.is_some() && q35 {
        // su q35 si collegano periferiche a caldo solo dietro una porta PCIe
        for k in 0..POSTI {
            arg(&["-device", &format!("pcie-root-port,id=posto{k},chassis={n},slot={n},addr=0x15.{k},multifunction=on,io-reserve=0", n = k + 1)]);
        }
    }

    // ---------------- Firmware ----------------
    if s.firmware == Firmware::Efi {
        let ovmf = amb.ovmf.as_ref().ok_or(
            "Il firmware UEFI (OVMF) non è installato. Su Debian/Ubuntu/Mint: sudo apt install ovmf".to_string(),
        )?;
        let nvram = avvio.nvram.as_ref().ok_or("manca il file delle variabili UEFI")?;
        let codice = if secure_boot { &ovmf.codice_secure_boot } else { &ovmf.codice };
        if secure_boot && ovmf.codice_secure_boot == ovmf.codice {
            avvisi.push("Il firmware UEFI con Secure Boot non è installato: la macchina parte senza Secure Boot.".into());
            secure_boot = false;
        }
        if secure_boot {
            arg(&["-global", "driver=cfi.pflash01,property=secure,value=on"]);
        }
        arg(&["-drive", &format!("if=pflash,format=raw,unit=0,readonly=on,file={}", esc(&codice.to_string_lossy()))]);
        arg(&["-drive", &format!("if=pflash,format=raw,unit=1,file={}", esc(&nvram.to_string_lossy()))]);
    } else if s.secure_boot {
        avvisi.push("Secure Boot funziona solo con UEFI: ignorato.".into());
    }

    // ---------------- TPM ----------------
    if s.tpm != "Nessuno" && !s.tpm.is_empty() {
        let sock = avvio.tpm.as_ref().ok_or("manca il socket del TPM (swtpm)")?;
        arg(&["-chardev", &format!("socket,id=chrtpm,path={}", esc(&sock.to_string_lossy()))]);
        arg(&["-tpmdev", "emulator,id=tpm0,chardev=chrtpm"]);
        arg(&["-device", if q35 && s.tpm == "2.0" { "tpm-crb,tpmdev=tpm0" } else { "tpm-tis,tpmdev=tpm0" }]);
    }

    // ---------------- Ordine di avvio → bootindex ----------------
    let mut rango: BTreeMap<&'static str, usize> = BTreeMap::new();
    for (pos, (d, attivo)) in s.ordine_avvio.iter().enumerate() {
        if *attivo {
            let chiave = match d {
                DispositivoAvvio::Floppy => "floppy",
                DispositivoAvvio::Ottico => "ottico",
                DispositivoAvvio::DiscoFisso => "disco",
                DispositivoAvvio::Rete => "rete",
            };
            rango.insert(chiave, pos);
        }
    }
    let mut contatori: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut bootindex = |chiave: &'static str| -> String {
        match rango.get(chiave) {
            Some(r) => {
                let n = contatori.entry(chiave).or_insert(0);
                *n += 1;
                format!(",bootindex={}", r * 10 + *n)
            }
            None => String::new(),
        }
    };

    // ---------------- Schermo ----------------
    let sc = &vm.schermo;
    let mut tre_d = sc.accelerazione_3d && matches!(sc.scheda, SchedaGrafica::VirtioGpu | SchedaGrafica::VmwareSvga) && !amb.windows;
    if sc.accelerazione_3d && !tre_d {
        avvisi.push("L'accelerazione 3D è disponibile solo con le schede VMSVGA e VirtIO GPU su Linux.".into());
    }
    // QEMU non mette insieme un server VNC e il 3D
    let vuole_vnc = sc.desktop_remoto || sc.registrazione;
    if tre_d && vuole_vnc {
        if avvio.stato_salvato.is_some() {
            avvisi.push("Lo stato è stato salvato con l'accelerazione 3D: schermo remoto e registrazione funzioneranno quando spegnerai e riaccenderai la macchina.".into());
        } else {
            tre_d = false;
            avvisi.push("QEMU non può usare l'accelerazione 3D insieme allo schermo remoto o alla registrazione: in questa sessione il 3D è spento.".into());
        }
    }
    match avvio.schermata {
        // anche senza interfaccia: la finestra si può aprire dopo
        _ if avvio.dbus => arg(&["-display", if tre_d { "dbus,p2p=yes,gl=on" } else { "dbus,p2p=yes" }]),
        Schermata::Finestra => arg(&["-display", if tre_d { "gtk,gl=on" } else { "gtk" }]),
        Schermata::Nessuna => arg(&["-display", "none"]),
    }
    let monitor = sc.monitor.max(1);
    // con più schermi la scheda ha un nome, per dare a ognuno il suo server VNC
    let nome = |k: u32| if monitor > 1 { format!(",id=video{k}") } else { String::new() };
    match sc.scheda {
        SchedaGrafica::Nessuna => {}
        SchedaGrafica::VgaStandard => arg(&["-device", &format!("VGA,vgamem_mb={}", memoria_video(sc.memoria_video_mb, 256))]),
        SchedaGrafica::Cirrus => arg(&["-device", &format!("cirrus-vga,vgamem_mb={}", memoria_video(sc.memoria_video_mb, 16).max(4))]),
        // VMSVGA: la «vmware-svga» di QEMU è incompleta e il driver vmwgfx dei
        // kernel Linux recenti la blocca (schermo fermo, nessun framebuffer:
        // verificato con Fedora 45, kernel 7.3). Si usa la scheda che QEMU
        // raccomanda, con 3D e più monitor come la VMSVGA di VirtualBox.
        SchedaGrafica::VirtioGpu | SchedaGrafica::VmwareSvga => {
            let dev = if tre_d { "virtio-vga-gl" } else { "virtio-vga" };
            arg(&["-device", &format!("{dev},max_outputs={monitor}{}", nome(0))]);
        }
        SchedaGrafica::Qxl if !avvio.qxl => {
            avvisi.push("Il QEMU in uso non ha la scheda QXL: la macchina usa la VirtIO GPU.".into());
            arg(&["-device", &format!("virtio-vga,max_outputs={monitor}{}", nome(0))]);
        }
        SchedaGrafica::Qxl => {
            arg(&["-device", &format!("qxl-vga,vgamem_mb={}{}", memoria_video(sc.memoria_video_mb, 256), nome(0))]);
            for k in 1..monitor {
                arg(&["-device", &format!("qxl{}", nome(k))]);
            }
        }
    }
    if monitor > 1 && !matches!(sc.scheda, SchedaGrafica::VirtioGpu | SchedaGrafica::VmwareSvga | SchedaGrafica::Qxl) {
        avvisi.push(format!("Più monitor richiedono la scheda VirtIO GPU o QXL: con {} ne viene usato uno.", sc.scheda.etichetta()));
    }
    if sc.desktop_remoto {
        porta_remota(vm)?;
        // mai partire senza protezione se la password è richiesta
        if sc.autenticazione_remota != "Nessuna" && (sc.password_remota.is_empty() || avvio.password_vnc.is_none()) {
            return Err(SENZA_PASSWORD.into());
        }
    }
    if let Some(dir) = avvio.vnc.as_ref().filter(|_| !tre_d) {
        let sock = |n: &str| esc(&dir.join(n).to_string_lossy());
        // solo per questo utente: alla rete li porta il processo «--remoto»
        let audio = if vm.audio.abilitato && (vm.audio.uscita || vm.audio.ingresso || avvio.audio_vivo) { ",audiodev=snd0" } else { "" };
        arg(&["-vnc", &format!("unix:{},id=registra,share=ignore{audio}", sock("registra.sock"))]);
        for k in 1..schermi(vm) {
            // la QXL ha una scheda per schermo, la VirtIO GPU una sola con più uscite
            let posto = if sc.scheda == SchedaGrafica::Qxl && avvio.qxl { format!("display=video{k},head=0") } else { format!("display=video0,head={k}") };
            arg(&["-vnc", &format!("unix:{},id=registra{k},share=ignore,{posto}{audio}", sock(&format!("registra{k}.sock")))]);
        }
        let password = match &avvio.password_vnc {
            Some(f) => {
                arg(&["-object", &format!("secret,id=vnc0,file={}", esc(&f.to_string_lossy()))]);
                "password-secret=vnc0"
            }
            // finché non se ne dà una non entra nessuno
            None => "password=on",
        };
        arg(&["-vnc", &format!("unix:{},id=remoto,share=ignore,{password}", sock("remoto.sock"))]);
    }

    // ---------------- USB (prima dei dischi USB, che ci si collegano) ----------------
    let tavoletta = s.puntamento != "Mouse PS/2";
    let filtri: Vec<_> = vm.usb.filtri.iter().filter(|f| f.attivo).collect();
    let usb = usa_usb(vm);
    if usb && !vm.usb.abilitato {
        avvisi.push("Il dispositivo di puntamento, un disco USB o la scheda di rete USB richiedono un controller USB: ne viene aggiunto uno (xHCI).".into());
    }
    if usb {
        let fisse = avvio.porte_usb;
        match controller_usb(vm) {
            ControllerUsb::Xhci => arg(&["-device", if fisse { "qemu-xhci,id=usb,p2=15,p3=15" } else { "qemu-xhci,id=usb" }]),
            ControllerUsb::Ohci => arg(&["-device", if fisse { "pci-ohci,id=usb,num-ports=15" } else { "pci-ohci,id=usb" }]),
            ControllerUsb::Ehci => {
                arg(&["-device", "ich9-usb-ehci1,id=usb,addr=1d.7,multifunction=on"]);
                arg(&["-device", "ich9-usb-uhci1,masterbus=usb.0,firstport=0,addr=1d.0,multifunction=on"]);
                arg(&["-device", "ich9-usb-uhci2,masterbus=usb.0,firstport=2,addr=1d.1"]);
                arg(&["-device", "ich9-usb-uhci3,masterbus=usb.0,firstport=4,addr=1d.2"]);
                // anche senza dischi: potrebbero arrivare a macchina accesa
                if fisse && vm.archiviazione.iter().any(|c| c.bus == TipoBus::Usb) {
                    arg(&["-device", "usb-ehci,id=usb2,addr=1d.3"]);
                }
            }
        }
        if tavoletta {
            arg(&["-device", &format!("usb-tablet,{}", if fisse { PORTA_TAVOLETTA } else { "bus=usb.0" })]);
        }
        if multitocco(vm) {
            if avvio.multitocco {
                arg(&["-device", "virtio-multitouch-pci"]);
                if windows_ospite && !avvio.multitocco_windows {
                    avvisi.push("In Windows il multitocco richiede il QEMU incluso nel pacchetto di Bisarca: il puntatore funziona come una normale tavoletta.".into());
                }
            } else {
                avvisi.push("Il multitocco richiede QEMU 8.0 o successivo, come quello incluso nel pacchetto di Bisarca: il puntatore funziona come una normale tavoletta.".into());
            }
        }
        if vm.usb.abilitato {
            // come VirtualBox: all'avvio la macchina prende i dispositivi
            // collegati che corrispondono ai filtri (quelli inseriti dopo li
            // aggiunge il gestore, a macchina accesa)
            let mut senza_permesso = Vec::new();
            let mut porte = if fisse { porte_host_usb(vm) } else { Vec::new() }.into_iter();
            for d in crate::usb::scelti(&vm.usb.filtri, &amb.usb) {
                if d.accessibile {
                    let porta = porte.next().map(|p| format!(",port={p}")).unwrap_or_default();
                    arg(&["-device", &format!("usb-host,bus=usb.0{porta},hostbus={},hostaddr={},id={}", d.bus, d.indirizzo, d.id_qemu())]);
                } else {
                    senza_permesso.push(d.descrizione());
                }
            }
            if !senza_permesso.is_empty() {
                avvisi.push(format!(
                    "Bisarca non ha il permesso di usare questi dispositivi USB, che restano al computer: {}. Concedilo una volta sola in Impostazioni → USB.",
                    senza_permesso.join(", ")
                ));
            }
        }
    } else if !filtri.is_empty() {
        avvisi.push("I filtri USB sono ignorati perché il controller USB è disattivato.".into());
    }


    // ---------------- Archiviazione ----------------
    let mut ha_fdc = false;
    for (ci, c) in vm.archiviazione.iter().enumerate() {
        let id = format!("ctl{ci}");
        match c.bus {
            TipoBus::Sata => {
                let porte = if avvio.porte_sata > 0 { format!(",bisarca-ports={}", avvio.porte_sata) } else { String::new() };
                arg(&["-device", &format!("ich9-ahci,id={id}{porte}")]);
                if let Some(d) = c.dispositivi.iter().find(|d| d.porta >= avvio.porte_sata.max(PORTE_SATA_QEMU)) {
                    return Err(format!("Il QEMU in uso ha solo {PORTE_SATA_QEMU} porte SATA: sposta su una porta libera il dispositivo di {} ({}), oppure usa il QEMU incluso nel pacchetto di Bisarca.", c.nome, c.nome_posizione(d.porta, d.dispositivo)));
                }
            }
            TipoBus::Scsi => {
                let dev = if c.modello.contains("MegaRAID") {
                    "megasas"
                } else if c.modello.contains("SAS") {
                    // file di versioni vecchie: SAS stava sotto SCSI
                    "mptsas1068"
                } else {
                    if c.modello == "BusLogic" {
                        avvisi.push(format!(
                            "QEMU non emula il controller BusLogic: «{}» diventa un controller SCSI LSI 53C895A. Se il sistema ospite non lo riconosce, scegli il tipo LsiLogic o AHCI.",
                            c.nome
                        ));
                    }
                    "lsi53c895a"
                };
                arg(&["-device", &format!("{dev},id={id}")]);
            }
            // lo stesso chip di VirtualBox: LSI SAS 1068
            TipoBus::Sas => arg(&["-device", &format!("mptsas1068,id={id}")]),
            TipoBus::VirtioScsi => {
                // un thread dedicato ai dischi: misurato +50-75% sulle
                // letture e scritture 4K un accesso alla volta
                arg(&["-object", &format!("iothread,id=io{ci}")]);
                arg(&["-device", &format!("virtio-scsi-pci,id={id},iothread=io{ci}")]);
            }
            TipoBus::Floppy => {
                if q35 && !ha_fdc {
                    arg(&["-device", "isa-fdc,id=fdc0"]);
                }
                ha_fdc = true;
            }
            TipoBus::Usb => {}
            TipoBus::Ide | TipoBus::Nvme => {}
        }
        let cache = if c.cache_host { "writeback" } else { "none" };
        for d in &c.dispositivi {
            let drive = nome_unita(ci, d);
            let ottico = d.tipo == TipoDispositivo::LettoreOttico;
            let mut spec = format!("if=none,id={drive}");
            let mut passa = false;
            match &d.supporto {
                // lettore ottico del computer
                Some(f) if ottico && crate::vm::unita_host(f).is_some() => {
                    let dev = crate::vm::unita_host(f).unwrap_or_default();
                    if !Path::new(dev).exists() {
                        avvisi.push(format!("Il lettore ottico del computer {dev} non c'è: il lettore della macchina resta vuoto."));
                    } else {
                        spec.push_str(&format!(",file={},driver=host_cdrom", esc(dev)));
                        if d.passthrough {
                            if matches!(c.bus, TipoBus::Scsi | TipoBus::Sas | TipoBus::VirtioScsi | TipoBus::Usb) {
                                passa = true;
                            } else {
                                avvisi.push(format!(
                                    "Il «Passthrough» del lettore {dev} richiede in QEMU un controller SCSI o USB (LsiLogic, LsiLogic SAS, virtio-scsi, USB): su {} il lettore funziona, ma senza masterizzazione.",
                                    c.nome
                                ));
                            }
                        }
                    }
                }
                Some(f) if !f.is_empty() => {
                    if !Path::new(f).exists() {
                        return Err(format!("Il file «{f}» collegato a {} ({}) non esiste.", c.nome, c.nome_posizione(d.porta, d.dispositivo)));
                    }
                    let ritoccata = avvio.installazione.as_ref().and_then(|i| i.iso_ritoccata.as_ref()).filter(|(o, _)| ottico && o == f);
                    if let Some((_, ov)) = ritoccata {
                        spec.push_str(&format!(",file={},format=qcow2", esc(&ov.to_string_lossy())));
                    } else {
                        let fmt = if ottico { "raw" } else { formato(f) };
                        spec.push_str(&format!(",file={},format={fmt}", esc(f)));
                    }
                    if d.tipo == TipoDispositivo::DiscoFisso {
                        // un clone collegato ha la password anche sulle basi
                        for (i, s) in crate::supporti::strati(f).iter().enumerate().filter(|(_, s)| crate::cifratura::cifrato(Path::new(s))) {
                            let chiave = avvio.chiavi.get(s).ok_or_else(|| format!("Il disco «{s}» è cifrato: serve la sua password."))?;
                            let (id, pre) = (format!("chiave-{drive}-{i}"), "backing.".repeat(i));
                            arg(&["-object", &format!("secret,id={id},file={}", esc(&chiave.to_string_lossy()))]);
                            spec.push_str(&format!(",{pre}encrypt.format=luks,{pre}encrypt.key-secret={id}"));
                        }
                    }
                    if !ottico {
                        spec.push_str(&format!(",cache={cache}"));
                        if avvio.io_uring {
                            spec.push_str(",aio=io_uring");
                        }
                    }
                }
                _ if d.tipo == TipoDispositivo::DiscoFisso => continue,
                _ => {}
            }
            if ottico && !passa {
                spec.push_str(",media=cdrom,readonly=on");
            }
            arg(&["-drive", &spec]);
            let ssd = if d.ssd { ",rotation_rate=1" } else { "" };
            let bi = bootindex(match d.tipo {
                TipoDispositivo::DiscoFisso => "disco",
                TipoDispositivo::LettoreOttico => "ottico",
                TipoDispositivo::LettoreFloppy => "floppy",
            });
            let ata = if ottico { "ide-cd".to_string() } else { format!("ide-hd{ssd}") };
            // Passthrough: i comandi SCSI vanno dritti al lettore (scsi-block)
            let scsi = if passa {
                "scsi-block".to_string()
            } else if ottico {
                "scsi-cd".to_string()
            } else {
                format!("scsi-hd{ssd}")
            };
            let dev = match c.bus {
                TipoBus::Ide if q35 => format!("{ata},drive={drive},bus=ide.{}", d.porta * 2 + d.dispositivo),
                TipoBus::Ide => format!("{ata},drive={drive},bus=ide.{},unit={}", d.porta, d.dispositivo),
                TipoBus::Sata => format!("{ata},drive={drive},bus={id}.{}", d.porta),
                // Linux vede i dischi dietro mptsas1068 solo se hanno un WWN
                // (Paolo Bonzini, qemu-devel, bug 1603693): uno fisso per
                // macchina, controller e porta, come l'indirizzo SAS vero
                TipoBus::Sas => format!("{scsi},drive={drive},bus={id}.0,scsi-id={},wwn={}", d.porta, wwn(&vm.uuid, ci, d.porta)),
                TipoBus::Scsi if c.modello.contains("SAS") && !c.modello.contains("MegaRAID") => {
                    format!("{scsi},drive={drive},bus={id}.0,scsi-id={},wwn={}", d.porta, wwn(&vm.uuid, ci, d.porta))
                }
                TipoBus::Scsi | TipoBus::VirtioScsi => format!("{scsi},drive={drive},bus={id}.0,scsi-id={}", d.porta),
                TipoBus::Nvme if ottico => {
                    avvisi.push("I lettori ottici non si possono collegare a un controller NVMe: ignorato.".into());
                    continue;
                }
                TipoBus::Nvme => format!("nvme,drive={drive},serial=BISARCA{ci}{}", d.porta),
                TipoBus::Floppy => format!("floppy,drive={drive},unit={}", d.porta.min(1)),
                // usb-storage non sa passare i comandi al lettore vero: serve
                // l'adattatore USB-SCSI con il lettore collegato dietro
                TipoBus::Usb if passa => {
                    arg(&["-device", &format!("usb-bot,id=x{drive},{}", porta_disco_usb(vm, ci, d.porta, avvio.porte_usb))]);
                    format!("{scsi},drive={drive},bus=x{drive}.0,scsi-id=0,lun=0")
                }
                // con «media=cdrom» l'ospite vede un lettore ottico, anche vuoto
                TipoBus::Usb => format!("usb-storage,drive={drive},{},serial={}", porta_disco_usb(vm, ci, d.porta, avvio.porte_usb), serie_usb(ci, d.porta)),
            };
            if c.bus == TipoBus::Floppy {
                // l'ordine di avvio del floppy sta sul controller
                arg(&["-device", &dev]);
                if let Some(n) = bi.strip_prefix(",bootindex=") {
                    let lettera = if d.porta == 0 { "A" } else { "B" };
                    arg(&["-global", &format!("isa-fdc.bootindex{lettera}={n}")]);
                }
            } else {
                // il nome serve a toglierlo a macchina accesa
                let sata = c.bus == TipoBus::Sata && avvio.porte_sata > 0;
                let caldo = if sata && d.collegabile_a_caldo { SATA_REMOVIBILE } else { "" };
                let nome = if (sata || bus_a_caldo(c.bus)) && !(passa && c.bus == TipoBus::Usb) { format!(",id=x{drive}") } else { String::new() };
                arg(&["-device", &format!("{dev}{}{bi}{nome}{caldo}", condiviso(d))]);
            }
            if d.collegabile_a_caldo && c.bus == TipoBus::Sata && avvio.porte_sata == 0 && avvio.stato_salvato.is_none() {
                avvisi.push("Il collegamento a caldo dei dischi SATA richiede il QEMU incluso nel pacchetto di Bisarca.".into());
            }
        }
    }

    // ---------------- Audio ----------------
    let au = &vm.audio;
    if au.abilitato && (au.uscita || au.ingresso || avvio.audio_vivo) {
        let driver = match au.driver.as_str() {
            "ALSA" => "alsa",
            "OSS" => "oss",
            "Audio Null" => "none",
            "Windows DirectSound" => "dsound",
            "Predefinito" if amb.windows => "dsound",
            _ => "pa",
        };
        let driver = avvio.audio.as_deref().unwrap_or(driver);
        if driver == "none" && au.driver != "Audio Null" {
            avvisi.push("L'audio del computer non è disponibile: la macchina parte senza suono.".into());
        }
        arg(&["-audiodev", &format!("{driver},id=snd0")]);
        match au.controller {
            ControllerAudio::IntelHda => {
                arg(&["-device", "intel-hda,id=hda"]);
                arg(&["-device", if au.ingresso || avvio.audio_vivo { "hda-duplex,audiodev=snd0" } else { "hda-output,audiodev=snd0" }]);
            }
            ControllerAudio::Ac97 => arg(&["-device", "AC97,audiodev=snd0"]),
            ControllerAudio::Sb16 => arg(&["-device", "sb16,audiodev=snd0"]),
        }
        if !au.uscita && !avvio.audio_vivo {
            avvisi.push("Per escludere l'uscita audio lasciando l'ingresso serve il QEMU incluso nel pacchetto di Bisarca.".into());
        }
    }

    // ---------------- Rete ----------------
    let mut reti = Vec::new();
    for (i, n) in vm.rete.iter().enumerate().filter(|(_, n)| n.abilitata) {
        let netdev = collegamento_rete(n, i, avvio.reti.as_deref(), &mut reti, &mut avvisi)?;
        let mut dev = format!("{},id=nic{i}", n.modello.dispositivo_qemu());
        if let Some(nd) = &netdev {
            arg(&["-netdev", nd]);
            arg(&["-netdev", &porta_hub(i)]);
        }
        arg(&["-netdev", &format!("hubport,id=sch{i},hubid={i}")]);
        dev.push_str(&format!(",netdev=sch{i}"));
        let m = mac(&n.mac);
        if !m.is_empty() {
            dev.push_str(&format!(",mac={m}"));
        }
        if n.modello == ModelloScheda::Usb {
            dev.push_str(",bus=usb.0");
            if let Some(p) = porta_rete_usb(vm, i).filter(|_| avvio.porte_usb) {
                dev.push_str(&format!(",port={p}"));
            }
        } else {
            dev.push_str(&bootindex("rete"));
        }
        arg(&["-device", &dev]);
    }

    // ---------------- Porte seriali ----------------
    let mut indirizzi: Vec<String> = Vec::new();
    for (i, p) in vm.porte_seriali.iter().enumerate().filter(|(_, p)| p.abilitata) {
        let id = format!("ser{i}");
        let percorso = p.percorso.trim();
        let server = if p.connetti_esistente { "server=off" } else { "server=on,wait=off" };
        let chardev = match p.modalita.as_str() {
            "Pipe host" => format!("socket,id={id},path={},{server}", esc(percorso)),
            "Dispositivo host" => format!("serial,id={id},path={}", esc(percorso)),
            "File raw" => format!("file,id={id},path={}", esc(percorso)),
            "TCP" => {
                let (host, porta) = match percorso.rsplit_once(':') {
                    Some((h, po)) => (if h.is_empty() { "127.0.0.1" } else { h }, po),
                    None => ("127.0.0.1", percorso),
                };
                format!("socket,id={id},host={host},port={porta},{server}")
            }
            _ => format!("null,id={id}"),
        };
        if p.modalita != "Non connessa" && percorso.is_empty() {
            return Err(format!("Porta seriale {}: manca il percorso/indirizzo.", i + 1));
        }
        if indirizzi.contains(&p.porta_io.to_lowercase()) {
            return Err(format!("Porta seriale {}: l'indirizzo {} è già usato da un'altra porta.", i + 1, p.porta_io));
        }
        indirizzi.push(p.porta_io.to_lowercase());
        arg(&["-chardev", &chardev]);
        arg(&["-device", &format!("isa-serial,chardev={id},iobase={},irq={}", p.porta_io.trim(), p.irq.trim())]);
    }

    // ---------------- Cartelle condivise (virtio-9p o virtiofs) ----------------
    let mut virtiofs = Vec::new();
    if let Some(dir) = posti.filter(|_| !windows_ospite) {
        // QEMU apre la cartella solo quando la si collega: fino ad allora il
        // percorso (un collegamento simbolico) può non esistere
        for k in 0..POSTI {
            let p = esc(&dir.join(k.to_string()).to_string_lossy());
            arg(&["-fsdev", &format!("local,id=caldo{k},path={p},security_model=none")]);
            arg(&["-fsdev", &format!("local,id=caldo{k}ro,path={p},security_model=none,readonly=on")]);
        }
    }
    if windows_ospite && !vm.cartelle_condivise.is_empty() && !usa_virtiofs {
        avvisi.push(
            "Le cartelle condivise in Windows richiedono virtiofsd, che non è stato trovato (va accanto a Bisarca o nel PATH): la macchina parte senza cartelle condivise."
                .into(),
        );
    }
    let assegnati = crate::caldo::posti(&vm.cartelle_condivise);
    for (i, c) in vm.cartelle_condivise.iter().enumerate() {
        let (i, dove) = match assegnati[i].filter(|_| posti.is_some()) {
            Some(k) => (k, format!(",id=cartella{k},{}", bus_del_posto(q35, k))),
            // i nomi dei posti restano liberi
            None if posti.is_some() => (i + POSTI, String::new()),
            None => (i, String::new()),
        };
        if !Path::new(&c.percorso).is_dir() {
            return Err(format!("La cartella condivisa «{}» non esiste: {}", c.nome, c.percorso));
        }
        if windows_ospite {
            if usa_virtiofs {
                let sock = avvio.qmp.with_file_name(format!("vfs{i}.sock"));
                arg(&["-chardev", &format!("socket,id=vfs{i},path={}", esc(&sock.to_string_lossy()))]);
                arg(&["-device", &format!("vhost-user-fs-pci,chardev=vfs{i},tag={}{dove}", esc(&c.nome))]);
                virtiofs.push((sock, c.percorso.clone(), c.sola_lettura));
            }
            continue;
        }
        let ro = if c.sola_lettura { ",readonly=on" } else { "" };
        arg(&["-fsdev", &format!("local,id=fs{i},path={},security_model=none{ro}", esc(&c.percorso))]);
        arg(&["-device", &format!("virtio-9p-pci,fsdev=fs{i},mount_tag={}{dove}", esc(&c.nome))]);
    }

    // ---------------- Canale con l'ospite ----------------
    // QEMU Guest Agent (il corrispettivo delle Guest Additions): spegnimento
    // pulito, indirizzi IP, verifica che il sistema sia partito
    let appunti = vm.appunti_condivisi != "Disabilitato" && !vm.appunti_condivisi.is_empty();
    if avvio.qga.is_some() || avvio.appunti != Canale::Nessuno {
        arg(&["-device", "virtio-serial-pci,id=vser"]);
    }
    if let Some(q) = &avvio.qga {
        arg(&["-chardev", &format!("socket,id=qga0,path={},server=on,wait=off", esc(&q.to_string_lossy()))]);
        arg(&["-device", "virtserialport,bus=vser.0,chardev=qga0,name=org.qemu.guest_agent.0"]);
    }

    // ---------------- Appunti e trascinamento ----------------
    match &avvio.appunti {
        Canale::Nessuno if appunti && avvio.stato_salvato.is_some() => {
            avvisi.push("Lo stato è stato salvato senza il canale degli appunti: torneranno condivisi quando spegnerai e riaccenderai la macchina.".into());
        }
        Canale::Nessuno if appunti => {
            avvisi.push("Il QEMU in uso non ha il canale degli appunti: in questa sessione gli appunti non sono condivisi.".into());
        }
        Canale::Nessuno => {}
        // sempre presente, così la direzione si può cambiare a macchina accesa
        Canale::Nostro(sock) => {
            arg(&["-chardev", &format!("socket,id=appunti,path={},server=on,wait=off", esc(&sock.to_string_lossy()))]);
            arg(&["-device", "virtserialport,bus=vser.0,chardev=appunti,name=com.redhat.spice.0"]);
        }
        Canale::Qemu => {
            arg(&["-chardev", "qemu-vdagent,id=vdagent,name=vdagent,clipboard=on"]);
            arg(&["-device", "virtserialport,bus=vser.0,chardev=vdagent,name=com.redhat.spice.0"]);
            if avvio.dbus {
                avvisi.push("Lo stato è stato salvato con una versione precedente di Bisarca: gli appunti torneranno condivisi quando spegnerai e riaccenderai la macchina.".into());
            } else if vm.appunti_condivisi != "Bidirezionale" {
                avvisi.push("Con la finestra di QEMU gli appunti sono condivisi nei due sensi: la direzione scelta non può essere limitata.".into());
            }
        }
    }
    if vm.trascinamento != "Disabilitato" && !vm.trascinamento.is_empty() && !avvio.dbus {
        avvisi.push("Il trascinamento di file funziona solo nella finestra di Bisarca, che con questo QEMU non è disponibile.".into());
    }

    // ---------------- Installazione non presidiata ----------------
    if let Some(inst) = &avvio.installazione {
        if let Some(k) = &inst.kernel {
            arg(&["-kernel", &k.to_string_lossy()]);
        }
        if let Some(i) = &inst.initrd {
            arg(&["-initrd", &i.to_string_lossy()]);
        }
        if !inst.append.is_empty() && inst.kernel.is_some() {
            arg(&["-append", &inst.append]);
        }
        if inst.no_reboot {
            arg(&["-no-reboot"]);
        }
        if !inst.cd.is_empty() {
            // un controller tutto suo: non tocca le porte scelte dall'utente
            arg(&["-device", "ich9-ahci,id=bisarcainst"]);
            for (n, cd) in inst.cd.iter().enumerate() {
                arg(&["-drive", &format!("if=none,id=dinst{n},file={},format=raw,media=cdrom,readonly=on", esc(&cd.to_string_lossy()))]);
                arg(&["-device", &format!("ide-cd,drive=dinst{n},bus=bisarcainst.{n}")]);
            }
        }
    }

    // ---------------- Memoria usata dall'ospite (src/risorse.rs) ----------------
    // in fondo: gli altri dispositivi PCI restano al loro posto e gli stati salvati prima si riprendono
    arg(&["-device", "virtio-balloon-pci,id=memoria"]);

    // ---------------- Controllo e stato salvato ----------------
    arg(&["-qmp", &format!("unix:{},server=on,wait=off", esc(&avvio.qmp.to_string_lossy()))]);
    if let Some((file, comandi)) = &avvio.registro_eventi {
        arg(&["-chardev", &format!("file,id=registro,path={},input-path={}", esc(&file.to_string_lossy()), esc(&comandi.to_string_lossy()))]);
        arg(&["-object", "monitor-qmp,id=eventi,chardev=registro"]);
    }
    if let Some(e) = &avvio.qmp_eventi {
        arg(&["-qmp", &format!("unix:{},server=on,wait=off", esc(&e.to_string_lossy()))]);
    }
    if let Some(f) = &avvio.stato_salvato {
        arg(&["-incoming", &format!("exec:cat {}", shell(&f.to_string_lossy()))]);
    }
    Ok(Comando { argomenti: a, avvisi, virtiofs, reti })
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::vm::*;

    fn amb() -> Ambiente {
        Ambiente {
            kvm: true,
            windows: false,
            ovmf: Some(Ovmf {
                codice: "/f/CODE.fd".into(),
                codice_secure_boot: "/f/CODE.sb.fd".into(),
                variabili: "/f/VARS.fd".into(),
                variabili_ms: "/f/VARS.ms.fd".into(),
            }),
            usb: Vec::new(),
        }
    }

    fn avvio() -> Avvio {
        Avvio { schermata: Schermata::Nessuna, qmp: "/run/q.sock".into(), nvram: Some("/v/n.fd".into()), tpm: Some("/run/t.sock".into()), stato_salvato: None, installazione: None, qmp_eventi: None, registro_eventi: None, qga: Some("/run/qga.sock".into()), virtiofsd: false, io_uring: false, limite_cpu: false, audio_vivo: false, senza_apic: false, multitocco: false, multitocco_windows: false, audio: None, qxl: true, appunti: Canale::Qemu, password_vnc: None, chiavi: Default::default(), dbus: false, vnc: None, posti: None, porte_sata: 6, porte_usb: true, memoria_condivisa: false, reti: Some("/r".into()) }
    }

    fn ha(c: &Comando, coppia: (&str, &str)) -> bool {
        c.argomenti.windows(2).any(|w| w[0] == coppia.0 && w[1] == coppia.1)
    }

    fn contiene(c: &Comando, pezzo: &str) -> bool {
        c.argomenti.iter().any(|a| a.contains(pezzo))
    }

    /// Mai due dispositivi sulla stessa porta, e le porte non cambiano se se ne
    /// toglie uno.
    #[test]
    fn porte_usb_fisse() {
        for controller in [ControllerUsb::Xhci, ControllerUsb::Ehci, ControllerUsb::Ohci] {
            let mut vm = Vm::default();
            vm.usb.abilitato = true;
            vm.usb.controller = controller;
            for n in vm.rete.iter_mut().take(2) {
                n.abilitata = true;
                n.modello = ModelloScheda::Usb;
            }
            let lettore = |porta| Collegamento { porta, dispositivo: 0, tipo: TipoDispositivo::LettoreOttico, supporto: None, ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false };
            vm.archiviazione = vec![Controller { nome: "USB".into(), bus: TipoBus::Usb, modello: "USB".into(), porte: 8, cache_host: true, dispositivi: (0..8).map(lettore).collect() }];
            let porte = |vm: &Vm, av: &Avvio| -> Vec<String> {
                let c = comando(vm, &amb(), av).unwrap();
                c.argomenti.iter().filter(|a| a.contains(",bus=usb")).map(|a| a.split(',').filter(|p| p.starts_with("bus=") || p.starts_with("port=")).collect::<Vec<_>>().join(",")).collect()
            };
            let mut p = porte(&vm, &avvio());
            let host = porte_host_usb(&vm);
            assert_eq!(host.len(), if controller == ControllerUsb::Ehci { 1 } else { 4 });
            p.extend(host.iter().map(|h| format!("bus=usb.0,port={h}")));
            let quante = p.len();
            assert!(p.iter().all(|x| x.contains(",port=")), "{p:?}");
            p.sort();
            p.dedup();
            assert_eq!(p.len(), quante, "{controller:?}: {p:?}");
            let ultima = porta_disco_usb(&vm, 0, 7, true);
            vm.archiviazione[0].dispositivi.remove(0);
            assert!(porte(&vm, &avvio()).contains(&ultima));
            // uno stato salvato da una versione precedente: come prima
            let vecchio = Avvio { porte_usb: false, ..avvio() };
            assert!(porte(&vm, &vecchio).iter().all(|x| x == "bus=usb.0"));
            assert!(!contiene(&comando(&vm, &amb(), &vecchio).unwrap(), "usb2"));
        }
    }

    #[test]
    fn sistema_di_base() {
        let mut vm = Vm { nome: "Prova, una".into(), uuid: "u".into(), ..Default::default() };
        vm.sistema.memoria_mb = 3000;
        vm.sistema.cpu = 3;
        let c = comando(&vm, &amb(), &avvio()).unwrap();
        assert!(ha(&c, ("-name", "Prova,, una,process=bisarca-vm")));
        assert!(ha(&c, ("-m", "3000M")));
        assert!(ha(&c, ("-smp", "3")));
        assert!(ha(&c, ("-machine", "pc")));
        assert!(ha(&c, ("-accel", "kvm")));
        assert!(ha(&c, ("-cpu", "host,-vmx,-svm")));
        assert!(ha(&c, ("-rtc", "base=utc")));
        assert!(ha(&c, ("-device", "usb-tablet,bus=usb.0,port=1")));
    }

    #[test]
    fn lettore_ottico_del_computer() {
        // /dev/null fa da lettore: esiste su ogni Linux
        let coll = |passthrough| Collegamento {
            porta: 0,
            dispositivo: 0,
            tipo: TipoDispositivo::LettoreOttico,
            supporto: Some("host:/dev/null".into()),
            ssd: false,
            collegabile_a_caldo: false,
            live_cd: false,
            passthrough,
        };
        let mut vm = Vm::default();
        vm.archiviazione.push(Controller { nome: "SATA".into(), bus: TipoBus::Sata, modello: "AHCI".into(), porte: 1, cache_host: false, dispositivi: vec![coll(true)] });
        vm.archiviazione.push(Controller { nome: "VirtIO".into(), bus: TipoBus::VirtioScsi, modello: "VirtIO".into(), porte: 1, cache_host: false, dispositivi: vec![coll(true)] });
        let c = comando(&vm, &amb(), &avvio()).unwrap();
        // SATA: lettore in sola lettura e avviso sul passthrough
        assert!(ha(&c, ("-drive", "if=none,id=d0_0_0,file=/dev/null,driver=host_cdrom,media=cdrom,readonly=on")));
        assert!(contiene(&c, "ide-cd,drive=d0_0_0"));
        assert!(c.avvisi.iter().any(|a| a.contains("Passthrough") && a.contains("SATA")));
        // SCSI: i comandi vanno dritti al lettore
        assert!(ha(&c, ("-drive", "if=none,id=d1_0_0,file=/dev/null,driver=host_cdrom")));
        assert!(contiene(&c, "scsi-block,drive=d1_0_0"));
        // lettore sparito: si parte col lettore vuoto e un avviso
        vm.archiviazione[0].dispositivi[0].supporto = Some("host:/dev/non-esiste".into());
        let c = comando(&vm, &amb(), &avvio()).unwrap();
        assert!(ha(&c, ("-drive", "if=none,id=d0_0_0,media=cdrom,readonly=on")));
        assert!(c.avvisi.iter().any(|a| a.contains("/dev/non-esiste")));
    }

    #[test]
    fn cartelle_condivise_windows_con_virtiofs() {
        let mut vm = Vm::nuova("W", "Windows11_64", 4096, 2, true, None, None);
        vm.cartelle_condivise.push(crate::vm::CartellaCondivisa { nome: "Dati".into(), percorso: "/tmp".into(), sola_lettura: true, montaggio_automatico: true, ..Default::default() });
        // senza virtiofsd: avviso e niente cartelle (9p non ha driver Windows)
        let c = comando(&vm, &amb(), &avvio()).unwrap();
        assert!(!contiene(&c, "virtio-9p") && !contiene(&c, "vhost-user-fs"));
        assert!(c.avvisi.iter().any(|a| a.contains("virtiofsd")));
        let mut a = avvio();
        a.virtiofsd = true;
        let c = comando(&vm, &amb(), &a).unwrap();
        assert!(ha(&c, ("-machine", "q35,smm=on,memory-backend=mem")));
        assert!(ha(&c, ("-object", "memory-backend-memfd,id=mem,size=4096M,share=on")));
        assert!(ha(&c, ("-chardev", "socket,id=vfs0,path=/run/vfs0.sock")));
        assert!(ha(&c, ("-device", "vhost-user-fs-pci,chardev=vfs0,tag=Dati")));
        assert_eq!(c.virtiofs, [(PathBuf::from("/run/vfs0.sock"), "/tmp".to_string(), true)]);
        // un ospite Linux resta su virtio-9p
        let mut l = Vm::nuova("L", "Debian_64", 2048, 2, false, None, None);
        l.cartelle_condivise = vm.cartelle_condivise.clone();
        let c = comando(&l, &amb(), &a).unwrap();
        assert!(contiene(&c, "virtio-9p-pci") && c.virtiofs.is_empty());
    }

    #[test]
    fn windows_11_uefi_secure_boot_tpm() {
        let vm = Vm::nuova("W", "Windows11_64", 4096, 2, true, None, None);
        let c = comando(&vm, &amb(), &avvio()).unwrap();
        assert!(ha(&c, ("-machine", "q35,smm=on")));
        assert!(contiene(&c, "file=/f/CODE.sb.fd"));
        assert!(contiene(&c, "unit=1,file=/v/n.fd"));
        assert!(ha(&c, ("-device", "tpm-crb,tpmdev=tpm0")));
        assert!(ha(&c, ("-rtc", "base=localtime")));
        assert!(contiene(&c, "hv_relaxed"));
        assert!(contiene(&c, "VGA,vgamem_mb=128"));
    }

    #[test]
    fn nx_si_spegne_solo_a_32_bit() {
        let nx = |tipo: &str, efi| {
            let mut vm = Vm::nuova("N", tipo, 1024, 1, efi, None, None);
            vm.sistema.pae_nx = false;
            !comando(&vm, &amb(), &avvio()).unwrap().argomenti.iter().any(|a| a.contains(",-nx"))
        };
        assert_eq!((nx("Windows11_64", true), nx("Debian_64", false), nx("Debian", false), nx("Debian", true)), (true, true, false, true));
    }

    #[test]
    fn senza_kvm_si_emula_e_si_avvisa() {
        let vm = Vm::default();
        let a = Ambiente { kvm: false, ..amb() };
        let c = comando(&vm, &a, &avvio()).unwrap();
        assert!(ha(&c, ("-accel", "tcg")));
        assert!(ha(&c, ("-cpu", "max")));
        assert!(!c.avvisi.is_empty());
        let mut vm = Vm::default();
        vm.sistema.acceleratore = Acceleratore::Kvm;
        assert!(comando(&vm, &a, &avvio()).is_err());
    }

    #[test]
    fn rete_inoltro_e_avvio_da_rete() {
        let mut vm = Vm::default();
        vm.rete[0].mac = "080027AABBCC".into();
        vm.rete[0].inoltro_porte.push(InoltroPorta {
            nome: "ssh".into(),
            protocollo: "TCP".into(),
            ip_host: "127.0.0.1".into(),
            porta_host: 2222,
            ip_ospite: String::new(),
            porta_ospite: 22,
        });
        vm.rete[1].abilitata = true;
        vm.rete[1].connessione = Connessione::ReteInterna;
        vm.rete[1].modello = ModelloScheda::Virtio;
        vm.sistema.ordine_avvio = vec![(DispositivoAvvio::Rete, true), (DispositivoAvvio::DiscoFisso, true)];
        let c = comando(&vm, &amb(), &avvio()).unwrap();
        assert!(ha(&c, ("-netdev", "user,id=net0,hostfwd=tcp:127.0.0.1:2222-:22")));
        assert!(ha(&c, ("-device", "e1000,id=nic0,netdev=sch0,mac=08:00:27:aa:bb:cc,bootindex=1")));
        assert!(contiene(&c, "stream,id=net1,server=off,addr.type=unix,addr.path=/r/interna-"));
        assert!(contiene(&c, "virtio-net-pci,id=nic1,netdev=sch1"));
        // la scheda passa da un hub: la rete si cambia a macchina accesa
        assert!(ha(&c, ("-netdev", "hubport,id=hub1,hubid=1,netdev=net1")));
        assert!(ha(&c, ("-netdev", "hubport,id=sch1,hubid=1")));
        vm.rete[1].mac = "080027AABBDD".into();
        vm.rete[1].modalita_promiscua = "Permetti MV".into();
        assert!(contiene(&comando(&vm, &amb(), &avvio()).unwrap(), "-080027aabbdd-1.sock,reconnect-ms"));
    }

    #[test]
    fn archiviazione_tutti_i_bus() {
        let dir = std::env::temp_dir().join(format!("bisarca-qemu-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let disco = dir.join("d,1.qcow2");
        std::fs::write(&disco, b"").unwrap();
        let d = disco.to_string_lossy().into_owned();
        let coll = |porta, tipo, supporto: Option<String>| Collegamento {
            porta,
            dispositivo: 0,
            tipo,
            supporto,
            ssd: true,
            collegabile_a_caldo: false,
            live_cd: false,
            passthrough: false,
        };
        let mut vm = Vm::default();
        for (bus, modello) in [
            (TipoBus::Ide, "PIIX4"),
            (TipoBus::Sata, "AHCI"),
            (TipoBus::Scsi, "LsiLogic"),
            (TipoBus::Nvme, "NVMe"),
            (TipoBus::VirtioScsi, "VirtIO"),
            (TipoBus::Floppy, "I82078"),
            (TipoBus::Usb, "USB"),
        ] {
            let tipo = if bus == TipoBus::Floppy { TipoDispositivo::LettoreFloppy } else { TipoDispositivo::DiscoFisso };
            vm.archiviazione.push(Controller {
                nome: bus.etichetta().into(),
                bus,
                modello: modello.into(),
                porte: 2,
                cache_host: bus == TipoBus::Ide,
                dispositivi: vec![coll(0, tipo, Some(d.clone()))],
            });
        }
        vm.archiviazione[0].dispositivi.push(coll(1, TipoDispositivo::LettoreOttico, None));
        vm.archiviazione[6].dispositivi.push(coll(1, TipoDispositivo::LettoreOttico, None));
        // /dev/null fa da lettore del computer: qui conta solo la riga di comando
        let vero = format!("{}/dev/null", crate::vm::PREFISSO_UNITA_HOST);
        vm.archiviazione[6].dispositivi.push(Collegamento { passthrough: true, ..coll(2, TipoDispositivo::LettoreOttico, Some(vero)) });
        vm.archiviazione.push(Controller { nome: "LsiLogic SAS".into(), bus: TipoBus::Sas, modello: "LsiLogic SAS".into(), porte: 8, cache_host: false, dispositivi: vec![coll(2, TipoDispositivo::DiscoFisso, Some(d.clone()))] });
        vm.archiviazione.push(Controller { nome: "BusLogic".into(), bus: TipoBus::Scsi, modello: "BusLogic".into(), porte: 16, cache_host: false, dispositivi: vec![] });
        let c = comando(&vm, &amb(), &avvio()).unwrap();
        let esc_d = d.replace(',', ",,");
        assert!(ha(&c, ("-drive", &format!("if=none,id=d0_0_0,file={esc_d},format=qcow2,cache=writeback"))));
        // con io_uring disponibile i dischi lo usano, i lettori ottici no
        let mut av = avvio();
        av.io_uring = true;
        let c2 = comando(&vm, &amb(), &av).unwrap();
        assert!(ha(&c2, ("-drive", &format!("if=none,id=d0_0_0,file={esc_d},format=qcow2,cache=writeback,aio=io_uring"))));
        assert!(!c2.argomenti.iter().any(|a| a.contains("media=cdrom") && a.contains("aio=")));
        assert!(contiene(&c, "ide-hd,rotation_rate=1,drive=d0_0_0,bus=ide.0,unit=0"));
        assert!(ha(&c, ("-drive", "if=none,id=d0_1_0,media=cdrom,readonly=on")));
        assert!(contiene(&c, "ide-cd,drive=d0_1_0,bus=ide.1,unit=0"));
        assert!(ha(&c, ("-device", "ich9-ahci,id=ctl1,bisarca-ports=6")));
        assert!(c.argomenti.iter().any(|a| a.contains("bus=ctl1.0") && a.ends_with(",id=xd1_0_0")));
        // più porte, disco rimovibile, e un QEMU senza la modifica
        {
            let mut v = vm.clone();
            v.archiviazione[1].dispositivi[0].collegabile_a_caldo = true;
            v.archiviazione[1].dispositivi[0].porta = 11;
            assert_eq!((porte_sata(&vm), porte_sata(&v)), (6, 12));
            let c = comando(&v, &amb(), &Avvio { porte_sata: 12, ..avvio() }).unwrap();
            assert!(ha(&c, ("-device", "ich9-ahci,id=ctl1,bisarca-ports=12")));
            assert!(c.argomenti.iter().any(|a| a.contains("bus=ctl1.11") && a.ends_with(",id=xd1_11_0,bisarca-hotplug=on")));
            let senza = Avvio { porte_sata: 0, ..avvio() };
            assert!(comando(&v, &amb(), &senza).unwrap_err().contains("solo 6 porte"));
            v.archiviazione[1].dispositivi[0].porta = 5;
            let c = comando(&v, &amb(), &senza).unwrap();
            assert!(ha(&c, ("-device", "ich9-ahci,id=ctl1")) && !contiene(&c, "bisarca-hotplug") && c.avvisi.iter().any(|a| a.contains("a caldo dei dischi SATA")));
        }
        assert!(contiene(&c, "bus=ctl1.0"));
        assert!(contiene(&c, "lsi53c895a,id=ctl2"));
        assert!(contiene(&c, "nvme,drive=d3_0_0"));
        assert!(contiene(&c, "virtio-scsi-pci,id=ctl4,iothread=io4"));
        assert!(contiene(&c, "floppy,drive=d5_0_0"));
        assert!(contiene(&c, "usb-storage,drive=d6_0_0"));
        assert!(ha(&c, ("-drive", "if=none,id=d6_1_0,media=cdrom,readonly=on")));
        assert!(contiene(&c, "usb-storage,drive=d6_1_0,bus=usb.0,port=3") && contiene(&c, ",id=xd6_1_0"));
        assert!(ha(&c, ("-device", "usb-bot,id=xd6_2_0,bus=usb.0,port=4")));
        assert!(contiene(&c, "scsi-block,drive=d6_2_0,bus=xd6_2_0.0,scsi-id=0,lun=0") && !contiene(&c, ",id=xd6_2_0,id="));
        assert_eq!(c.argomenti.iter().filter(|a| a.contains("id=xd6_2_0")).count(), 1);
        assert!(ha(&c, ("-device", "mptsas1068,id=ctl7")));
        assert!(contiene(&c, "drive=d7_2_0,bus=ctl7.0,scsi-id=2,wwn=0x5"));
        assert_eq!(wwn("a", 1, 2), wwn("a", 1, 2));
        assert_ne!(wwn("a", 1, 2), wwn("a", 1, 3));
        assert_eq!(wwn("a", 1, 2).len(), 18);
        assert!(ha(&c, ("-device", "lsi53c895a,id=ctl8")));
        // un file mancante blocca l'avvio con un messaggio chiaro
        vm.archiviazione[1].dispositivi[0].supporto = Some("/non/esiste.vdi".into());
        assert!(comando(&vm, &amb(), &avvio()).unwrap_err().contains("non esiste"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn seriali_audio_usb_cartelle_appunti() {
        let mut vm = Vm::default();
        vm.porte_seriali[0].abilitata = true;
        vm.porte_seriali[0].modalita = "TCP".into();
        vm.porte_seriali[0].connetti_esistente = false;
        vm.porte_seriali[0].percorso = "4555".into();
        vm.porte_seriali[1].abilitata = true;
        vm.audio.ingresso = true;
        vm.audio.controller = ControllerAudio::Ac97;
        vm.usb.abilitato = true;
        vm.usb.controller = ControllerUsb::Ehci;
        vm.usb.filtri.push(FiltroUsb { nome: "x".into(), attivo: true, id_produttore: "046d".into(), id_prodotto: "c52b".into(), ..Default::default() });
        vm.cartelle_condivise.push(CartellaCondivisa {
            nome: "casa".into(),
            percorso: std::env::temp_dir().to_string_lossy().into_owned(),
            sola_lettura: true,
            montaggio_automatico: true,
            ..Default::default()
        });
        vm.appunti_condivisi = "Bidirezionale".into();
        let c = comando(&vm, &amb(), &avvio()).unwrap();
        assert!(ha(&c, ("-chardev", "socket,id=ser0,host=127.0.0.1,port=4555,server=on,wait=off")));
        assert!(ha(&c, ("-device", "isa-serial,chardev=ser0,iobase=0x3F8,irq=4")));
        assert!(ha(&c, ("-chardev", "null,id=ser1")));
        assert!(ha(&c, ("-device", "AC97,audiodev=snd0")));
        assert!(contiene(&c, "pa,id=snd0"));
        // col QEMU incluso uscita e ingresso si cambiano a macchina accesa
        let mut spento = vm.clone();
        spento.audio.controller = ControllerAudio::IntelHda;
        (spento.audio.uscita, spento.audio.ingresso) = (false, false);
        assert!(!contiene(&comando(&spento, &amb(), &avvio()).unwrap(), "hda-"));
        assert!(contiene(&comando(&spento, &amb(), &Avvio { audio_vivo: true, ..avvio() }).unwrap(), "hda-duplex"));
        // senza server audio la macchina parte lo stesso, muta e con un avviso
        let muto = comando(&vm, &amb(), &Avvio { audio: Some("none".into()), ..avvio() }).unwrap();
        assert!(contiene(&muto, "none,id=snd0") && muto.avvisi.iter().any(|a| a.contains("senza suono")));
        assert!(contiene(&c, "ich9-usb-ehci1,id=usb"));
        assert!(!contiene(&c, "usb-host"), "nessun dispositivo collegato corrisponde al filtro");
        let mut a = amb();
        a.usb.push(crate::usb::Dispositivo { id_produttore: "046d".into(), id_prodotto: "c52b".into(), bus: 3, indirizzo: 9, accessibile: true, ..Default::default() });
        a.usb.push(crate::usb::Dispositivo { id_produttore: "1234".into(), id_prodotto: "5678".into(), bus: 3, indirizzo: 10, accessibile: true, ..Default::default() });
        let c2 = comando(&vm, &a, &avvio()).unwrap();
        assert!(ha(&c2, ("-device", "usb-host,bus=usb.0,port=4,hostbus=3,hostaddr=9,id=usbh-3-9")));
        assert!(!contiene(&c2, "hostaddr=10"));
        a.usb[0].accessibile = false;
        let c3 = comando(&vm, &a, &avvio()).unwrap();
        assert!(!contiene(&c3, "usb-host") && c3.avvisi.iter().any(|x| x.contains("permesso")));
        assert!(contiene(&c, "security_model=none,readonly=on"));
        assert!(contiene(&c, "mount_tag=casa"));
        assert!(contiene(&c, "qemu-vdagent"));
        assert!(ha(&c, ("-device", "virtserialport,bus=vser.0,chardev=qga0,name=org.qemu.guest_agent.0")));
        // il palloncino è l'ultimo dispositivo: gli altri non cambiano posto negli stati già salvati
        assert_eq!(c.argomenti.iter().skip_while(|x| *x != "virtio-balloon-pci,id=memoria").filter(|x| *x == "-device").count(), 0);
        assert!(ha(&c, ("-device", "virtio-balloon-pci,id=memoria")));
        assert_eq!(c.argomenti.iter().filter(|a| a.starts_with("virtio-serial-pci")).count(), 1);
    }

    #[test]
    fn stato_salvato_e_schermo_remoto() {
        let mut vm = Vm::default();
        vm.schermo.desktop_remoto = true;
        vm.schermo.porta_remota = "5901".into();
        vm.schermo.scheda = SchedaGrafica::VirtioGpu;
        vm.schermo.monitor = 2;
        let mut av = avvio();
        av.stato_salvato = Some("/v/it's.stato".into());
        let c = comando(&vm, &amb(), &av).unwrap();
        // senza la cartella dei socket (Windows) nessun server VNC
        assert!(!c.argomenti.iter().any(|a| a == "-vnc"));
        av.vnc = Some("/run".into());
        let c = comando(&vm, &amb(), &av).unwrap();
        assert!(ha(&c, ("-vnc", "unix:/run/registra.sock,id=registra,share=ignore,audiodev=snd0")));
        assert!(ha(&c, ("-vnc", "unix:/run/remoto.sock,id=remoto,share=ignore,password=on")));
        // con la password richiesta ma non scritta non si parte
        vm.schermo.autenticazione_remota = "Password".into();
        assert_eq!(comando(&vm, &amb(), &av).unwrap_err(), SENZA_PASSWORD);
        vm.schermo.password_remota = "x".into();
        av.password_vnc = Some("/run/vnc.pw".into());
        let c = comando(&vm, &amb(), &av).unwrap();
        assert!(ha(&c, ("-vnc", "unix:/run/remoto.sock,id=remoto,share=ignore,password-secret=vnc0")));
        vm.schermo.porta_remota = "80".into();
        assert!(comando(&vm, &amb(), &av).is_err());
        vm.schermo.porta_remota = "5901".into();
        // QEMU non accetta il VNC insieme al 3D
        vm.schermo.accelerazione_3d = true;
        let c = comando(&vm, &amb(), &av).unwrap();
        assert!(!c.argomenti.iter().any(|a| a == "-vnc"), "uno stato salvato col 3D lo tiene");
        av.stato_salvato = None;
        let c2 = comando(&vm, &amb(), &av).unwrap();
        assert!(c2.argomenti.iter().any(|a| a == "-vnc") && !contiene(&c2, "gl=on"));
        assert!(ha(&c2, ("-device", "virtio-vga,max_outputs=2,id=video0")));
        assert!(ha(&c2, ("-vnc", "unix:/run/registra1.sock,id=registra1,share=ignore,display=video0,head=1,audiodev=snd0")));
        assert!(ha(&c, ("-incoming", "exec:cat '/v/it'\\''s.stato'")));
    }

    #[test]
    fn senza_apic_solo_quando_si_puo() {
        let mut vm = Vm::nuova("a", "Ubuntu_64", 256, 1, false, None, None);
        (vm.sistema.chipset, vm.sistema.firmware, vm.sistema.secure_boot) = ("PIIX3".into(), Firmware::Bios, false);
        assert!(!senza_apic(&vm, true));
        vm.sistema.io_apic = false;
        vm.usb.abilitato = true;
        vm.usb.controller = ControllerUsb::Xhci;
        assert_eq!(senza_apic(&vm, true), !cfg!(windows));
        assert!(!senza_apic(&vm, false));
        assert!(comando(&vm, &amb(), &avvio()).unwrap().avvisi.iter().any(|a| a.contains("APIC")));
        let mut vecchia = vm.clone();
        (vecchia.usb.abilitato, vecchia.sistema.puntamento) = (false, "Mouse PS/2".into());
        assert_eq!(senza_apic(&vecchia, false), !cfg!(windows));
        vm.usb.controller = ControllerUsb::Ehci;
        assert_eq!(senza_apic(&vm, false), !cfg!(windows));
        for f in [|v: &mut Vm| v.sistema.cpu = 2, |v: &mut Vm| v.sistema.chipset = "ICH9".into()] {
            let mut v = vm.clone();
            f(&mut v);
            assert!(!senza_apic(&v, true));
        }
        vm.sistema.paravirtualizzazione = "Hyper-V".into();
        let cpu = |senza_apic| {
            let c = comando(&vm, &amb(), &Avvio { senza_apic, stato_salvato: Some("/s".into()), ..avvio() }).unwrap();
            assert!(!c.avvisi.iter().any(|a| a.contains("APIC")));
            c.argomenti[c.argomenti.iter().position(|a| a == "-cpu").unwrap() + 1].clone()
        };
        assert!(cpu(true).ends_with(",-apic,-x2apic") && !cpu(true).contains("hv_vapic"));
        // stato salvato da una versione precedente: resta com'era
        assert!(!cpu(false).contains("-apic") && cpu(false).contains("hv_vapic"));
    }

    #[test]
    fn installazione_non_presidiata() {
        let vm = Vm::nuova("u", "Ubuntu_64", 2048, 2, false, None, None);
        let mut a = avvio();
        a.installazione = Some(Installazione {
            kernel: Some("/v/Unattended/vmlinuz".into()),
            initrd: Some("/v/Unattended/initrd".into()),
            append: "autoinstall ds=nocloud ---".into(),
            cd: vec!["/v/Unattended/cidata,1.iso".into()],
            no_reboot: true,
            iso_ritoccata: None,
        });
        a.qmp_eventi = Some("/run/e.sock".into());
        a.registro_eventi = Some(("/v,1/Eventi.log".into(), "/run/c".into()));
        let c = comando(&vm, &Ambiente { kvm: true, windows: false, ovmf: None, usb: Vec::new() }, &a).unwrap();
        assert!(ha(&c, ("-kernel", "/v/Unattended/vmlinuz")));
        assert!(ha(&c, ("-append", "autoinstall ds=nocloud ---")));
        assert!(c.argomenti.iter().any(|x| x == "-no-reboot"));
        assert!(ha(&c, ("-drive", "if=none,id=dinst0,file=/v/Unattended/cidata,,1.iso,format=raw,media=cdrom,readonly=on")));
        assert!(ha(&c, ("-device", "ide-cd,drive=dinst0,bus=bisarcainst.0")));
        assert!(ha(&c, ("-qmp", "unix:/run/e.sock,server=on,wait=off")));
        assert!(ha(&c, ("-chardev", "file,id=registro,path=/v,,1/Eventi.log,input-path=/run/c")));

        // Secure Boot: nel lettore va lo strato ritoccato al posto della ISO
        let iso = std::env::temp_dir().join(format!("bisarca-qemu-rit-{}.iso", std::process::id()));
        std::fs::write(&iso, b"x").unwrap();
        let iso_s = iso.to_string_lossy().into_owned();
        let vm = Vm::nuova("u", "Ubuntu_64", 2048, 2, false, Some(iso_s.clone()), None);
        let mut a = avvio();
        a.installazione = Some(Installazione { iso_ritoccata: Some((iso_s.clone(), "/v/Unattended/installazione.qcow2".into())), append: "priority=critical ---".into(), no_reboot: true, ..Default::default() });
        let c = comando(&vm, &Ambiente { kvm: true, windows: false, ovmf: None, usb: Vec::new() }, &a).unwrap();
        assert!(c.argomenti.iter().any(|x| x.contains("file=/v/Unattended/installazione.qcow2,format=qcow2") && x.contains("media=cdrom")));
        assert!(!c.argomenti.iter().any(|x| x.contains(&format!("file={iso_s}"))));
        assert!(!c.argomenti.iter().any(|x| x == "-kernel" || x == "-append"));
        let _ = std::fs::remove_file(&iso);
    }
}
