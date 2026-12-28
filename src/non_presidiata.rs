// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Installazione non presidiata del sistema ospite, come «Unattended Guest OS
//! Install» di VirtualBox: dai dati raccolti dalla procedura Nuova macchina
//! virtuale si preparano i file di risposta dell'installatore e il modo di
//! farglieli trovare.
//!
//! | Sistema | File di risposta | Come lo trova |
//! |---|---|---|
//! | Ubuntu | autoinstall (cloud-init) | CD «CIDATA» + kernel della ISO avviato con `autoinstall` |
//! | Debian | preseed.cfg | dentro l'initrd della ISO |
//! | Fedora, Red Hat | ks.cfg (kickstart) | CD «OEMDRV» + kernel della ISO |
//! | Windows | Autounattend.xml | CD di risposta (non un disco: Windows non deve poterlo cancellare) |
//!
//! Le password di Linux vanno nei file già cifrate (SHA-512 crypt). I file
//! stanno in `<cartella della VM>/Unattended` (solo per l'utente) e vengono
//! cancellati, insieme ai dati dell'installazione, appena l'installatore non ne
//! ha più bisogno.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::cripta;
use crate::iso9660::{self, Iso};
use crate::qemu::Installazione;
use crate::vm::{Firmware, NonPresidiata, TipoDispositivo, Vm};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metodo {
    Ubuntu,
    Debian,
    Kickstart,
    Windows,
}

impl Metodo {
    /// Il metodo per quel tipo di VirtualBox. Solo sistemi a 64 bit x86 delle
    /// versioni che usano lo stesso programma d'installazione: Ubuntu dalla
    /// 20.04 (autoinstall), Debian dalla 10 (preseed), Fedora e Red Hat dalla
    /// 8 (kickstart), Windows 10, 11 e Server dal 2016 (autounattend.xml).
    pub fn da_tipo(tipo_so: &str) -> Option<Metodo> {
        let t = tipo_so;
        if !t.ends_with("_64") {
            return None;
        }
        let num = |p: &str| -> Option<u32> {
            let r = t.strip_prefix(p)?.trim_end_matches("_64").trim_end_matches("_LTS");
            if r.is_empty() { Some(u32::MAX) } else { r.parse().ok() }
        };
        Some(if num("Ubuntu").is_some_and(|v| v >= 20) {
            Metodo::Ubuntu
        } else if num("Debian").is_some_and(|v| v >= 10) {
            Metodo::Debian
        } else if t == "Fedora_64" || num("RedHat").is_some_and(|v| v >= 8) {
            Metodo::Kickstart
        } else if matches!(t, "Windows10_64" | "Windows11_64" | "Windows2016_64" | "Windows2019_64" | "Windows2022_64" | "Windows2025_64") {
            Metodo::Windows
        } else {
            return None;
        })
    }
}

/// Lingua, tastiera e fuso orario del computer: l'ospite viene installato uguale.
#[derive(Clone, Debug)]
pub struct Locale {
    /// es. "it_IT"
    pub lingua: String,
    /// es. "it"
    pub tastiera: String,
    /// es. "Europe/Rome"
    pub fuso: String,
}

impl Locale {
    pub fn host() -> Locale {
        let mut candidati: Vec<String> = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).collect();
        candidati.extend(gtk::glib::language_names().iter().map(|l| l.to_string()));
        let lingua = lingua_da_candidati(&candidati);
        let fuso = fuso_host();
        Locale { tastiera: tastiera_da_lingua(&lingua), lingua, fuso }
    }

    /// es. "it-IT", per Windows.
    pub fn tag(&self) -> String {
        self.lingua.replace('_', "-")
    }
}

/// «it_IT.UTF-8» → «it_IT»; se c'è solo «it» → «it_IT» (inglese → en_US).
fn lingua_da_candidati(c: &[String]) -> String {
    let pulisci = |l: &str| l.split('.').next().unwrap_or("").split('@').next().unwrap_or("").to_string();
    let valida = |l: &str| l.len() == 5 && l.as_bytes()[2] == b'_' && l[..2].chars().all(|x| x.is_ascii_lowercase());
    if let Some(l) = c.iter().map(|l| pulisci(l)).find(|l| valida(l)) {
        return l;
    }
    match c.iter().map(|l| pulisci(l)).find(|l| l.len() == 2 && l.chars().all(|x| x.is_ascii_lowercase())) {
        Some(l) if l == "en" => "en_US".into(),
        Some(l) => format!("{l}_{}", l.to_uppercase()),
        None => "en_US".into(),
    }
}

fn fuso_host() -> String {
    let id = gtk::glib::TimeZone::local().identifier().to_string();
    if id.contains('/') && !id.starts_with(':') && !id.starts_with('/') {
        return id;
    }
    if let Ok(t) = fs::read_to_string("/etc/timezone") {
        if t.trim().contains('/') {
            return t.trim().to_string();
        }
    }
    if let Ok(l) = fs::read_link("/etc/localtime") {
        let s = l.to_string_lossy().into_owned();
        if let Some((_, z)) = s.split_once("zoneinfo/") {
            return z.to_string();
        }
    }
    "UTC".into()
}

fn tastiera_da_lingua(lingua: &str) -> String {
    let (l, paese) = lingua.split_once('_').unwrap_or((lingua, ""));
    match (l, paese) {
        ("en", "GB") => "gb",
        ("en", _) => "us",
        ("pt", "BR") => "br",
        ("de", "CH") | ("fr", "CH") => "ch",
        ("fr", "BE") | ("nl", "BE") => "be",
        _ => l,
    }
    .to_string()
}

