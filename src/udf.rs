// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Lettura dei file da un disco UDF (ECMA-167 / OSTA UDF 1.02–2.60): le ISO di
//! installazione di Windows 10 e 11 hanno i file solo in UDF (l'albero ISO 9660
//! contiene appena un README). Serve per leggere `sources/lang.ini` e l'elenco
//! delle edizioni dentro `sources/install.wim`.
//!
//! Si gestiscono le partizioni di tipo 1 (quelle dei CD/DVD normali), le voci
//! File Entry ed Extended File Entry, le allocazioni short_ad, long_ad e i dati
//! incorporati. Sola lettura.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

const SETTORE: u64 = 2048;

fn le16(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn le32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn le64(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

fn errore(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("UDF: {m}"))
}

/// Dove stanno i dati di un file.
#[derive(Debug, Clone)]
pub enum Dati {
    /// (byte di inizio nel disco, lunghezza)
    Estensioni(Vec<(u64, u64)>),
    Incorporati(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct Voce {
    pub nome: String,
    pub cartella: bool,
    pub lunghezza: u64,
    pub dati: Dati,
}

pub struct Udf {
    /// Primo settore della partizione.
    partizione: u64,
    blocco: u64,
    radice: Voce,
}

impl Udf {
    /// C'è un riconoscimento «NSR02»/«NSR03» nei settori 16..? (disco UDF)
    pub fn presente(f: &mut File) -> bool {
        let mut d = [0u8; 8];
        for s in 16..32u64 {
            if f.seek(SeekFrom::Start(s * SETTORE)).is_err() || f.read_exact(&mut d).is_err() {
                return false;
            }
            if &d[1..6] == b"NSR02" || &d[1..6] == b"NSR03" {
                return true;
            }
        }
        false
    }

    fn settore(f: &mut File, n: u64) -> io::Result<Vec<u8>> {
        let mut b = vec![0u8; SETTORE as usize];
        f.seek(SeekFrom::Start(n * SETTORE))?;
        f.read_exact(&mut b)?;
        Ok(b)
    }

    pub fn apri(f: &mut File) -> io::Result<Udf> {
        // Anchor Volume Descriptor Pointer al settore 256
        let avdp = Self::settore(f, 256)?;
        if le16(&avdp, 0) != 2 {
            return Err(errore("manca l'ancora al settore 256"));
        }
        let (vds_len, vds_pos) = (le32(&avdp, 16) as u64, le32(&avdp, 20) as u64);
        let mut partizione = None;
        let mut fsd = None;
        let mut blocco = SETTORE;
        for i in 0..(vds_len / SETTORE).max(1) {
            let d = Self::settore(f, vds_pos + i)?;
            match le16(&d, 0) {
                5 => partizione = Some(le32(&d, 188) as u64),
                6 => {
                    blocco = le32(&d, 212) as u64;
                    fsd = Some(le32(&d, 252) as u64);
                }
                8 => break,
                _ => {}
            }
        }
        let (Some(partizione), Some(fsd)) = (partizione, fsd) else {
            return Err(errore("descrittori di partizione o di volume mancanti"));
        };
        if blocco != SETTORE {
            return Err(errore("blocchi diversi da 2048 byte non gestiti"));
        }
        let mut u = Udf { partizione, blocco, radice: Voce { nome: String::new(), cartella: true, lunghezza: 0, dati: Dati::Incorporati(vec![]) } };
        let d = Self::settore(f, partizione + fsd)?;
        if le16(&d, 0) != 256 {
            return Err(errore("File Set Descriptor non trovato"));
        }
        // long_ad della cartella radice
        u.radice = u.voce(f, le32(&d, 404) as u64, String::new())?;
        Ok(u)
    }

    /// Legge una File Entry (261) o Extended File Entry (266) al blocco `lbn`.
    fn voce(&self, f: &mut File, lbn: u64, nome: String) -> io::Result<Voce> {
        let d = Self::settore(f, self.partizione + lbn)?;
        let (tag, tipo_file, flag) = (le16(&d, 0), d[16 + 11], le16(&d, 16 + 18));
        let (lunghezza, l_ea, l_ad, inizio) = match tag {
            261 => (le64(&d, 56), le32(&d, 168) as usize, le32(&d, 172) as usize, 176),
            266 => (le64(&d, 56), le32(&d, 208) as usize, le32(&d, 212) as usize, 216),
            _ => return Err(errore(&format!("voce inattesa (tag {tag}) per {nome}"))),
        };
        let a = inizio + l_ea;
        if a + l_ad > d.len() {
            return Err(errore("descrittori di allocazione troppo lunghi"));
        }
        let ad = &d[a..a + l_ad];
        let dati = match flag & 7 {
            3 => Dati::Incorporati(ad[..(lunghezza as usize).min(ad.len())].to_vec()),
            t @ (0 | 1) => {
                let passo = if t == 0 { 8 } else { 16 };
                let mut estensioni = Vec::new();
                for c in ad.chunks(passo).filter(|c| c.len() == passo) {
                    let len = (le32(c, 0) & 0x3fff_ffff) as u64;
                    if len == 0 {
                        break;
                    }
                    // tipo 3 = continuazione dei descrittori: non serve per i file di un DVD
                    if le32(c, 0) >> 30 == 3 {
                        return Err(errore("estensioni a catena non gestite"));
                    }
                    estensioni.push(((self.partizione + le32(c, 4) as u64) * self.blocco, len));
                }
                Dati::Estensioni(estensioni)
            }
            _ => return Err(errore("tipo di allocazione non gestito")),
        };
        Ok(Voce { nome, cartella: tipo_file == 4, lunghezza, dati })
    }

    /// Legge `len` byte di un file a partire da `da`.
    pub fn leggi_parte(&self, f: &mut File, v: &Voce, da: u64, len: u64) -> io::Result<Vec<u8>> {
        let fine = (da + len).min(v.lunghezza);
        let mut out = Vec::with_capacity((fine.saturating_sub(da)) as usize);
        match &v.dati {
            Dati::Incorporati(b) => out.extend_from_slice(&b[(da as usize).min(b.len())..(fine as usize).min(b.len())]),
            Dati::Estensioni(e) => {
                let mut pos = 0u64;
                for (inizio, l) in e {
                    let (a, b) = (pos, pos + l);
                    if b > da && a < fine {
                        let da_qui = da.max(a) - a;
                        let fino = fine.min(b) - a;
                        f.seek(SeekFrom::Start(inizio + da_qui))?;
                        let mut buf = vec![0u8; (fino - da_qui) as usize];
                        f.read_exact(&mut buf)?;
                        out.extend(buf);
                    }
                    pos = b;
                }
            }
        }
        Ok(out)
    }

    fn cartella(&self, f: &mut File, c: &Voce) -> io::Result<Vec<Voce>> {
        let dati = self.leggi_parte(f, c, 0, c.lunghezza)?;
        let mut voci = Vec::new();
        let mut i = 0;
        while i + 38 <= dati.len() {
            if le16(&dati, i) != 257 {
                break;
            }
            let caratt = dati[i + 18];
            let l_fi = dati[i + 19] as usize;
            let icb = le32(&dati, i + 24) as u64;
            let l_iu = le16(&dati, i + 36) as usize;
            let n = &dati[i + 38 + l_iu..(i + 38 + l_iu + l_fi).min(dati.len())];
            // padre (bit 3) e cancellati (bit 2) si saltano
            if caratt & 0x0c == 0 && !n.is_empty() {
                let nome = match n[0] {
                    16 => String::from_utf16_lossy(&n[1..].chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
                    _ => String::from_utf8_lossy(&n[1..]).into_owned(),
                };
                voci.push(self.voce(f, icb, nome)?);
            }
            i += (38 + l_iu + l_fi).div_ceil(4) * 4;
        }
        Ok(voci)
    }

    pub fn trova(&self, f: &mut File, percorso: &str) -> io::Result<Voce> {
        let mut attuale = self.radice.clone();
        for parte in percorso.split(['/', '\\']).filter(|p| !p.is_empty()) {
            if !attuale.cartella {
                return Err(io::Error::new(io::ErrorKind::NotFound, format!("{percorso} non c'è nell'immagine")));
            }
            attuale = self
                .cartella(f, &attuale)?
                .into_iter()
                .find(|v| v.nome.eq_ignore_ascii_case(parte))
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{percorso} non c'è nell'immagine")))?;
        }
        Ok(attuale)
    }
}
