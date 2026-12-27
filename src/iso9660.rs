// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Lettura dei file da un'immagine ISO 9660 (CD/DVD di installazione), senza
//! programmi esterni: serve all'installazione non presidiata per prendere
//! kernel e initrd di Linux e la lingua delle ISO di Windows. Funziona anche
//! su Windows, dove non ci sono 7z o isoinfo.
//!
//! Si usa l'albero principale (nomi ISO 9660, confrontati senza maiuscole, senza
//! «;1» e senza il punto finale) con i nomi Rock Ridge (`NM`) quando ci sono.
//! Le ISO di Windows hanno soltanto UDF accanto a un albero ISO 9660 minimo:
//! per quelle si legge l'albero Joliet, che c'è sempre.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

pub const SETTORE: u64 = 2048;

/// Un elemento di una cartella dell'ISO.
#[derive(Debug, Clone)]
struct Voce {
    nome: String,
    settore: u32,
    lunghezza: u32,
    cartella: bool,
    /// Byte del record nella ISO (per ritoccarlo).
    record: u64,
}

pub struct Iso {
    f: File,
    /// Cartella radice: (settore, lunghezza, joliet).
    radice: (u32, u32, bool),
    /// Albero UDF (ISO di Windows), se c'è.
    udf: Option<crate::udf::Udf>,
    /// Radici di tutti gli alberi ISO 9660 (principale e Joliet).
    alberi: Vec<(u32, u32, bool)>,
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Nome confrontabile: minuscolo, senza versione «;1» e senza punto finale.
fn normalizza(n: &str) -> String {
    let n = n.split(';').next().unwrap_or("");
    n.trim_end_matches('.').to_lowercase()
}

/// Nome Rock Ridge (voce di sistema «NM») dall'area di sistema di un record.
fn nome_rock_ridge(area: &[u8]) -> Option<String> {
    let mut i = 0;
    let mut nome = Vec::new();
    while i + 4 <= area.len() {
        let (sig, len) = (&area[i..i + 2], area[i + 2] as usize);
        if len < 4 || i + len > area.len() {
            break;
        }
        if sig == b"NM" && len > 5 {
            nome.extend_from_slice(&area[i + 5..i + len]);
        }
        i += len;
    }
    if nome.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(&nome).into_owned())
    }
}