/// Fuso orario nel formato di Windows (i più comuni; altrimenti UTC).
fn fuso_windows(iana: &str) -> &'static str {
    match iana {
        "Europe/Rome" | "Europe/Berlin" | "Europe/Vienna" | "Europe/Zurich" | "Europe/Amsterdam" | "Europe/Stockholm"
        | "Europe/Oslo" | "Europe/Copenhagen" | "Europe/Luxembourg" | "Europe/Monaco" | "Europe/San_Marino"
        | "Europe/Vatican" | "Europe/Malta" => "W. Europe Standard Time",
        "Europe/Paris" | "Europe/Brussels" | "Europe/Madrid" => "Romance Standard Time",
        "Europe/Prague" | "Europe/Budapest" | "Europe/Ljubljana" | "Europe/Bratislava" | "Europe/Belgrade" => {
            "Central Europe Standard Time"
        }
        "Europe/Warsaw" | "Europe/Zagreb" | "Europe/Sarajevo" | "Europe/Skopje" => "Central European Standard Time",
        "Europe/Athens" | "Europe/Bucharest" => "GTB Standard Time",
        "Europe/Helsinki" | "Europe/Kiev" | "Europe/Kyiv" | "Europe/Riga" | "Europe/Sofia" | "Europe/Tallinn"
        | "Europe/Vilnius" => "FLE Standard Time",
        "Europe/London" | "Europe/Dublin" | "Europe/Lisbon" => "GMT Standard Time",
        "America/New_York" | "America/Toronto" | "America/Detroit" => "Eastern Standard Time",
        "America/Chicago" | "America/Winnipeg" => "Central Standard Time",
        "America/Denver" | "America/Edmonton" => "Mountain Standard Time",
        "America/Los_Angeles" | "America/Vancouver" => "Pacific Standard Time",
        "America/Sao_Paulo" => "E. South America Standard Time",
        "Asia/Tokyo" => "Tokyo Standard Time",
        "Asia/Shanghai" | "Asia/Hong_Kong" => "China Standard Time",
        "Asia/Kolkata" => "India Standard Time",
        "Australia/Sydney" | "Australia/Melbourne" => "AUS Eastern Standard Time",
        _ => "UTC",
    }
}

// ------------------------------------------------------------ controlli

/// Nome utente valido per Linux (useradd).
fn utente_linux_valido(u: &str) -> bool {
    let mut c = u.chars();
    matches!(c.next(), Some(p) if p.is_ascii_lowercase() || p == '_')
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_' || x == '-')
        && u.len() <= 32
}

/// Toglie gli a capo (ogni valore sta su una riga del file di risposta).
fn riga(t: &str) -> String {
    t.replace(['\r', '\n'], " ").trim().to_string()
}

fn yaml(t: &str) -> String {
    format!("\"{}\"", riga(t).replace('\\', "\\\\").replace('"', "\\\""))
}

