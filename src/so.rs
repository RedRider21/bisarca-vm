// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Catalogo dei sistemi operativi ospiti.
//!
//! Gli identificativi (`id`) sono gli stessi usati da VirtualBox nei file .vbox
//! (attributo `OSType`), così l'importazione delle VM esistenti è diretta.

#[derive(Debug, PartialEq)]
pub struct TipoSo {
    pub id: &'static str,
    /// "Linux", "Microsoft Windows", "BSD", "Altro"
    pub famiglia: &'static str,
    /// Distribuzione (solo Linux/BSD); vuota per Windows e Altro.
    pub distribuzione: &'static str,
    /// Testo mostrato all'utente, es. "Ubuntu (64-bit)".
    pub descrizione: &'static str,
    pub icona: &'static str,
    pub bit64: bool,
    pub ram_mb: u32,
    pub disco_gb: u32,
    pub efi: bool,
    pub tpm: bool,
}

const fn so(
    id: &'static str,
    famiglia: &'static str,
    distribuzione: &'static str,
    descrizione: &'static str,
    icona: &'static str,
    ram_mb: u32,
    disco_gb: u32,
    efi: bool,
    tpm: bool,
) -> TipoSo {
    TipoSo { id, famiglia, distribuzione, descrizione, icona, bit64: true, ram_mb, disco_gb, efi, tpm }
}

pub const FAMIGLIE: [&str; 4] = ["Linux", "Microsoft Windows", "BSD", "Altro"];

pub static CATALOGO: &[TipoSo] = &[
    // --- Linux ---
    so("Ubuntu_64", "Linux", "Ubuntu", "Ubuntu (64-bit)", "os-ubuntu", 4096, 25, false, false),
    so("Debian_64", "Linux", "Debian", "Debian (64-bit)", "os-debian", 2048, 20, false, false),
    so("Fedora_64", "Linux", "Fedora", "Fedora (64-bit)", "os-fedora", 4096, 25, false, false),
    so("ArchLinux_64", "Linux", "Arch Linux", "Arch Linux (64-bit)", "os-arch", 2048, 20, false, false),
    so("OpenSUSE_64", "Linux", "openSUSE", "openSUSE (64-bit)", "os-opensuse", 2048, 20, false, false),
    so("RedHat_64", "Linux", "Red Hat", "Red Hat (64-bit)", "os-linux", 4096, 25, false, false),
    so("Gentoo_64", "Linux", "Gentoo", "Gentoo (64-bit)", "os-linux", 2048, 20, false, false),
    so("Alpine_64", "Linux", "Alpine", "Alpine Linux (64-bit)", "os-alpine", 1024, 8, false, false),
    so("Linux26_64", "Linux", "Altro Linux", "Linux 2.6 / 3.x / 4.x / 5.x (64-bit)", "os-linux", 1024, 8, false, false),
    so("Linux_64", "Linux", "Altro Linux", "Other Linux (64-bit)", "os-linux", 1024, 8, false, false),
    // --- Windows ---
    so("Windows11_64", "Microsoft Windows", "", "Windows 11 (64-bit)", "os-windows11", 4096, 80, true, true),
    so("Windows10_64", "Microsoft Windows", "", "Windows 10 (64-bit)", "os-windows10", 2048, 50, false, false),
    so("Windows81_64", "Microsoft Windows", "", "Windows 8.1 (64-bit)", "os-windows", 2048, 32, false, false),
    so("Windows7_64", "Microsoft Windows", "", "Windows 7 (64-bit)", "os-windows", 2048, 32, false, false),
    so("Windows2022_64", "Microsoft Windows", "", "Windows Server 2022 (64-bit)", "os-windows", 4096, 50, true, true),
    so("Windows2019_64", "Microsoft Windows", "", "Windows Server 2019 (64-bit)", "os-windows", 2048, 50, false, false),
    // --- BSD ---
    so("FreeBSD_64", "BSD", "FreeBSD", "FreeBSD (64-bit)", "os-bsd", 2048, 16, false, false),
    so("OpenBSD_64", "BSD", "OpenBSD", "OpenBSD (64-bit)", "os-bsd", 1024, 16, false, false),
    so("NetBSD_64", "BSD", "NetBSD", "NetBSD (64-bit)", "os-bsd", 1024, 16, false, false),
    // --- Altro ---
    so("Other_64", "Altro", "", "Other/Unknown (64-bit)", "os-altro", 1024, 8, false, false),
    TipoSo {
        id: "Other",
        famiglia: "Altro",
        distribuzione: "",
        descrizione: "Other/Unknown",
        icona: "os-altro32",
        bit64: false,
        ram_mb: 512,
        disco_gb: 4,
        efi: false,
        tpm: false,
    },
    TipoSo {
        id: "DOS",
        famiglia: "Altro",
        distribuzione: "",
        descrizione: "DOS",
        icona: "os-altro32",
        bit64: false,
        ram_mb: 32,
        disco_gb: 1,
        efi: false,
        tpm: false,
    },
];

