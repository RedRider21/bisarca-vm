// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Modello di una macchina virtuale: le stesse impostazioni della finestra
//! "Impostazioni" di VirtualBox, tradotte poi in una riga di comando QEMU.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StatoVm {
    #[default]
    Spenta,
    InEsecuzione,
    InPausa,
    Salvata,
    Interrotta,
    /// Il file della macchina manca o non si legge: solo in memoria.
    Inaccessibile,
}

impl StatoVm {
    pub fn etichetta(self) -> &'static str {
        match self {
            StatoVm::Spenta => "Spenta",
            StatoVm::InEsecuzione => "In esecuzione",
            StatoVm::InPausa => "In pausa",
            StatoVm::Salvata => "Salvata",
            StatoVm::Interrotta => "Interrotta",
            StatoVm::Inaccessibile => "Inaccessibile",
        }
    }
    pub fn icona(self) -> &'static str {
        match self {
            StatoVm::Spenta => "stato-spenta",
            StatoVm::InEsecuzione => "stato-in-esecuzione",
            StatoVm::InPausa => "stato-in-pausa",
            StatoVm::Salvata => "stato-salvata",
            StatoVm::Interrotta => "stato-interrotta",
            StatoVm::Inaccessibile => "stato-inaccessibile",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Firmware {
    #[default]
    Bios,
    Efi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DispositivoAvvio {
    Floppy,
    Ottico,
    DiscoFisso,
    Rete,
}

impl DispositivoAvvio {
    pub fn etichetta(self) -> &'static str {
        match self {
            DispositivoAvvio::Floppy => "Floppy",
            DispositivoAvvio::Ottico => "Ottico",
            DispositivoAvvio::DiscoFisso => "Disco fisso",
            DispositivoAvvio::Rete => "Rete",
        }
    }
}

/// Acceleratore di QEMU: KVM su Linux, WHPX su Windows, TCG (emulazione) ovunque.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Acceleratore {
    #[default]
    Automatico,
    Kvm,
    Whpx,
    Tcg,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Sistema {
    pub memoria_mb: u32,
    pub cpu: u32,
    pub cap_esecuzione: u32,
    /// Ordine di avvio con la spunta di abilitazione, come nella lista di VirtualBox.
    pub ordine_avvio: Vec<(DispositivoAvvio, bool)>,
    /// "PIIX3" (QEMU i440fx) o "ICH9" (QEMU q35).
    pub chipset: String,
    /// "Nessuno", "1.2", "2.0"
    pub tpm: String,
    pub puntamento: String,
    pub firmware: Firmware,
    pub secure_boot: bool,
    /// Chiesto con «Ripristina chiavi Secure Boot»: non si salva, viene
    /// eseguito alla conferma delle Impostazioni.
    #[serde(skip)]
    pub ripristina_chiavi: bool,
    pub io_apic: bool,
    pub orologio_utc: bool,
    pub pae_nx: bool,
    pub vt_nidificata: bool,
    pub paravirtualizzazione: String,
    pub paginazione_nidificata: bool,
    pub acceleratore: Acceleratore,
}

impl Default for Sistema {
    fn default() -> Self {
        Sistema {
            memoria_mb: 2048,
            cpu: 1,
            cap_esecuzione: 100,
            ordine_avvio: vec![
                (DispositivoAvvio::Floppy, true),
                (DispositivoAvvio::Ottico, true),
                (DispositivoAvvio::DiscoFisso, true),
                (DispositivoAvvio::Rete, false),
            ],
            chipset: "PIIX3".into(),
            tpm: "Nessuno".into(),
            puntamento: "Tavoletta USB".into(),
            firmware: Firmware::Bios,
            secure_boot: false,
            ripristina_chiavi: false,
            io_apic: true,
            orologio_utc: true,
            pae_nx: true,
            vt_nidificata: false,
            paravirtualizzazione: "Predefinita".into(),
            paginazione_nidificata: true,
            acceleratore: Acceleratore::Automatico,
        }
    }
}

/// Scheda grafica: nomi dei dispositivi QEMU equivalenti.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SchedaGrafica {
    Nessuna,
    VgaStandard,
    #[default]
    VmwareSvga,
    VirtioGpu,
    Qxl,
    Cirrus,
}