impl Iso {
    pub fn apri(percorso: &Path) -> io::Result<Iso> {
        let mut f = File::open(percorso)?;
        let mut primaria = None;
        let mut joliet = None;
        let mut d = [0u8; SETTORE as usize];
        for settore in 16..64u64 {
            f.seek(SeekFrom::Start(settore * SETTORE))?;
            if f.read_exact(&mut d).is_err() || &d[1..6] != b"CD001" {
                break;
            }
            let radice = (le32(&d[156 + 2..]), le32(&d[156 + 10..]));
            match d[0] {
                1 => primaria = Some(radice),
                // descrittore supplementare con sequenza di escape UCS-2 = Joliet
                2 if d[88] == 0x25 && d[89] == 0x2f && matches!(d[90], 0x40 | 0x43 | 0x45) => joliet = Some(radice),
                255 => break,
                _ => {}
            }
        }
        let udf = if crate::udf::Udf::presente(&mut f) { crate::udf::Udf::apri(&mut f).ok() } else { None };
        let radice = match (primaria, joliet) {
            (_, Some((s, l))) => (s, l, true),
            (Some((s, l)), None) => (s, l, false),
            _ if udf.is_some() => (0, 0, false),
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "non è un'immagine ISO 9660")),
        };
        let alberi = primaria.map(|(s, l)| (s, l, false)).into_iter().chain(joliet.map(|(s, l)| (s, l, true))).collect();
        let mut iso = Iso { f, radice, udf, alberi };
        // Con Rock Ridge l'albero principale ha già i nomi lunghi (Linux): meglio quello
        if iso.radice.2 {
            if let Some((s, l)) = primaria {
                let voci = iso.leggi_cartella(s, l, false)?;
                if voci.iter().any(|v| v.nome.chars().any(|c| c.is_lowercase())) {
                    iso.radice = (s, l, false);
                }
            }
        }
        Ok(iso)
    }

    fn leggi_cartella(&mut self, settore: u32, lunghezza: u32, joliet: bool) -> io::Result<Vec<Voce>> {
        let mut dati = vec![0u8; lunghezza as usize];
        self.f.seek(SeekFrom::Start(settore as u64 * SETTORE))?;
        self.f.read_exact(&mut dati)?;
        let mut voci = Vec::new();
        let mut i = 0usize;
        while i < dati.len() {
            let len = dati[i] as usize;
            if len == 0 {
                // i record non attraversano i settori: si passa al successivo
                i = (i / SETTORE as usize + 1) * SETTORE as usize;
                continue;
            }
            if i + len > dati.len() || len < 34 {
                break;
            }
            let r = &dati[i..i + len];
            let lung_nome = r[32] as usize;
            let grezzo = &r[33..33 + lung_nome.min(len - 33)];
            if !(lung_nome == 1 && (grezzo[0] == 0 || grezzo[0] == 1)) {
                let mut nome = if joliet {
                    let u: Vec<u16> = grezzo.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                    String::from_utf16_lossy(&u)
                } else {
                    String::from_utf8_lossy(grezzo).into_owned()
                };
                if !joliet {
                    let inizio_area = 33 + lung_nome + (1 - lung_nome % 2);
                    if inizio_area < len {
                        if let Some(rr) = nome_rock_ridge(&r[inizio_area..]) {
                            nome = rr;
                        }
                    }
                }
                voci.push(Voce {
                    nome,
                    settore: le32(&r[2..]),
                    lunghezza: le32(&r[10..]),
                    cartella: r[25] & 2 != 0,
                    record: settore as u64 * SETTORE + i as u64,
                });
            }
            i += len;
        }
        Ok(voci)
    }

    fn trova(&mut self, percorso: &str) -> io::Result<Voce> {
        self.trova_in(self.radice, percorso)
    }

    /// Dove sta il record di un file in ciascun albero (principale, Joliet):
    /// (byte del record, settore dei dati, lunghezza). Serve a ritoccare la ISO.
    pub fn record_di(&mut self, percorso: &str) -> Vec<(u64, u32, u32)> {
        let alberi = self.alberi.clone();
        alberi.into_iter().filter_map(|a| self.trova_in(a, percorso).ok()).filter(|v| !v.cartella).map(|v| (v.record, v.settore, v.lunghezza)).collect()
    }

    /// Dimensione dell'immagine dichiarata nel descrittore principale (in settori).
    pub fn settori(&mut self) -> io::Result<u32> {
        let mut d = [0u8; 4];
        self.f.seek(SeekFrom::Start(16 * SETTORE + 80))?;
        self.f.read_exact(&mut d)?;
        Ok(u32::from_le_bytes(d))
    }

    fn trova_in(&mut self, radice: (u32, u32, bool), percorso: &str) -> io::Result<Voce> {
        let (mut settore, mut lunghezza, joliet) = radice;
        let parti: Vec<&str> = percorso.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        for (n, parte) in parti.iter().enumerate() {
            let voci = self.leggi_cartella(settore, lunghezza, joliet)?;
            let cercato = normalizza(parte);
            let Some(v) = voci.into_iter().find(|v| normalizza(&v.nome) == cercato) else {
                return Err(io::Error::new(io::ErrorKind::NotFound, format!("{percorso} non c'è nell'immagine")));
            };
            if n + 1 == parti.len() {
                return Ok(v);
            }
            if !v.cartella {
                return Err(io::Error::new(io::ErrorKind::NotFound, format!("{percorso} non c'è nell'immagine")));
            }
            (settore, lunghezza) = (v.settore, v.lunghezza);
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "percorso vuoto"))
    }

    /// Il file in UDF, se non c'è nell'albero ISO 9660 (ISO di Windows).
    fn trova_udf(&mut self, percorso: &str) -> Option<crate::udf::Voce> {
        if self.radice.1 > 0 && self.trova(percorso).is_ok() {
            return None;
        }
        let u = self.udf.as_ref()?;
        u.trova(&mut self.f, percorso).ok()
    }

    pub fn esiste(&mut self, percorso: &str) -> bool {
        if let Some(v) = self.trova_udf(percorso) {
            return !v.cartella;
        }
        self.trova(percorso).map(|v| !v.cartella).unwrap_or(false)
    }

    /// Dimensione di un file.
    #[allow(dead_code)]
    pub fn dimensione(&mut self, percorso: &str) -> io::Result<u64> {
        if let Some(v) = self.trova_udf(percorso) {
            return Ok(v.lunghezza);
        }
        Ok(self.trova(percorso)?.lunghezza as u64)
    }

    /// Legge `len` byte di un file a partire da `da` (per i file grandi come install.wim).
    pub fn leggi_parte(&mut self, percorso: &str, da: u64, len: u64) -> io::Result<Vec<u8>> {
        if let Some(v) = self.trova_udf(percorso) {
            let u = self.udf.as_ref().unwrap();
            return u.leggi_parte(&mut self.f, &v, da, len);
        }
        let v = self.trova(percorso)?;
        let fine = (da + len).min(v.lunghezza as u64);
        let mut b = vec![0u8; fine.saturating_sub(da) as usize];
        self.f.seek(SeekFrom::Start(v.settore as u64 * SETTORE + da))?;
        self.f.read_exact(&mut b)?;
        Ok(b)
    }

    /// Legge un file piccolo (configurazioni, lang.ini).
    pub fn leggi(&mut self, percorso: &str) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        self.copia(percorso, &mut out)?;
        Ok(out)
    }

    /// Copia un file dell'immagine in `dest` (anche grande: a blocchi).
    pub fn copia(&mut self, percorso: &str, dest: &mut impl Write) -> io::Result<u64> {
        if let Some(v) = self.trova_udf(percorso) {
            if v.cartella {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{percorso} è una cartella")));
            }
            let mut fatto = 0;
            while fatto < v.lunghezza {
                let pezzo = (v.lunghezza - fatto).min(8 << 20);
                let b = self.udf.as_ref().unwrap().leggi_parte(&mut self.f, &v, fatto, pezzo)?;
                dest.write_all(&b)?;
                fatto += pezzo;
            }
            return Ok(fatto);
        }
        let v = self.trova(percorso)?;
        if v.cartella {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{percorso} è una cartella")));
        }
        self.f.seek(SeekFrom::Start(v.settore as u64 * SETTORE))?;
        io::copy(&mut (&mut self.f).take(v.lunghezza as u64), dest)
    }
}