fn xml(t: &str) -> String {
    riga(t).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// Nome del computer per Windows: al massimo 15 caratteri, lettere, cifre e trattini.
fn nome_computer(h: &str) -> String {
    let n: String = h.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(15).collect();
    if n.is_empty() {
        "BISARCA-VM".into()
    } else {
        n
    }
}

// ------------------------------------------------------- file di risposta

/// cloud-init «user-data» con la sezione autoinstall di Ubuntu (server e desktop dalla 23.04).
pub fn ubuntu_user_data(np: &NonPresidiata, loc: &Locale, hash: &str) -> String {
    let mut s = String::from("#cloud-config\n# Bisarca VM: installazione non presidiata\nautoinstall:\n  version: 1\n");
    s += &format!("  locale: {}\n", yaml(&format!("{}.UTF-8", loc.lingua)));
    s += &format!("  keyboard:\n    layout: {}\n", yaml(&loc.tastiera));
    s += &format!("  timezone: {}\n", yaml(&loc.fuso));
    s += "  identity:\n";
    s += &format!("    hostname: {}\n", yaml(&np.nome_host));
    s += &format!("    realname: {}\n", yaml(&np.utente));
    s += &format!("    username: {}\n", yaml(&np.utente));
    s += &format!("    password: {}\n", yaml(hash));
    s += "  ssh:\n    install-server: false\n";
    // come VirtualBox: senza rete installa quello che c'è sul disco
    s += "  apt:\n    fallback: offline-install\n";
    s += "  storage:\n    layout:\n      name: direct\n";
    // L'installatore riapplica la rete, aspetta l'indirizzo ma non la rotta, e quasi
    // sempre si crede senza rete (26.04.1): questa rotta finta vive solo durante
    // l'installazione. Se la rete manca davvero, il controllo degli archivi fallisce
    // e «fallback» fa installare dal disco. Sopra 20000 le rotte non contano.
    s += "  early-commands:\n    - \"ip link add bisarca0 type dummy && ip link set bisarca0 up && ip route add default dev bisarca0 metric 19999 || true\"\n";
    if np.strumenti_ospite {
        // non in «packages»: lì un pacchetto che non si scarica ferma l'installazione
        s += "  late-commands:\n    - \"curtin in-target --target=/target -- sh -c 'apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y qemu-guest-agent spice-vdagent' || true\"\n";
    }
    s += "  shutdown: reboot\n";
    s
}

pub fn ubuntu_meta_data(vm: &Vm, np: &NonPresidiata) -> String {
    format!("instance-id: bisarca-{}\nlocal-hostname: {}\n", vm.uuid, riga(&np.nome_host))
}

/// preseed.cfg per l'installatore di Debian (va nella radice dell'initrd).
pub fn debian_preseed(np: &NonPresidiata, loc: &Locale, hash: &str) -> String {
    let mut p = vec![
        "# Bisarca VM: installazione non presidiata".to_string(),
        format!("d-i debian-installer/locale string {}.UTF-8", loc.lingua),
        format!("d-i keyboard-configuration/xkb-keymap select {}", loc.tastiera),
        "d-i console-setup/ask_detect boolean false".into(),
        format!("d-i console-setup/layoutcode string {}", loc.tastiera),
        "d-i netcfg/choose_interface select auto".into(),
        format!("d-i netcfg/get_hostname string {}", riga(&np.nome_host)),
        format!("d-i netcfg/get_domain string {}", riga(&np.dominio)),
        format!("d-i netcfg/hostname string {}", riga(&np.nome_host)),
        "d-i mirror/country string manual".into(),
        "d-i mirror/http/hostname string deb.debian.org".into(),
        "d-i mirror/http/directory string /debian".into(),
        "d-i mirror/http/proxy string".into(),
        "d-i passwd/root-login boolean false".into(),
        // come VirtualBox: l'utente amministra il sistema con sudo
        "d-i passwd/user-default-groups string sudo".into(),
        format!("d-i passwd/user-fullname string {}", riga(&np.utente)),
        format!("d-i passwd/username string {}", riga(&np.utente)),
        format!("d-i passwd/user-password-crypted password {hash}"),
        "d-i clock-setup/utc boolean true".into(),
        format!("d-i time/zone string {}", loc.fuso),
        "d-i clock-setup/ntp boolean true".into(),
        "d-i partman-auto/method string regular".into(),
        "d-i partman-lvm/device_remove_lvm boolean true".into(),
        "d-i partman-md/device_remove_md boolean true".into(),
        "d-i partman-auto/choose_recipe select atomic".into(),
        "d-i partman-partitioning/confirm_write_new_label boolean true".into(),
        "d-i partman/choose_partition select finish".into(),
        "d-i partman/confirm boolean true".into(),
        "d-i partman/confirm_nooverwrite boolean true".into(),
        "d-i partman-efi/non_efi_system boolean true".into(),
        "d-i apt-setup/cdrom/set-first boolean false".into(),
        "d-i apt-setup/cdrom/set-next boolean false".into(),
        "d-i apt-setup/cdrom/set-failed boolean false".into(),
        "tasksel tasksel/first multiselect standard, desktop".into(),
        "popularity-contest popularity-contest/participate boolean false".into(),
        "d-i grub-installer/only_debian boolean true".into(),
        "d-i grub-installer/with_other_os boolean true".into(),
        "d-i grub-installer/bootdev string default".into(),
        "d-i finish-install/reboot_in_progress note".into(),
    ];
    if np.strumenti_ospite {
        p.push("d-i pkgsel/include string qemu-guest-agent spice-vdagent".into());
    }
    p.join("\n") + "\n"
}

/// ks.cfg (kickstart) per Fedora e Red Hat e derivate.
pub fn kickstart(np: &NonPresidiata, loc: &Locale, hash: &str) -> String {
    let host = if np.dominio.trim().is_empty() {
        riga(&np.nome_host)
    } else {
        format!("{}.{}", riga(&np.nome_host), riga(&np.dominio))
    };
    let mut k = vec![
        "# Bisarca VM: installazione non presidiata".to_string(),
        "text".into(),
        format!("lang {}.UTF-8", loc.lingua),
        format!("keyboard --vckeymap={0} --xlayouts={0}", loc.tastiera),
        format!("timezone {} --utc", loc.fuso),
        format!("network --bootproto=dhcp --device=link --activate --hostname={host}"),
        "rootpw --lock".into(),
        format!("user --name={0} --gecos=\"{0}\" --groups=wheel --iscrypted --password={hash}", riga(&np.utente)),
        "zerombr".into(),
        "clearpart --all --initlabel".into(),
        "autopart".into(),
        "bootloader".into(),
        "firstboot --disable".into(),
        // Red Hat, Rocky, Alma chiedono di accettare la licenza
        "eula --agreed".into(),
        "reboot".into(),
        // come VirtualBox: i pacchetti che una distribuzione non ha non fermano l'installazione
        "%packages --ignoremissing".into(),
        "@^server-product-environment".into(),
    ];
    if np.strumenti_ospite {
        k.push("qemu-guest-agent".into());
        k.push("spice-vdagent".into());
    }
    k.push("%end".into());
    k.join("\n") + "\n"
}

/// Chiave generica di installazione di Windows 10/11 Pro pubblicata da
/// Microsoft: sceglie l'edizione senza attivarla (si attiva poi con la propria).
const CHIAVE_GENERICA_PRO: &str = "VK7JG-NPHTM-C97JM-9MPGT-3V66T";

/// Password nel formato «non in chiaro» di Windows (Base64 di UTF-16LE + suffisso).
fn password_windows(p: &str, suffisso: &str) -> String {
    let byte: Vec<u8> = format!("{p}{suffisso}").encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    base64(&byte)
}

fn base64(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// WinFsp dal CD di risposta, al primo accesso (prova: `caldo::test::windows_vero`).
pub const INSTALLA_WINFSP: &str = "cmd.exe /c for %d in (D E F G H I J) do if exist %d:\\winfsp.msi start /wait msiexec.exe /i %d:\\winfsp.msi /qn /norestart";

/// Autounattend.xml per Windows 10, 11, Server 2019 e 2022.
pub fn autounattend(np: &NonPresidiata, loc: &Locale, efi: bool, lingua_iso: &str, server: bool) -> String {
    let a = r#"processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS" xmlns:wcm="http://schemas.microsoft.com/WMIConfig/2002/State" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""#;
    let tastiera = loc.tag();
    let internazionale = |pe: bool| {
        format!(
            r#"    <component name="Microsoft-Windows-International-Core{}" {a}>
{}      <InputLocale>{tastiera}</InputLocale>
      <SystemLocale>{tastiera}</SystemLocale>
      <UILanguage>{lingua_iso}</UILanguage>
      <UserLocale>{tastiera}</UserLocale>
    </component>
"#,
            if pe { "-WinPE" } else { "" },
            if pe { format!("      <SetupUILanguage><UILanguage>{lingua_iso}</UILanguage></SetupUILanguage>\n") } else { String::new() }
        )
    };
    let partizioni = if efi {
        r#"          <CreatePartitions>
            <CreatePartition wcm:action="add"><Order>1</Order><Type>EFI</Type><Size>260</Size></CreatePartition>
            <CreatePartition wcm:action="add"><Order>2</Order><Type>MSR</Type><Size>16</Size></CreatePartition>
            <CreatePartition wcm:action="add"><Order>3</Order><Type>Primary</Type><Extend>true</Extend></CreatePartition>
          </CreatePartitions>
          <ModifyPartitions>
            <ModifyPartition wcm:action="add"><Order>1</Order><PartitionID>1</PartitionID><Format>FAT32</Format><Label>System</Label></ModifyPartition>
            <ModifyPartition wcm:action="add"><Order>2</Order><PartitionID>3</PartitionID><Format>NTFS</Format><Label>Windows</Label><Letter>C</Letter></ModifyPartition>
          </ModifyPartitions>"#
    } else {
        r#"          <CreatePartitions>
            <CreatePartition wcm:action="add"><Order>1</Order><Type>Primary</Type><Extend>true</Extend></CreatePartition>
          </CreatePartitions>
          <ModifyPartitions>
            <ModifyPartition wcm:action="add"><Order>1</Order><PartitionID>1</PartitionID><Format>NTFS</Format><Label>Windows</Label><Letter>C</Letter><Active>true</Active></ModifyPartition>
          </ModifyPartitions>"#
    };
    let partizione_windows = if efi { 3 } else { 1 };
    let chiave = riga(&np.product_key);
    let indice = |n: u32| format!("        <InstallFrom><MetaData wcm:action=\"add\"><Key>/IMAGE/INDEX</Key><Value>{n}</Value></MetaData></InstallFrom>\n");
    let (chiave, immagine) = if np.edizione > 0 {
        // edizione scelta nella procedura (come VirtualBox): la chiave solo se data
        (chiave, indice(np.edizione))
    } else if !chiave.is_empty() {
        (chiave, String::new())
    } else if server {
        // ISO di valutazione: seconda immagine = Standard con esperienza desktop
        (
            String::new(),
            "        <InstallFrom><MetaData wcm:action=\"add\"><Key>/IMAGE/INDEX</Key><Value>2</Value></MetaData></InstallFrom>\n".into(),
        )
    } else {
        (CHIAVE_GENERICA_PRO.into(), String::new())
    };
    let chiave_xml = if chiave.is_empty() {
        String::new()
    } else {
        format!("        <ProductKey><Key>{}</Key><WillShowUI>OnError</WillShowUI></ProductKey>\n", xml(&chiave))
    };
    // Windows 11: i controlli di TPM, Secure Boot e memoria non devono fermare
    // l'installazione se l'utente ha cambiato l'hardware proposto.
    let salta_controlli = ["BypassCPUCheck", "BypassRAMCheck", "BypassSecureBootCheck", "BypassStorageCheck", "BypassTPMCheck"]
        .iter()
        .enumerate()
        .map(|(i, k)| {
            format!(
                "        <RunSynchronousCommand wcm:action=\"add\"><Order>{}</Order><Path>reg add HKLM\\SYSTEM\\Setup\\LabConfig /v {k} /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>\n",
                i + 1
            )
        })
        .collect::<String>();
    let utente = xml(&np.utente);
    // Come le Guest Additions di VirtualBox: driver, agenti e cartelle condivise dal
    // CD virtio-win, al primo accesso (che ha i permessi di amministratore).
    let strumenti = if np.strumenti_ospite && !np.iso_driver.is_empty() {
        let c = "cmd.exe /c for %d in (D E F G H I J) do if exist %d:\\virtio-win-guest-tools.exe start /wait %d:\\virtio-win-guest-tools.exe /install /quiet /norestart";
        [("Driver e strumenti per la macchina virtuale", c), ("WinFsp, per le cartelle condivise", INSTALLA_WINFSP)]
            .iter()
            .enumerate()
            .map(|(i, (d, c))| format!("\n        <SynchronousCommand wcm:action=\"add\"><Order>{}</Order><Description>{d}</Description><CommandLine>{}</CommandLine></SynchronousCommand>", i + 2, xml(c)))
            .collect()
    } else {
        String::new()
    };
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!-- Bisarca VM: installazione non presidiata -->
<unattend xmlns="urn:schemas-microsoft-com:unattend">
  <settings pass="windowsPE">
{pe}    <component name="Microsoft-Windows-Setup" {a}>
      <RunSynchronous>
{salta_controlli}      </RunSynchronous>
      <DiskConfiguration>
        <Disk wcm:action="add">
          <DiskID>0</DiskID>
          <WillWipeDisk>true</WillWipeDisk>
{partizioni}
        </Disk>
      </DiskConfiguration>
      <ImageInstall>
        <OSImage>
{immagine}          <InstallTo><DiskID>0</DiskID><PartitionID>{partizione_windows}</PartitionID></InstallTo>
        </OSImage>
      </ImageInstall>
      <UserData>
{chiave_xml}        <AcceptEula>true</AcceptEula>
      </UserData>
    </component>
  </settings>
  <settings pass="specialize">
    <component name="Microsoft-Windows-Shell-Setup" {a}>
      <ComputerName>{computer}</ComputerName>
      <TimeZone>{fuso}</TimeZone>
    </component>
    <component name="Microsoft-Windows-Deployment" {a}>
      <RunSynchronous>
{salta_controlli}      </RunSynchronous>
    </component>
  </settings>
  <settings pass="oobeSystem">
{oobe}    <component name="Microsoft-Windows-Shell-Setup" {a}>
      <OOBE>
        <HideEULAPage>true</HideEULAPage>
        <HideOEMRegistrationScreen>true</HideOEMRegistrationScreen>
        <HideOnlineAccountScreens>true</HideOnlineAccountScreens>
        <HideWirelessSetupInOOBE>true</HideWirelessSetupInOOBE>
        <ProtectYourPC>3</ProtectYourPC>
      </OOBE>
      <UserAccounts>
        <LocalAccounts>
          <LocalAccount wcm:action="add">
            <Name>{utente}</Name>
            <DisplayName>{utente}</DisplayName>
            <Group>Administrators</Group>
            <Password><Value>{password}</Value><PlainText>false</PlainText></Password>
          </LocalAccount>
        </LocalAccounts>
      </UserAccounts>
      <!-- come VirtualBox: primo accesso automatico dell'utente creato -->
      <AutoLogon>
        <Enabled>true</Enabled>
        <LogonCount>1</LogonCount>
        <Username>{utente}</Username>
        <Password><Value>{password_accesso}</Value><PlainText>false</PlainText></Password>
      </AutoLogon>
      <FirstLogonCommands>
        <SynchronousCommand wcm:action="add"><Order>1</Order><Description>Niente richiesta sulla rete</Description><CommandLine>reg.exe add "HKLM\SYSTEM\CurrentControlSet\Control\Network\NewNetworkWindowOff" /f</CommandLine></SynchronousCommand>{strumenti}
      </FirstLogonCommands>
    </component>
  </settings>
</unattend>
"#,
        pe = internazionale(true),
        oobe = internazionale(false),
        computer = xml(&nome_computer(&np.nome_host)),
        fuso = fuso_windows(&loc.fuso),
        password = password_windows(&np.password, "Password"),
        password_accesso = password_windows(&np.password, "Password"),
    )
}

/// L'edizione da installare: quella scelta; altrimenti, se nella ISO non c'è la
/// «Pro» della chiave generica (ISO di valutazione, LTSC, Education…), la prima.
/// 0 = decide la chiave.
fn edizione_windows(np: &NonPresidiata, server: bool, nella_iso: &[(u32, String)]) -> u32 {
    if np.edizione > 0 || server || !np.product_key.trim().is_empty() || nella_iso.iter().any(|(_, n)| n.ends_with(" Pro")) {
        return np.edizione;
    }
    nella_iso.first().map_or(0, |(i, _)| *i)
}

/// Lingua dell'interfaccia di una ISO di Windows (sources/lang.ini), es. "it-IT".
fn lingua_iso_windows(iso: &mut Iso) -> String {
    let testo = iso.leggi("sources/lang.ini").map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    lingua_da_lang_ini(&testo)
}

fn lingua_da_lang_ini(testo: &str) -> String {
    let mut nella_sezione = false;
    for l in testo.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            nella_sezione = l.eq_ignore_ascii_case("[Available UI Languages]");
            continue;
        }
        if nella_sezione {
            if let Some((lingua, _)) = l.split_once('=') {
                let lingua = lingua.trim();
                if lingua.len() >= 5 {
                    return lingua.to_string();
                }
            }
        }
    }
    "en-US".into()
}

