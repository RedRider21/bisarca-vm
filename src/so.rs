// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Catalogo dei sistemi operativi ospiti.
//!
//! Gli identificativi (`id`) sono gli stessi usati da VirtualBox nei file .vbox
//! (attributo `OSType`), così l'importazione delle VM esistenti è diretta.

#[derive(Debug, PartialEq)]
pub struct TipoSo {
    pub id: &'static str,
    /// Famiglia come la mostra VirtualBox: "Microsoft Windows", "Linux", "Solaris",
    /// "BSD", "IBM OS/2", "Mac OS X", "Other".
    pub famiglia: &'static str,
    /// Sottotipo di VirtualBox (la «Distribuzione SO»); vuoto dove non c'è.
    pub distribuzione: &'static str,
    /// Testo mostrato all'utente, es. "Ubuntu (64-bit)".
    pub descrizione: &'static str,
    pub icona: &'static str,
    pub bit64: bool,
    /// Ospite ARM: VirtualBox lo mostra solo su un computer ARM.
    pub arm: bool,
    pub ram_mb: u32,
    pub vram_mb: u32,
    pub disco_mb: u32,
    pub efi: bool,
    pub secure_boot: bool,
    pub tpm: bool,
    pub cpu: u32,
    pub orologio_utc: bool,
    pub usb3: bool,
}

#[path = "so_catalogo.rs"]
mod catalogo;
pub use catalogo::{CATALOGO, FAMIGLIE};

/// Il tipo è fra quelli che la procedura propone su questo computer: come
/// VirtualBox, su un computer x86 non compaiono i tipi ARM e viceversa.
pub fn visibile(t: &TipoSo) -> bool {
    t.arm == cfg!(target_arch = "aarch64")
}

/// Il tipo che VirtualBox propone quando si sceglie una famiglia (verificato
/// sulla procedura «Nuova» di VirtualBox 7.2): Windows 11 per Windows, Oracle
/// Linux per Linux, altrimenti la prima versione a 64 bit, o la prima.
pub fn predefinito(famiglia: &str, distribuzione: &str) -> Option<&'static TipoSo> {
    let mut v = CATALOGO.iter().filter(|t| visibile(t) && t.famiglia == famiglia && (distribuzione.is_empty() || t.distribuzione == distribuzione));
    let preferito = match (famiglia, distribuzione) {
        ("Microsoft Windows", _) => Some(if cfg!(target_arch = "aarch64") { "Windows11_arm64" } else { "Windows11_64" }),
        ("Linux", "") | ("Linux", "Oracle Linux") => Some(if cfg!(target_arch = "aarch64") { "Oracle_arm64" } else { "Oracle_64" }),
        _ => None,
    };
    if let Some(id) = preferito {
        if let Some(t) = v.clone().find(|t| t.id == id) {
            return Some(t);
        }
    }
    v.clone().find(|t| t.bit64).or_else(|| v.next())
}

/// Identificativi usati da versioni precedenti di Bisarca VM e che VirtualBox
/// non ha: si leggono come il tipo di VirtualBox più vicino.
const SOSTITUTI: &[(&str, &str)] = &[("Alpine_64", "Linux_64")];

/// Restituisce il tipo di SO con quell'identificativo, o "Other/Unknown (64-bit)".
pub fn cerca(id: &str) -> &'static TipoSo {
    let id = SOSTITUTI.iter().find(|(v, _)| v.eq_ignore_ascii_case(id)).map(|(_, n)| *n).unwrap_or(id);
    CATALOGO
        .iter()
        .find(|t| t.id.eq_ignore_ascii_case(id))
        .unwrap_or_else(|| CATALOGO.iter().find(|t| t.id == "Other_64").unwrap())
}

