// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Registrazione dello schermo e dell'audio di una macchina in un file WebM,
//! come VirtualBox. È un processo a parte (`bisarca --registra <file.json>`),
//! così continua anche se il gestore viene chiuso e finisce da sé quando la
//! macchina si spegne.
//!
//! Le immagini e l'audio arrivano da QEMU con un server VNC locale (socket
//! nella cartella di runtime, separato dallo schermo remoto), uno per schermo:
//! ogni schermo scelto ha il suo filmato. La posizione del puntatore il VNC non
//! la dice: arriva dallo schermo su D-Bus (`schermo_dbus`). Video in AV1
//! (rav1e), audio in Opus (opus-rs), contenitore WebM scritto qui.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rav1e::prelude as av1;
use serde::{Deserialize, Serialize};

use crate::vm::Vm;

const HZ: usize = 48000;
/// Campioni di un pacchetto Opus (20 ms).
const PACCHETTO: usize = HZ / 50;
/// L'audio viene scritto con questo ritardo: tollera le irregolarità di arrivo.
const RITARDO_AUDIO: f64 = 0.25;
/// Ogni quanti secondi un fotogramma completo (per spostarsi nel filmato).
const SECONDI_CHIAVE: f64 = 5.0;
/// Quando lo schermo si ferma, fotogrammi in più che rendono nitida l'immagine
/// (durante il movimento la compressione è più forte).
const RIFINITURE: u32 = 12;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Parametri {
    pub socket: PathBuf,
    pub file: PathBuf,
    pub titolo: String,
    pub video: bool,
    pub audio: bool,
    pub larghezza: usize,
    pub altezza: usize,
    pub fps: u32,
    pub kbps_video: u32,
    pub kbps_audio: u32,
    /// Quale schermo della macchina, dal primo (0).
    pub schermo: usize,
    /// Fili di esecuzione del codificatore.
    pub fili: usize,
}

/// Quello che fa il processo `--registra`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lavoro {
    /// Un filmato per schermo.
    pub filmati: Vec<Parametri>,
    /// Canale di comando di QEMU, se può dire dov'è il puntatore.
    pub puntatore: Option<PathBuf>,
    /// La scheda dà la posizione dell'angolo dell'immagine (VirtIO GPU) e non
    /// quella della punta (QXL).
    pub angolo: bool,
}

impl Lavoro {
    /// Dalle impostazioni della macchina; senza filmati se non c'è niente da registrare.
    pub fn da_vm(vm: &Vm, percorso_vm: &Path, run: &Path, adesso: &str) -> Lavoro {
        let mut scelti: Vec<u32> = vm.schermo.schermi_registrati.iter().copied().filter(|k| *k < crate::qemu::schermi(vm)).collect();
        scelti.sort_unstable();
        scelti.dedup();
        if vm.schermo.modalita_registrazione == "Solo audio" {
            // l'audio è uno solo: basta un file
            scelti.truncate(1);
        }
        let mut filmati: Vec<Parametri> = scelti.iter().filter_map(|k| Parametri::da_vm(vm, percorso_vm, run, *k as usize, adesso)).filter(|p| p.video || p.audio).collect();
        // metà dei processori in tutto: la macchina ha la precedenza
        let meta = std::thread::available_parallelism().map(|n| n.get() / 2).unwrap_or(1).clamp(1, 6);
        let n = filmati.len().max(1);
        filmati.iter_mut().for_each(|p| p.fili = (meta / n).max(1));
        let puo = crate::motore::schermo_dbus() && crate::motore::versione_qemu() >= PIU_ASCOLTI && filmati.iter().any(|p| p.video);
        Lavoro { filmati, puntatore: puo.then(|| run.join("qmp.sock")), angolo: vm.schermo.scheda != crate::vm::SchedaGrafica::Qxl || !crate::motore::qxl() }
    }
}

/// Primo QEMU provato con più ascoltatori dello schermo insieme. Con altre
/// versioni la finestra della macchina potrebbe smettere di aggiornarsi: meglio
/// un filmato senza puntatore.
const PIU_ASCOLTI: (u32, u32) = (11, 2);

/// Kbit al secondo per la qualità audio scelta (bassa, media, alta).
pub fn kbps_audio(qualita: u32) -> u32 {
    match qualita {
        0 | 1 => 64,
        2 => 128,
        _ => 192,
    }
}

/// Socket del server VNC di uno schermo.
fn socket(run: &Path, schermo: usize) -> PathBuf {
    run.join(if schermo == 0 { "registra.sock".to_string() } else { format!("registra{schermo}.sock") })
}

impl Parametri {
    /// Dalle impostazioni della macchina. `None` se la registrazione è spenta.
    fn da_vm(vm: &Vm, percorso_vm: &Path, run: &Path, schermo: usize, adesso: &str) -> Option<Parametri> {
        let s = &vm.schermo;
        if !s.registrazione {
            return None;
        }
        let audio_vm = vm.audio.abilitato && (vm.audio.uscita || vm.audio.ingresso);
        Some(Parametri {
            socket: socket(run, schermo),
            file: nome_file(&s.percorso_registrazione, &vm.nome, percorso_vm.parent().unwrap_or(Path::new(".")), schermo, adesso),
            schermo,
            fili: 1,
            titolo: vm.nome.clone(),
            video: s.modalita_registrazione != "Solo audio",
            audio: s.modalita_registrazione != "Solo video" && audio_vm,
            larghezza: (s.dimensioni_fotogramma.0 as usize).clamp(16, 8192) & !1,
            altezza: (s.dimensioni_fotogramma.1 as usize).clamp(16, 8192) & !1,
            fps: s.fotogrammi_al_secondo.clamp(1, 60),
            kbps_video: s.qualita_video_kbps.max(32),
            kbps_audio: kbps_audio(s.qualita_audio),
        })
    }
}

/// Nome del filmato: quello scelto, o come VirtualBox
/// `<macchina>-<data e ora>-screen0.webm` nella cartella della macchina. Al nome
/// scelto si aggiunge lo schermo solo dal secondo in poi.
/// Un filmato esistente non viene mai sovrascritto.
fn nome_file(scelto: &str, nome_vm: &str, cartella_vm: &Path, schermo: usize, adesso: &str) -> PathBuf {
    let pulito: String = nome_vm.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let automatico = format!("{pulito}-{adesso}-screen{schermo}.webm");
    let scelto = scelto.trim();
    if scelto.is_empty() {
        return cartella_vm.join(automatico);
    }
    let p = cartella_vm.join(scelto);
    if p.is_dir() || scelto.ends_with('/') {
        return p.join(automatico);
    }
    let mut p = p.with_extension("webm");
    if schermo > 0 {
        let base = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        p.set_file_name(format!("{base}-screen{schermo}.webm"));
    }
    if !p.exists() {
        return p;
    }
    let base = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    p.with_file_name(format!("{base}-{adesso}.webm"))
}