/// Edizioni di Windows contenute in `sources/install.wim` (o `.esd`): (indice, nome).
/// Il file WIM ha in testa la posizione dei suoi metadati XML (UTF-16, non compressi).
pub fn edizioni_windows(iso: &Path) -> Vec<(u32, String)> {
    let Ok(mut i) = Iso::apri(iso) else { return Vec::new() };
    for f in ["sources/install.wim", "sources/install.esd"] {
        let Ok(testa) = i.leggi_parte(f, 0, 208) else { continue };
        if testa.len() < 96 || &testa[..8] != b"MSWIM\0\0\0" {
            continue;
        }
        let dim = u64::from_le_bytes(testa[72..80].try_into().unwrap()) & 0x00ff_ffff_ffff_ffff;
        let pos = u64::from_le_bytes(testa[80..88].try_into().unwrap());
        if dim == 0 || dim > 16 << 20 {
            continue;
        }
        let Ok(xml) = i.leggi_parte(f, pos, dim) else { continue };
        let u: Vec<u16> = xml.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return immagini_da_xml(&String::from_utf16_lossy(&u));
    }
    Vec::new()
}

fn immagini_da_xml(x: &str) -> Vec<(u32, String)> {
    let tra = |t: &str, tag: &str| -> Option<String> {
        let a = t.find(&format!("<{tag}>"))? + tag.len() + 2;
        let b = t[a..].find(&format!("</{tag}>"))? + a;
        Some(t[a..b].trim().to_string())
    };
    let mut out = Vec::new();
    for pezzo in x.split("<IMAGE INDEX=\"").skip(1) {
        let Some((n, resto)) = pezzo.split_once('"') else { continue };
        let Ok(indice) = n.parse::<u32>() else { continue };
        let corpo = resto.split("</IMAGE>").next().unwrap_or("");
        // il nome mostrato (anche tradotto) se c'è, altrimenti quello tecnico
        let nome = tra(corpo, "DISPLAYNAME").or_else(|| tra(corpo, "NAME")).unwrap_or_else(|| format!("Edizione {indice}"));
        out.push((indice, nome.replace("&amp;", "&")));
    }
    out
}