/// Tabella con cui la procedura «Nuova» di VirtualBox 7.2 sceglie il tipo
/// mentre si scrive il nome: espressioni provate in quest'ordine, senza
/// distinguere maiuscole. Ricostruita dal programma originale e verificata
/// sulla sua procedura.
const REGOLE_NOMI: &[(&str, &str)] = &[
    ("DOS", "DOS"),
    ("Wi.*98", "Windows98"),
    ("Wi.*95", "Windows95"),
    ("Wi.*Me", "WindowsMe"),
    ("(Wi.*NT)|(NT[-._v]*4)", "WindowsNT4"),
    ("NT[-._v]*3[.,]*[51x]", "WindowsNT3x"),
    ("(Wi.*XP.*64)|(XP.*64)", "WindowsXP_64"),
    ("(XP)", "WindowsXP"),
    ("((Wi.*2003)|(W2K3)|(Win2K3)).*64", "Windows2003_64"),
    ("((Wi.*2003)|(W2K3)|(Win2K3)).*32", "Windows2003"),
    ("((Wi.*Vis)|(Vista)).*64", "WindowsVista_64"),
    ("((Wi.*Vis)|(Vista)).*32", "WindowsVista"),
    ("(Wi.*2025)|(W2K25)|(Win2K25)", "Windows2025_64"),
    ("(Wi.*2022)|(W2K22)|(Win2K22)", "Windows2022_64"),
    ("(Wi.*2016)|(W2K16)|(Win2K16)", "Windows2016_64"),
    ("(Wi.*2012)|(W2K12)|(Win2K12)", "Windows2012_64"),
    ("((Wi.*2008)|(W2K8)|(Win2k8)).*64", "Windows2008_64"),
    ("((Wi.*2008)|(W2K8)|(Win2K8)).*32", "Windows2008"),
    ("(Wi.*2000)|(W2K)|(Win2K)", "Windows2000"),
    ("(Wi.*7.*64)|(W7.*64)", "Windows7_64"),
    ("(Wi.*7.*32)|(W7.*32)", "Windows7"),
    ("(Wi.*8.*1.*64)|(W8.*64)", "Windows81_64"),
    ("(Wi.*8.*1.*32)|(W8.*32)", "Windows81"),
    ("(Wi.*8.*64)|(W8.*64)", "Windows8_64"),
    ("(Wi.*8.*32)|(W8.*32)", "Windows8"),
    ("(Wi.*10.*64)|(W10.*64)", "Windows10_64"),
    ("(Wi.*10.*32)|(W10.*32)", "Windows10"),
    ("(Wi.*11)|(W11)", "Windows11_64"),
    ("Wi.*3.*1", "Windows31"),
    ("Wi.*64", "Windows10_64"),
    ("Wi.*32", "Windows10"),
    ("Wi.*", "Windows10_64"),
    ("Reac.*", "Windows2003"),
    ("((Op.*Sol)|(os20[01][0-9])|(India)|(Illum)|(Neva)).*64", "OpenSolaris_64"),
    ("((Op.*Sol)|(os20[01][0-9])|(India)|(Illum)|(Neva)).*32", "OpenSolaris"),
    ("(Sol.*10.*(10/09)|(9/10)|(8/11)|(1/13)).*64", "Solaris10U8_or_later_64"),
    ("(Sol.*10.*(10/09)|(9/10)|(8/11)|(1/13)).*32", "Solaris10U8_or_later"),
    ("(Sol.*10.*(U[89])|(U1[01])).*64", "Solaris10U8_or_later_64"),
    ("(Sol.*10.*(U[89])|(U1[01])).*32", "Solaris10U8_or_later"),
    ("(Sol.*10.*(1/06)|(6/06)|(11/06)|(8/07)|(5/08)|(10/08)|(5/09)).*64", "Solaris_64"),
    ("(Sol.*10.*(1/06)|(6/06)|(11/06)|(8/07)|(5/08)|(10/08)|(5/09)).*32", "Solaris"),
    ("((Sol.*10.*U[1-7])|(Sol.*10)).*64", "Solaris_64"),
    ("((Sol.*10.*U[1-7])|(Sol.*10)).*32", "Solaris"),
    ("((Sol.*11)|(Sol.*)).*64", "Solaris11_64"),
    ("OS[/|!-]{,1}2.*W.*4.?5", "OS2Warp45"),
    ("OS[/|!-]{,1}2.*W.*4", "OS2Warp4"),
    ("OS[/|!-]{,1}2.*W", "OS2Warp3"),
    ("OS[/|!-]{,1}2.*e", "OS2eCS"),
    ("OS[/|!-]{,1}2.*Ar.*", "OS2ArcaOS"),
    ("OS[/|!-]{,1}2", "OS2"),
    ("(eComS.*|eCS.*)", "OS2eCS"),
    ("Arca.*", "OS2ArcaOS"),
    ("QN", "QNX"),
    ("((mac.*10[.,]{0,1}4)|(os.*x.*10[.,]{0,1}4)|(mac.*ti)|(os.*x.*ti)|(Tig)).64", "MacOS_64"),
    ("((mac.*10[.,]{0,1}4)|(os.*x.*10[.,]{0,1}4)|(mac.*ti)|(os.*x.*ti)|(Tig)).32", "MacOS"),
    ("((mac.*10[.,]{0,1}5)|(os.*x.*10[.,]{0,1}5)|(mac.*leo)|(os.*x.*leo)|(Leop)).*64", "MacOS_64"),
    ("((mac.*10[.,]{0,1}5)|(os.*x.*10[.,]{0,1}5)|(mac.*leo)|(os.*x.*leo)|(Leop)).*32", "MacOS"),
    ("((mac.*10[.,]{0,1}6)|(os.*x.*10[.,]{0,1}6)|(mac.*SL)|(os.*x.*SL)|(Snow L)).*64", "MacOS106_64"),
    ("((mac.*10[.,]{0,1}6)|(os.*x.*10[.,]{0,1}6)|(mac.*SL)|(os.*x.*SL)|(Snow L)).*32", "MacOS106"),
    ("(mac.*10[.,]{0,1}7)|(os.*x.*10[.,]{0,1}7)|(mac.*ML)|(os.*x.*ML)|(Mount)", "MacOS107_64"),
    ("(mac.*10[.,]{0,1}8)|(os.*x.*10[.,]{0,1}8)|(Lion)", "MacOS108_64"),
    ("(mac.*10[.,]{0,1}9)|(os.*x.*10[.,]{0,1}9)|(mac.*mav)|(os.*x.*mav)|(Mavericks)", "MacOS109_64"),
    ("(mac.*yos)|(os.*x.*yos)|(Yosemite)", "MacOS1010_64"),
    ("(mac.*cap)|(os.*x.*capit)|(Capitan)", "MacOS1011_64"),
    ("(mac.*hig)|(os.*x.*high.*sierr)|(High Sierra)", "MacOS1013_64"),
    ("(mac.*sie)|(os.*x.*sierr)|(Sierra)", "MacOS1012_64"),
    ("((Mac)|(Tig)|(Leop)|(Yose)|(os[ ]*x)).*64", "MacOS_64"),
    ("((Mac)|(Tig)|(Leop)|(Yose)|(os[ ]*x)).*32", "MacOS"),
    ("((bianca)|(cassandra)|(celena)|(daryna)|(elyssa)|(felicia)|(gloria)|(helena)|(isadora)|(julia)|(katya)|(lisa)|(maya)|(nadia)|(olivia)|(petra)|(qiana)|(rebecca)|(rafaela)|(rosa)).*64", "Ubuntu_64"),
    ("((bianca)|(cassandra)|(celena)|(daryna)|(elyssa)|(felicia)|(gloria)|(helena)|(isadora)|(julia)|(katya)|(lisa)|(maya)|(nadia)|(olivia)|(petra)|(qiana)|(rebecca)|(rafaela)|(rosa)).*32", "Ubuntu"),
    ("((edgy)|(feisty)|(gutsy)|(hardy)|(intrepid)|(jaunty)|(karmic)).*64", "Ubuntu_64"),
    ("((edgy)|(feisty)|(gutsy)|(hardy)|(intrepid)|(jaunty)|(karmic)).*32", "Ubuntu"),
    ("((eft)|(fawn)|(gibbon)|(heron)|(ibex)|(jackalope)|(koala)).*64", "Ubuntu_64"),
    ("((eft)|(fawn)|(gibbon)|(heron)|(ibex)|(jackalope)|(koala)).*32", "Ubuntu"),
    ("((lucid)|(lynx)).*64", "Ubuntu10_LTS_64"),
    ("((lucid)|(lynx)).*32", "Ubuntu10_LTS"),
    ("((maverick)|(meerkat)).*64", "Ubuntu10_64"),
    ("((maverick)|(meerkat)).*32", "Ubuntu10"),
    ("((natty)|(narwhal)|(oneiric)|(ocelot)).*64", "Ubuntu11_64"),
    ("((natty)|(narwhal)|(oneiric)|(ocelot)).*32", "Ubuntu11"),
    ("((precise)|(pangolin)).*64", "Ubuntu12_LTS_64"),
    ("((precise)|(pangolin)).*32", "Ubuntu12_LTS"),
    ("((quantal)|(quetzal)).*64", "Ubuntu12_64"),
    ("((quantal)|(quetzal)).*32", "Ubuntu12"),
    ("((raring)|(ringtail)|(saucy)|(salamander)).*64", "Ubuntu13_64"),
    ("((raring)|(ringtail)|(saucy)|(salamander)).*32", "Ubuntu13"),
    ("((trusty)|(tahr)).*64", "Ubuntu14_LTS_64"),
    ("((trusty)|(tahr)).*32", "Ubuntu14_LTS"),
    ("((utopic)|(unicorn)).*64", "Ubuntu14_64"),
    ("((utopic)|(unicorn)).*32", "Ubuntu14"),
    ("((vivid)|(vervet)|(wily)|(werewolf)).*64", "Ubuntu15_64"),
    ("((vivid)|(vervet)|(wily)|(werewolf)).*32", "Ubuntu15"),
    ("((xenial)|(xerus)).*64", "Ubuntu16_LTS_64"),
    ("((xenial)|(xerus)).*32", "Ubuntu16_LTS"),
    ("((yakkety)|(yak)).*64", "Ubuntu16_64"),
    ("((yakkety)|(yak)).*32", "Ubuntu16"),
    ("((zesty)|(zapus)|(artful)|(aardvark)).*64", "Ubuntu17_64"),
    ("((zesty)|(zapus)|(artful)|(aardvark)).*32", "Ubuntu17"),
    ("((bionic)|(beaver)).*64", "Ubuntu18_LTS_64"),
    ("((bionic)|(beaver)).*32", "Ubuntu18_LTS"),
    ("((cosmic)|(cuttlefish)).*64", "Ubuntu18_64"),
    ("((cosmic)|(cuttlefish)).*32", "Ubuntu18"),
    ("((disco)|(dingo)|(eoan)|(ermine)).*64", "Ubuntu19_64"),
    ("((disco)|(dingo)|(eoan)|(ermine)).*32", "Ubuntu19"),
    ("((focal)|(fossa)).*64", "Ubuntu20_LTS_64"),
    ("((groovy)|(gorilla)).*64", "Ubuntu20_64"),
    ("((hirsute)|(hippo)|(impish)|(indri)).*64", "Ubuntu21_64"),
    ("((jammy)|(jellyfish)).*64", "Ubuntu22_LTS_64"),
    ("((kinetic)|(kudu)).*64", "Ubuntu22_64"),
    ("((lunar)|(lobster)).*64", "Ubuntu23_64"),
    ("((mantic)|(minotaur)).*64", "Ubuntu231_64"),
    ("((noble)|(numbat)).*64", "Ubuntu24_LTS_64"),
    ("((oracular)|(oriole)).*64", "Ubuntu24_64"),
    ("((plucky)|(puffin)).*64", "Ubuntu25_64"),
    ("sarge.*32", "Debian31"),
    ("^etch.*64", "Debian4_64"),
    ("debian.*4.*64", "Debian4_64"),
    ("^etch.*32", "Debian4"),
    ("debian.*4.*32", "Debian4"),
    ("lenny.*64", "Debian5_64"),
    ("lenny.*32", "Debian5"),
    ("squeeze.*64", "Debian6_64"),
    ("debian.*6.*64", "Debian6_64"),
    ("squeeze.*32", "Debian6"),
    ("debian.*6.*32", "Debian6"),
    ("wheezy.*64", "Debian7_64"),
    ("debian.*7.*64", "Debian7_64"),
    ("wheezy.*32", "Debian7"),
    ("debian.*7.*32", "Debian7"),
    ("jessie.*64", "Debian8_64"),
    ("debian.*8.*64", "Debian8_64"),
    ("jessie.*32", "Debian8"),
    ("debian.*8*32", "Debian8"),
    ("stretch.*64", "Debian9_64"),
    ("debian.*9.*64", "Debian9_64"),
    ("debian.*9.*32", "Debian9"),
    ("stretch.*32", "Debian9"),
    ("buster.*64", "Debian10_64"),
    ("debian.*10.*64", "Debian10_64"),
    ("buster.*32", "Debian10"),
    ("debian.*10.*32", "Debian10"),
    ("bullseye.*64", "Debian11_64"),
    ("debian.*11.*64", "Debian11_64"),
    ("bullseye.*32", "Debian11"),
    ("debian.*11.*32", "Debian11"),
    ("bookworm.*64", "Debian12_64"),
    ("debian.*12.*64", "Debian12_64"),
    ("debian.*12", "Debian12"),
    ("bookworm.*32", "Debian12"),
    ("trixie.*64", "Debian13_64"),
    ("debian.*13.*64", "Debian13_64"),
    ("debian.*13", "Debian13"),
    ("((forky)|(duke)|(sid)).*64", "Debian_64"),
    ("((moonshine)|(werewolf)|(sulphur)|(cambridge)|(leonidas)|(constantine)|(goddard)|(laughlin)|(lovelock)|(verne)|(beefy)|(spherical)|(schrodinger)|(heisenberg)).*64", "Fedora_64"),
    ("((moonshine)|(werewolf)|(sulphur)|(cambridge)|(leonidas)|(constantine)|(goddard)|(laughlin)|(lovelock)|(verne)|(beefy)|(spherical)|(schrodinger)|(heisenberg)).*32", "Fedora"),
    ("((basilisk)|(emerald)|(teal)|(celadon)|(asparagus)|(mantis)|(dartmouth)|(bottle)|(harlequin)).*64", "OpenSUSE_64"),
    ("((basilisk)|(emerald)|(teal)|(celadon)|(asparagus)|(mantis)|(dartmouth)|(bottle)|(harlequin)).*32", "OpenSUSE"),
    ("Arc.*64", "ArchLinux_64"),
    ("Arc.*32", "ArchLinux"),
    ("Deb.*64", "Debian_64"),
    ("Deb.*32", "Debian"),
    ("SU.*Leap.*64", "OpenSUSE_Leap_64"),
    ("SU.*Tumble.*64", "OpenSUSE_Tumbleweed_64"),
    ("SU.*Tumble.*32", "OpenSUSE_Tumbleweed"),
    ("((SU)|(Nov)|(SLE)).*64", "OpenSUSE_64"),
    ("((SU)|(Nov)|(SLE)).*32", "OpenSUSE"),
    ("Fe.*64", "Fedora_64"),
    ("Fe.*32", "Fedora"),
    ("((Gen)|(Sab)).*64", "Gentoo_64"),
    ("((Gen)|(Sab)).*32", "Gentoo"),
    ("^Man.*64", "Mandriva_64"),
    ("^Man.*32", "Mandriva"),
    ("Op.*Man.*Lx.*64", "OpenMandriva_Lx_64"),
    ("Op.*Man.*Lx.*32", "OpenMandriva_Lx"),
    ("PCL.*OS.*64", "PCLinuxOS_64"),
    ("PCL.*OS.*32", "PCLinuxOS"),
    ("Mageia.*64", "Mageia_64"),
    ("Mageia.*32", "Mageia"),
    ("((Red)|(rhel)|(cen)).*64", "RedHat_64"),
    ("((Red)|(rhel)|(cen)).*32", "RedHat"),
    ("Tur.*64", "Turbolinux_64"),
    ("Tur.*32", "Turbolinux"),
    ("Lub.*64", "Lubuntu_64"),
    ("Lub.*32", "Lubuntu"),
    ("Xub.*64", "Xubuntu_64"),
    ("Xub.*32", "Xubuntu"),
    ("((Ub)|(Mint)).*64", "Ubuntu_64"),
    ("((Ub)|(Mint)).*32", "Ubuntu"),
    ("Xa.*64", "Xandros_64"),
    ("Xa.*32", "Xandros"),
    ("((Or)|(oel)|(^ol)).*64", "Oracle_64"),
    ("((Or)|(oel)|(^ol)).*32", "Oracle"),
    ("Knoppix", "Linux26"),
    ("Dsl", "Linux24"),
    ("((Lin)|(lnx)).*2.?2", "Linux22"),
    ("((Lin)|(lnx)).*2.?4.*64", "Linux24_64"),
    ("((Lin)|(lnx)).*2.?4.*32", "Linux24"),
    ("((((Lin)|(lnx)).*2.?6)|(LFS)).*64", "Linux26_64"),
    ("((((Lin)|(lnx)).*2.?6)|(LFS)).*32", "Linux26"),
    ("((Lin)|(lnx)).*64", "Linux26_64"),
    ("((Lin)|(lnx)).*32", "Linux26"),
    ("L4", "L4"),
    ("((Fr.*B)|(fbsd)).*64", "FreeBSD_64"),
    ("((Fr.*B)|(fbsd)).*32", "FreeBSD"),
    ("Op.*B.*64", "OpenBSD_64"),
    ("Op.*B.*32", "OpenBSD"),
    ("Ne.*B.*64", "NetBSD_64"),
    ("Ne.*B.*32", "NetBSD"),
    ("Net", "Netware"),
    ("Rocki", "JRockitVE"),
    ("bs[23]{0,1}-", "VBoxBS_64"),
    ("Ot", "Other"),
];