// ------------------------------------------------------------------ WebM

fn dimensione(n: u64) -> Vec<u8> {
    for b in 1..=8u32 {
        if n < (1u64 << (7 * b)) - 1 {
            let v = n | 1u64 << (7 * b);
            return v.to_be_bytes()[8 - b as usize..].to_vec();
        }
    }
    unreachable!("elemento troppo grande")
}

fn elemento(id: u32, dati: &[u8]) -> Vec<u8> {
    let i = id.to_be_bytes();
    let mut v = i[i.iter().position(|b| *b != 0).unwrap_or(3)..].to_vec();
    v.extend(dimensione(dati.len() as u64));
    v.extend_from_slice(dati);
    v
}

fn intero(id: u32, n: u64) -> Vec<u8> {
    let b = n.to_be_bytes();
    elemento(id, &b[b.iter().position(|x| *x != 0).unwrap_or(7)..])
}

fn reale(id: u32, n: f64) -> Vec<u8> {
    elemento(id, &n.to_be_bytes())
}

const TRACCIA_VIDEO: u8 = 1;
const TRACCIA_AUDIO: u8 = 2;
/// Spazio lasciato all'inizio per l'indice (SeekHead), scritto alla fine.
const SPAZIO_INDICE: usize = 96;

struct Blocco {
    ms: u64,
    traccia: u8,
    chiave: bool,
    dati: Vec<u8>,
}

struct Webm {
    f: File,
    inizio_segmento: u64,
    pos_indice: u64,
    pos_info: u64,
    pos_tracce: u64,
    pos_durata: u64,
    /// Blocchi non ancora scritti: vanno messi in ordine di tempo.
    attesa: Vec<Blocco>,
    gruppo: Vec<u8>,
    gruppo_ms: Option<u64>,
    /// (tempo, posizione) dei gruppi da cui si può ripartire.
    punti: Vec<(u64, u64)>,
    video: bool,
}

impl Webm {
    /// `video`: larghezza, altezza e intestazione AV1; `audio`: ritardo di Opus in campioni.
    fn crea(file: &Path, titolo: &str, video: Option<(usize, usize, &[u8])>, audio: Option<usize>) -> io::Result<Webm> {
        let mut f = File::options().write(true).create_new(true).open(file)?;
        let testa = [
            intero(0x4286, 1), intero(0x42F7, 1), intero(0x42F2, 4), intero(0x42F3, 8),
            elemento(0x4282, b"webm"), intero(0x4287, 4), intero(0x4285, 2),
        ]
        .concat();
        f.write_all(&elemento(0x1A45DFA3, &testa))?;
        // dimensione ignota finché si registra: se il computer si spegne il
        // filmato resta leggibile
        f.write_all(&[0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF])?;
        let inizio_segmento = f.stream_position()?;
        let pos_indice = inizio_segmento;
        f.write_all(&elemento(0xEC, &[0; SPAZIO_INDICE - 2]))?;
        let pos_info = f.stream_position()?;
        let app = format!("Bisarca VM {}", env!("CARGO_PKG_VERSION"));
        // la durata è l'ultimo elemento: si riscrive alla fine
        let info = [
            intero(0x2AD7B1, 1_000_000), elemento(0x7BA9, titolo.as_bytes()),
            elemento(0x4D80, app.as_bytes()), elemento(0x5741, app.as_bytes()), reale(0x4489, 0.0),
        ]
        .concat();
        f.write_all(&elemento(0x1549A966, &info))?;
        let pos_tracce = f.stream_position()?;
        let mut tracce = Vec::new();
        if let Some((l, a, privati)) = video {
            tracce.extend(elemento(0xAE, &[
                intero(0xD7, TRACCIA_VIDEO as u64), intero(0x73C5, 1), intero(0x9C, 0), intero(0x83, 1),
                elemento(0x86, b"V_AV1"), elemento(0x63A2, privati),
                elemento(0xE0, &[intero(0xB0, l as u64), intero(0xBA, a as u64)].concat()),
            ].concat()));
        }
        if let Some(ritardo) = audio {
            let mut testa = b"OpusHead\x01\x02".to_vec();
            testa.extend((ritardo as u16).to_le_bytes());
            testa.extend((HZ as u32).to_le_bytes());
            testa.extend([0, 0, 0]);
            tracce.extend(elemento(0xAE, &[
                intero(0xD7, TRACCIA_AUDIO as u64), intero(0x73C5, 2), intero(0x9C, 0), intero(0x83, 2),
                elemento(0x86, b"A_OPUS"), elemento(0x63A2, &testa),
                intero(0x56AA, ritardo as u64 * 1_000_000_000 / HZ as u64), intero(0x56BB, 80_000_000),
                elemento(0xE1, &[reale(0xB5, HZ as f64), intero(0x9F, 2)].concat()),
            ].concat()));
        }
        f.write_all(&elemento(0x1654AE6B, &tracce))?;
        Ok(Webm {
            f, inizio_segmento, pos_indice, pos_info, pos_tracce, pos_durata: pos_tracce - 8,
            attesa: Vec::new(), gruppo: Vec::new(), gruppo_ms: None, punti: Vec::new(), video: video.is_some(),
        })
    }

    fn blocco(&mut self, traccia: u8, ms: u64, chiave: bool, dati: Vec<u8>) {
        self.attesa.push(Blocco { ms, traccia, chiave, dati });
    }