// ------------------------------------------------------------------ scrittura

/// Data fissa dei record (1/1/2026): non serve altro a chi legge questi CD.
const DATA_RECORD: [u8; 7] = [126, 1, 1, 0, 0, 0, 0];

pub fn ambo16(v: u16) -> [u8; 4] {
    let (l, b) = (v.to_le_bytes(), v.to_be_bytes());
    [l[0], l[1], b[0], b[1]]
}

pub fn ambo32(v: u32) -> [u8; 8] {
    let (l, b) = (v.to_le_bytes(), v.to_be_bytes());
    [l[0], l[1], l[2], l[3], b[0], b[1], b[2], b[3]]
}

pub fn record(nome: &[u8], settore: u32, lunghezza: u32, cartella: bool) -> Vec<u8> {
    let pad = if nome.len() % 2 == 0 { 1 } else { 0 };
    let mut r = vec![0u8; 33 + nome.len() + pad];
    r[0] = r.len() as u8;
    r[2..10].copy_from_slice(&ambo32(settore));
    r[10..18].copy_from_slice(&ambo32(lunghezza));
    r[18..25].copy_from_slice(&DATA_RECORD);
    r[25] = if cartella { 2 } else { 0 };
    r[28..32].copy_from_slice(&ambo16(1));
    r[32] = nome.len() as u8;
    r[33..33 + nome.len()].copy_from_slice(nome);
    r
}

pub fn ucs2(testo: &str) -> Vec<u8> {
    testo.encode_utf16().flat_map(|c| c.to_be_bytes()).collect()
}

