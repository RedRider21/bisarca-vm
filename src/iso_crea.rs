// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Crea un'immagine ISO da file e cartelle del computer, come i VISO di
//! VirtualBox. QEMU non legge i VISO: qui il disco è un'ISO vera (ISO 9660 con
//! i nomi lunghi Joliet), leggibile da ogni sistema e fuori da Bisarca.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::iso9660::{ambo16, ambo32, nome_8_3, record, ucs2, SETTORE};

const S: u64 = SETTORE;
/// Un pezzo di file in un record: sotto i 4 GiB e multiplo del settore. I file
/// più grandi ne hanno più d'uno (ISO 9660 livello 3).
const PEZZO: u64 = 0xffff_f800;
/// Lunghezza massima di un nome Joliet, in caratteri UTF-16 (come mkisofs -joliet-long).
const NOME_JOLIET: usize = 101;

/// Una voce scelta dall'utente: posto nel disco («/Documenti/a.txt») e file o
/// cartella del computer; `None` è una cartella nuova, vuota.
pub type VoceIso = (String, Option<PathBuf>);

struct Nodo {
    nome: String,
    data: i64,
    corpo: Corpo,
}

enum Corpo {
    Cartella(Vec<Nodo>),
    File(PathBuf, u64),
}

fn data_di(m: &fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// File o cartella del computer con tutto il suo contenuto. I collegamenti si
/// seguono, tranne quelli che riportano a una cartella da cui si è passati.
fn leggi(p: &Path, nome: &str, sopra: &mut Vec<PathBuf>) -> Result<Option<Nodo>, String> {
    let errore = |e: io::Error| format!("{}: {e}", p.display());
    let m = match fs::metadata(p) {
        Ok(m) => m,
        // collegamento a un file che non c'è più
        Err(_) if fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink()) && !sopra.is_empty() => return Ok(None),
        Err(e) => return Err(errore(e)),
    };
    let corpo = if m.is_dir() {
        let vero = p.canonicalize().map_err(errore)?;
        if sopra.contains(&vero) {
            return Ok(None);
        }
        sopra.push(vero);
        let mut figli = Vec::new();
        for e in fs::read_dir(p).map_err(errore)? {
            let e = e.map_err(errore)?;
            figli.extend(leggi(&e.path(), &e.file_name().to_string_lossy(), sopra)?);
        }
        sopra.pop();
        Corpo::Cartella(figli)
    } else if m.is_file() {
        // meglio saperlo prima di scrivere l'immagine
        File::open(p).map_err(errore)?;
        Corpo::File(p.to_path_buf(), m.len())
    } else {
        return Ok(None); // dispositivi, socket
    };
    Ok(Some(Nodo { nome: nome.into(), data: data_di(&m), corpo }))
}

fn albero(voci: &[VoceIso]) -> Result<Nodo, String> {
    let adesso = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let cartella = |nome: &str| Nodo { nome: nome.into(), data: adesso, corpo: Corpo::Cartella(Vec::new()) };
    let mut radice = cartella("");
    let mut voci: Vec<&VoceIso> = voci.iter().collect();
    // le cartelle prima di quello che contengono
    voci.sort();
    for (posto, da) in voci {
        let mut parti: Vec<&str> = posto.split('/').filter(|p| !p.is_empty()).collect();
        let Some(nome) = parti.pop() else { continue };
        let mut qui = &mut radice;
        for p in parti {
            let Corpo::Cartella(figli) = &mut qui.corpo else { return Err(format!("«{}» non è una cartella", qui.nome)) };
            let i = figli.iter().position(|f| f.nome == p).unwrap_or_else(|| {
                figli.push(cartella(p));
                figli.len() - 1
            });
            qui = &mut figli[i];
        }
        let nuovo = match da {
            None => cartella(nome),
            Some(p) => leggi(p, nome, &mut Vec::new())?.ok_or_else(|| format!("{}: non è un file né una cartella", p.display()))?,
        };
        let Corpo::Cartella(figli) = &mut qui.corpo else { return Err(format!("«{}» non è una cartella", qui.nome)) };
        // una voce scelta dopo prende il posto di quella dentro una cartella
        figli.retain(|f| f.nome != nome);
        figli.push(nuovo);
    }
    Ok(radice)
}