    /// Scrive i blocchi fino a questo istante (da lì in poi ne possono arrivare altri).
    fn scrivi_fino_a(&mut self, ms: u64) -> io::Result<()> {
        self.attesa.sort_by_key(|b| (b.ms, b.traccia));
        let n = self.attesa.partition_point(|b| b.ms <= ms);
        for b in self.attesa.drain(..n).collect::<Vec<_>>() {
            let punto = b.chiave && (b.traccia == TRACCIA_VIDEO || !self.video);
            let nuovo = match self.gruppo_ms {
                None => true,
                Some(g) => {
                    // il tempo nel gruppo è di 16 bit; un fotogramma chiave ne apre uno nuovo
                    let da = b.ms - g;
                    da > 30_000 || (punto && (b.traccia == TRACCIA_VIDEO || da >= 2000))
                }
            };
            if nuovo {
                self.chiudi_gruppo()?;
                self.gruppo_ms = Some(b.ms);
                if punto {
                    self.punti.push((b.ms, self.f.stream_position()? - self.inizio_segmento));
                }
            }
            let rel = (b.ms - self.gruppo_ms.unwrap_or(b.ms)) as i16;
            let mut d = vec![0x80 | b.traccia];
            d.extend(rel.to_be_bytes());
            d.push(if b.chiave { 0x80 } else { 0 });
            d.extend(b.dati);
            self.gruppo.extend(elemento(0xA3, &d));
        }
        Ok(())
    }

    fn chiudi_gruppo(&mut self) -> io::Result<()> {
        if let Some(ms) = self.gruppo_ms.take() {
            let mut d = intero(0xE7, ms);
            d.append(&mut self.gruppo);
            self.f.write_all(&elemento(0x1F43B675, &d))?;
        }
        Ok(())
    }

    fn finisci(mut self, durata_ms: u64) -> io::Result<()> {
        self.scrivi_fino_a(u64::MAX)?;
        self.chiudi_gruppo()?;
        let pos_punti = self.f.stream_position()?;
        let traccia = if self.video { TRACCIA_VIDEO } else { TRACCIA_AUDIO } as u64;
        let punti: Vec<u8> = self
            .punti
            .iter()
            .flat_map(|(ms, pos)| elemento(0xBB, &[intero(0xB3, *ms), elemento(0xB7, &[intero(0xF7, traccia), intero(0xF1, *pos)].concat())].concat()))
            .collect();
        if !punti.is_empty() {
            self.f.write_all(&elemento(0x1C53BB6B, &punti))?;
        }
        let fine = self.f.stream_position()?;
        let voce = |id: u32, pos: u64| elemento(0x4DBB, &[elemento(0x53AB, &id.to_be_bytes()), intero(0x53AC, pos - self.inizio_segmento)].concat());
        let mut voci = [voce(0x1549A966, self.pos_info), voce(0x1654AE6B, self.pos_tracce)].concat();
        if !punti.is_empty() {
            voci.extend(voce(0x1C53BB6B, pos_punti));
        }
        let mut indice = elemento(0x114D9B74, &voci);
        let resto = SPAZIO_INDICE - indice.len();
        indice.extend(elemento(0xEC, &vec![0; resto - 2]));
        self.f.seek(SeekFrom::Start(self.pos_indice))?;
        self.f.write_all(&indice)?;
        self.f.seek(SeekFrom::Start(self.pos_durata))?;
        self.f.write_all(&(durata_ms as f64).to_be_bytes())?;
        self.f.seek(SeekFrom::Start(self.inizio_segmento - 7))?;
        self.f.write_all(&(fine - self.inizio_segmento).to_be_bytes()[1..])?;
        self.f.sync_all()
    }
}

// --------------------------------------------------------------- Immagini

/// Immagine RGB a 32 bit (B, G, R, x), come la manda QEMU.
#[derive(Default)]
struct Immagine {
    l: usize,
    a: usize,
    dati: Vec<u8>,
}

/// Porta l'immagine nel fotogramma del filmato, in YUV 4:2:0 (BT.709, 16-235):
/// rimpicciolita se è più grande, centrata con bordi neri se è più piccola.
fn in_yuv(im: &Immagine, l: usize, a: usize) -> [Vec<u8>; 3] {
    let mut y = vec![16u8; l * a];
    let mut u = vec![128u8; l / 2 * (a / 2)];
    let mut v = u.clone();
    if im.l == 0 || im.a == 0 {
        return [y, u, v];
    }
    let scala = (l as f64 / im.l as f64).min(a as f64 / im.a as f64).min(1.0);
    let (nl, na) = (((im.l as f64 * scala).round() as usize).clamp(1, l), ((im.a as f64 * scala).round() as usize).clamp(1, a));
    let (dx, dy) = ((l - nl) / 2 & !1, (a - na) / 2 & !1);
    // per ogni punto: i due vicini e il peso del secondo (su 256)
    let vicini = |n: usize, sorg: usize| -> Vec<(usize, usize, i32)> {
        (0..n)
            .map(|i| {
                let p = ((i as f64 + 0.5) * sorg as f64 / n as f64 - 0.5).clamp(0.0, (sorg - 1) as f64);
                (p as usize, (p as usize + 1).min(sorg - 1), (p.fract() * 256.0) as i32)
            })
            .collect()
    };
    let (xs, ys) = (vicini(nl, im.l), vicini(na, im.a));
    let mut rgb = vec![[0i32; 3]; l * 2];
    for coppia in 0..na.div_ceil(2) {
        for (j, riga) in rgb.chunks_mut(l).enumerate() {
            let r = (coppia * 2 + j).min(na - 1);
            let (y0, y1, fy) = ys[r];
            let (r0, r1) = (&im.dati[y0 * im.l * 4..][..im.l * 4], &im.dati[y1 * im.l * 4..][..im.l * 4]);
            for (x, &(x0, x1, fx)) in xs.iter().enumerate() {
                let p = &mut riga[x];
                if fx == 0 && fy == 0 {
                    *p = [r0[x0 * 4] as i32, r0[x0 * 4 + 1] as i32, r0[x0 * 4 + 2] as i32];
                } else {
                    for (c, z) in p.iter_mut().enumerate() {
                        let alto = r0[x0 * 4 + c] as i32 * (256 - fx) + r0[x1 * 4 + c] as i32 * fx;
                        let basso = r1[x0 * 4 + c] as i32 * (256 - fx) + r1[x1 * 4 + c] as i32 * fx;
                        *z = (alto * (256 - fy) + basso * fy) >> 16;
                    }
                }
                let [b, g, r_] = *p;
                if coppia * 2 + j < na {
                    y[(dy + r) * l + dx + x] = (16 + ((47 * r_ + 157 * g + 16 * b + 128) >> 8)) as u8;
                }
            }
        }
        for x in 0..nl.div_ceil(2) {
            let x1 = (x * 2 + 1).min(nl - 1);
            let mut m = [0i32; 3];
            for q in [x * 2, x1, l + x * 2, l + x1] {
                for c in 0..3 {
                    m[c] += rgb[q][c];
                }
            }
            let [b, g, r] = m;
            let k = (dy / 2 + coppia) * (l / 2) + dx / 2 + x;
            if k < u.len() {
                u[k] = (128 + ((-26 * r - 86 * g + 112 * b + 512) >> 10)).clamp(16, 240) as u8;
                v[k] = (128 + ((112 * r - 102 * g - 10 * b + 512) >> 10)).clamp(16, 240) as u8;
            }
        }
    }
    [y, u, v]
}

