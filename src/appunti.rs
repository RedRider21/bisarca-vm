// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Appunti condivisi: protocollo di spice-vdagent (l'agente già presente in
//! quasi tutte le distribuzioni e nei driver per Windows), con testo e
//! immagini. Il canale di QEMU è un socket tenuto sempre aperto da un processo
//! per macchina (`bisarca --appunti <cartella>`): senza nessuno all'altro capo
//! l'agente nell'ospite girerebbe a vuoto. La finestra della macchina si
//! collega a quel processo e decide che cosa passa (`ui/appunti.rs`).

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const APPUNTI: u32 = 4;
pub const CAPACITA: u32 = 6;
pub const PRENDI: u32 = 7;
pub const CHIEDI: u32 = 8;
pub const LASCIA: u32 = 9;

pub const NIENTE: u32 = 0;
pub const TESTO: u32 = 1;
pub const PNG: u32 = 2;

/// Capacità (numero del bit).
pub const CAP_A_RICHIESTA: u32 = 5;
pub const CAP_SELEZIONE: u32 = 6;
pub const CAP_CRLF: u32 = 9;

/// Dati per blocco e messaggio più grande accettato dall'ospite.
const BLOCCO: usize = 2048;
const MASSIMO: usize = 256 << 20;
const TESTATA: usize = 20;

/// Riconosce gli stati salvati con questo canale (vedi `Canale::dello_stato`).
const MARCA: &[u8] = b"\nBISARCA canale=appunti\n";

#[derive(Debug, Clone, PartialEq)]
pub struct Messaggio {
    pub tipo: u32,
    pub dati: Vec<u8>,
}

impl Messaggio {
    pub fn nuovo(tipo: u32, dati: Vec<u8>) -> Messaggio {
        Messaggio { tipo, dati }
    }

    /// Per la selezione «appunti» (0), con numeri a 32 bit e poi dati.
    pub fn appunti(tipo: u32, selezione: bool, numeri: &[u32], dati: &[u8]) -> Messaggio {
        let mut v = Vec::with_capacity(4 + numeri.len() * 4 + dati.len());
        if selezione {
            v.extend([0; 4]);
        }
        numeri.iter().for_each(|n| v.extend(n.to_le_bytes()));
        v.extend(dati);
        Messaggio { tipo, dati: v }
    }

    pub fn capacita(richiesta: bool, bit: &[u32]) -> Messaggio {
        let b = bit.iter().fold(0u32, |a, b| a | 1 << b);
        Messaggio::appunti(CAPACITA, false, &[richiesta as u32, b], &[])
    }