/// grub.cfg che avvia subito l'installatore con le opzioni non presidiate.
pub fn grub_cfg(kernel: &str, initrd: &str, append: &str) -> String {
    // in grub la barra rovescia è un carattere speciale: gli argomenti che ne
    // hanno una (es. LABEL=Fedora\x20...) vanno tra apici
    let args: Vec<String> = append.split(' ').filter(|a| !a.is_empty()).map(|a| if a.contains('\\') { format!("'{a}'") } else { a.to_string() }).collect();
    format!(
        "# Bisarca VM: installazione non presidiata\nset timeout=0\nset default=0\nmenuentry 'Bisarca VM: installazione non presidiata' {{\n    linux /{kernel} {}\n    initrd /{initrd}\n}}\n",
        args.join(" ")
    )
}

// ------------------------------------------------------------ initrd

/// Archivio cpio «newc» (quello degli initramfs di Linux) con alcuni file.
fn cpio_newc(file: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut voce = |nome: &str, modo: u32, dati: &[u8], ino: u32| {
        let nome_z = format!("{nome}\0");
        out.extend(format!(
            "070701{ino:08X}{modo:08X}{:08X}{:08X}{:08X}{:08X}{:08X}{:08X}{:08X}{:08X}{:08X}{:08X}{:08X}",
            0,
            0,
            1,
            0,
            dati.len(),
            0,
            0,
            0,
            0,
            nome_z.len(),
            0
        ).bytes());
        out.extend(nome_z.bytes());
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(dati);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    };
    for (i, (n, d)) in file.iter().enumerate() {
        voce(n, 0o100600, d, i as u32 + 1);
    }
    voce("TRAILER!!!", 0, &[], 0);
    out
}

// ------------------------------------------------------------ preparazione

/// Cosa serve all'avvio dell'installazione.
pub struct Preparazione {
    pub metodo: Metodo,
    pub installazione: Installazione,
    /// Windows con UEFI: il CD chiede «premi un tasto» per avviarsi.
    pub premi_tasti: bool,
    pub in_background: bool,
}

/// L'installazione era già partita (e non è stata conclusa)?
pub fn gia_avviata(percorso_vm: &Path) -> bool {
    cartella(percorso_vm).join("avviata").exists()
}

/// Segna che l'installazione è partita davvero (QEMU avviato): se il gestore
/// viene chiuso a metà, al prossimo avvio si chiede se ripeterla, perché
/// ripeterla cancella il disco.
pub fn segna_avviata(percorso_vm: &Path) {
    let _ = fs::write(cartella(percorso_vm).join("avviata"), "");
}