fn esiste(id: &str) -> Option<&'static TipoSo> {
    CATALOGO.iter().find(|t| t.id == id)
}

/// Su un computer ARM VirtualBox usa la variante ARM dello stesso tipo.
fn per_questo_computer(t: &'static TipoSo) -> &'static TipoSo {
    if cfg!(target_arch = "aarch64") && !t.arm {
        let base = t.id.trim_end_matches("_64");
        return esiste(&format!("{base}_arm64")).unwrap_or(t);
    }
    t
}

/// Sceglie il tipo dal nome della macchina come VirtualBox: se il nome non
/// dice «32» o «64» si aggiunge «64» (la versione a 64 bit è la proposta), poi
/// vale la prima regola della tabella che corrisponde.
pub fn dal_nome(nome: &str) -> Option<&'static TipoSo> {
    let mut n = nome.to_string();
    if !n.contains("32") && !n.contains("64") {
        n.push_str("64");
    }
    for (schema, id) in REGOLE_NOMI {
        if gtk::glib::Regex::match_simple(*schema, &n, gtk::glib::RegexCompileFlags::CASELESS, gtk::glib::RegexMatchFlags::empty()) {
            if let Some(t) = esiste(id) {
                return Some(per_questo_computer(t));
            }
        }
    }
    None
}