/// Nome 8.3 maiuscolo per l'albero principale (i nomi veri stanno in Joliet).
pub fn nome_8_3(nome: &str, usati: &mut Vec<String>) -> String {
    let pulisci = |t: &str, n: usize| -> String {
        t.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).take(n).collect()
    };
    let (base, est) = match nome.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b, e),
        _ => (nome, ""),
    };
    let mut b = pulisci(base, 8);
    let e = pulisci(est, 3);
    let mut n = 1;
    while usati.contains(&format!("{b}.{e}")) {
        let suffisso = format!("~{n}");
        b = format!("{}{suffisso}", &pulisci(base, 8 - suffisso.len()));
        n += 1;
    }
    usati.push(format!("{b}.{e}"));
    format!("{b}.{e};1")
}

/// Crea un piccolo CD (ISO 9660 + Joliet) con alcuni file nella radice: i file
/// di risposta dell'installazione non presidiata. `etichetta` è il nome del
/// volume che l'installatore cerca (CIDATA, OEMDRV...).
pub fn crea(percorso: &Path, etichetta: &str, file: &[(&str, &[u8])]) -> io::Result<()> {
    let mut file: Vec<(&str, &[u8])> = file.to_vec();
    file.sort_by(|a, b| a.0.cmp(b.0));
    let mut usati = Vec::new();
    let primari: Vec<String> = file.iter().map(|(n, _)| nome_8_3(n, &mut usati)).collect();
    // 16 descrittore primario, 17 Joliet, 18 terminatore, 19-22 tabelle dei
    // percorsi, 23-24 cartelle radice, poi i dati
    let (pt_l, pt_m, jpt_l, jpt_m, radice, jradice) = (19u32, 20u32, 21u32, 22u32, 23u32, 24u32);
    let mut posizioni = Vec::new();
    let mut prossimo = 25u32;
    for (_, dati) in &file {
        posizioni.push(prossimo);
        prossimo += (dati.len() as u32).div_ceil(SETTORE as u32).max(1);
    }
    let totale = prossimo;

    let cartella = |joliet: bool, se_stessa: u32| -> Vec<u8> {
        let mut c = Vec::new();
        c.extend(record(&[0], se_stessa, SETTORE as u32, true));
        c.extend(record(&[1], se_stessa, SETTORE as u32, true));
        for (i, (n, dati)) in file.iter().enumerate() {
            let nome = if joliet { ucs2(&format!("{n};1")) } else { primari[i].clone().into_bytes() };
            c.extend(record(&nome, posizioni[i], dati.len() as u32, false));
        }
        c.resize(SETTORE as usize, 0);
        c
    };
    if cartella(false, radice).len() > SETTORE as usize || cartella(true, jradice).len() > SETTORE as usize {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "troppi file per il CD di risposta"));
    }
    let tabella = |lba: u32, grande: bool| -> Vec<u8> {
        let mut t = vec![1u8, 0];
        t.extend(if grande { lba.to_be_bytes() } else { lba.to_le_bytes() });
        t.extend(if grande { 1u16.to_be_bytes() } else { 1u16.to_le_bytes() });
        t.extend([0u8, 0]);
        t
    };
    let descrittore = |tipo: u8, joliet: bool, pt: (u32, u32), rad: u32| -> Vec<u8> {
        let mut d = vec![0u8; SETTORE as usize];
        d[0] = tipo;
        d[1..6].copy_from_slice(b"CD001");
        d[6] = 1;
        let testo = |d: &mut Vec<u8>, da: usize, len: usize, t: &str| {
            if joliet {
                let mut u = ucs2(t);
                while u.len() < len {
                    u.extend([0, 0x20]);
                }
                d[da..da + len].copy_from_slice(&u[..len]);
            } else {
                let mut b: Vec<u8> = t.bytes().collect();
                b.resize(len, b' ');
                d[da..da + len].copy_from_slice(&b[..len]);
            }
        };
        testo(&mut d, 8, 32, "");
        testo(&mut d, 40, 32, &etichetta.to_uppercase());
        d[80..88].copy_from_slice(&ambo32(totale));
        if joliet {
            d[88..91].copy_from_slice(&[0x25, 0x2f, 0x45]);
        }
        d[120..124].copy_from_slice(&ambo16(1));
        d[124..128].copy_from_slice(&ambo16(1));
        d[128..132].copy_from_slice(&ambo16(SETTORE as u16));
        d[132..140].copy_from_slice(&ambo32(10));
        d[140..144].copy_from_slice(&pt.0.to_le_bytes());
        d[148..152].copy_from_slice(&pt.1.to_be_bytes());
        d[156..190].copy_from_slice(&record(&[0], rad, SETTORE as u32, true));
        for campo in [190usize, 318, 446] {
            testo(&mut d, campo, 128, "");
        }
        testo(&mut d, 574, 128, "BISARCA VM");
        for campo in [702usize, 739, 776] {
            testo(&mut d, campo, 37, "");
        }
        for data in [813usize, 830, 847, 864] {
            d[data..data + 16].copy_from_slice(b"2026010100000000");
        }
        d[881] = 1;
        d
    };
    let mut out = io::BufWriter::new(File::create(percorso)?);
    out.write_all(&vec![0u8; 16 * SETTORE as usize])?;
    out.write_all(&descrittore(1, false, (pt_l, pt_m), radice))?;
    out.write_all(&descrittore(2, true, (jpt_l, jpt_m), jradice))?;
    let mut fine = vec![0u8; SETTORE as usize];
    fine[0] = 255;
    fine[1..6].copy_from_slice(b"CD001");
    fine[6] = 1;
    out.write_all(&fine)?;
    for (lba, grande) in [(radice, false), (radice, true), (jradice, false), (jradice, true)] {
        let mut t = tabella(lba, grande);
        t.resize(SETTORE as usize, 0);
        out.write_all(&t)?;
    }
    out.write_all(&cartella(false, radice))?;
    out.write_all(&cartella(true, jradice))?;
    for (_, dati) in &file {
        out.write_all(dati)?;
        let resto = dati.len() % SETTORE as usize;
        if resto != 0 || dati.is_empty() {
            out.write_all(&vec![0u8; SETTORE as usize - resto])?;
        }
    }
    out.flush()
}