/// Restituisce il tipo di SO con quell'identificativo, o "Other/Unknown (64-bit)".
pub fn cerca(id: &str) -> &'static TipoSo {
    CATALOGO
        .iter()
        .find(|t| t.id.eq_ignore_ascii_case(id))
        .unwrap_or_else(|| CATALOGO.iter().find(|t| t.id == "Other_64").unwrap())
}

/// Indovina il sistema da un testo libero: il nome della VM, il nome del file
/// ISO o la sua etichetta di volume. Come VirtualBox, che sceglie il tipo
/// mentre si scrive il nome ("Ubuntu" → Ubuntu 64-bit).
pub fn indovina(testo: &str) -> Option<&'static TipoSo> {
    let t = testo.to_lowercase().replace(['_', '-', '.'], " ");
    let ha = |parole: &[&str]| parole.iter().any(|p| t.contains(p));
    let id = if ha(&["windows 11", "win11", "win 11"]) {
        "Windows11_64"
    } else if ha(&["windows 10", "win10", "win 10"]) {
        "Windows10_64"
    } else if ha(&["windows 8", "win8", "win 8"]) {
        "Windows81_64"
    } else if ha(&["windows 7", "win7", "win 7"]) {
        "Windows7_64"
    } else if ha(&["server 2022", "2022 server", "sserver2022"]) {
        "Windows2022_64"
    } else if ha(&["server 2019", "2019 server"]) {
        "Windows2019_64"
    } else if ha(&["cccoma", "ccsa", "windows", "win server"]) {
        // etichetta dei DVD Microsoft: non dice la versione, si propone l'ultima
        "Windows11_64"
    } else if ha(&["ubuntu", "kubuntu", "xubuntu", "lubuntu", "mint", "pop os", "elementary", "zorin"]) {
        "Ubuntu_64"
    } else if ha(&["debian", "kali", "mx linux", "devuan", "parrot"]) {
        "Debian_64"
    } else if ha(&["fedora"]) {
        "Fedora_64"
    } else if ha(&["arch", "manjaro", "endeavour"]) {
        "ArchLinux_64"
    } else if ha(&["opensuse", "suse", "tumbleweed", "leap"]) {
        "OpenSUSE_64"
    } else if ha(&["red hat", "redhat", "rhel", "rocky", "alma", "centos", "oracle linux"]) {
        "RedHat_64"
    } else if ha(&["gentoo"]) {
        "Gentoo_64"
    } else if ha(&["alpine", "nexussec"]) {
        "Alpine_64"
    } else if ha(&["freebsd"]) {
        "FreeBSD_64"
    } else if ha(&["openbsd"]) {
        "OpenBSD_64"
    } else if ha(&["netbsd"]) {
        "NetBSD_64"
    } else if ha(&["freedos", "msdos", "ms dos"]) {
        "DOS"
    } else if ha(&["linux"]) {
        "Linux_64"
    } else {
        return None;
    };
    Some(cerca(id))
}

/// Sistemi per cui Bisarca VM sa preparare l'installazione non presidiata
/// (autoinstall/cloud-init per Ubuntu, preseed per Debian, kickstart per Fedora
/// e Red Hat, autounattend.xml per Windows).
pub fn supporta_non_presidiata(id: &str) -> bool {
    matches!(
        id,
        "Ubuntu_64" | "Debian_64" | "Fedora_64" | "RedHat_64" | "Windows11_64" | "Windows10_64" | "Windows2022_64" | "Windows2019_64"
    )
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn riconoscimento_da_nome_e_iso() {
        assert_eq!(indovina("ubuntu-24.04.1-desktop-amd64.iso").unwrap().id, "Ubuntu_64");
        assert_eq!(indovina("Win11_24H2_Italian_x64.iso").unwrap().id, "Windows11_64");
        assert_eq!(indovina("CCCOMA_X64FRE_IT-IT_DV9").unwrap().id, "Windows11_64");
        assert_eq!(indovina("debian-12.8.0-amd64-netinst.iso").unwrap().id, "Debian_64");
        assert_eq!(indovina("Fedora-Workstation-Live-x86_64-41").unwrap().id, "Fedora_64");
        assert_eq!(indovina("Il mio server di casa"), None);
    }

    #[test]
    fn id_unici_e_ricerca() {
        for (i, a) in CATALOGO.iter().enumerate() {
            for b in &CATALOGO[i + 1..] {
                assert_ne!(a.id, b.id);
            }
            assert!(FAMIGLIE.contains(&a.famiglia), "{}", a.id);
        }
        assert_eq!(cerca("ubuntu_64").descrizione, "Ubuntu (64-bit)");
        assert_eq!(cerca("inesistente").id, "Other_64");
    }
}