// ------------------------------------------------------------- Puntatore

/// Puntatore della macchina su uno schermo.
#[derive(Default)]
struct Puntatore {
    /// Larghezza, altezza, punta, pixel BGRA già moltiplicati per l'alfa.
    forma: Option<(i32, i32, (i32, i32), Vec<u8>)>,
    posto: (i32, i32),
    visibile: bool,
    cambiato: bool,
}

impl Puntatore {
    fn evento(&mut self, ev: crate::schermo_dbus::Evento) {
        use crate::schermo_dbus::Evento;
        match ev {
            Evento::Puntatore(l, a, hx, hy, dati) if l > 0 && a > 0 && dati.len() >= l as usize * a as usize * 4 => {
                self.cambiato |= self.visibile;
                self.forma = Some((l, a, (hx, hy), crate::schermo_dbus::moltiplicata(dati)));
            }
            Evento::Posizione(x, y, visibile) => {
                self.cambiato |= visibile != self.visibile || (visibile && (x, y) != self.posto);
                self.posto = (x, y);
                self.visibile = visibile;
            }
            _ => {}
        }
    }

    /// Lo disegna sull'immagine dello schermo.
    fn disegna(&self, im: &mut Immagine, angolo: bool) {
        let (true, Some((l, a, punta, dati))) = (self.visibile, &self.forma) else { return };
        let (x0, y0) = if angolo { self.posto } else { (self.posto.0 - punta.0, self.posto.1 - punta.1) };
        for (k, p) in dati.chunks_exact(4).take((l * a) as usize).enumerate() {
            let (x, y) = (x0 as i64 + k as i64 % *l as i64, y0 as i64 + k as i64 / *l as i64);
            if p[3] == 0 || x < 0 || y < 0 || x >= im.l as i64 || y >= im.a as i64 {
                continue;
            }
            let sotto = &mut im.dati[(y as usize * im.l + x as usize) * 4..][..3];
            for (s, c) in sotto.iter_mut().zip(p) {
                *s = (*c as u32 + *s as u32 * (255 - p[3] as u32) / 255).min(255) as u8;
            }
        }
    }
}

/// Segue i puntatori degli schermi registrati, finché servono. Prende il canale
/// D-Bus di QEMU solo per il tempo di registrarsi: se era della finestra della
/// macchina, lei si ricollega da sé (`appena_partita`).
fn segui_puntatori(qmp: PathBuf, schermi: Vec<(usize, std::sync::Weak<Mutex<Puntatore>>)>) {
    use crate::schermo_dbus::Collegamento;
    use gtk::glib;
    let ctx = glib::MainContext::new();
    let lavoro = async {
        let attesa = Instant::now();
        let c = loop {
            match Collegamento::nuovo(&qmp).await {
                Ok(c) => break c,
                Err(e) if attesa.elapsed() > Duration::from_secs(15) => return eprintln!("puntatore: {e}"),
                Err(_) => glib::timeout_future(Duration::from_millis(100)).await,
            }
        };
        let console = c.schermi().await;
        for (k, p) in &schermi {
            let Some(n) = console.get(*k) else {
                eprintln!("puntatore: lo schermo {} non c'è", k + 1);
                continue;
            };
            let p = p.clone();
            let f = move |ev| {
                if let Some(p) = p.upgrade() {
                    p.lock().unwrap().evento(ev);
                }
            };
            if let Err(e) = c.ascolta(*n, std::rc::Rc::new(f)).await {
                eprintln!("puntatore: {e}");
            }
        }
        let _ascolti = c.solo_ascolti();
        while schermi.iter().any(|(_, p)| p.strong_count() > 0) {
            glib::timeout_future(Duration::from_millis(500)).await;
        }
    };
    if ctx.with_thread_default(|| ctx.block_on(lavoro)).is_err() {
        eprintln!("puntatore: errore interno");
    }
}

/// Una registrazione partita da poco: può aver preso il canale dello schermo.
pub fn appena_partita(qmp: &Path) -> bool {
    let viva = std::fs::metadata(qmp.with_file_name(VIVA)).and_then(|m| m.modified());
    viva.is_ok_and(|t| t.elapsed().is_ok_and(|d| d < Duration::from_secs(20)))
}

// -------------------------------------------------------- Codificatore AV1

struct Video {
    ctx: av1::Context<u8>,
    l: usize,
    a: usize,
    /// Istanti dei fotogrammi consegnati e non ancora usciti.
    tempi: VecDeque<u64>,
    ultima_chiave: Option<u64>,
}

impl Video {
    fn nuovo(p: &Parametri) -> Result<Video, String> {
        let mut e = av1::EncoderConfig::with_speed_preset(10);
        e.width = p.larghezza;
        e.height = p.altezza;
        e.time_base = av1::Rational::new(1, p.fps as u64);
        e.bitrate = p.kbps_video as i32 * 1000;
        e.low_latency = true;
        e.pixel_range = av1::PixelRange::Limited;
        e.color_description = Some(av1::ColorDescription {
            color_primaries: av1::ColorPrimaries::BT709,
            transfer_characteristics: av1::TransferCharacteristics::BT709,
            matrix_coefficients: av1::MatrixCoefficients::BT709,
        });
        // con il limite predefinito (100) i dati superano di molto la qualità
        // scelta e il codificatore non sta al passo: misurati 17 fotogrammi/s
        // contro 29 con tutto lo schermo che scorre a 1024x768
        e.quantizer = 255;
        e.tune = av1::Tune::Psnr;
        e.tiles = 16;
        let ctx = av1::Config::new().with_encoder_config(e).with_threads(p.fili.max(1)).new_context().map_err(|e| format!("AV1: {e}"))?;
        Ok(Video { ctx, l: p.larghezza, a: p.altezza, tempi: VecDeque::new(), ultima_chiave: None })
    }