/// Indovina il sistema da un'immagine ISO (nome del file, etichetta o nome
/// dell'edizione di Windows): la tabella dei nomi di VirtualBox, più le
/// etichette dei DVD Microsoft che non dicono la versione.
pub fn indovina(testo: &str) -> Option<&'static TipoSo> {
    let t = testo.to_lowercase();
    if ["cccoma", "ccsa", "sserver"].iter().any(|p| t.contains(p)) {
        let id = if t.contains("sserver") { "Windows2022_64" } else { "Windows11_64" };
        return esiste(id).map(per_questo_computer);
    }
    if let Some(t) = da_nome_iso(&t) {
        return Some(per_questo_computer(t));
    }
    dal_nome(testo)
}

/// Versione e architettura dal nome del file ISO delle distribuzioni più
/// comuni ("debian-12.8.0-i386-netinst", "ubuntu-24.04.1-desktop-amd64"):
/// VirtualBox le ricava dal contenuto del disco, qui basta il nome.
fn da_nome_iso(t: &str) -> Option<&'static TipoSo> {
    let bit32 = ["i386", "i686", "x86_32", "32bit", "32-bit"].iter().any(|p| t.contains(p)) || (t.contains("x86") && !t.contains("x86_64") && !t.contains("x86-64"));
    let suffisso = if bit32 { "" } else { "_64" };
    let numero = |dopo: &str| -> Option<(u32, u32)> {
        let r = &t[t.find(dopo)? + dopo.len()..];
        let r = r.trim_start_matches(['-', '_', ' ']);
        let mut parti = r.split(|c: char| !c.is_ascii_digit());
        let a: u32 = parti.next()?.parse().ok()?;
        let b: u32 = parti.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        Some((a, b))
    };
    if t.contains("debian") {
        let (v, _) = numero("debian")?;
        return esiste(&format!("Debian{v}{suffisso}")).or_else(|| esiste(&format!("Debian{suffisso}")));
    }
    if t.contains("ubuntu") && !t.contains("lubuntu") && !t.contains("xubuntu") {
        let (a, b) = numero("ubuntu")?;
        let id = match (a, b) {
            (23, 10) => format!("Ubuntu231{suffisso}"),
            (a, 4) if a % 2 == 0 => format!("Ubuntu{a}_LTS{suffisso}"),
            (a, _) => format!("Ubuntu{a}{suffisso}"),
        };
        return esiste(&id).or_else(|| esiste(&format!("Ubuntu{suffisso}")));
    }
    None
}