#[cfg(test)]
mod test {
    use super::*;
    use std::fs;

    /// Costruisce una ISO vera con genisoimage (se c'è) e la rilegge.
    #[test]
    fn legge_file_da_una_iso() {
        let Ok(gen) = which("genisoimage") else { return };
        let dir = std::env::temp_dir().join(format!("bisarca-isolegge-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let src = dir.join("albero");
        fs::create_dir_all(src.join("casper")).unwrap();
        fs::create_dir_all(src.join("sources")).unwrap();
        fs::write(src.join("casper").join("vmlinuz"), b"KERNEL").unwrap();
        let grande: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(src.join("casper").join("initrd"), &grande).unwrap();
        fs::write(src.join("sources").join("lang.ini"), b"[Available UI Languages]\r\nit-IT = 3\r\n").unwrap();
        for (opzioni, nome) in [(&["-R", "-J"][..], "rr.iso"), (&["-J"][..], "joliet.iso")] {
            let iso = dir.join(nome);
            let ok = std::process::Command::new(&gen)
                .args(opzioni)
                .args(["-quiet", "-V", "PROVA", "-o"])
                .arg(&iso)
                .arg(&src)
                .status()
                .unwrap();
            assert!(ok.success());
            let mut i = Iso::apri(&iso).unwrap();
            assert_eq!(i.leggi("casper/vmlinuz").unwrap(), b"KERNEL", "{nome}");
            assert_eq!(i.leggi("/CASPER/INITRD").unwrap(), grande, "{nome}");
            assert!(String::from_utf8(i.leggi("sources/lang.ini").unwrap()).unwrap().contains("it-IT"));
            assert!(i.esiste("casper/vmlinuz"));
            assert!(!i.esiste("casper"));
            assert!(!i.esiste("install.amd/vmlinuz"));
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn crea_e_rilegge_un_cd_di_risposta() {
        let dir = std::env::temp_dir().join(format!("bisarca-isoc-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let iso = dir.join("risposta.iso");
        let grande = vec![7u8; 5000];
        crea(&iso, "cidata", &[("user-data", b"#cloud-config\n"), ("meta-data", b""), ("Autounattend.xml", &grande)]).unwrap();
        let mut i = Iso::apri(&iso).unwrap();
        assert_eq!(i.leggi("user-data").unwrap(), b"#cloud-config\n");
        assert_eq!(i.leggi("meta-data").unwrap(), b"");
        assert_eq!(i.leggi("autounattend.xml").unwrap(), grande);
        assert_eq!(crate::supporti::etichetta_iso(&iso).as_deref(), Some("CIDATA"));
        // controllo indipendente con isoinfo, se installato
        if let Ok(isoinfo) = which("isoinfo") {
            let o = std::process::Command::new(isoinfo).args(["-J", "-f", "-i"]).arg(&iso).output().unwrap();
            let elenco = String::from_utf8_lossy(&o.stdout);
            assert!(elenco.contains("/Autounattend.xml") && elenco.contains("/user-data"), "{elenco}");
            let o = std::process::Command::new(which("isoinfo").unwrap()).args(["-d", "-i"]).arg(&iso).output().unwrap();
            assert!(String::from_utf8_lossy(&o.stdout).contains("Volume id: CIDATA"));
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Disco UDF vero (genisoimage -udf), letto con il lettore UDF.
    #[test]
    fn legge_un_disco_udf() {
        let Ok(gen) = which("genisoimage") else { return };
        let dir = std::env::temp_dir().join(format!("bisarca-udf-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let src = dir.join("albero").join("sources");
        fs::create_dir_all(&src).unwrap();
        let grande: Vec<u8> = (0..1_000_000u32).map(|i| (i % 253) as u8).collect();
        fs::write(src.join("install.wim"), &grande).unwrap();
        fs::write(src.join("lang.ini"), b"[Available UI Languages]\r\nit-IT = 3\r\n").unwrap();
        let iso = dir.join("udf.iso");
        assert!(std::process::Command::new(gen).args(["-quiet", "-udf", "-J", "-o"]).arg(&iso).arg(dir.join("albero")).status().unwrap().success());
        let mut f = File::open(&iso).unwrap();
        assert!(crate::udf::Udf::presente(&mut f));
        let u = crate::udf::Udf::apri(&mut f).unwrap();
        let v = u.trova(&mut f, "SOURCES/Install.wim").unwrap();
        assert_eq!(v.lunghezza, grande.len() as u64);
        assert_eq!(u.leggi_parte(&mut f, &v, 0, v.lunghezza).unwrap(), grande);
        assert_eq!(u.leggi_parte(&mut f, &v, 999_990, 100).unwrap(), &grande[999_990..]);
        let l = u.trova(&mut f, "sources/lang.ini").unwrap();
        assert!(String::from_utf8(u.leggi_parte(&mut f, &l, 0, 100).unwrap()).unwrap().contains("it-IT"));
        // anche dall'interfaccia comune
        let mut i = Iso::apri(&iso).unwrap();
        assert_eq!(i.leggi_parte("sources/install.wim", 10, 5).unwrap(), &grande[10..15]);
        assert_eq!(i.dimensione("sources/install.wim").unwrap(), 1_000_000);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nomi_8_3_unici() {
        let mut u = Vec::new();
        assert_eq!(nome_8_3("Autounattend.xml", &mut u), "AUTOUNAT.XML;1");
        assert_eq!(nome_8_3("user-data", &mut u), "USER_DAT.;1");
        assert_eq!(nome_8_3("user-data2", &mut u), "USER_D~1.;1");
    }

    fn which(p: &str) -> Result<std::path::PathBuf, ()> {
        std::env::var_os("PATH")
            .and_then(|ps| std::env::split_paths(&ps).map(|d| d.join(p)).find(|f| f.exists()))
            .ok_or(())
    }

    /// Su una ISO Linux reale: `BISARCA_ISO_PROVA=<iso> BISARCA_KERNEL_PROVA=<percorso nel CD>
    /// cargo test -- --ignored` (ad esempio una ISO Alpine con boot/vmlinuz-lts).
    #[test]
    #[ignore]
    fn iso_reale() {
        let (Some(p), Some(k)) = (std::env::var_os("BISARCA_ISO_PROVA"), std::env::var("BISARCA_KERNEL_PROVA").ok()) else {
            return;
        };
        let mut i = Iso::apri(Path::new(&p)).unwrap();
        let k = i.leggi(&k).unwrap();
        // un kernel Linux bzImage ha la firma «HdrS» all'offset 0x202
        assert_eq!(&k[0x202..0x206], b"HdrS");
    }
}