/// Un file o una cartella nell'ordine in cui andrà sul disco.
struct Posto {
    padre: usize,
    figli: Vec<usize>,
    cartella: bool,
    da: PathBuf,
    byte: u64,
    data: i64,
    /// Nome nell'albero principale e in quello Joliet.
    nomi: [Vec<u8>; 2],
    /// Primo settore: contenuto di un file, o cartella nei due alberi.
    settore: [u32; 2],
    /// Byte della cartella nei due alberi.
    lungo: [u32; 2],
}

fn nome_joliet(nome: &str, usati: &mut Vec<Vec<u8>>) -> Vec<u8> {
    let pulito: String = nome.chars().map(|c| if "*/:;?\\".contains(c) || c.is_control() { '_' } else { c }).collect();
    let taglia = |t: &str, n: usize| -> String {
        let mut lungo = 0;
        t.chars()
            .take_while(|c| {
                lungo += c.len_utf16();
                lungo <= n
            })
            .collect()
    };
    let (base, est) = match pulito.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() && e.encode_utf16().count() <= 16 => (b.to_string(), format!(".{e}")),
        _ => (pulito.clone(), String::new()),
    };
    let posto = NOME_JOLIET - est.encode_utf16().count();
    let mut v = ucs2(&format!("{}{est}", taglia(&base, posto)));
    let mut n = 1;
    while usati.contains(&v) {
        let suffisso = format!("~{n}");
        v = ucs2(&format!("{}{suffisso}{est}", taglia(&base, posto - suffisso.len())));
        n += 1;
    }
    usati.push(v.clone());
    v
}

/// Mette l'albero in fila, un livello dopo l'altro (l'ordine delle tabelle dei percorsi).
fn in_fila(radice: Nodo) -> Vec<Posto> {
    let vuoto = |data| Posto { padre: 0, figli: vec![], cartella: true, da: PathBuf::new(), byte: 0, data, nomi: [vec![0], vec![0]], settore: [0; 2], lungo: [0; 2] };
    let mut v = vec![vuoto(radice.data)];
    let mut coda = std::collections::VecDeque::from([(0usize, radice)]);
    while let Some((i, n)) = coda.pop_front() {
        let Corpo::Cartella(mut figli) = n.corpo else { continue };
        figli.sort_by(|a, b| a.nome.cmp(&b.nome));
        let (mut u1, mut u2) = (Vec::new(), Vec::new());
        for f in figli {
            let mut p = Posto { padre: i, ..vuoto(f.data) };
            let corto = nome_8_3(&f.nome, &mut u1);
            let lungo = nome_joliet(&f.nome, &mut u2);
            match &f.corpo {
                // il nome di una cartella non ha estensione né versione
                Corpo::Cartella(_) => {
                    let base = corto.trim_end_matches(";1").trim_end_matches('.').replace('.', "_");
                    p.nomi = [base.into_bytes(), lungo];
                }
                Corpo::File(da, byte) => {
                    p.cartella = false;
                    p.da = da.clone();
                    p.byte = *byte;
                    p.nomi = [corto.into_bytes(), [lungo, ucs2(";1")].concat()];
                }
            }
            let k = v.len();
            v.push(p);
            v[i].figli.push(k);
            coda.push_back((k, f));
        }
    }
    v
}

fn data_record(secondi: i64) -> [u8; 7] {
    let Ok(d) = gtk::glib::DateTime::from_unix_utc(secondi) else { return [126, 1, 1, 0, 0, 0, 0] };
    [(d.year() - 1900).clamp(0, 255) as u8, d.month() as u8, d.day_of_month() as u8, d.hour() as u8, d.minute() as u8, d.second() as u8, 0]
}

/// I record di un file o di una cartella: più d'uno solo per i file enormi.
fn record_di(p: &Posto, nome: &[u8], a: usize) -> Vec<Vec<u8>> {
    let uno = |settore: u32, byte: u32, altri: bool| {
        let mut r = record(nome, settore, byte, p.cartella);
        r[18..25].copy_from_slice(&data_record(p.data));
        if altri {
            r[25] |= 0x80;
        }
        r
    };
    if p.cartella {
        return vec![uno(p.settore[a], p.lungo[a], false)];
    }
    let pezzi = p.byte.div_ceil(PEZZO).max(1);
    (0..pezzi).map(|k| uno(p.settore[0] + (k * (PEZZO / S)) as u32, (p.byte - k * PEZZO).min(PEZZO) as u32, k + 1 < pezzi)).collect()
}