    fn fotogramma(&mut self, im: &Immagine, ms: u64, w: &mut Webm) -> Result<(), String> {
        let mut f = self.ctx.new_frame();
        let piani = in_yuv(im, self.l, self.a);
        for (i, p) in piani.iter().enumerate() {
            f.planes[i].copy_from_raw_u8(p, if i == 0 { self.l } else { self.l / 2 }, 1);
        }
        let chiave = self.ultima_chiave.map(|k| ms - k >= (SECONDI_CHIAVE * 1000.0) as u64).unwrap_or(true);
        if chiave {
            self.ultima_chiave = Some(ms);
        }
        let par = av1::FrameParameters {
            frame_type_override: if chiave { av1::FrameTypeOverride::Key } else { av1::FrameTypeOverride::No },
            ..Default::default()
        };
        self.tempi.push_back(ms);
        self.ctx.send_frame((f, par)).map_err(|e| format!("AV1: {e}"))?;
        self.ritira(w)
    }

    fn ritira(&mut self, w: &mut Webm) -> Result<(), String> {
        loop {
            match self.ctx.receive_packet() {
                Ok(p) => {
                    let ms = self.tempi.pop_front().ok_or("AV1: fotogramma inatteso")?;
                    // in WebM i delimitatori temporali non vanno scritti
                    let dati = p.data.strip_prefix(&[0x12, 0x00]).unwrap_or(&p.data).to_vec();
                    w.blocco(TRACCIA_VIDEO, ms, p.frame_type == av1::FrameType::KEY, dati);
                }
                Err(av1::EncoderStatus::Encoded) => continue,
                Err(av1::EncoderStatus::NeedMoreData) | Err(av1::EncoderStatus::LimitReached) => return Ok(()),
                Err(e) => return Err(format!("AV1: {e}")),
            }
        }
    }
}

// ----------------------------------------------------------------- Audio

/// Audio in arrivo messo sulla linea del tempo: QEMU manda i campioni solo
/// mentre la macchina suona, il resto è silenzio.
#[derive(Default)]
struct LineaAudio {
    campioni: VecDeque<i16>,
    /// Istanti (non valori) messi in coda dall'inizio.
    totale: u64,
}

impl LineaAudio {
    fn silenzio_fino_a(&mut self, pos: u64) {
        if pos > self.totale {
            self.campioni.extend(std::iter::repeat_n(0, (pos - self.totale) as usize * 2));
            self.totale = pos;
        }
    }

    /// Campioni stereo arrivati all'istante `t` (secondi).
    fn arrivo(&mut self, t: f64, dati: &[u8]) {
        let n = (dati.len() / 4) as u64;
        let atteso = ((t * HZ as f64) as u64).saturating_sub(n);
        // piccole irregolarità si ignorano, un vero buco diventa silenzio
        if atteso > self.totale + HZ as u64 / 10 {
            self.silenzio_fino_a(atteso);
        }
        // troppo in anticipo (macchina ripresa dopo una pausa): si scarta
        if self.totale > atteso + HZ as u64 {
            return;
        }
        self.campioni.extend(dati.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
        self.totale += n;
    }

    fn pacchetto(&mut self) -> Option<Vec<i16>> {
        (self.campioni.len() >= PACCHETTO * 2).then(|| self.campioni.drain(..PACCHETTO * 2).collect())
    }
}

struct Audio {
    enc: opus_rs::OpusEncoder,
    fatti: u64,
}

impl Audio {
    fn nuovo(kbps: u32) -> Result<Audio, String> {
        let mut enc = opus_rs::OpusEncoder::new(HZ as i32, 2, opus_rs::Application::Audio).map_err(|e| format!("Opus: {e}"))?;
        enc.bitrate_bps = kbps as i32 * 1000;
        Ok(Audio { enc, fatti: 0 })
    }

