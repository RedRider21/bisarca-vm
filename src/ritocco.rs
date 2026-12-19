// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! «ISO ritoccata»: un disco qcow2 che ha come base la ISO originale (intatta)
//! e contiene solo i file sostituiti, per esempio il grub.cfg con le opzioni
//! dell'installazione non presidiata.
//!
//! VirtualBox fa lo stesso costruendo una ISO ausiliaria: così l'ospite si
//! avvia con il proprio bootloader firmato e l'installazione funziona anche con
//! Secure Boot attivo (il caricamento diretto del kernel di QEMU non è firmato).
//! Qui non si copia la ISO: i file nuovi vanno in fondo all'immagine e si
//! cambiano solo i loro record nelle cartelle (albero principale e Joliet).

use crate::iso9660::Iso;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;

const SETTORE: u64 = 2048;

fn ambo32(n: u32) -> [u8; 8] {
    let mut b = [0u8; 8];
    b[..4].copy_from_slice(&n.to_le_bytes());
    b[4..].copy_from_slice(&n.to_be_bytes());
    b
}

fn qemu_io() -> &'static str {
    if cfg!(windows) {
        "qemu-io.exe"
    } else {
        "qemu-io"
    }
}

/// Le scritture da fare sopra la ISO: (byte, contenuto) e nuova dimensione in settori.
pub fn scritture(iso: &Path, sostituzioni: &[(&str, &[u8])]) -> Result<(Vec<(u64, Vec<u8>)>, u32), String> {
    let mut i = Iso::apri(iso).map_err(|e| e.to_string())?;
    let lung_file = fs::metadata(iso).map_err(|e| e.to_string())?.len();
    let mut prossimo = (i.settori().unwrap_or(0) as u64).max(lung_file.div_ceil(SETTORE)) as u32;
    let mut w = Vec::new();
    for (percorso, dati) in sostituzioni {
        let record = i.record_di(percorso);
        if record.is_empty() {
            return Err(format!("{percorso} non c'è nella ISO"));
        }
        let settore = prossimo;
        prossimo += (dati.len() as u64).div_ceil(SETTORE).max(1) as u32;
        let mut pieno = dati.to_vec();
        pieno.resize(((dati.len() as u64).div_ceil(SETTORE).max(1) * SETTORE) as usize, 0);
        w.push((settore as u64 * SETTORE, pieno));
        for (r, _, _) in record {
            w.push((r + 2, ambo32(settore).to_vec()));
            w.push((r + 10, ambo32(dati.len() as u32).to_vec()));
        }
    }
    // dimensione del volume nei descrittori (principale e supplementari)
    let mut f = fs::File::open(iso).map_err(|e| e.to_string())?;
    let mut d = [0u8; 7];
    for s in 16..64u64 {
        if f.seek(SeekFrom::Start(s * SETTORE)).is_err() || f.read_exact(&mut d).is_err() || &d[1..6] != b"CD001" || d[0] == 255 {
            break;
        }
        if d[0] == 1 || d[0] == 2 {
            w.push((s * SETTORE + 80, ambo32(prossimo).to_vec()));
        }
    }
    Ok((w, prossimo))
}