/// Contenuto di una cartella: un record non può stare a cavallo di due settori.
fn cartella(v: &[Posto], i: usize, a: usize) -> Vec<u8> {
    let mut c: Vec<u8> = Vec::new();
    let mut metti = |r: Vec<u8>| {
        let resto = S as usize - c.len() % S as usize;
        if r.len() > resto {
            c.resize(c.len() + resto, 0);
        }
        c.extend(r);
    };
    record_di(&v[i], &[0], a).into_iter().for_each(&mut metti);
    record_di(&v[v[i].padre], &[1], a).into_iter().for_each(&mut metti);
    let mut figli = v[i].figli.clone();
    figli.sort_by(|x, y| v[*x].nomi[a].cmp(&v[*y].nomi[a]));
    for f in figli {
        record_di(&v[f], &v[f].nomi[a], a).into_iter().for_each(&mut metti);
    }
    c.resize(c.len().next_multiple_of(S as usize), 0);
    c
}

fn tabella(v: &[Posto], a: usize, grande: bool) -> Vec<u8> {
    // le cartelle per livello, poi per padre, poi per nome
    let mut ordine = vec![0usize];
    let mut da = 0;
    while da < ordine.len() {
        let mut figli: Vec<usize> = v[ordine[da]].figli.iter().copied().filter(|f| v[*f].cartella).collect();
        figli.sort_by(|x, y| v[*x].nomi[a].cmp(&v[*y].nomi[a]));
        ordine.extend(figli);
        da += 1;
    }
    let mut numero = vec![1u16; v.len()];
    for (n, i) in ordine.iter().enumerate() {
        numero[*i] = (n + 1) as u16;
    }
    let mut t = Vec::new();
    for i in ordine {
        let (nome, padre) = (&v[i].nomi[a], numero[v[i].padre]);
        t.extend([nome.len() as u8, 0]);
        t.extend(if grande { v[i].settore[a].to_be_bytes() } else { v[i].settore[a].to_le_bytes() });
        t.extend(if grande { padre.to_be_bytes() } else { padre.to_le_bytes() });
        t.extend(nome);
        if nome.len() % 2 == 1 {
            t.push(0);
        }
    }
    t
}

fn descrittore(v: &[Posto], a: usize, etichetta: &str, totale: u32, tab: (u32, u32, u32)) -> Vec<u8> {
    let mut d = vec![0u8; S as usize];
    d[0] = 1 + a as u8;
    d[1..6].copy_from_slice(b"CD001");
    d[6] = 1;
    let mut testo = |da: usize, len: usize, t: &str| {
        let mut b = if a == 1 { ucs2(t) } else { t.bytes().collect() };
        while b.len() < len {
            b.extend(if a == 1 { &[0, b' '][..] } else { b" " });
        }
        d[da..da + len].copy_from_slice(&b[..len]);
    };
    testo(8, 32, "");
    // nell'albero principale solo A-Z, 0-9 e _
    let corta: String = etichetta.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    testo(40, 32, if a == 1 { etichetta } else { &corta });
    for campo in [190usize, 318, 446] {
        testo(campo, 128, "");
    }
    testo(574, 128, "BISARCA VM");
    for campo in [702usize, 739, 776] {
        testo(campo, 37, "");
    }
    d[80..88].copy_from_slice(&ambo32(totale));
    if a == 1 {
        d[88..91].copy_from_slice(&[0x25, 0x2f, 0x45]);
    }
    d[120..124].copy_from_slice(&ambo16(1));
    d[124..128].copy_from_slice(&ambo16(1));
    d[128..132].copy_from_slice(&ambo16(S as u16));
    d[132..140].copy_from_slice(&ambo32(tab.0));
    d[140..144].copy_from_slice(&tab.1.to_le_bytes());
    d[148..152].copy_from_slice(&tab.2.to_be_bytes());
    d[156..190].copy_from_slice(&record_di(&v[0], &[0], a)[0]);
    let ora = gtk::glib::DateTime::from_unix_utc(v[0].data).ok().and_then(|d| d.format("%Y%m%d%H%M%S00").ok()).map(|s| s.to_string()).filter(|s| s.len() == 16).unwrap_or("2026010100000000".into());
    for (campo, t) in [(813usize, &ora[..]), (830, &ora), (847, "0000000000000000"), (864, "0000000000000000")] {
        d[campo..campo + 16].copy_from_slice(t.as_bytes());
    }
    d[881] = 1;
    d
}