/// Sistemi per cui Bisarca VM sa preparare l'installazione non presidiata
/// (autoinstall/cloud-init per Ubuntu, preseed per Debian, kickstart per Fedora
/// e Red Hat, autounattend.xml per Windows).
pub fn supporta_non_presidiata(id: &str) -> bool {
    crate::non_presidiata::Metodo::da_tipo(id).is_some()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn riconoscimento_da_nome_e_iso() {
        assert_eq!(indovina("Win11_24H2_Italian_x64.iso").unwrap().id, "Windows11_64");
        assert_eq!(indovina("CCCOMA_X64FRE_IT-IT_DV9").unwrap().id, "Windows11_64");
        assert_eq!(indovina("debian-12.8.0-amd64-netinst.iso").unwrap().id, "Debian12_64");
        assert_eq!(indovina("debian-12.8.0-i386-netinst.iso").unwrap().id, "Debian12");
        assert_eq!(indovina("ubuntu-24.04.1-desktop-amd64.iso").unwrap().id, "Ubuntu24_LTS_64");
        assert_eq!(indovina("ubuntu-18.04.6-desktop-i386.iso").unwrap().id, "Ubuntu18_LTS");
        assert_eq!(indovina("Fedora-Workstation-Live-x86_64-41").unwrap().id, "Fedora_64");
        assert_eq!(indovina("Il mio server di casa"), None);
    }

    /// Risultati letti sulla procedura «Nuova» di VirtualBox 7.2 scrivendo il nome.
    #[test]
    fn come_virtualbox_mentre_si_scrive_il_nome() {
        for (nome, id) in [
            ("Windows", "Windows10_64"),
            ("Windows 32", "Windows10"),
            ("ReactOS", "Windows2003"),
            ("Other", "Other"),
            ("Linux", "Linux26_64"),
            ("Mac OS X", "MacOS_64"),
            ("Solaris", "Solaris11_64"),
            ("Ubuntu", "Ubuntu_64"),
            ("Debian", "Debian_64"),
            ("Fedora", "Fedora_64"),
        ] {
            assert_eq!(dal_nome(nome).map(|t| t.id), Some(id), "{nome}");
        }
        // in VirtualBox la regola di Debian 8 a 32 bit è "debian.*8*32"
        // (zero o più 8): «Debian 32» porta a Debian 8, ed è così anche qui
        assert_eq!(dal_nome("Debian 32").unwrap().id, "Debian8");
        assert_eq!(dal_nome("Fedora 32").unwrap().id, "Fedora");
        assert_eq!(dal_nome("Ubuntu noble").unwrap().id, "Ubuntu24_LTS_64");
        assert_eq!(dal_nome("Windows 7 32").unwrap().id, "Windows7");
    }

    #[test]
    fn proposte_per_famiglia() {
        assert_eq!(predefinito("Microsoft Windows", "").unwrap().id, "Windows11_64");
        assert_eq!(predefinito("Linux", "").unwrap().id, "Oracle_64");
        assert_eq!(predefinito("BSD", "").unwrap().id, "FreeBSD_64");
        assert_eq!(predefinito("Solaris", "").unwrap().id, "Solaris_64");
        assert_eq!(predefinito("IBM OS/2", "").unwrap().id, "OS21x");
        assert_eq!(predefinito("Mac OS X", "").unwrap().id, "MacOS_64");
        assert_eq!(predefinito("Other", "").unwrap().id, "Other_64");
        assert_eq!(cerca("Alpine_64").id, "Linux_64");
    }

    #[test]
    fn id_unici_e_ricerca() {
        for (i, a) in CATALOGO.iter().enumerate() {
            for b in &CATALOGO[i + 1..] {
                assert_ne!(a.id, b.id);
            }
            assert!(FAMIGLIE.contains(&a.famiglia), "{}", a.id);
        }
        assert_eq!(CATALOGO.len(), 228);
        assert_eq!(CATALOGO.iter().filter(|t| visibile(t)).count(), 196);
        // ogni regola dei nomi porta a un tipo che esiste (tranne Debian 13 a
        // 32 bit, che VirtualBox nomina ma non ha)
        for (_, id) in REGOLE_NOMI {
            assert!(esiste(id).is_some() || *id == "Debian13", "{id}");
        }
        assert_eq!(cerca("ubuntu_64").descrizione, "Ubuntu (64-bit)");
        assert_eq!(cerca("inesistente").id, "Other_64");
    }
}
