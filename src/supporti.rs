// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! File dei supporti (dischi virtuali, immagini ISO e floppy): formato e
//! dimensioni, letti con `qemu-img info` quando è disponibile.

use std::path::Path;
use std::process::Command;

pub struct InfoSupporto {
    /// "VDI", "VMDK", "VHD", "QCOW2", "RAW", "ISO", ...
    pub formato: String,
    pub dimensione_virtuale: u64,
    pub dimensione_effettiva: u64,
    /// "Allocato dinamicamente" / "Dimensione fissa" (quando si sa).
    pub allocazione: Option<String>,
}

/// Formato dedotto dall'estensione del file.
pub fn formato_da_estensione(p: &Path) -> String {
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("vdi") => "VDI",
        Some("vmdk") => "VMDK",
        Some("vhd") | Some("vhdx") => "VHD",
        Some("qcow2") | Some("qcow") => "QCOW2",
        Some("iso") => "ISO",
        Some("img") | Some("ima") | Some("flp") => "RAW",
        _ => "RAW",
    }
    .to_string()
}

/// Nome dell'eseguibile qemu-img (su Windows accanto a quello di QEMU).
pub fn qemu_img() -> &'static str {
    if cfg!(windows) {
        "qemu-img.exe"
    } else {
        "qemu-img"
    }
}

/// Formati proposti alla creazione di un disco: (etichetta, formato per qemu-img, estensione).
pub const FORMATI_DISCO: [(&str, &str, &str); 5] = [
    ("QCOW2 (QEMU Copy-On-Write v2)", "qcow2", "qcow2"),
    ("VDI (VirtualBox Disk Image)", "vdi", "vdi"),
    ("VHD (Virtual Hard Disk)", "vpc", "vhd"),
    ("VMDK (Virtual Machine Disk)", "vmdk", "vmdk"),
    ("RAW (immagine grezza)", "raw", "img"),
];

/// Argomenti di `qemu-img create` per un nuovo disco.
pub fn argomenti_crea(percorso: &Path, formato: &str, byte: u64, prealloca: bool, dividi: bool) -> Vec<String> {
    let mut a = vec!["create".to_string(), "-q".into(), "-f".into(), formato.into()];
    let mut opzioni: Vec<String> = Vec::new();
    if prealloca {
        opzioni.push(
            match formato {
                "qcow2" | "raw" => "preallocation=falloc",
                "vdi" => "static=on",
                "vpc" => "subformat=fixed",
                _ => "subformat=monolithicFlat",
            }
            .into(),
        );
    } else if formato == "vmdk" && dividi {
        opzioni.push("subformat=twoGbMaxExtentSparse".into());
    }
    if !opzioni.is_empty() {
        a.push("-o".into());
        a.push(opzioni.join(","));
    }
    a.push(percorso.to_string_lossy().into_owned());
    a.push(byte.to_string());
    a
}

/// Crea un disco virtuale con qemu-img (bloccante: va chiamata fuori dal thread grafico).
pub fn crea_disco(percorso: &Path, formato: &str, byte: u64, prealloca: bool, dividi: bool) -> Result<(), String> {
    if let Some(dir) = percorso.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let o = Command::new(qemu_img())
        .args(argomenti_crea(percorso, formato, byte, prealloca, dividi))
        .output()
        .map_err(|e| format!("{} non trovato: {e}", qemu_img()))?;
    if o.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
    }
}