impl SchedaGrafica {
    pub const TUTTE: [SchedaGrafica; 6] = [
        SchedaGrafica::Nessuna,
        SchedaGrafica::VgaStandard,
        SchedaGrafica::VmwareSvga,
        SchedaGrafica::VirtioGpu,
        SchedaGrafica::Qxl,
        SchedaGrafica::Cirrus,
    ];
    pub fn etichetta(self) -> &'static str {
        match self {
            SchedaGrafica::Nessuna => "Nessuna",
            SchedaGrafica::VgaStandard => "VGA standard",
            SchedaGrafica::VmwareSvga => "VMSVGA",
            SchedaGrafica::VirtioGpu => "VirtIO GPU",
            SchedaGrafica::Qxl => "QXL",
            SchedaGrafica::Cirrus => "Cirrus VGA",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Schermo {
    pub memoria_video_mb: u32,
    pub monitor: u32,
    pub fattore_scala: u32,
    pub scheda: SchedaGrafica,
    pub accelerazione_3d: bool,
    pub desktop_remoto: bool,
    pub porta_remota: String,
    pub autenticazione_remota: String,
    /// Password VNC (il protocollo usa solo i primi 8 caratteri); il file
    /// della macchina è leggibile solo dall'utente.
    pub password_remota: String,
    pub timeout_autenticazione: String,
    pub connessioni_multiple: bool,
    pub registrazione: bool,
    pub modalita_registrazione: String,
    pub percorso_registrazione: String,
    /// Schermi da registrare (dal primo, 0): un filmato per ognuno.
    pub schermi_registrati: Vec<u32>,
    pub dimensioni_fotogramma: (u32, u32),
    pub fotogrammi_al_secondo: u32,
    pub qualita_video_kbps: u32,
    pub qualita_audio: u32,
}

impl Default for Schermo {
    fn default() -> Self {
        Schermo {
            memoria_video_mb: 16,
            monitor: 1,
            fattore_scala: 100,
            scheda: SchedaGrafica::VmwareSvga,
            accelerazione_3d: false,
            desktop_remoto: false,
            porta_remota: "5900".into(),
            autenticazione_remota: "Nessuna".into(),
            password_remota: String::new(),
            timeout_autenticazione: "5000".into(),
            connessioni_multiple: false,
            registrazione: false,
            modalita_registrazione: "Solo video".into(),
            percorso_registrazione: String::new(),
            schermi_registrati: vec![0],
            dimensioni_fotogramma: (1024, 768),
            fotogrammi_al_secondo: 25,
            qualita_video_kbps: 512,
            qualita_audio: 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TipoBus {
    Ide,
    Sata,
    Scsi,
    /// SAS (LsiLogic SAS), bus a sé come in VirtualBox.
    Sas,
    Nvme,
    VirtioScsi,
    Floppy,
    Usb,
}

impl TipoBus {
    pub fn etichetta(self) -> &'static str {
        match self {
            TipoBus::Ide => "IDE",
            TipoBus::Sata => "SATA",
            TipoBus::Scsi => "SCSI",
            TipoBus::Sas => "SAS",
            TipoBus::Nvme => "NVMe",
            TipoBus::VirtioScsi => "VirtIO",
            TipoBus::Floppy => "Floppy",
            TipoBus::Usb => "USB",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TipoDispositivo {
    DiscoFisso,
    LettoreOttico,
    LettoreFloppy,
}

impl TipoDispositivo {
    pub fn etichetta(self) -> &'static str {
        match self {
            TipoDispositivo::DiscoFisso => "Disco fisso",
            TipoDispositivo::LettoreOttico => "Lettore ottico",
            TipoDispositivo::LettoreFloppy => "Lettore floppy",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Collegamento {
    pub porta: u32,
    pub dispositivo: u32,
    pub tipo: TipoDispositivo,
    /// Percorso del file (disco, ISO, immagine floppy); None = lettore vuoto.
    pub supporto: Option<String>,
    #[serde(default)]
    pub ssd: bool,
    #[serde(default)]
    pub collegabile_a_caldo: bool,
    #[serde(default)]
    pub live_cd: bool,
    /// Lettore ottico del computer con «Passthrough» (masterizzazione).
    #[serde(default)]
    pub passthrough: bool,
}

/// Un lettore ottico del computer si salva come supporto «host:/dev/sr0».
pub const PREFISSO_UNITA_HOST: &str = "host:";

/// Il dispositivo dell'unità del computer, se il supporto è un'unità host.
pub fn unita_host(supporto: &str) -> Option<&str> {
    supporto.strip_prefix(PREFISSO_UNITA_HOST)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Controller {
    pub nome: String,
    pub bus: TipoBus,
    /// Modello: "PIIX4", "AHCI", "LsiLogic", "NVMe", "VirtIO", "I82078"...
    pub modello: String,
    pub porte: u32,
    #[serde(default)]
    pub cache_host: bool,
    #[serde(default)]
    pub dispositivi: Vec<Collegamento>,
}

impl Controller {
    /// Nome della posizione come lo scrive VirtualBox nei Dettagli.
    pub fn nome_posizione(&self, porta: u32, dispositivo: u32) -> String {
        match self.bus {
            TipoBus::Ide => {
                let canale = if porta == 0 { "primario" } else { "secondario" };
                format!("Dispositivo IDE {canale} {dispositivo}")
            }
            TipoBus::Floppy => format!("Dispositivo floppy {dispositivo}"),
            b => format!("Porta {} {porta}", b.etichetta()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Connessione {
    NonConnessa,
    #[default]
    Nat,
    ReteNat,
    ReteCloud,
    Bridge,
    ReteInterna,
    SoloHost,
    Generico,
}

impl Connessione {
    /// Richiede il programma con i permessi di rete (`rete_host.rs`).
    pub fn con_permesso(self) -> bool {
        matches!(self, Connessione::Bridge | Connessione::SoloHost)
    }
    /// Stesso ordine della casella "Connessa a" di VirtualBox.
    pub const TUTTE: [Connessione; 8] = [
        Connessione::Nat,
        Connessione::Bridge,
        Connessione::ReteInterna,
        Connessione::SoloHost,
        Connessione::Generico,
        Connessione::ReteNat,
        Connessione::ReteCloud,
        Connessione::NonConnessa,
    ];
    pub fn etichetta(self) -> &'static str {
        match self {
            Connessione::NonConnessa => "Non connesso",
            Connessione::Nat => "NAT",
            Connessione::ReteNat => "Rete con NAT",
            Connessione::ReteCloud => "Rete cloud [SPERIMENTALE]",
            Connessione::Bridge => "Scheda con bridge",
            Connessione::ReteInterna => "Rete interna",
            Connessione::SoloHost => "Scheda solo host",
            Connessione::Generico => "Driver generico",
        }
    }
    /// Testo breve tra parentesi nei Dettagli.
    pub fn breve(self) -> &'static str {
        match self {
            Connessione::NonConnessa => "Non connessa",
            Connessione::Nat => "NAT",
            Connessione::ReteNat => "Rete con NAT",
            Connessione::ReteCloud => "Rete cloud [SPERIMENTALE]",
            Connessione::Bridge => "Scheda con bridge",
            Connessione::ReteInterna => "Rete interna",
            Connessione::SoloHost => "Scheda solo host",
            Connessione::Generico => "Driver generico",
        }
    }
}

/// Modelli di scheda di rete: sono esattamente i dispositivi emulati da QEMU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelloScheda {
    PcnetPci,
    PcnetFast,
    #[default]
    E1000,
    E1000T,
    E1000Server,
    E1000e,
    Rtl8139,
    Virtio,
    Usb,
}

impl ModelloScheda {
    /// Nell'ordine di VirtualBox; e1000e e RTL8139 sono in più (QEMU).
    pub const TUTTI: [ModelloScheda; 9] = [
        ModelloScheda::PcnetPci,
        ModelloScheda::PcnetFast,
        ModelloScheda::E1000,
        ModelloScheda::E1000T,
        ModelloScheda::E1000Server,
        ModelloScheda::Virtio,
        ModelloScheda::Usb,
        ModelloScheda::E1000e,
        ModelloScheda::Rtl8139,
    ];
    pub fn etichetta(self) -> &'static str {
        match self {
            ModelloScheda::PcnetPci => "PCnet-PCI II (Am79C970A)",
            ModelloScheda::PcnetFast => "PCnet-FAST III (Am79C973)",
            ModelloScheda::E1000 => "Intel PRO/1000 MT Desktop (82540EM)",
            ModelloScheda::E1000T => "Intel PRO/1000 T Server (82543GC)",
            ModelloScheda::E1000Server => "Intel PRO/1000 MT Server (82545EM)",
            ModelloScheda::Usb => "Ethernet tramite USB (usbnet)",
            ModelloScheda::E1000e => "Intel 82574L Gigabit (e1000e)",
            ModelloScheda::Rtl8139 => "Realtek RTL8139",
            ModelloScheda::Virtio => "Rete paravirtualizzata (virtio-net)",
        }
    }
    /// Nome breve usato nei Dettagli.
    pub fn breve(self) -> &'static str {
        match self {
            ModelloScheda::PcnetPci => "PCnet-PCI II",
            ModelloScheda::PcnetFast => "PCnet-FAST III",
            ModelloScheda::E1000 => "Intel PRO/1000 MT Desktop",
            ModelloScheda::E1000T => "Intel PRO/1000 T Server",
            ModelloScheda::E1000Server => "Intel PRO/1000 MT Server",
            ModelloScheda::Usb => "Ethernet USB",
            ModelloScheda::E1000e => "Intel 82574L",
            ModelloScheda::Rtl8139 => "Realtek RTL8139",
            ModelloScheda::Virtio => "virtio-net",
        }
    }
    pub fn dispositivo_qemu(self) -> &'static str {
        match self {
            // QEMU emula un solo PCnet (Am79C970A), che i driver del FAST III riconoscono
            ModelloScheda::PcnetPci | ModelloScheda::PcnetFast => "pcnet",
            ModelloScheda::E1000 => "e1000",
            // 82543GC non c'è in QEMU: la 82544GC è la sorella più vicina (stesso driver)
            ModelloScheda::E1000T => "e1000-82544gc",
            ModelloScheda::E1000Server => "e1000-82545em",
            ModelloScheda::Usb => "usb-net",
            ModelloScheda::E1000e => "e1000e",
            ModelloScheda::Rtl8139 => "rtl8139",
            ModelloScheda::Virtio => "virtio-net-pci",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InoltroPorta {
    pub nome: String,
    pub protocollo: String,
    pub ip_host: String,
    pub porta_host: u16,
    pub ip_ospite: String,
    pub porta_ospite: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SchedaRete {
    pub abilitata: bool,
    pub connessione: Connessione,
    /// Nome della rete interna / interfaccia bridge / rete solo host.
    pub nome: String,
    pub modello: ModelloScheda,
    pub modalita_promiscua: String,
    pub mac: String,
    pub cavo_collegato: bool,
    pub inoltro_porte: Vec<InoltroPorta>,
}

impl Default for SchedaRete {
    fn default() -> Self {
        SchedaRete {
            abilitata: false,
            connessione: Connessione::Nat,
            nome: String::new(),
            modello: ModelloScheda::E1000,
            modalita_promiscua: "Nega".into(),
            mac: genera_mac(),
            cavo_collegato: true,
            inoltro_porte: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControllerAudio {
    #[default]
    IntelHda,
    Ac97,
    Sb16,
}

impl ControllerAudio {
    pub const TUTTI: [ControllerAudio; 3] = [ControllerAudio::IntelHda, ControllerAudio::Ac97, ControllerAudio::Sb16];
    pub fn etichetta(self) -> &'static str {
        match self {
            ControllerAudio::IntelHda => "Intel HD Audio",
            ControllerAudio::Ac97 => "ICH AC97",
            ControllerAudio::Sb16 => "SoundBlaster 16",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Audio {
    pub abilitato: bool,
    /// "Predefinito", "PulseAudio", "PipeWire", "ALSA", "Windows Audio Session", "Nullo"
    pub driver: String,
    pub controller: ControllerAudio,
    pub uscita: bool,
    pub ingresso: bool,
}

impl Default for Audio {
    fn default() -> Self {
        Audio {
            abilitato: true,
            driver: "Predefinito".into(),
            controller: ControllerAudio::IntelHda,
            uscita: true,
            ingresso: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControllerUsb {
    Ohci,
    Ehci,
    #[default]
    Xhci,
}

impl ControllerUsb {
    pub fn breve(self) -> &'static str {
        match self {
            ControllerUsb::Ohci => "OHCI",
            ControllerUsb::Ehci => "OHCI, EHCI",
            ControllerUsb::Xhci => "xHCI",
        }
    }
}

/// Filtro USB, con i campi della finestra «Dettagli filtro USB» di
/// VirtualBox. Un campo vuoto vale per qualsiasi valore.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FiltroUsb {
    pub nome: String,
    pub attivo: bool,
    /// «ID venditore» (es. 046d).
    pub id_produttore: String,
    pub id_prodotto: String,
    /// bcdDevice (es. 0100).
    pub revisione: String,
    /// Testo del produttore e del prodotto come li dichiara il dispositivo.
    pub produttore: String,
    pub prodotto: String,
    pub numero_serie: String,
    pub porta: String,
    /// "" (= Qualsiasi), "Sì", "No".
    pub remoto: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Usb {
    pub abilitato: bool,
    pub controller: ControllerUsb,
    pub filtri: Vec<FiltroUsb>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CartellaCondivisa {
    pub nome: String,
    pub percorso: String,
    pub sola_lettura: bool,
    pub montaggio_automatico: bool,
    pub punto_di_montaggio: String,
    /// Vale finché la macchina è accesa: non si salva nel file.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub di_passaggio: bool,
    /// Posto occupato nella macchina accesa (`caldo::posti`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub posto: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PortaSeriale {
    pub abilitata: bool,
    /// "COM1".."COM4" o "Definita dall'utente"
    pub numero: String,
    pub irq: String,
    pub porta_io: String,
    /// "Non connessa", "Pipe host", "Dispositivo host", "File raw", "TCP"
    pub modalita: String,
    pub connetti_esistente: bool,
    pub percorso: String,
}

impl Default for PortaSeriale {
    fn default() -> Self {
        PortaSeriale::com(1)
    }
}

impl PortaSeriale {
    /// Porta COMn con IRQ e indirizzo standard del PC.
    pub fn com(n: u32) -> PortaSeriale {
        let (irq, io) = match n {
            2 => ("3", "0x2F8"),
            3 => ("4", "0x3E8"),
            4 => ("3", "0x2E8"),
            _ => ("4", "0x3F8"),
        };
        PortaSeriale {
            abilitata: false,
            numero: format!("COM{n}"),
            irq: irq.into(),
            porta_io: io.into(),
            modalita: "Non connessa".into(),
            connetti_esistente: true,
            percorso: String::new(),
        }
    }
}

/// Impostazioni "Interfaccia utente" della finestra della VM.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Interfaccia {
    /// Menu visibili nella finestra della VM.
    pub menu: Vec<(String, bool)>,
    pub barra_menu: bool,
    /// "Normale (finestra)", "Schermo intero", "Scalata"
    pub aspetto: String,
    pub mini_barra_schermo_intero: bool,
    pub mini_barra_in_alto: bool,
    pub barra_stato: bool,
    /// Indicatori della barra di stato.
    pub indicatori: Vec<(String, bool)>,
}

impl Default for Interfaccia {
    fn default() -> Self {
        let menu = ["File", "Macchina", "Visualizza", "Inserimento", "Dispositivi", "Aiuto"];
        let indicatori = [
            "Dischi fissi", "Dischi ottici", "Dischi floppy", "Audio", "Rete", "USB", "Cartelle condivise",
            "Schermo", "Registrazione", "Funzionalità", "Mouse", "Tastiera",
        ];
        Interfaccia {
            menu: menu.iter().map(|m| (m.to_string(), true)).collect(),
            barra_menu: true,
            aspetto: "Normale (finestra)".into(),
            mini_barra_schermo_intero: true,
            mini_barra_in_alto: false,
            barra_stato: true,
            indicatori: indicatori.iter().map(|m| (m.to_string(), true)).collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Istantanea {
    pub uuid: String,
    pub nome: String,
    #[serde(default)]
    pub descrizione: String,
    /// Secondi dall'epoca Unix.
    pub creata: i64,
    #[serde(default)]
    pub online: bool,
    /// Le impostazioni della macchina in quel momento, con i dischi di allora
    /// (da allora fermi: la macchina scrive su differenziali).
    #[serde(default)]
    pub macchina: Option<Box<Vm>>,
    /// Un'eliminazione si è interrotta a metà: i dischi non sono più quelli di
    /// allora, si può solo finire di eliminarla.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrotta: bool,
    #[serde(default)]
    pub figli: Vec<Istantanea>,
}

impl Istantanea {
    pub fn trova(&self, uuid: &str) -> Option<&Istantanea> {
        if self.uuid == uuid {
            return Some(self);
        }
        self.figli.iter().find_map(|f| f.trova(uuid))
    }

    pub fn trova_mut(&mut self, uuid: &str) -> Option<&mut Istantanea> {
        if self.uuid == uuid {
            return Some(self);
        }
        self.figli.iter_mut().find_map(|f| f.trova_mut(uuid))
    }

    /// Questa e tutte quelle che ne discendono.
    pub fn tutte(&self) -> Vec<&Istantanea> {
        std::iter::once(self).chain(self.figli.iter().flat_map(|f| f.tutte())).collect()
    }

    pub fn per_ogni(&mut self, f: &mut dyn FnMut(&mut Vm)) {
        if let Some(m) = self.macchina.as_mut() {
            f(m);
        }
        for x in &mut self.figli {
            x.per_ogni(f);
        }
    }
}

/// Dati dell'installazione non presidiata scelti nella procedura "Nuova macchina
/// virtuale": usati al primo avvio e poi cancellati (contengono la password).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NonPresidiata {
    pub iso: String,
    pub utente: String,
    pub password: String,
    pub product_key: String,
    pub nome_host: String,
    pub dominio: String,
    pub in_background: bool,
    pub strumenti_ospite: bool,
    pub iso_driver: String,
    /// Windows: indice dell'edizione in install.wim/esd (0 = la prima).
    pub edizione: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Vm {
    pub uuid: String,
    /// UUID visto dal sistema ospite (SMBIOS); vuoto = uguale a `uuid`. Un clone
    /// con «Mantieni UUID hardware» tiene quello della macchina d'origine.
    pub uuid_hardware: String,
    pub nome: String,
    pub tipo_so: String,
    pub gruppo: String,
    pub descrizione: String,
    pub cartella_istantanee: String,
    pub appunti_condivisi: String,
    pub trascinamento: String,
    pub sistema: Sistema,
    pub schermo: Schermo,
    pub archiviazione: Vec<Controller>,
    pub audio: Audio,
    pub rete: Vec<SchedaRete>,
    pub porte_seriali: Vec<PortaSeriale>,
    pub usb: Usb,
    pub cartelle_condivise: Vec<CartellaCondivisa>,
    pub istantanee: Option<Istantanea>,
    pub istantanea_corrente: Option<String>,
    /// La macchina è stata accesa dopo l'ultima istantanea.
    pub dischi_modificati: bool,
    pub stato: StatoVm,
    pub cifra_dischi: bool,
    pub cifrario: String,
    /// Password di cifratura scritte nelle Impostazioni (nuova, conferma): mai salvate.
    #[serde(skip)]
    pub nuova_cifratura: (String, String),
    pub interfaccia: Interfaccia,
    pub non_presidiata: Option<NonPresidiata>,
}

impl Default for Vm {
    fn default() -> Self {
        // non «vec![…; 4]»: copierebbe lo stesso MAC su tutte
        let mut rete: Vec<_> = (0..4).map(|_| SchedaRete::default()).collect();
        rete[0].abilitata = true;
        Vm {
            cifra_dischi: false,
            cifrario: "AES-XTS256-PLAIN64".into(),
            nuova_cifratura: Default::default(),
            interfaccia: Interfaccia::default(),
            uuid: String::new(),
            uuid_hardware: String::new(),
            nome: String::new(),
            tipo_so: "Other_64".into(),
            gruppo: "/".into(),
            descrizione: String::new(),
            cartella_istantanee: "Snapshots".into(),
            appunti_condivisi: "Disabilitato".into(),
            trascinamento: "Disabilitato".into(),
            sistema: Sistema::default(),
            schermo: Schermo::default(),
            archiviazione: Vec::new(),
            audio: Audio::default(),
            rete,
            porte_seriali: (1..=4).map(PortaSeriale::com).collect(),
            usb: Usb::default(),
            cartelle_condivise: Vec::new(),
            istantanee: None,
            istantanea_corrente: None,
            dischi_modificati: false,
            stato: StatoVm::Spenta,
            non_presidiata: None,
        }
    }
}

impl Vm {
    /// Nuova VM con le impostazioni consigliate per il sistema scelto, come fa
    /// VirtualBox (adattate a QEMU: q35 per UEFI/Secure Boot, VGA standard per
    /// Windows che non ha driver VMSVGA). `iso` va nel lettore ottico, `disco`
    /// sul primo controller.
    pub fn nuova(nome: &str, tipo_so: &str, memoria_mb: u32, cpu: u32, efi: bool, iso: Option<String>, disco: Option<String>) -> Vm {
        let tipo = crate::so::cerca(tipo_so);
        let windows = tipo.famiglia == "Microsoft Windows";
        let mut vm = Vm { uuid: gtk::glib::uuid_string_random().to_string(), nome: nome.to_string(), tipo_so: tipo.id.to_string(), ..Default::default() };
        vm.sistema.memoria_mb = memoria_mb;
        vm.sistema.cpu = cpu.max(1);
        if efi {
            vm.sistema.firmware = Firmware::Efi;
            vm.sistema.chipset = "ICH9".into();
        }
        if tipo.tpm {
            vm.sistema.tpm = "2.0".into();
        }
        vm.sistema.secure_boot = efi && tipo.secure_boot;
        vm.sistema.orologio_utc = tipo.orologio_utc;
        vm.schermo.memoria_video_mb = tipo.vram_mb;
        vm.schermo.scheda = if windows { SchedaGrafica::VgaStandard } else { SchedaGrafica::VmwareSvga };
        vm.usb.abilitato = true;
        let disco = disco.map(|d| Collegamento {
            porta: 0,
            dispositivo: 0,
            tipo: TipoDispositivo::DiscoFisso,
            supporto: Some(d),
            ssd: false,
            collegabile_a_caldo: false,
            live_cd: false,
            passthrough: false,
        });
        let mut ottico = Collegamento {
            porta: 1,
            dispositivo: 0,
            tipo: TipoDispositivo::LettoreOttico,
            supporto: iso,
            ssd: false,
            collegabile_a_caldo: false,
            live_cd: false,
            passthrough: false,
        };
        let sata = |dispositivi: Vec<Collegamento>, porte: u32| Controller {
            nome: "SATA".into(),
            bus: TipoBus::Sata,
            modello: "AHCI".into(),
            porte,
            cache_host: false,
            dispositivi,
        };
        if windows {
            // Windows: un solo controller SATA, disco sulla porta 0 e lettore sulla 1.
            let mut d: Vec<Collegamento> = disco.into_iter().collect();
            d.push(ottico);
            vm.archiviazione.push(sata(d, 2));
        } else {
            // Gli altri: lettore sull'IDE secondario, disco sul SATA (come VirtualBox).
            ottico.porta = 1;
            vm.archiviazione.push(Controller {
                nome: "IDE".into(),
                bus: TipoBus::Ide,
                modello: "PIIX4".into(),
                porte: 2,
                cache_host: true,
                dispositivi: vec![ottico],
            });
            if let Some(d) = disco {
                vm.archiviazione.push(sata(vec![d], 1));
            }
        }
        vm
    }

    /// UUID hardware effettivo (quello passato a QEMU con -uuid).
    pub fn uuid_hw(&self) -> &str {
        if self.uuid_hardware.is_empty() { &self.uuid } else { &self.uuid_hardware }
    }

    pub fn tipo(&self) -> &'static crate::so::TipoSo {
        crate::so::cerca(&self.tipo_so)
    }

    /// Interfaccia di paravirtualizzazione effettiva: "Predefinita" diventa
    /// Hyper-V per Windows e KVM per gli altri sistemi, come in VirtualBox.
    pub fn paravirtualizzazione_effettiva(&self) -> Option<String> {
        match self.sistema.paravirtualizzazione.as_str() {
            "" | "Nessuna" => None,
            "Predefinita" if self.tipo().famiglia == "Microsoft Windows" => Some("Hyper-V".into()),
            "Predefinita" => Some("KVM".into()),
            altra => Some(altra.to_string()),
        }
    }

    /// Fino alla 0.7.0 le schede di una macchina nuova avevano tutte lo stesso
    /// MAC. La prima lo tiene, le altre prendono i successivi (sempre gli
    /// stessi a ogni caricamento).
    pub fn separa_mac(&mut self) {
        for i in 1..self.rete.len() {
            let mut n = u64::from_str_radix(&self.rete[i].mac, 16).unwrap_or(0);
            while n != 0 && self.rete[..i].iter().any(|s| u64::from_str_radix(&s.mac, 16) == Ok(n)) {
                n = (n & !0xff_ffff) | ((n + 1) & 0xff_ffff);
                self.rete[i].mac = format!("{n:012X}");
            }
        }
    }

    /// La macchina com'è adesso e com'era in ogni istantanea.
    pub fn tutte(&self) -> Vec<&Vm> {
        let vecchie = self.istantanee.iter().flat_map(|r| r.tutte()).filter_map(|i| i.macchina.as_deref());
        std::iter::once(self).chain(vecchie).collect()
    }

    /// Cambia la macchina com'è adesso e com'era in ogni istantanea.
    pub fn per_ogni(&mut self, f: &mut dyn FnMut(&mut Vm)) {
        f(self);
        if let Some(r) = self.istantanee.as_mut() {
            r.per_ogni(f);
        }
    }

    /// Nome dell'istantanea corrente, mostrato tra parentesi nell'elenco delle VM.
    pub fn nome_istantanea_corrente(&self) -> Option<&str> {
        let radice = self.istantanee.as_ref()?;
        let uuid = self.istantanea_corrente.as_deref()?;
        radice.trova(uuid).map(|s| s.nome.as_str())
    }
}

/// MAC casuale con il prefisso 08:00:27 usato storicamente dalle VM desktop,
/// così gli ospiti già configurati non vedono una "scheda nuova" all'importazione.
pub fn genera_mac() -> String {
    let u = gtk::glib::uuid_string_random();
    let hex: String = u.chars().filter(|c| c.is_ascii_hexdigit()).take(6).collect();
    format!("080027{}", hex.to_uppercase())
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn ogni_scheda_ha_il_suo_mac() {
        let diversi = |vm: &Vm| vm.rete.iter().map(|s| s.mac.clone()).collect::<std::collections::HashSet<_>>().len();
        let mut vm = Vm::default();
        assert_eq!(diversi(&vm), 4);
        vm.rete.iter_mut().for_each(|s| s.mac = "080027FFFFFE".into());
        vm.separa_mac();
        assert_eq!(vm.rete.iter().map(|s| &s.mac[..]).collect::<Vec<_>>(), ["080027FFFFFE", "080027FFFFFF", "080027000000", "080027000001"]);
    }

    #[test]
    fn json_andata_e_ritorno() {
        let mut vm = Vm { nome: "Prova".into(), ..Default::default() };
        vm.archiviazione.push(Controller {
            nome: "SATA".into(),
            bus: TipoBus::Sata,
            modello: "AHCI".into(),
            porte: 30,
            cache_host: false,
            dispositivi: vec![],
        });
        let s = serde_json::to_string(&vm).unwrap();
        let r: Vm = serde_json::from_str(&s).unwrap();
        assert_eq!(r.nome, "Prova");
        assert_eq!(r.rete.len(), 4);
        // un file con campi mancanti si carica con i valori predefiniti
        let r: Vm = serde_json::from_str(r#"{"nome":"Vecchia"}"#).unwrap();
        assert_eq!(r.sistema.memoria_mb, 2048);
    }

    #[test]
    fn nuova_vm_windows_e_linux() {
        let w = Vm::nuova("W", "Windows11_64", 4096, 2, true, Some("w.iso".into()), Some("w.qcow2".into()));
        assert_eq!(w.sistema.tpm, "2.0");
        assert!(w.sistema.secure_boot);
        assert_eq!(w.sistema.chipset, "ICH9");
        assert_eq!(w.archiviazione.len(), 1);
        assert_eq!(w.archiviazione[0].dispositivi.len(), 2);
        let l = Vm::nuova("U", "Ubuntu_64", 4096, 2, false, None, Some("u.qcow2".into()));
        assert_eq!(l.archiviazione.len(), 2);
        assert_eq!(l.archiviazione[0].bus, TipoBus::Ide);
        assert!(l.sistema.orologio_utc);
        let senza = Vm::nuova("N", "Ubuntu_64", 1024, 1, false, None, None);
        assert_eq!(senza.archiviazione.len(), 1);
    }

    #[test]
    fn mac_valido() {
        let m = genera_mac();
        assert_eq!(m.len(), 12);
        assert!(m.starts_with("080027"));
    }

    #[test]
    fn nomi_posizione() {
        let ide = Controller { nome: "IDE".into(), bus: TipoBus::Ide, modello: "PIIX4".into(), porte: 2, cache_host: true, dispositivi: vec![] };
        assert_eq!(ide.nome_posizione(1, 0), "Dispositivo IDE secondario 0");
        let sata = Controller { bus: TipoBus::Sata, ..ide };
        assert_eq!(sata.nome_posizione(0, 0), "Porta SATA 0");
    }
}
