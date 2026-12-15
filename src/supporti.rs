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

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn estensioni() {
        assert_eq!(formato_da_estensione(Path::new("a/b.VDI")), "VDI");
        assert_eq!(formato_da_estensione(Path::new("x.iso")), "ISO");
        assert_eq!(formato_da_estensione(Path::new("x.qcow2")), "QCOW2");
    }
}