    fn codifica(&mut self, linea: &Mutex<LineaAudio>, fino_a: f64, w: &mut Webm) -> Result<(), String> {
        let fino = (fino_a.max(0.0) * HZ as f64) as u64;
        linea.lock().unwrap().silenzio_fino_a(fino);
        while (self.fatti + 1) * PACCHETTO as u64 <= fino {
            let Some(c) = linea.lock().unwrap().pacchetto() else { break };
            let mut buf = [0u8; 4000];
            let n = self.enc.encode_i16(&c, PACCHETTO, &mut buf).map_err(|e| format!("Opus: {e}"))?;
            w.blocco(TRACCIA_AUDIO, self.fatti * 20, true, buf[..n].to_vec());
            self.fatti += 1;
        }
        Ok(())
    }
}

// ------------------------------------------------------------ Client VNC

#[derive(Default)]
struct Schermo {
    im: Immagine,
    cambiata: bool,
    chiuso: bool,
}

fn leggi<const N: usize>(s: &mut impl Read) -> io::Result<[u8; N]> {
    let mut b = [0; N];
    s.read_exact(&mut b)?;
    Ok(b)
}

fn u16_be(b: &[u8]) -> usize {
    u16::from_be_bytes([b[0], b[1]]) as usize
}

/// Apertura della connessione; restituisce la dimensione dello schermo.
fn presentati(s: &mut (impl Read + Write), audio: bool) -> io::Result<(usize, usize)> {
    let errore = |t: &str| io::Error::other(t.to_string());
    let _: [u8; 12] = leggi(s)?;
    s.write_all(b"RFB 003.008\n")?;
    let [n] = leggi(s)?;
    let mut tipi = vec![0; n as usize];
    s.read_exact(&mut tipi)?;
    if !tipi.contains(&1) {
        return Err(errore("QEMU chiede una password sul canale di registrazione"));
    }
    s.write_all(&[1])?;
    if leggi::<4>(s)? != [0; 4] {
        return Err(errore("QEMU rifiuta la registrazione"));
    }
    s.write_all(&[1])?; // condivisa con altri
    let testa: [u8; 24] = leggi(s)?;
    let mut nome = vec![0; u32::from_be_bytes(testa[20..24].try_into().unwrap()) as usize];
    s.read_exact(&mut nome)?;
    // 32 bit, B G R x
    s.write_all(&[0, 0, 0, 0, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0])?;
    let mut codifiche: Vec<i32> = vec![0, -223]; // immagini semplici, cambio di dimensione
    if audio {
        codifiche.push(-259);
    }
    let mut m = vec![2, 0];
    m.extend((codifiche.len() as u16).to_be_bytes());
    codifiche.iter().for_each(|c| m.extend(c.to_be_bytes()));
    if audio {
        // 48 kHz stereo a 16 bit con segno, poi «accendi»
        m.extend([255, 1, 0, 2, 3, 2]);
        m.extend((HZ as u32).to_be_bytes());
        m.extend([255, 1, 0, 0]);
    }
    s.write_all(&m)?;
    Ok((u16_be(&testa[0..2]), u16_be(&testa[2..4])))
}

/// Legge i messaggi di QEMU finché la macchina non si spegne.
fn ascolta(s: &mut (impl Read + Write), video: bool, schermo: &Mutex<Schermo>, linea: &Mutex<LineaAudio>, inizio: Instant) -> io::Result<()> {
    // chiede l'immagine intera, poi a ogni risposta solo ciò che cambia
    let chiedi = |s: &mut dyn Write, solo_cambi: bool, im: &Immagine| {
        let mut m = vec![3, solo_cambi as u8, 0, 0, 0, 0];
        m.extend((im.l as u16).to_be_bytes());
        m.extend((im.a as u16).to_be_bytes());
        s.write_all(&m)
    };
    if video {
        chiedi(s, false, &schermo.lock().unwrap().im)?;
    }
    let mut dati = Vec::new();
    loop {
        match leggi::<1>(s)?[0] {
            0 => {
                let n = u16_be(&leggi::<3>(s)?[1..]);
                for _ in 0..n {
                    let r: [u8; 12] = leggi(s)?;
                    let (x, y, l, a) = (u16_be(&r[0..]), u16_be(&r[2..]), u16_be(&r[4..]), u16_be(&r[6..]));
                    match i32::from_be_bytes(r[8..12].try_into().unwrap()) {
                        0 => {
                            dati.resize(l * a * 4, 0);
                            s.read_exact(&mut dati)?;
                            let im = &mut schermo.lock().unwrap().im;
                            if l > 0 && x + l <= im.l && y + a <= im.a {
                                for (i, riga) in dati.chunks_exact(l * 4).enumerate() {
                                    let da = ((y + i) * im.l + x) * 4;
                                    im.dati[da..da + l * 4].copy_from_slice(riga);
                                }
                            }
                        }
                        -223 => schermo.lock().unwrap().im = Immagine { l, a, dati: vec![0; l * a * 4] },
                        -259 => {}
                        c => return Err(io::Error::other(format!("codifica VNC {c} inattesa"))),
                    }
                }
                let mut sc = schermo.lock().unwrap();
                sc.cambiata = true;
                chiedi(s, true, &sc.im)?;
            }
            1 => {
                let n = u16_be(&leggi::<5>(s)?[3..]);
                dati.resize(n * 6, 0);
                s.read_exact(&mut dati)?;
            }
            2 => {}
            3 => {
                let t: [u8; 7] = leggi(s)?;
                let n = i32::from_be_bytes(t[3..7].try_into().unwrap()).unsigned_abs() as usize;
                dati.resize(n, 0);
                s.read_exact(&mut dati)?;
            }
            255 => {
                let t: [u8; 3] = leggi(s)?;
                if t[0] == 1 && u16_be(&t[1..]) == 2 {
                    let n = u32::from_be_bytes(leggi(s)?) as usize;
                    dati.resize(n, 0);
                    s.read_exact(&mut dati)?;
                    linea.lock().unwrap().arrivo(inizio.elapsed().as_secs_f64(), &dati);
                }
            }
            m => return Err(io::Error::other(format!("messaggio VNC {m} inatteso"))),
        }
    }
}

/// Registra tutti gli schermi scelti finché la macchina è accesa. Bloccante.
#[cfg(unix)]
pub fn registra(lavoro: &Lavoro) -> Result<(), String> {
    let puntatori: Vec<Arc<Mutex<Puntatore>>> = lavoro.filmati.iter().map(|_| Default::default()).collect();
    if let Some(qmp) = lavoro.puntatore.clone() {
        let v = lavoro.filmati.iter().zip(&puntatori).filter(|(p, _)| p.video).map(|(p, a)| (p.schermo, Arc::downgrade(a))).collect();
        std::thread::spawn(move || segui_puntatori(qmp, v));
    }
    // uno schermo che non si riesce a registrare non ferma gli altri
    let esiti: Vec<Result<(), String>> = std::thread::scope(|s| {
        let fili: Vec<_> = lavoro.filmati.iter().zip(&puntatori).map(|(p, a)| s.spawn(|| registra_schermo(p, a, lavoro.angolo))).collect();
        fili.into_iter().map(|f| f.join().unwrap_or_else(|_| Err("errore interno".into()))).collect()
    });
    let errori: Vec<String> = esiti.into_iter().zip(&lavoro.filmati).filter_map(|(e, p)| e.err().map(|e| format!("schermo {}: {e}", p.schermo + 1))).collect();
    if errori.is_empty() { Ok(()) } else { Err(errori.join("\n")) }
}

#[cfg(unix)]
fn registra_schermo(p: &Parametri, puntatore: &Mutex<Puntatore>, angolo: bool) -> Result<(), String> {
    use std::os::unix::net::UnixStream;
    let attesa = Instant::now();
    let mut s = loop {
        match UnixStream::connect(&p.socket) {
            Ok(s) => break s,
            Err(e) if attesa.elapsed() > Duration::from_secs(15) => return Err(format!("{}: {e}", p.socket.display())),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let (l, a) = presentati(&mut s, p.audio).map_err(|e| format!("VNC: {e}"))?;

    let mut video = if p.video { Some(Video::nuovo(p)?) } else { None };
    let mut audio = if p.audio { Some(Audio::nuovo(p.kbps_audio)?) } else { None };
    let testa = video.as_ref().map(|v| v.ctx.container_sequence_header());
    let mut w = Webm::crea(
        &p.file,
        &p.titolo,
        testa.as_ref().map(|t| (p.larghezza, p.altezza, t.as_slice())),
        audio.as_ref().map(|a| a.enc.lookahead()),
    )
    .map_err(|e| format!("{}: {e}", p.file.display()))?;

    let inizio = Instant::now();
    let schermo = Arc::new(Mutex::new(Schermo { im: Immagine { l, a, dati: vec![0; l * a * 4] }, ..Default::default() }));
    let linea = Arc::new(Mutex::new(LineaAudio::default()));
    let mut lettore = s.try_clone().map_err(|e| e.to_string())?;
    {
        let (schermo, linea) = (schermo.clone(), linea.clone());
        let video = p.video;
        std::thread::spawn(move || {
            if let Err(e) = ascolta(&mut lettore, video, &schermo, &linea, inizio) {
                if e.kind() != io::ErrorKind::UnexpectedEof && e.kind() != io::ErrorKind::ConnectionReset {
                    eprintln!("VNC: {e}");
                }
            }
            schermo.lock().unwrap().chiuso = true;
        });
    }

    let passo = Duration::from_secs_f64(1.0 / p.fps as f64);
    let mut prossimo = inizio;
    let mut rifiniture = 0;
    let ferma = p.socket.with_file_name(FERMA);
    let mut copia = Immagine::default();
    loop {
        let t = inizio.elapsed();
        let (nuova, chiuso) = {
            let mut sc = schermo.lock().unwrap();
            let mut punta = puntatore.lock().unwrap();
            let nuova = (sc.cambiata || punta.cambiato) && p.video;
            if nuova {
                sc.cambiata = false;
                punta.cambiato = false;
                copia.l = sc.im.l;
                copia.a = sc.im.a;
                copia.dati.clone_from(&sc.im.dati);
                punta.disegna(&mut copia, angolo);
            }
            (nuova, sc.chiuso || ferma.exists())
        };
        let ms = t.as_millis() as u64;
        if let Some(v) = video.as_mut() {
            // anche a schermo fermo un fotogramma ogni tanto, per potersi spostare
            let fermo = v.ultima_chiave.is_some_and(|k| ms >= k + 2 * (SECONDI_CHIAVE * 1000.0) as u64);
            if nuova || fermo {
                rifiniture = RIFINITURE;
            } else if v.ultima_chiave.is_some() {
                rifiniture -= rifiniture.min(1);
            }
            if nuova || fermo || rifiniture > 0 {
                v.fotogramma(&copia, ms, &mut w)?;
            }
        }
        let scritto_fino = if chiuso { t.as_secs_f64() } else { t.as_secs_f64() - RITARDO_AUDIO };
        if let Some(a) = audio.as_mut() {
            a.codifica(&linea, scritto_fino, &mut w)?;
        }
        if chiuso {
            if let Some(v) = video.as_mut() {
                // l'ultima immagine chiude il filmato alla durata giusta
                if v.tempi.is_empty() && v.ultima_chiave.is_some() && !nuova {
                    v.fotogramma(&copia, ms, &mut w)?;
                }
                v.ctx.flush();
                v.ritira(&mut w)?;
            }
            return w.finisci(ms).map_err(|e| format!("{}: {e}", p.file.display()));
        }
        w.scrivi_fino_a(((scritto_fino - 0.05).max(0.0) * 1000.0) as u64).map_err(|e| format!("{}: {e}", p.file.display()))?;
        // se il computer non sta al passo si saltano fotogrammi, non si accumula ritardo
        prossimo = (prossimo + passo).max(Instant::now());
        std::thread::sleep(prossimo.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)));
        if prossimo < Instant::now() {
            prossimo = Instant::now();
        }
    }
}

#[cfg(not(unix))]
pub fn registra(_p: &Lavoro) -> Result<(), String> {
    Err("La registrazione su Windows arriverà con la tappa 3.".into())
}

/// `bisarca --registra <file.json>`.
pub fn da_riga(file: &str) -> Result<(), String> {
    let t = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let p: Lavoro = serde_json::from_str(&t).map_err(|e| format!("{file}: {e}"))?;
    let esito = registra(&p);
    let _ = std::fs::remove_file(Path::new(file).with_file_name(VIVA));
    esito
}

const FERMA: &str = "registra.ferma";
/// C'è finché si registra.
const VIVA: &str = "registra.viva";

/// Chiude il filmato in corso e aspetta che sia completo.
pub fn ferma(run: &Path) {
    if !run.join(VIVA).exists() {
        return;
    }
    let _ = std::fs::write(run.join(FERMA), "");
    let inizio = Instant::now();
    while run.join(VIVA).exists() && inizio.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Comincia a registrare secondo le impostazioni di `vm`.
pub fn avvia_per(vm: &Vm, percorso_vm: &Path, run: &Path) -> Result<(), String> {
    let adesso = gtk::glib::DateTime::now_local().and_then(|d| d.format("%Y-%m-%dT%H-%M-%S")).map(|s| s.to_string()).unwrap_or_default();
    if !vm.schermo.registrazione {
        return Ok(());
    }
    let p = Lavoro::da_vm(vm, percorso_vm, run, &adesso);
    if p.filmati.is_empty() {
        if vm.schermo.modalita_registrazione != "Solo audio" {
            return Err("Nessuno degli schermi da registrare esiste in questa macchina: non viene registrato nulla. Sceglili in Impostazioni → Schermo → Registrazione.".into());
        }
        return Err("Registrazione «Solo audio», ma l'audio della macchina è disattivato: non viene registrato nulla.".into());
    }
    let _ = std::fs::remove_file(run.join(FERMA));
    let registro = crate::esecuzione::file_registro(percorso_vm).with_file_name("Registrazione.log");
    avvia(&p, run, &registro).map_err(|e| format!("La registrazione non è partita: {e}"))
}

/// Avvia il processo che registra. Il registro va accanto a quello di QEMU.
fn avvia(p: &Lavoro, run: &Path, registro: &Path) -> Result<(), String> {
    let viva = run.join(VIVA);
    std::fs::write(&viva, "").map_err(|e| e.to_string())?;
    if cfg!(test) {
        // nei test l'eseguibile è quello dei test
        let p = p.clone();
        std::thread::spawn(move || {
            registra(&p).unwrap_or_else(|e| eprintln!("registrazione: {e}"));
            let _ = std::fs::remove_file(viva);
        });
        return Ok(());
    }
    let json = run.join("registra.json");
    std::fs::write(&json, serde_json::to_string(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let log = File::create(registro).map_err(|e| format!("{}: {e}", registro.display()))?;
    let log2 = log.try_clone().map_err(|e| e.to_string())?;
    let exe = crate::motore::bisarca().map_err(|e| e.to_string())?;
    let mut figlio = std::process::Command::new(exe)
        .arg("--registra")
        .arg(&json)
        .stdin(std::process::Stdio::null())
        .stdout(log)
        .stderr(log2)
        .spawn()
        .map_err(|e| format!("registrazione: {e}"))?;
    std::thread::spawn(move || figlio.wait());
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn numeri_webm() {
        assert_eq!(dimensione(0), [0x80]);
        assert_eq!(dimensione(126), [0xFE]);
        assert_eq!(dimensione(127), [0x40, 0x7F]); // 0xFF vorrebbe dire «ignota»
        assert_eq!(intero(0xD7, 1), [0xD7, 0x81, 1]);
        assert_eq!(intero(0x2AD7B1, 1_000_000), [0x2A, 0xD7, 0xB1, 0x83, 0x0F, 0x42, 0x40]);
    }

    #[test]
    fn nomi_dei_filmati() {
        let d = std::env::temp_dir().join(format!("bisarca-nomi-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(nome_file("", "A/B", &d, 0, "ORA"), d.join("A_B-ORA-screen0.webm"));
        assert_eq!(nome_file("", "A", &d, 2, "ORA"), d.join("A-ORA-screen2.webm"));
        assert_eq!(nome_file("film.webm", "A", &d, 1, "ORA"), d.join("film-screen1.webm"));
        assert_eq!(nome_file("film", "A", &d, 0, "ORA"), d.join("film.webm"));
        std::fs::write(d.join("film.webm"), "x").unwrap();
        assert_eq!(nome_file("film.webm", "A", &d, 0, "ORA"), d.join("film-ORA.webm"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn colori_e_bordi() {
        // 4x4 rossa in un fotogramma 8x8: centrata, bordi neri
        let im = Immagine { l: 4, a: 4, dati: [0, 0, 255, 0].repeat(16) };
        let [y, u, v] = in_yuv(&im, 8, 8);
        assert_eq!((y[0], y[2 * 8 + 2], y[5 * 8 + 5], y[6 * 8 + 6]), (16, 63, 63, 16));
        assert_eq!((u[0], v[0]), (128, 128));
        assert_eq!((u[5], v[5]), (102, 240));
        // bianca più grande: rimpicciolita, tutta bianca
        let im = Immagine { l: 31, a: 31, dati: vec![255; 31 * 31 * 4] };
        assert!(in_yuv(&im, 8, 8)[0].iter().all(|p| *p == 235 || *p == 236));
    }

    #[test]
    fn schermi_scelti() {
        let mut vm = Vm::nuova("A", "Linux_64", 512, 1, false, None, None);
        let quali = |vm: &Vm| Lavoro::da_vm(vm, Path::new("/m/a.bvm"), Path::new("/r"), "ORA").filmati.iter().map(|p| (p.schermo, p.socket.clone())).collect::<Vec<_>>();
        assert!(quali(&vm).is_empty(), "registrazione spenta");
        vm.schermo.registrazione = true;
        assert_eq!(quali(&vm), [(0, "/r/registra.sock".into())]);
        vm.schermo.schermi_registrati = vec![2, 0, 7];
        vm.schermo.monitor = 3;
        assert_eq!(quali(&vm), [(0, "/r/registra.sock".into()), (2, "/r/registra2.sock".into())]);
        vm.schermo.scheda = crate::vm::SchedaGrafica::VgaStandard;
        assert_eq!(quali(&vm).len(), 1, "la VGA ha uno schermo solo");
    }

    #[test]
    fn puntatore_sul_filmato() {
        use crate::schermo_dbus::Evento;
        let nera = || Immagine { l: 4, a: 4, dati: vec![0; 64] };
        let mut p = Puntatore::default();
        // 2x1: bianco pieno e bianco a metà, punta nel secondo
        p.evento(Evento::Puntatore(2, 1, 1, 0, vec![255, 255, 255, 255, 255, 255, 255, 128]));
        assert!(!p.cambiato, "nascosto: niente da ridisegnare");
        p.evento(Evento::Posizione(3, 1, true));
        assert!(p.cambiato);
        let rosso = |im: &Immagine, x: usize, y: usize| im.dati[(y * 4 + x) * 4 + 2];
        let mut im = nera();
        p.disegna(&mut im, true);
        assert_eq!((rosso(&im, 3, 1), rosso(&im, 0, 2)), (255, 0), "fuori dal bordo non si disegna");
        let mut im = nera();
        p.disegna(&mut im, false);
        assert_eq!((rosso(&im, 2, 1), rosso(&im, 3, 1)), (255, 128));
        p.evento(Evento::Posizione(3, 1, false));
        let mut im = nera();
        p.disegna(&mut im, true);
        assert!(im.dati.iter().all(|b| *b == 0));
    }

    #[test]
    fn audio_e_silenzi() {
        let mut l = LineaAudio::default();
        // 10 ms di suono arrivati a 1 s: prima c'è silenzio
        l.arrivo(1.0, &[1, 0, 1, 0].repeat(480));
        assert_eq!(l.totale, 48000);
        assert_eq!(l.campioni.iter().filter(|c| **c != 0).count(), 960);
        // il pezzo seguente, con poco ritardo, si attacca senza buchi
        l.arrivo(1.05, &[1, 0, 1, 0].repeat(480));
        assert_eq!(l.totale, 48480);
    }

    /// Registra una macchina vera finché si spegne da sola.
    /// `BISARCA_ISO_PROVA=<iso> BISARCA_FILMATO=<cartella> cargo test --release -- --ignored registrazione_reale`
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn registrazione_reale() {
        use crate::vm::*;
        let iso = std::env::var("BISARCA_ISO_PROVA").expect("BISARCA_ISO_PROVA");
        let dir = PathBuf::from(std::env::var("BISARCA_FILMATO").expect("BISARCA_FILMATO"));
        let mut vm = Vm::nuova("filmato", "Linux_64", 512, 2, false, None, None);
        vm.archiviazione = vec![Controller {
            nome: "IDE".into(), bus: TipoBus::Ide, modello: "PIIX4".into(), porte: 2, cache_host: true,
            dispositivi: vec![Collegamento {
                porta: 0, dispositivo: 0, tipo: TipoDispositivo::LettoreOttico, supporto: Some(iso),
                ssd: false, live_cd: false, collegabile_a_caldo: false, passthrough: false,
            }],
        }];
        vm.audio.abilitato = true;
        vm.audio.driver = "Audio Null".into();
        vm.schermo.registrazione = true;
        vm.schermo.modalita_registrazione = "Video/Audio".into();
        if let Ok(k) = std::env::var("BISARCA_KBPS") {
            vm.schermo.qualita_video_kbps = k.parse().unwrap();
        }
        let bvm = dir.join("filmato.bvm");
        let (mut s, avvisi) = crate::esecuzione::avvia(&vm, &bvm, crate::qemu::Schermata::Nessuna, &Default::default()).unwrap();
        println!("avvisi: {avvisi:?}");
        let inizio = Instant::now();
        while s.viva() && inizio.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("durata macchina: {:.1} s", inizio.elapsed().as_secs_f64());
        s.termina();
        s.chiudi();
        std::thread::sleep(Duration::from_secs(3));
    }
}