/// Crea `dest` (qcow2 sopra `iso`) con i file sostituiti.
pub fn crea(iso: &Path, dest: &Path, sostituzioni: &[(&str, &[u8])]) -> Result<(), String> {
    let (scritture, settori) = scritture(iso, sostituzioni)?;
    let _ = fs::remove_file(dest);
    let base = fs::canonicalize(iso).map_err(|e| e.to_string())?;
    let esito = Command::new(crate::supporti::qemu_img())
        .args(["create", "-q", "-f", "qcow2", "-F", "raw", "-b"])
        .arg(&base)
        .arg(dest)
        .arg((settori as u64 * SETTORE).to_string())
        .output()
        .map_err(|e| format!("qemu-img: {e}"))?;
    if !esito.status.success() {
        return Err(format!("qemu-img: {}", String::from_utf8_lossy(&esito.stderr).trim()));
    }
    let pezzo = dest.with_extension("pezzo");
    let mut cmd = Command::new(qemu_io());
    cmd.args(["-f", "qcow2"]);
    // un solo qemu-io per tutte le scritture: ogni pezzo in un file a parte
    let mut pezzi = Vec::new();
    for (n, (off, dati)) in scritture.iter().enumerate() {
        let p = pezzo.with_extension(format!("pezzo{n}"));
        fs::write(&p, dati).map_err(|e| e.to_string())?;
        cmd.arg("-c").arg(format!("write -q -s {} {off} {}", p.to_string_lossy(), dati.len()));
        pezzi.push(p);
    }
    let esito = cmd.arg(dest).output();
    for p in &pezzi {
        let _ = fs::remove_file(p);
    }
    let esito = esito.map_err(|e| format!("qemu-io: {e}"))?;
    let errori = String::from_utf8_lossy(&esito.stderr).trim().to_string() + String::from_utf8_lossy(&esito.stdout).trim();
    if !esito.status.success() || !errori.is_empty() {
        return Err(format!("qemu-io: {errori}"));
    }
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    /// La ISO ritoccata, letta come la legge l'ospite, ha il file nuovo
    /// (più lungo dell'originale) in tutti e due gli alberi; il resto è intatto.
    #[test]
    fn sostituisce_un_file_dentro_la_iso() {
        let Ok(gen) = which("genisoimage") else { return };
        if which("qemu-io").is_err() || which("qemu-img").is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("bisarca-ritocco-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("albero/boot/grub")).unwrap();
        fs::write(dir.join("albero/boot/grub/grub.cfg"), "menuentry vecchio {}\n").unwrap();
        fs::write(dir.join("albero/altro.txt"), "intatto").unwrap();
        let iso = dir.join("orig.iso");
        assert!(Command::new(gen).args(["-quiet", "-R", "-J", "-V", "PROVA", "-o"]).arg(&iso).arg(dir.join("albero")).status().unwrap().success());
        let prima = fs::read(&iso).unwrap();
        let nuovo = "menuentry nuovo {\n".to_string() + &"# riga lunga\n".repeat(400) + "}\n";
        let ov = dir.join("rit.qcow2");
        crea(&iso, &ov, &[("boot/grub/grub.cfg", nuovo.as_bytes())]).unwrap();
        assert_eq!(fs::read(&iso).unwrap(), prima, "la ISO originale è cambiata");
        // si legge lo strato come lo legge QEMU
        let raw = dir.join("letto.iso");
        assert!(Command::new("qemu-img").args(["convert", "-O", "raw"]).arg(&ov).arg(&raw).status().unwrap().success());
        let mut l = Iso::apri(&raw).unwrap();
        assert_eq!(l.leggi("boot/grub/grub.cfg").unwrap(), nuovo.as_bytes());
        assert_eq!(l.leggi("altro.txt").unwrap(), b"intatto");
        assert_eq!(l.record_di("boot/grub/grub.cfg").len(), 2);
        // e anche un lettore indipendente (isoinfo) vede il file nuovo in entrambi gli alberi
        if which("isoinfo").is_ok() {
            for opz in [&["-R"][..], &["-J"][..]] {
                let o = Command::new("isoinfo").args(opz).args(["-x", "/boot/grub/grub.cfg", "-i"]).arg(&raw).output().unwrap();
                assert_eq!(String::from_utf8_lossy(&o.stdout), nuovo, "{opz:?}");
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    fn which(p: &str) -> Result<std::path::PathBuf, ()> {
        std::env::var_os("PATH")
            .and_then(|v| std::env::split_paths(&v).map(|d| d.join(p)).find(|f| f.is_file()))
            .ok_or(())
    }
}