pub fn cartella(percorso_vm: &Path) -> PathBuf {
    percorso_vm.parent().unwrap_or(Path::new(".")).join("Unattended")
}

fn crea_cartella_privata(d: &Path) -> Result<(), String> {
    let _ = fs::remove_dir_all(d);
    fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(d, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Copia il primo dei `candidati` che c'è nella ISO; dice quale.
fn copia_da_iso(iso: &mut Iso, candidati: &[&str], dest: &Path) -> Result<String, String> {
    for c in candidati {
        if iso.esiste(c) {
            let mut f = fs::File::create(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
            iso.copia(c, &mut f).map_err(|e| format!("{c}: {e}"))?;
            return Ok(c.to_string());
        }
    }
    Err(format!("nell'immagine manca {}", candidati.join(" / ")))
}

/// Prepara i file per l'installazione della VM (che ha `non_presidiata`).
pub fn prepara(vm: &Vm, percorso_vm: &Path) -> Result<Preparazione, String> {
    let np = vm.non_presidiata.as_ref().ok_or("nessuna installazione non presidiata")?;
    let metodo = Metodo::da_tipo(&vm.tipo_so).ok_or("Il sistema scelto non permette l'installazione non presidiata.")?;
    let iso_p = Path::new(&np.iso);
    let mut iso = Iso::apri(iso_p).map_err(|e| format!("Immagine di installazione {}: {e}", iso_p.display()))?;
    if metodo != Metodo::Windows && !utente_linux_valido(&np.utente) {
        return Err(format!(
            "«{}» non va bene come nome utente di Linux: usa lettere minuscole, cifre, «-» e «_», cominciando con una lettera.",
            np.utente
        ));
    }
    if np.password.is_empty() {
        return Err("Manca la password dell'utente.".into());
    }
    let efi = vm.sistema.firmware == Firmware::Efi;
    let dir = cartella(percorso_vm);
    crea_cartella_privata(&dir)?;
    let loc = Locale::host();
    let hash = cripta::sha512_crypt(&np.password, &cripta::sale_casuale());
    let mut inst = Installazione { no_reboot: metodo != Metodo::Windows, ..Default::default() };
    let errore = |e: String| format!("{e}\n\nL'immagine scelta non sembra un disco di installazione adatto.");
    // percorsi dentro la ISO di kernel e initrd (per il grub.cfg con Secure Boot)
    let (mut k_iso, mut i_iso) = (String::new(), String::new());
    match metodo {
        Metodo::Ubuntu => {
            let cd = dir.join("cidata.iso");
            let ud = ubuntu_user_data(np, &loc, &hash);
            let md = ubuntu_meta_data(vm, np);
            iso9660::crea(&cd, "CIDATA", &[("user-data", ud.as_bytes()), ("meta-data", md.as_bytes())]).map_err(|e| e.to_string())?;
            k_iso = copia_da_iso(&mut iso, &["casper/vmlinuz", "casper/hwe-vmlinuz"], &dir.join("vmlinuz")).map_err(errore)?;
            i_iso = copia_da_iso(&mut iso, &["casper/initrd", "casper/initrd.lz", "casper/initrd.gz", "casper/hwe-initrd"], &dir.join("initrd")).map_err(errore)?;
            inst.kernel = Some(dir.join("vmlinuz"));
            inst.initrd = Some(dir.join("initrd"));
            inst.append = "autoinstall ds=nocloud ---".into();
            inst.cd.push(cd);
        }
        Metodo::Debian => {
            k_iso = copia_da_iso(&mut iso, &["install.amd/vmlinuz", "install/vmlinuz"], &dir.join("vmlinuz")).map_err(errore)?;
            let initrd = dir.join("initrd");
            i_iso = copia_da_iso(&mut iso, &["install.amd/initrd.gz", "install/initrd.gz"], &initrd).map_err(errore)?;
            // preseed.cfg in fondo all'initrd: l'installatore lo legge da solo
            let preseed = debian_preseed(np, &loc, &hash);
            let mut f = fs::OpenOptions::new().append(true).open(&initrd).map_err(|e| e.to_string())?;
            let lung = f.metadata().map(|m| m.len()).unwrap_or(0);
            f.write_all(&vec![0u8; ((4 - lung % 4) % 4) as usize]).map_err(|e| e.to_string())?;
            f.write_all(&cpio_newc(&[("preseed.cfg", preseed.as_bytes())])).map_err(|e| e.to_string())?;
            inst.kernel = Some(dir.join("vmlinuz"));
            inst.initrd = Some(initrd);
            inst.append = format!(
                // niente «auto=true»: rimanda lingua e tastiera a un preseed dalla rete
                // (auto-install.active=1) e, col preseed già nell'initrd, il passo della
                // tastiera non parte più → /etc/default/keyboard manca e il sistema
                // installato chiede la tastiera (verificato su Debian 13.8)
                "priority=critical debian-installer/locale={}.UTF-8 keyboard-configuration/xkb-keymap={} netcfg/get_hostname={} netcfg/get_domain={} ---",
                loc.lingua,
                loc.tastiera,
                riga(&np.nome_host).replace(' ', ""),
                riga(&np.dominio).replace(' ', "")
            );
        }
        Metodo::Kickstart => {
            let cd = dir.join("oemdrv.iso");
            iso9660::crea(&cd, "OEMDRV", &[("ks.cfg", kickstart(np, &loc, &hash).as_bytes())]).map_err(|e| e.to_string())?;
            k_iso = copia_da_iso(&mut iso, &["images/pxeboot/vmlinuz", "isolinux/vmlinuz"], &dir.join("vmlinuz")).map_err(|e| {
                format!("{e}\n\nServe una ISO con l'installatore Anaconda (Fedora Server, Everything, Red Hat, Rocky, Alma): le ISO «Live» non vanno bene.")
            })?;
            i_iso = copia_da_iso(&mut iso, &["images/pxeboot/initrd.img", "isolinux/initrd.img"], &dir.join("initrd")).map_err(errore)?;
            let etichetta = crate::supporti::etichetta_iso(iso_p).unwrap_or_default().replace(' ', "\\x20");
            inst.kernel = Some(dir.join("vmlinuz"));
            inst.initrd = Some(dir.join("initrd"));
            inst.append = format!("inst.stage2=hd:LABEL={etichetta} inst.ks=hd:LABEL=OEMDRV:/ks.cfg");
            inst.cd.push(cd);
        }
        Metodo::Windows => {
            let lingua = lingua_iso_windows(&mut iso);
            let server = vm.tipo_so.starts_with("Windows20");
            let cd = dir.join("autounattend.iso");
            let np = &NonPresidiata { edizione: edizione_windows(np, server, &edizioni_windows(iso_p)), ..np.clone() };
            let x = autounattend(np, &loc, efi, &lingua, server);
            let winfsp = crate::motore::winfsp().filter(|_| np.strumenti_ospite).and_then(|p| fs::read(p).ok());
            let mut file = vec![("Autounattend.xml", x.as_bytes())];
            file.extend(winfsp.as_ref().map(|w| ("winfsp.msi", w.as_slice())));
            iso9660::crea(&cd, "BISARCA", &file).map_err(|e| e.to_string())?;
            inst.cd.push(cd);
        }
    }
    if !np.iso_driver.is_empty() && Path::new(&np.iso_driver).exists() {
        inst.cd.push(PathBuf::from(&np.iso_driver));
    }

    if metodo != Metodo::Windows && efi && vm.sistema.secure_boot {
        // Secure Boot: il firmware accetta solo kernel firmati, quindi niente
        // avvio diretto di QEMU. Si avvia la ISO col suo shim/grub firmati e si
        // sostituisce il grub.cfg (come la ISO ausiliaria di VirtualBox); l'initrd
        // non è controllato dalla firma, quello di Debian (con preseed) va al suo posto.
        let cfg = grub_cfg(&k_iso, &i_iso, &inst.append);
        let mut sostituzioni: Vec<(&str, Vec<u8>)> = Vec::new();
        for c in ["boot/grub/grub.cfg", "boot/grub2/grub.cfg", "EFI/BOOT/grub.cfg", "EFI/boot/grub.cfg"] {
            if !iso.record_di(c).is_empty() && !sostituzioni.iter().any(|(p, _)| p.eq_ignore_ascii_case(c)) {
                sostituzioni.push((c, cfg.clone().into_bytes()));
            }
        }
        if sostituzioni.is_empty() {
            return Err("Nella ISO non c'è un grub.cfg da usare per l'avvio con Secure Boot: disattiva Secure Boot (Impostazioni → Sistema) e riprova.".into());
        }
        if metodo == Metodo::Debian {
            let i = fs::read(dir.join("initrd")).map_err(|e| e.to_string())?;
            sostituzioni.push((i_iso.as_str(), i));
        }
        let ov = dir.join("installazione.qcow2");
        let rif: Vec<(&str, &[u8])> = sostituzioni.iter().map(|(p, d)| (*p, d.as_slice())).collect();
        crate::ritocco::crea(iso_p, &ov, &rif)?;
        let _ = fs::remove_file(dir.join("vmlinuz"));
        let _ = fs::remove_file(dir.join("initrd"));
        inst.kernel = None;
        inst.initrd = None;
        inst.iso_ritoccata = Some((np.iso.clone(), ov));
    }
    Ok(Preparazione { metodo, installazione: inst, premi_tasti: metodo == Metodo::Windows && efi, in_background: np.in_background })
}

/// Fine dell'installazione: cancella i dati (password compresa) e i file di
/// risposta e toglie la ISO di installazione dal lettore, così la macchina si
/// avvia dal disco. Restituisce la VM aggiornata.
pub fn concludi(percorso_vm: &Path) -> Result<Vm, String> {
    let mut vm = crate::config::carica_vm(percorso_vm).map_err(|e| e.to_string())?;
    if let Some(np) = vm.non_presidiata.take() {
        for c in &mut vm.archiviazione {
            for d in &mut c.dispositivi {
                if d.tipo == TipoDispositivo::LettoreOttico && d.supporto.as_deref() == Some(np.iso.as_str()) {
                    d.supporto = None;
                }
            }
        }
    }
    crate::config::salva_vm(&vm, percorso_vm).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(cartella(percorso_vm));
    Ok(vm)
}

#[cfg(test)]
mod test {
    use super::*;

    fn np() -> NonPresidiata {
        NonPresidiata {
            iso: String::new(),
            utente: "mario".into(),
            password: "segreta \"x\"".into(),
            product_key: String::new(),
            nome_host: "prova".into(),
            dominio: "myguest.bisarca.lan".into(),
            in_background: false,
            strumenti_ospite: true,
            iso_driver: String::new(),
            edizione: 0,
        }
    }

    fn loc() -> Locale {
        Locale { lingua: "it_IT".into(), tastiera: "it".into(), fuso: "Europe/Rome".into() }
    }

    #[test]
    fn edizioni_da_install_wim() {
        let x = r#"<WIM><TOTALBYTES>1</TOTALBYTES><IMAGE INDEX="1"><NAME>Windows 11 Home</NAME><DISPLAYNAME>Windows 11 Home</DISPLAYNAME></IMAGE><IMAGE INDEX="6"><NAME>Windows 11 Pro</NAME><DISPLAYNAME>Windows 11 Pro</DISPLAYNAME></IMAGE><IMAGE INDEX="7"><NAME>Windows Server 2022 SERVERSTANDARD</NAME></IMAGE></WIM>"#;
        assert_eq!(
            immagini_da_xml(x),
            vec![(1, "Windows 11 Home".into()), (6, "Windows 11 Pro".into()), (7, "Windows Server 2022 SERVERSTANDARD".into())]
        );
        // un vero file WIM finto (intestazione + XML UTF-16) dentro un CD
        let dir = std::env::temp_dir().join(format!("bisarca-wim-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut xml: Vec<u8> = vec![0xff, 0xfe];
        xml.extend(x.encode_utf16().flat_map(|c| c.to_le_bytes()));
        let mut wim = vec![0u8; 208];
        wim[..8].copy_from_slice(b"MSWIM\0\0\0");
        wim[72..80].copy_from_slice(&(xml.len() as u64).to_le_bytes());
        wim[80..88].copy_from_slice(&208u64.to_le_bytes());
        wim.extend(&xml);
        let albero = dir.join("albero");
        fs::create_dir_all(albero.join("sources")).unwrap();
        fs::write(albero.join("sources").join("install.wim"), &wim).unwrap();
        let iso = dir.join("win.iso");
        if std::process::Command::new("genisoimage").args(["-quiet", "-udf", "-J", "-o"]).arg(&iso).arg(&albero).status().map(|s| s.success()).unwrap_or(false) {
            let e = edizioni_windows(&iso);
            assert_eq!(e.len(), 3);
            assert_eq!(e[1], (6, "Windows 11 Pro".to_string()));
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn grub_per_secure_boot() {
        let g = grub_cfg("images/pxeboot/vmlinuz", "images/pxeboot/initrd.img", "inst.stage2=hd:LABEL=Fedora\\x20S inst.ks=hd:LABEL=OEMDRV:/ks.cfg");
        assert!(g.contains("    linux /images/pxeboot/vmlinuz 'inst.stage2=hd:LABEL=Fedora\\x20S' inst.ks=hd:LABEL=OEMDRV:/ks.cfg\n"));
        assert!(g.contains("    initrd /images/pxeboot/initrd.img\n") && g.contains("set timeout=0"));
    }

    #[test]
    fn lingua_del_computer() {
        let v = |x: &[&str]| lingua_da_candidati(&x.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(v(&["it_IT.UTF-8", "it", "C"]), "it_IT");
        assert_eq!(v(&["C.UTF-8", "it", "C"]), "it_IT");
        assert_eq!(v(&["de_CH.UTF-8"]), "de_CH");
        assert_eq!(v(&["en", "C"]), "en_US");
        assert_eq!(v(&["C"]), "en_US");
        assert_eq!(tastiera_da_lingua("it_IT"), "it");
        assert_eq!(tastiera_da_lingua("en_GB"), "gb");
    }

    #[test]
    fn file_linux() {
        let u = ubuntu_user_data(&np(), &loc(), "$6$s$h");
        assert!(u.starts_with("#cloud-config\nautoinstall:") || u.contains("\nautoinstall:\n  version: 1"));
        assert!(u.contains("username: \"mario\"") && u.contains("password: \"$6$s$h\""));
        // i componenti per l'ospite non devono poter fermare l'installazione
        assert!(!u.contains("  packages:") && u.contains("qemu-guest-agent spice-vdagent' || true\"\n"));
        assert!(u.contains("  early-commands:\n    - \"ip link add bisarca0 type dummy"));
        assert!(!u.contains("segreta"), "la password in chiaro non deve esserci");
        let d = debian_preseed(&np(), &loc(), "$6$s$h");
        assert!(d.contains("d-i passwd/user-password-crypted password $6$s$h") && d.contains("xkb-keymap select it"));
        let k = kickstart(&np(), &loc(), "$6$s$h");
        assert!(k.contains("--iscrypted --password=$6$s$h") && k.contains("--hostname=prova.myguest.bisarca.lan"));
        assert!(!d.contains("segreta") && !k.contains("segreta"));
        assert!(utente_linux_valido("mario") && !utente_linux_valido("Mario") && !utente_linux_valido("1x"));
    }

    #[test]
    fn file_windows() {
        let x = autounattend(&np(), &loc(), true, "it-IT", false);
        assert!(x.contains("<UILanguage>it-IT</UILanguage>") && x.contains("<Type>EFI</Type>"));
        assert!(x.contains(CHIAVE_GENERICA_PRO) && x.contains("<PartitionID>3</PartitionID></InstallTo>"));
        assert!(x.contains("W. Europe Standard Time") && x.contains("<ComputerName>prova</ComputerName>"));
        assert!(!x.contains("segreta"));
        // la password si decodifica come fa Windows
        assert!(x.contains(&password_windows("segreta \"x\"", "Password")));
        let b = autounattend(&np(), &loc(), false, "en-US", true);
        assert!(b.contains("<Active>true</Active>") && b.contains("/IMAGE/INDEX") && !b.contains(CHIAVE_GENERICA_PRO));
        assert!(!x.contains("guest-tools"));
        let con = autounattend(&NonPresidiata { iso_driver: "/v.iso".into(), strumenti_ospite: true, ..np() }, &loc(), true, "it-IT", false);
        assert!(con.contains("<Order>2</Order>") && con.contains("virtio-win-guest-tools.exe /install /quiet /norestart</CommandLine>"));
        assert!(con.contains("<Order>3</Order>") && con.contains("%d:\\winfsp.msi /qn /norestart</CommandLine>"));
        let (casa, valut) = ([(1, "Windows 11 Home".to_string()), (5, "Windows 11 Pro".into())], [(1, "Windows 11 Enterprise LTSC Evaluation".to_string())]);
        let senza = NonPresidiata { edizione: 0, product_key: String::new(), ..np() };
        assert_eq!((edizione_windows(&senza, false, &casa), edizione_windows(&senza, false, &valut), edizione_windows(&senza, true, &valut)), (0, 1, 0));
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
        assert_eq!(nome_computer("una macchina con nome lungo"), "unamacchinaconn");
        // XML ben formato almeno nelle parti generate
        assert_eq!(x.matches("<component").count(), x.matches("</component>").count());
    }

    #[test]
    fn cpio_e_lang_ini() {
        let c = cpio_newc(&[("preseed.cfg", b"abc")]);
        assert!(c.starts_with(b"070701"));
        assert_eq!(c.len() % 4, 0);
        // controllo indipendente con cpio, se installato
        let dir = std::env::temp_dir().join(format!("bisarca-cpio-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.cpio");
        fs::write(&f, &c).unwrap();
        if let Ok(o) = std::process::Command::new("cpio").args(["-it", "--quiet"]).stdin(fs::File::open(&f).unwrap()).output() {
            assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "preseed.cfg");
        }
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(lingua_da_lang_ini("[Available UI Languages]\r\nde-DE = 3\r\n\r\n[Fallback Languages]\r\nde-DE = en-us\r\n"), "de-DE");
        assert_eq!(lingua_da_lang_ini(""), "en-US");
    }
}