/// Scrive l'immagine. Prima in un file provvisorio: se qualcosa va storto,
/// quella che c'era resta com'era. Bloccante.
pub fn crea(percorso: &Path, etichetta: &str, voci: &[VoceIso], av: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
    let mut v = in_fila(albero(voci)?);
    if v.iter().filter(|p| p.cartella).count() > u16::MAX as usize {
        return Err("Troppe cartelle per un disco ottico: al massimo 65535.".into());
    }
    // 16 e 17 descrittori, 18 fine, poi tabelle, cartelle e file
    let mut libero = 19u64;
    let mut prendi = |byte: u64| {
        let da = libero;
        libero += byte.div_ceil(S);
        da
    };
    let mut tab = [(0u32, 0u32, 0u32); 2];
    for (a, t) in tab.iter_mut().enumerate() {
        let lunga = tabella(&v, a, false).len() as u64;
        *t = (lunga as u32, prendi(lunga) as u32, prendi(lunga) as u32);
    }
    for a in 0..2 {
        for i in 0..v.len() {
            if v[i].cartella {
                // la lunghezza non dipende dai settori, ancora da decidere
                let lunga = cartella(&v, i, a).len() as u64;
                v[i].lungo[a] = lunga as u32;
                v[i].settore[a] = prendi(lunga) as u32;
            }
        }
    }
    for p in v.iter_mut().filter(|p| !p.cartella) {
        p.settore[0] = prendi(p.byte).min(u32::MAX as u64) as u32;
    }
    let totale = u32::try_from(libero).map_err(|_| "Troppi dati per un'immagine ISO: al massimo 8 TB.".to_string())?;

    let provvisorio = PathBuf::from(format!("{}.parziale", percorso.display()));
    let scrivi = || -> Result<(), String> {
        let e = |e: io::Error| format!("{}: {e}", percorso.display());
        let mut out = BufWriter::with_capacity(1 << 20, File::create(&provvisorio).map_err(e)?);
        let mut settori = |b: &[u8]| -> io::Result<()> {
            out.write_all(b)?;
            out.write_all(&vec![0; b.len().next_multiple_of(S as usize) - b.len()])
        };
        settori(&vec![0; 16 * S as usize]).map_err(e)?;
        for (a, t) in tab.iter().enumerate() {
            settori(&descrittore(&v, a, etichetta, totale, *t)).map_err(e)?;
        }
        let mut fine = vec![0u8; S as usize];
        fine[0] = 255;
        fine[1..6].copy_from_slice(b"CD001");
        fine[6] = 1;
        settori(&fine).map_err(e)?;
        for a in 0..2 {
            settori(&tabella(&v, a, false)).map_err(e)?;
            settori(&tabella(&v, a, true)).map_err(e)?;
        }
        for a in 0..2 {
            for i in (0..v.len()).filter(|i| v[*i].cartella) {
                settori(&cartella(&v, i, a)).map_err(e)?;
            }
        }
        let (tutti, mut fatti) = (v.iter().map(|p| p.byte).sum::<u64>().max(1), 0u64);
        let mut buf = vec![0u8; 1 << 20];
        for p in v.iter().filter(|p| !p.cartella && p.byte > 0) {
            let mut f = File::open(&p.da).map_err(|e| format!("{}: {e}", p.da.display()))?;
            let mut manca = p.byte;
            while manca > 0 {
                if annulla.load(Ordering::Relaxed) {
                    return Err("Operazione annullata.".into());
                }
                let n = f.read(&mut buf[..manca.min(1 << 20) as usize]).map_err(|e| format!("{}: {e}", p.da.display()))?;
                if n == 0 {
                    return Err(format!("{}: il file è cambiato mentre lo si copiava", p.da.display()));
                }
                out.write_all(&buf[..n]).map_err(e)?;
                manca -= n as u64;
                fatti += n as u64;
                av(fatti as f64 / tutti as f64);
            }
            out.write_all(&vec![0; (p.byte.next_multiple_of(S) - p.byte) as usize]).map_err(e)?;
        }
        out.into_inner().map_err(|x| e(x.into_error()))?.sync_all().map_err(e)?;
        fs::rename(&provvisorio, percorso).map_err(e)
    };
    scrivi().inspect_err(|_| {
        let _ = fs::remove_file(&provvisorio);
    })
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::iso9660::Iso;

    #[test]
    fn iso_da_file_e_cartelle() {
        let dir = std::env::temp_dir().join(format!("bisarca-viso-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let casa = dir.join("casa");
        fs::create_dir_all(casa.join("uno/due/tre")).unwrap();
        let grosso: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(casa.join("uno/due/tre/Perché no.bin"), &grosso).unwrap();
        fs::write(casa.join("vuoto.txt"), b"").unwrap();
        // tanti nomi lunghi: la cartella occupa più settori
        for i in 0..200 {
            fs::write(casa.join("uno").join(format!("un nome piuttosto lungo per riempire la cartella {i:03}.txt")), i.to_string()).unwrap();
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&casa, casa.join("uno/giro")).unwrap();
            std::os::unix::fs::symlink("/non/esiste", casa.join("uno/rotto")).unwrap();
        }
        let iso = dir.join("a.iso");
        let voci: Vec<VoceIso> = vec![
            ("/Dati/casa".into(), Some(casa.clone())),
            ("/Nuova".into(), None),
            ("/Dati/casa/vuoto.txt".into(), Some(casa.join("uno/due/tre/Perché no.bin"))),
        ];
        let visto = std::cell::Cell::new(0.0);
        crea(&iso, "Prova Mia", &voci, &|x| visto.set(x), &AtomicBool::new(false)).unwrap();
        assert!(visto.get() > 0.99);
        assert_eq!(crate::supporti::etichetta_iso(&iso).as_deref(), Some("PROVA_MIA"));
        assert_eq!(fs::metadata(&iso).unwrap().len() % S, 0);
        let mut i = Iso::apri(&iso).unwrap();
        assert_eq!(i.leggi("Dati/casa/uno/due/tre/Perché no.bin").unwrap(), grosso);
        assert_eq!(i.leggi("Dati/casa/vuoto.txt").unwrap(), grosso, "la voce scelta a parte sostituisce quella della cartella");
        assert_eq!(i.leggi("Dati/casa/uno/un nome piuttosto lungo per riempire la cartella 199.txt").unwrap(), b"199");
        assert!(!i.esiste("Dati/casa/uno/giro") && !i.esiste("Dati/casa/uno/rotto"));

        // un lettore che non è il nostro vede le stesse cose, nei due alberi
        if let Ok(o) = std::process::Command::new("isoinfo").args(["-J", "-f", "-i"]).arg(&iso).output() {
            let t = String::from_utf8_lossy(&o.stdout).into_owned();
            assert!(t.contains("/Nuova") && t.contains("cartella 000.txt") && t.lines().count() == 208, "{} righe\n{t}", t.lines().count());
            let o = std::process::Command::new("isoinfo").args(["-f", "-i"]).arg(&iso).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&o.stdout).lines().count(), 208);
        }

        // annullata: l'immagine di prima resta
        let prima = fs::read(&iso).unwrap();
        assert!(crea(&iso, "X", &voci, &|_| (), &AtomicBool::new(true)).is_err());
        assert_eq!(fs::read(&iso).unwrap(), prima);
        assert!(crea(&iso, "X", &[("/a".into(), Some("/non/esiste".into()))], &|_| (), &AtomicBool::new(false)).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Un file oltre i 4 GiB sta in più record.
    #[test]
    fn file_enorme() {
        let p = Posto { padre: 0, figli: vec![], cartella: false, da: PathBuf::new(), byte: 5 << 30, data: 0, nomi: [vec![b'A'], vec![0, b'A']], settore: [100, 0], lungo: [0; 2] };
        let r = record_di(&p, &p.nomi[0], 0);
        assert_eq!(r.len(), 2);
        let n = |r: &[u8]| (u32::from_le_bytes(r[2..6].try_into().unwrap()), u32::from_le_bytes(r[10..14].try_into().unwrap()) as u64, r[25]);
        assert_eq!(n(&r[0]), (100, PEZZO, 0x80));
        assert_eq!(n(&r[1]), (100 + (PEZZO / S) as u32, (5 << 30) - PEZZO, 0));
    }
}
