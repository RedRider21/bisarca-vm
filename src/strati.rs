// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Dischi differenziali di VirtualBox, quelli delle istantanee, in VDI, VMDK e
//! VHD. QEMU non li legge: rifiuta i VDI e i VHD, e prende i VMDK per dischi a
//! sé, perché VirtualBox indica la base solo con un suo identificativo. Qui un
//! differenziale diventa un differenziale QCOW2 con lo stesso contenuto, blocco
//! per blocco, sopra la base già convertita.

use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Blocco mai scritto: vale quello della base.
const LIBERO: u64 = u64::MAX;
/// Blocco scartato: vale zero, qualunque cosa ci sia nella base.
const ZERO: u64 = u64::MAX - 1;
const GRUPPO: u64 = 65536;
/// Voci di 8 byte in un gruppo.
const VOCI: u64 = GRUPPO / 8;

/// Identificativi scritti nel disco, minuscoli e senza graffe.
#[derive(Debug, Clone, PartialEq)]
pub struct Identita {
    pub uuid: String,
    /// La base; None = non è un differenziale.
    pub base: Option<String>,
}

fn testa(f: &mut File, da: u64, n: usize) -> io::Result<Vec<u8>> {
    let mut v = Vec::new();
    f.seek(SeekFrom::Start(da))?;
    f.take(n as u64).read_to_end(&mut v)?;
    v.resize(n, 0);
    Ok(v)
}

