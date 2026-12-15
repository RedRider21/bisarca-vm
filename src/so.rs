// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Catalogo dei sistemi operativi ospiti.
//!
//! Gli identificativi (`id`) sono gli stessi usati da VirtualBox nei file .vbox
//! (attributo `OSType`), così l'importazione delle VM esistenti è diretta.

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

#[cfg(test)]
mod test {
    use super::*;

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