    pub fn numero(&self, i: usize) -> Option<u32> {
        self.dati.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn in_byte(&self) -> Vec<u8> {
        let mut m = Vec::with_capacity(TESTATA + self.dati.len());
        m.extend(1u32.to_le_bytes());
        m.extend(self.tipo.to_le_bytes());
        m.extend(0u64.to_le_bytes());
        m.extend((self.dati.len() as u32).to_le_bytes());
        m.extend(&self.dati);
        let mut v = Vec::with_capacity(m.len() + (m.len() / BLOCCO + 1) * 8);
        for b in m.chunks(BLOCCO) {
            v.extend(1u32.to_le_bytes());
            v.extend((b.len() as u32).to_le_bytes());
            v.extend(b);
        }
        v
    }
}

/// Ricompone i messaggi dai blocchi.
#[derive(Default)]
pub struct Lettore {
    grezzi: Vec<u8>,
}

impl Lettore {
    /// Prossimo messaggio; errore se il canale si chiude o i dati non tornano.
    pub fn leggi(&mut self, da: &mut impl Read) -> std::io::Result<Messaggio> {
        let guasto = || std::io::Error::new(std::io::ErrorKind::InvalidData, "messaggio non valido");
        loop {
            if self.grezzi.len() >= TESTATA {
                let n = |i: usize| u32::from_le_bytes([self.grezzi[i], self.grezzi[i + 1], self.grezzi[i + 2], self.grezzi[i + 3]]);
                let lungo = n(16) as usize;
                if n(0) != 1 || lungo > MASSIMO {
                    return Err(guasto());
                }
                if self.grezzi.len() >= TESTATA + lungo {
                    let tipo = n(4);
                    let resto = self.grezzi.split_off(TESTATA + lungo);
                    let dati = std::mem::replace(&mut self.grezzi, resto).split_off(TESTATA);
                    return Ok(Messaggio { tipo, dati });
                }
            }
            let mut t = [0u8; 8];
            da.read_exact(&mut t)?;
            let porta = u32::from_le_bytes([t[0], t[1], t[2], t[3]]);
            let lungo = u32::from_le_bytes([t[4], t[5], t[6], t[7]]) as usize;
            // spice-vdagent manda un messaggio intero, anche di MB, in un blocco solo
            if lungo > MASSIMO + TESTATA {
                return Err(guasto());
            }
            let prima = self.grezzi.len();
            // la memoria cresce con i dati arrivati, non con la lunghezza dichiarata
            if da.by_ref().take(lungo as u64).read_to_end(&mut self.grezzi)? < lungo {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            if porta != 1 {
                self.grezzi.truncate(prima);
            }
        }
    }
}

// ------------------------------------------------------------------ processo che tiene il canale

/// `bisarca --appunti <cartella dei socket>`: finisce con la macchina.
pub fn da_riga(run: &Path) -> Result<(), String> {
    let e = |x: std::io::Error| x.to_string();
    let nostro = run.join("appunti.sock");
    let _ = std::fs::remove_file(&nostro);
    let ascolto = UnixListener::bind(&nostro).map_err(e)?;
    // la finestra collegata, col suo numero d'ordine, e il canale verso QEMU
    let finestra: Finestra = Default::default();
    let verso: Arc<Mutex<Option<UnixStream>>> = Default::default();
    let (f, v) = (finestra.clone(), verso.clone());
    let mut ascolto = Some(ascolto);
    loop {
        let mut prove = 0;
        let mut qemu = loop {
            match UnixStream::connect(run.join("vdagent.sock")) {
                Ok(s) => break s,
                Err(x) if prove > 600 => return Err(e(x)),
                Err(_) => prove += 1,
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        *verso.lock().unwrap() = Some(qemu.try_clone().map_err(e)?);
        if let Some(a) = ascolto.take() {
            let (f, v) = (f.clone(), v.clone());
            std::thread::spawn(move || accogli(a, f, v));
        }
        let mut l = Lettore::default();
        let errore = loop {
            let m = match l.leggi(&mut qemu) {
                Ok(m) => m,
                Err(x) => break x,
            };
            let mut g = finestra.lock().unwrap();
            if g.as_mut().is_some_and(|(_, s)| s.write_all(&m.in_byte()).is_err()) {
                if let Some((_, s)) = g.take() {
                    let _ = s.shutdown(std::net::Shutdown::Both);
                }
            }
        };
        if errore.kind() != std::io::ErrorKind::InvalidData {
            return Ok(()); // la macchina è finita
        }
        // dati senza senso: ricollegandosi, l'agente ricomincia da capo
        let _ = qemu.shutdown(std::net::Shutdown::Both);
        std::thread::sleep(Duration::from_millis(500));
    }
}

type Finestra = Arc<Mutex<Option<(u64, UnixStream)>>>;

fn accogli(ascolto: UnixListener, finestra: Finestra, verso: Arc<Mutex<Option<UnixStream>>>) {
    let manda = |verso: &Mutex<Option<UnixStream>>, m: &Messaggio| verso.lock().unwrap().as_mut().is_some_and(|s| s.write_all(&m.in_byte()).is_ok());
    for (n, s) in ascolto.incoming().flatten().enumerate() {
        let (n, Ok(mut s2)) = (n as u64, s.try_clone()) else { continue };
        let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
        if let Some((_, vecchia)) = finestra.lock().unwrap().replace((n, s)) {
            let _ = vecchia.shutdown(std::net::Shutdown::Both);
        }
        let (finestra, verso) = (finestra.clone(), verso.clone());
        std::thread::spawn(move || {
            let mut l = Lettore::default();
            let mut lascia = None;
            while let Ok(m) = l.leggi(&mut s2) {
                match m.tipo {
                    PRENDI => lascia = Some(m.dati.iter().take(4).copied().collect::<Vec<u8>>()),
                    LASCIA => lascia = None,
                    _ => {}
                }
                // se QEMU si sta ricollegando il messaggio si perde, ma la finestra resta
                manda(&verso, &m);
            }
            let mut g = finestra.lock().unwrap();
            if g.as_ref().is_some_and(|(k, _)| *k == n) {
                *g = None;
                drop(g);
                // chiusa la finestra, nell'ospite non resta un contenuto che nessuno può più dare
                if let Some(sel) = lascia {
                    manda(&verso, &Messaggio::nuovo(LASCIA, sel));
                }
            }
        });
    }
}

/// Avvia il processo che tiene il canale.
pub fn avvia(run: &Path) -> Result<(), String> {
    if cfg!(test) {
        // nei test l'eseguibile è quello dei test
        let run = run.to_path_buf();
        std::thread::spawn(move || da_riga(&run));
        return Ok(());
    }
    let exe = crate::motore::bisarca().map_err(|e| e.to_string())?;
    let nulla = std::process::Stdio::null;
    let mut p = std::process::Command::new(exe).arg("--appunti").arg(run).stdin(nulla()).stdout(nulla()).stderr(nulla()).spawn().map_err(|e| format!("appunti: {e}"))?;
    std::thread::spawn(move || p.wait());
    Ok(())
}

// ------------------------------------------------------------------ stati salvati

/// Canale degli appunti della macchina virtuale.
#[derive(Debug, Clone, PartialEq)]
pub enum Canale {
    Nessuno,
    /// Quello di QEMU, per la finestra di QEMU: solo testo, nei due sensi.
    Qemu,
    /// Il nostro, con questo socket.
    Nostro(std::path::PathBuf),
}

/// Aggiunge in coda allo stato salvato la marca del canale (QEMU smette di
/// leggere prima): alla ripresa la macchina deve avere gli stessi dispositivi.
pub fn marca_stato(file: &Path) -> std::io::Result<()> {
    std::fs::OpenOptions::new().append(true).open(file)?.write_all(MARCA)
}

/// Canale che aveva la macchina quando si è salvato lo stato; anche gli stati
/// delle versioni fino alla 0.7.0, senza marca, si devono riaprire.
pub fn canale_dello_stato(file: &Path, nostro: &Path) -> Canale {
    use std::io::{Seek, SeekFrom};
    let mut coda = Vec::new();
    if let Ok(mut f) = std::fs::File::open(file) {
        let lungo = f.metadata().map(|m| m.len()).unwrap_or(0);
        // la descrizione dei dispositivi, in fondo, sta in poche centinaia di kB
        let _ = f.seek(SeekFrom::Start(lungo.saturating_sub(4 << 20)));
        let _ = f.read_to_end(&mut coda);
    }
    if coda.ends_with(MARCA) {
        Canale::Nostro(nostro.into())
    } else if coda.windows(17).any(|w| w == b"\"name\": \"vdagent\"") {
        Canale::Qemu
    } else {
        Canale::Nessuno
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn messaggi_a_blocchi() {
        let grande = Messaggio::appunti(APPUNTI, true, &[PNG], &(0..100_000u32).map(|i| i as u8).collect::<Vec<_>>());
        let piccolo = Messaggio::capacita(true, &[CAP_A_RICHIESTA, CAP_SELEZIONE]);
        assert_eq!(piccolo.dati, [1, 0, 0, 0, 0x60, 0, 0, 0]);
        let mut b = grande.in_byte();
        assert_eq!(b[..8], [1, 0, 0, 0, 0, 8, 0, 0]);
        // un blocco per il server SPICE, in mezzo, va saltato
        b.extend([2, 0, 0, 0, 3, 0, 0, 0, 9, 9, 9]);
        b.extend(piccolo.in_byte());
        let (mut l, mut da) = (Lettore::default(), &b[..]);
        assert_eq!(l.leggi(&mut da).unwrap(), grande);
        assert_eq!(l.leggi(&mut da).unwrap(), piccolo);
        assert!(l.leggi(&mut da).is_err());
        // tutto in un blocco solo, come fa l'agente vero
        let intero: Vec<u8> = [1u32.to_le_bytes(), (TESTATA as u32 + grande.dati.len() as u32).to_le_bytes(), 1u32.to_le_bytes(), APPUNTI.to_le_bytes(), [0; 4], [0; 4], (grande.dati.len() as u32).to_le_bytes()]
            .concat()
            .into_iter()
            .chain(grande.dati.iter().copied())
            .collect();
        assert_eq!(Lettore::default().leggi(&mut &intero[..]).unwrap(), grande);
        // dati senza senso
        assert!(Lettore::default().leggi(&mut &[1, 0, 0, 0, 255, 255, 255, 255][..]).is_err());
    }

    #[test]
    fn canale_e_finestre() {
        let d = std::env::temp_dir().join(format!("bisarca-appunti-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let qemu = UnixListener::bind(d.join("vdagent.sock")).unwrap();
        avvia(&d).unwrap();
        let (mut ospite, _) = qemu.accept().unwrap();
        ospite.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut lo = Lettore::default();
        // senza finestra i messaggi dell'ospite si scartano e non lo bloccano
        for _ in 0..200 {
            ospite.write_all(&Messaggio::nuovo(APPUNTI, vec![7; 5000]).in_byte()).unwrap();
        }
        let prendi = Messaggio::appunti(PRENDI, true, &[TESTO], &[]);
        for _ in 0..2 {
            let mut f = UnixStream::connect(d.join("appunti.sock")).unwrap();
            f.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            f.write_all(&prendi.in_byte()).unwrap();
            assert_eq!(lo.leggi(&mut ospite).unwrap(), prendi);
            let chiedi = Messaggio::appunti(CHIEDI, true, &[TESTO], &[]);
            ospite.write_all(&chiedi.in_byte()).unwrap();
            let mut lf = Lettore::default();
            while lf.leggi(&mut f).unwrap() != chiedi {}
            // chiusa la finestra, l'ospite lascia gli appunti
            drop(f);
            assert_eq!(lo.leggi(&mut ospite).unwrap(), Messaggio::nuovo(LASCIA, vec![0; 4]));
        }
        // dati non validi: il canale si riapre da solo
        ospite.write_all(&[1, 0, 0, 0, 255, 255, 255, 255]).unwrap();
        let (mut ospite, _) = qemu.accept().unwrap();
        let mut f = UnixStream::connect(d.join("appunti.sock")).unwrap();
        f.write_all(&prendi.in_byte()).unwrap();
        ospite.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(Lettore::default().leggi(&mut ospite).unwrap(), prendi);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn stati_vecchi_e_nuovi() {
        let f = std::env::temp_dir().join(format!("bisarca-stato-{}", std::process::id()));
        let n = Path::new("/run/v");
        std::fs::write(&f, b"QEVM....{\"name\": \"virtio-console\"}").unwrap();
        assert_eq!(canale_dello_stato(&f, n), Canale::Nessuno);
        marca_stato(&f).unwrap();
        assert_eq!(canale_dello_stato(&f, n), Canale::Nostro(n.into()));
        std::fs::write(&f, b"QEVM....{\"name\": \"vdagent\", \"instance_id\": 0}").unwrap();
        assert_eq!(canale_dello_stato(&f, n), Canale::Qemu);
        std::fs::remove_file(&f).unwrap();
    }
}