fn le32(b: &[u8], i: usize) -> u64 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as u64
}
fn le64(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
fn be32(b: &[u8], i: usize) -> u64 {
    u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as u64
}
fn be64(b: &[u8], i: usize) -> u64 {
    u64::from_be_bytes(b[i..i + 8].try_into().unwrap())
}

/// Sedici byte come UUID; `misto` = primi tre campi rovesciati (VDI).
fn uuid(b: &[u8], misto: bool) -> String {
    let ordine: [usize; 16] = if misto { [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15] } else { std::array::from_fn(|i| i) };
    let h: String = ordine.iter().map(|i| format!("{:02x}", b[*i])).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

const NIENTE: &str = "00000000-0000-0000-0000-000000000000";

fn vdi(b: &[u8]) -> bool {
    le32(b, 0x40) == 0xbeda_107f && le32(b, 0x44) >> 16 == 1
}

/// Identificativi di un VDI, VMDK o VHD; None per gli altri file.
pub fn identita(p: &Path) -> io::Result<Option<Identita>> {
    let mut f = File::open(p)?;
    let b = testa(&mut f, 0, 1024)?;
    let base = |u: String| Some(u).filter(|u| u != NIENTE && !u.is_empty());
    if vdi(&b) {
        return Ok(Some(Identita { uuid: uuid(&b[0x188..], true), base: base(uuid(&b[0x1a8..], true)).filter(|_| le32(&b, 0x4c) == 4) }));
    }
    let descrizione = if b.starts_with(b"KDMV") {
        testa(&mut f, le64(&b, 28).saturating_mul(512), le64(&b, 36).saturating_mul(512).min(1 << 20) as usize)?
    } else if b.starts_with(b"# Disk DescriptorFile") {
        testa(&mut f, 0, 1 << 20)?
    } else if b.starts_with(b"conectix") {
        // la copia dell'intestazione in testa c'è nei dischi dinamici e differenziali
        let d = testa(&mut f, be64(&b, 16), 1024)?;
        return Ok(Some(Identita { uuid: uuid(&b[68..], false), base: base(uuid(&d[40..], false)).filter(|_| be32(&b, 60) == 4) }));
    } else {
        return Ok(None);
    };
    let t = String::from_utf8_lossy(&descrizione);
    let campo = |nome: &str| t.lines().find_map(|r| r.trim().strip_prefix(nome)?.trim().strip_prefix('=')).map(|v| v.trim().trim_matches('"').to_lowercase()).unwrap_or_default();
    Ok(Some(Identita { uuid: campo("ddb.uuid.image"), base: base(campo("ddb.uuid.parent")) }))
}

/// Che cosa contiene uno strato: per ogni blocco dove stanno i dati nel file.
struct Mappa {
    byte: u64,
    blocco: u64,
    posti: Vec<u64>,
}

/// Legge `n` numeri di 32 bit; il file deve contenerli davvero, così una
/// misura inventata non fa riservare memoria a caso.
fn tabella(f: &mut File, da: u64, n: u64, be: bool) -> Result<Vec<u64>, String> {
    let lungo = f.metadata().map_err(|e| e.to_string())?.len();
    if n.checked_mul(4).and_then(|x| x.checked_add(da)).is_none_or(|fine| fine > lungo) {
        return Err("l'intestazione del disco è danneggiata".into());
    }
    let b = testa(f, da, n as usize * 4).map_err(|e| e.to_string())?;
    Ok((0..n as usize).map(|i| if be { be32(&b, i * 4) } else { le32(&b, i * 4) }).collect())
}

fn mappa(f: &mut File) -> Result<Mappa, String> {
    let io = |e: io::Error| e.to_string();
    let rovinato = || "l'intestazione del disco è danneggiata".to_string();
    let b = testa(f, 0, 1024).map_err(io)?;
    let m = if vdi(&b) {
        let (blocco, extra, dati) = (le32(&b, 0x178), le32(&b, 0x17c), le32(&b, 0x158));
        let t = tabella(f, le32(&b, 0x154), le32(&b, 0x180), false)?;
        let posto = |x: u64| match x {
            0xffff_ffff => LIBERO,
            0xffff_fffe => ZERO,
            x => dati + x * (blocco + extra) + extra,
        };
        Mappa { byte: le64(&b, 0x170), blocco, posti: t.into_iter().map(posto).collect() }
    } else if b.starts_with(b"KDMV") {
        let (byte, blocco) = (le64(&b, 12).checked_mul(512).ok_or_else(rovinato)?, le64(&b, 20).checked_mul(512).ok_or_else(rovinato)?);
        let (per_tabella, indice) = (le32(&b, 44), le64(&b, 56));
        if le32(&b, 8) & (1 << 16) != 0 || indice == u64::MAX {
            return Err("un'istantanea in formato VMDK compresso non si può importare".into());
        }
        if blocco == 0 || per_tabella == 0 {
            return Err(rovinato());
        }
        let blocchi = byte.div_ceil(blocco);
        let mut posti = Vec::new();
        for t in tabella(f, indice.checked_mul(512).ok_or_else(rovinato)?, blocchi.div_ceil(per_tabella), false)? {
            if t == 0 {
                posti.extend(std::iter::repeat_n(LIBERO, per_tabella as usize));
            } else {
                posti.extend(tabella(f, t * 512, per_tabella, false)?.into_iter().map(|x| match x {
                    0 => LIBERO,
                    1 => ZERO,
                    x => x * 512,
                }));
            }
        }
        posti.truncate(blocchi as usize);
        Mappa { byte, blocco, posti }
    } else if b.starts_with(b"conectix") {
        let d = testa(f, be64(&b, 16), 1024).map_err(io)?;
        let (byte, blocco) = (be64(&b, 48), be32(&d, 32));
        if !d.starts_with(b"cxsparse") || blocco == 0 || blocco % GRUPPO != 0 {
            return Err(rovinato());
        }
        // ogni blocco comincia con un bit per settore: 1 = scritto qui
        let segni = (blocco / 512 / 8).next_multiple_of(512);
        let mut posti = Vec::new();
        for t in tabella(f, be64(&d, 16), byte.div_ceil(blocco), true)? {
            if t == 0xffff_ffff {
                posti.extend(std::iter::repeat_n(LIBERO, (blocco / GRUPPO) as usize));
                continue;
            }
            for (i, g) in testa(f, t * 512, (blocco / 512 / 8) as usize).map_err(io)?.chunks((GRUPPO / 512 / 8) as usize).enumerate() {
                posti.push(if g.iter().all(|x| *x == 0xff) {
                    t * 512 + segni + i as u64 * GRUPPO
                } else if g.iter().all(|x| *x == 0) {
                    LIBERO
                } else {
                    return Err("questa istantanea in formato VHD non è stata scritta da VirtualBox e non si può importare".into());
                });
            }
        }
        posti.truncate(byte.div_ceil(GRUPPO) as usize);
        Mappa { byte, blocco: GRUPPO, posti }
    } else {
        return Err("le istantanee dei dischi in questo formato non si possono importare: in VirtualBox clona la macchina (Clonazione completa) e importa il clone".into());
    };
    if m.byte == 0 || m.blocco == 0 || m.blocco % GRUPPO != 0 || (m.posti.len() as u64).checked_mul(m.blocco).is_none_or(|n| n < m.byte) {
        return Err(rovinato());
    }
    Ok(m)
}

/// Scrive in `a` un QCOW2 con i soli blocchi del differenziale `da`; il resto
/// si legge da `base` (nel formato di QEMU `formato`).
pub fn in_qcow2(da: &Path, a: &Path, base: &Path, formato: &str, avanzamento: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
    let io = |e: io::Error| e.to_string();
    let mut f = File::open(da).map_err(|e| format!("{}: {e}", da.display()))?;
    let t = mappa(&mut f)?;
    let mappa = &t.posti;

    // ---- posti: intestazione, L1, tabelle L2, dati, conteggi ----
    let gruppi = t.byte.div_ceil(GRUPPO);
    let per_blocco = t.blocco / GRUPPO;
    let voci_l1 = gruppi.div_ceil(VOCI);
    let gruppi_l1 = voci_l1.div_ceil(VOCI);
    let mut l1 = vec![0u64; voci_l1 as usize];
    let mut tabelle = 0u64;
    let inizio_l2 = 1 + gruppi_l1;
    for (i, _) in mappa.iter().enumerate().filter(|(_, x)| **x != LIBERO) {
        for g in [i as u64 * per_blocco, (i as u64 + 1) * per_blocco - 1] {
            if let Some(v) = l1.get_mut((g / VOCI) as usize).filter(|v| **v == 0) {
                *v = (inizio_l2 + tabelle) * GRUPPO;
                tabelle += 1;
            }
        }
        // un blocco più grande di una tabella: anche quelle in mezzo
        for v in (i as u64 * per_blocco / VOCI + 1)..((i as u64 + 1) * per_blocco - 1) / VOCI {
            if let Some(v) = l1.get_mut(v as usize).filter(|v| **v == 0) {
                *v = (inizio_l2 + tabelle) * GRUPPO;
                tabelle += 1;
            }
        }
    }
    const COPIATO: u64 = 1 << 63;
    let mut l2 = vec![0u64; (tabelle * VOCI) as usize];
    let mut prossimo = inizio_l2 + tabelle;

    let mut u = BufWriter::with_capacity(1 << 20, File::create(a).map_err(|e| format!("{}: {e}", a.display()))?);
    u.seek(SeekFrom::Start(prossimo * GRUPPO)).map_err(io)?;
    let mut buf = vec![0u8; GRUPPO as usize];
    let pieni = mappa.iter().filter(|x| **x < ZERO).count().max(1) as f64;
    let mut fatti = 0u64;
    for (i, &posto) in mappa.iter().enumerate().filter(|(_, x)| **x != LIBERO) {
        if annulla.load(Ordering::Relaxed) {
            return Err("Operazione annullata.".into());
        }
        if posto != ZERO {
            f.seek(SeekFrom::Start(posto)).map_err(io)?;
        }
        for k in 0..per_blocco {
            let g = i as u64 * per_blocco + k;
            if g >= gruppi {
                break;
            }
            let mut voce = 1; // tutto zero
            if posto != ZERO {
                // l'ultimo gruppo può andare oltre la fine del disco
                let n = GRUPPO.min(t.byte - g * GRUPPO) as usize;
                buf[n..].fill(0);
                f.read_exact(&mut buf[..n]).map_err(|_| "il disco è incompleto".to_string())?;
                if n < buf.len() {
                    f.seek_relative((buf.len() - n) as i64).map_err(io)?;
                }
                if buf.iter().any(|b| *b != 0) {
                    u.write_all(&buf).map_err(io)?;
                    voce = (prossimo * GRUPPO) | COPIATO;
                    prossimo += 1;
                }
            }
            let tab = l1[(g / VOCI) as usize] / GRUPPO - inizio_l2;
            l2[(tab * VOCI + g % VOCI) as usize] = voce;
        }
        if posto != ZERO {
            fatti += 1;
            avanzamento(fatti as f64 / pieni);
        }
    }

    // ---- conteggi (tutti 1), che contano anche se stessi ----
    let per_conteggio = GRUPPO / 2;
    let (mut nc, mut nt) = (1, 1);
    loop {
        let totale = prossimo + nc + nt;
        let (c, t) = (totale.div_ceil(per_conteggio), totale.div_ceil(per_conteggio).div_ceil(VOCI));
        if (c, t) == (nc, nt) {
            break;
        }
        (nc, nt) = (c, t);
    }
    let mut conteggi = vec![0u8; (nc * GRUPPO) as usize];
    conteggi[..((prossimo + nc + nt) * 2) as usize].chunks_exact_mut(2).for_each(|c| c[1] = 1);
    u.write_all(&conteggi).map_err(io)?;
    let mut tabella = vec![0u8; (nt * GRUPPO) as usize];
    for i in 0..nc {
        tabella[(i * 8) as usize..][..8].copy_from_slice(&((prossimo + i) * GRUPPO).to_be_bytes());
    }
    u.write_all(&tabella).map_err(io)?;

    // ---- L1 e L2 ----
    u.seek(SeekFrom::Start(GRUPPO)).map_err(io)?;
    let mut v = vec![0u8; (gruppi_l1 * GRUPPO) as usize];
    for (i, x) in l1.iter().enumerate().filter(|(_, x)| **x != 0) {
        v[i * 8..i * 8 + 8].copy_from_slice(&(x | COPIATO).to_be_bytes());
    }
    u.write_all(&v).map_err(io)?;
    for x in &l2 {
        u.write_all(&x.to_be_bytes()).map_err(io)?;
    }

    // ---- intestazione (versione 3) ----
    let nome = base.to_str().filter(|n| n.len() <= 1023).ok_or("il percorso del disco di base è troppo lungo")?;
    let mut h: Vec<u8> = Vec::with_capacity(2048);
    let estensione = 104u32;
    let lunga = 8 + formato.len().next_multiple_of(8) as u32 + 8;
    h.extend(b"QFI\xfb");
    h.extend(3u32.to_be_bytes());
    h.extend(((estensione + lunga) as u64).to_be_bytes());
    h.extend((nome.len() as u32).to_be_bytes());
    h.extend(16u32.to_be_bytes());
    h.extend(t.byte.to_be_bytes());
    h.extend(0u32.to_be_bytes()); // cifratura
    h.extend((voci_l1 as u32).to_be_bytes());
    h.extend(GRUPPO.to_be_bytes());
    h.extend(((prossimo + nc) * GRUPPO).to_be_bytes());
    h.extend((nt as u32).to_be_bytes());
    h.extend([0u8; 4 + 8 + 24]); // istantanee interne, caratteristiche
    h.extend(4u32.to_be_bytes()); // conteggi a 16 bit
    h.extend(estensione.to_be_bytes());
    h.extend(0xe279_2acau32.to_be_bytes()); // formato della base
    h.extend((formato.len() as u32).to_be_bytes());
    h.extend(formato.as_bytes());
    h.resize((estensione + lunga) as usize, 0);
    h.extend(nome.as_bytes());
    u.seek(SeekFrom::Start(0)).and_then(|_| u.write_all(&h)).and_then(|_| u.flush()).map_err(io)
}

#[cfg(test)]
pub mod test {
    use super::*;
    use std::process::Command;

    /// Un VDI con le impronte e i blocchi dati (None = libero, Some(None) = scartato).
    pub fn scrivi(p: &Path, tipo: u32, id: u8, base: Option<u8>, byte: u64, blocchi: &[Option<Option<u8>>]) {
        const B: usize = 1 << 20;
        let mut h = vec![0u8; 2 << 20];
        let mut w = |i: usize, v: &[u8]| h[i..i + v.len()].copy_from_slice(v);
        w(0x40, &0xbeda_107fu32.to_le_bytes());
        w(0x44, &0x10001u32.to_le_bytes());
        w(0x48, &400u32.to_le_bytes());
        w(0x4c, &tipo.to_le_bytes());
        w(0x154, &(B as u32).to_le_bytes());
        w(0x158, &(2 * B as u32).to_le_bytes());
        w(0x168, &512u32.to_le_bytes());
        w(0x170, &byte.to_le_bytes());
        w(0x178, &(B as u32).to_le_bytes());
        w(0x180, &(blocchi.len() as u32).to_le_bytes());
        w(0x188, &[id; 16]);
        w(0x198, &[id + 100; 16]);
        if let Some(b) = base {
            w(0x1a8, &[b; 16]);
            w(0x1b8, &[b + 100; 16]);
        }
        let mut dati = Vec::new();
        let mut n = 0u32;
        for (i, b) in blocchi.iter().enumerate() {
            let v = match b {
                None => u32::MAX,
                Some(None) => u32::MAX - 1,
                Some(Some(x)) => {
                    // mezzo blocco pieno, mezzo a zero
                    dati.extend(std::iter::repeat_n(*x, B / 2));
                    dati.extend(std::iter::repeat_n(0, B / 2));
                    n += 1;
                    n - 1
                }
            };
            w(B + i * 4, &v.to_le_bytes());
        }
        w(0x184, &n.to_le_bytes());
        h.extend(dati);
        std::fs::write(p, h).unwrap();
    }

    fn qemu(a: &[&str]) -> String {
        let o = Command::new(crate::supporti::qemu_img()).args(a).output().unwrap();
        assert!(o.status.success(), "{a:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    #[test]
    fn differenziale() {
        let d = std::env::temp_dir().join(format!("bisarca-vdi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (b, f, q, g) = (d.join("b.vdi"), d.join("f.vdi"), d.join("f.qcow2"), d.join("g.raw"));
        // 700 MB: più di una tabella L2; l'ultimo blocco è pieno solo in parte
        let byte = (700 << 20) - 300 * 1024;
        let mut uno = vec![None; 700];
        (uno[0], uno[1], uno[2], uno[699]) = (Some(Some(1)), Some(Some(2)), Some(Some(3)), Some(Some(4)));
        let mut due = vec![None; 700];
        (due[1], due[2], due[600], due[699]) = (Some(Some(9)), Some(None), Some(Some(8)), Some(Some(7)));
        scrivi(&b, 1, 1, None, byte, &uno);
        scrivi(&f, 4, 2, Some(1), byte, &due);
        let id = |x: u8| uuid(&[x; 16], true);
        assert_eq!(identita(&f).unwrap(), Some(Identita { uuid: id(2), base: Some(id(1)) }));
        assert_eq!(identita(&b).unwrap(), Some(Identita { uuid: id(1), base: None }));
        in_qcow2(&f, &q, &b, "vdi", &|_| {}, &AtomicBool::new(false)).unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        assert!(qemu(&["check", &s(&q)]).contains("No errors"));
        assert_eq!(crate::supporti::base(&q).unwrap(), b);
        qemu(&["convert", "-O", "raw", &s(&q), &s(&g)]);
        let r = std::fs::read(&g).unwrap();
        assert_eq!(r.len() as u64, byte);
        const M: usize = 1 << 20;
        for (blocco, x) in [(0, 1), (1, 9), (2, 0), (3, 0), (600, 8), (699, 7)] {
            assert_eq!((r[blocco * M], r[blocco * M + M / 2 - 1], r[blocco * M + M / 2]), (x, x, 0), "blocco {blocco}");
        }
        // annullato, troncato, non VDI
        assert!(in_qcow2(&f, &q, &b, "vdi", &|_| {}, &AtomicBool::new(true)).is_err());
        File::options().write(true).open(&f).unwrap().set_len(3 << 20).unwrap();
        assert!(in_qcow2(&f, &q, &b, "vdi", &|_| {}, &AtomicBool::new(false)).unwrap_err().contains("incompleto"));
        File::options().write(true).open(&f).unwrap().set_len(1 << 20).unwrap();
        assert!(in_qcow2(&f, &q, &b, "vdi", &|_| {}, &AtomicBool::new(false)).is_err());
        assert_eq!(identita(&g).unwrap(), None);
        assert_eq!(uuid(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15], true), "03020100-0504-0706-0809-0a0b0c0d0e0f");
        std::fs::remove_dir_all(d).unwrap();
    }
}