/// Etichetta di volume di un'immagine ISO 9660 (es. "Ubuntu 24.04 LTS amd64"),
/// letta dal descrittore primario a 32 KiB dall'inizio del file.
pub fn etichetta_iso(p: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p).ok()?;
    f.seek(SeekFrom::Start(0x8000)).ok()?;
    let mut b = [0u8; 72];
    f.read_exact(&mut b).ok()?;
    if b[0] != 1 || &b[1..6] != b"CD001" {
        return None;
    }
    let s = String::from_utf8_lossy(&b[40..72]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn info(p: &Path) -> InfoSupporto {
    let effettiva = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let mut info = InfoSupporto {
        formato: formato_da_estensione(p),
        dimensione_virtuale: effettiva,
        dimensione_effettiva: effettiva,
        allocazione: None,
    };
    if info.formato == "ISO" {
        return info;
    }
    let uscita = Command::new(qemu_img()).args(["info", "--output=json", "-U"]).arg(p).output();
    if let Ok(o) = uscita {
        if o.status.success() {
            if let Ok(j) = serde_json::from_slice::<serde_json::Value>(&o.stdout) {
                if let Some(f) = j.get("format").and_then(|v| v.as_str()) {
                    info.formato = match f {
                        "vpc" => "VHD".to_string(),
                        altro => altro.to_uppercase(),
                    };
                }
                if let Some(v) = j.get("virtual-size").and_then(|v| v.as_u64()) {
                    info.dimensione_virtuale = v;
                }
                if let Some(v) = j.get("actual-size").and_then(|v| v.as_u64()) {
                    info.dimensione_effettiva = v;
                }
                info.allocazione = Some(if info.dimensione_effettiva + 1024 * 1024 < info.dimensione_virtuale {
                    "Allocato dinamicamente".into()
                } else {
                    "Dimensione fissa".into()
                });
            }
        }
    }
    info
}

/// Formato del file per qemu-img ("qcow2", "vdi", "vpc", "vmdk", "raw").
pub fn formato_qemu(p: &Path) -> String {
    let uscita = Command::new(qemu_img()).args(["info", "--output=json", "-U"]).arg(p).output();
    if let Ok(o) = uscita {
        if let Ok(j) = serde_json::from_slice::<serde_json::Value>(&o.stdout) {
            if let Some(f) = j.get("format").and_then(|v| v.as_str()) {
                return f.to_string();
            }
        }
    }
    match formato_da_estensione(p).as_str() {
        "VHD" => "vpc".into(),
        f => f.to_lowercase(),
    }
}

/// File di base da cui dipende un disco differenziale (il disco escluso), dal
/// più vicino al più lontano. Vuoto per un disco senza base.
pub fn catena(p: &Path) -> Vec<std::path::PathBuf> {
    let uscita = Command::new(qemu_img()).args(["info", "--output=json", "-U", "--backing-chain"]).arg(p).output();
    let Ok(o) = uscita else { return Vec::new() };
    let Ok(j) = serde_json::from_slice::<serde_json::Value>(&o.stdout) else { return Vec::new() };
    j.as_array()
        .map(|v| v.iter().skip(1).filter_map(|x| x.get("filename").and_then(|f| f.as_str())).map(std::path::PathBuf::from).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn argomenti_qemu_img() {
        let p = Path::new("/x/d.qcow2");
        assert_eq!(argomenti_crea(p, "qcow2", 1024, false, false), ["create", "-q", "-f", "qcow2", "/x/d.qcow2", "1024"]);
        let a = argomenti_crea(p, "vmdk", 1024, false, true);
        assert!(a.contains(&"subformat=twoGbMaxExtentSparse".to_string()));
        let a = argomenti_crea(p, "vdi", 1024, true, false);
        assert!(a.contains(&"static=on".to_string()));
    }

    #[test]
    fn etichetta_di_una_iso_finta() {
        let dir = std::env::temp_dir().join(format!("bisarca-iso-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("prova.iso");
        let mut dati = vec![0u8; 0x8000 + 2048];
        dati[0x8000] = 1;
        dati[0x8001..0x8006].copy_from_slice(b"CD001");
        let nome = b"Ubuntu 24.04 LTS amd64          ";
        dati[0x8000 + 40..0x8000 + 72].copy_from_slice(nome);
        std::fs::write(&p, dati).unwrap();
        assert_eq!(etichetta_iso(&p).as_deref(), Some("Ubuntu 24.04 LTS amd64"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn estensioni() {
        assert_eq!(formato_da_estensione(Path::new("a/b.VDI")), "VDI");
        assert_eq!(formato_da_estensione(Path::new("x.iso")), "ISO");
        assert_eq!(formato_da_estensione(Path::new("x.qcow2")), "QCOW2");
    }
}
