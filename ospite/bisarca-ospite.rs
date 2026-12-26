// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Aiutante di Bisarca VM nei sistemi ospiti Linux: trascinamento dei file.
//! Bisarca lo copia nella macchina con l'agente QEMU e lo avvia lì; nessuna
//! dipendenza, eseguibile statico. Parla da sé il protocollo X11 (XDND 5).
//!
//!   bisarca-ospite rilascia CARTELLA   posa i file della cartella sulla finestra sotto
//!                                      il puntatore, o sulla Scrivania se non li accetta
//!   bisarca-ospite lista               elenca i file che l'utente sta trascinando

mod file;

use file::{da_uri, in_uri};
use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

extern "C" {
    fn setgroups(n: usize, g: *const u32) -> i32;
    fn setgid(g: u32) -> i32;
    fn setuid(u: u32) -> i32;
    fn lchown(p: *const std::ffi::c_char, u: u32, g: u32) -> i32;
    fn getuid() -> u32;
}

/// La sessione grafica dell'utente.
struct Sessione {
    uid: u32,
    gid: u32,
    schermo: String,
    autorizzazione: Option<PathBuf>,
    casa: PathBuf,
}

fn sessione() -> Option<Sessione> {
    let mut trovate = Vec::new();
    for e in fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let (Ok(m), Ok(amb)) = (e.metadata(), fs::read(e.path().join("environ"))) else { continue };
        let var = |n: &str| {
            amb.split(|b| *b == 0).find_map(|v| v.strip_prefix(n.as_bytes())?.strip_prefix(b"=")).map(|v| String::from_utf8_lossy(v).into_owned())
        };
        let (Some(schermo), Some(casa)) = (var("DISPLAY").filter(|d| !d.is_empty()), var("HOME")) else { continue };
        let s = Sessione { uid: m.uid(), gid: m.gid(), schermo, autorizzazione: var("XAUTHORITY").map(PathBuf::from), casa: casa.into() };
        // gli utenti veri prima di root e delle schermate di accesso
        trovate.push((s.uid < 1000 || s.uid == 65534, s.uid, pid, s));
    }
    trovate.sort_by_key(|(a, b, c, _)| (*a, *b, *c));
    trovate.into_iter().next().map(|t| t.3)
}

impl Sessione {
    /// Da qui in poi si agisce come l'utente, non come root.
    fn diventa(&self) {
        unsafe {
            if getuid() == 0 {
                assert!(setgroups(0, std::ptr::null()) == 0 && setgid(self.gid) == 0 && setuid(self.uid) == 0, "cambio di utente non riuscito");
            }
        }
    }

    fn scrivania(&self) -> PathBuf {
        let f = fs::read_to_string(self.casa.join(".config/user-dirs.dirs")).unwrap_or_default();
        let c = f
            .lines()
            .find_map(|r| r.strip_prefix("XDG_DESKTOP_DIR="))
            .map(|v| PathBuf::from(v.trim_matches('"').replace("$HOME", &self.casa.to_string_lossy())))
            .filter(|c| c.is_dir());
        c.or_else(|| ["Desktop", "Scrivania"].iter().map(|n| self.casa.join(n)).find(|c| c.is_dir())).unwrap_or_else(|| self.casa.clone())
    }
}

// ------------------------------------------------------------------ X11

struct X {
    s: UnixStream,
    prossimo_id: u32,
    seq: u16,
    radice: u32,
    eventi: VecDeque<[u8; 32]>,
}

fn u16a(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32a(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn riempi(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

/// Le chiavi di accesso allo schermo (file Xauthority).
fn chiavi(f: &Path, numero: &str) -> Vec<Vec<u8>> {
    let b = fs::read(f).unwrap_or_default();
    let (mut i, mut v) = (0, Vec::new());
    'voci: while i + 2 <= b.len() {
        i += 2;
        let mut campi = Vec::new();
        for _ in 0..4 {
            if i + 2 > b.len() {
                break 'voci;
            }
            let n = u16::from_be_bytes([b[i], b[i + 1]]) as usize;
            i += 2;
            if i + n > b.len() {
                break 'voci;
            }
            campi.push(b[i..i + n].to_vec());
            i += n;
        }
        if campi[2] == b"MIT-MAGIC-COOKIE-1" && (campi[1].is_empty() || campi[1] == numero.as_bytes()) {
            v.push(campi[3].clone());
        }
    }
    v
}

impl X {
    fn apri(s: &Sessione) -> Option<X> {
        let numero = s.schermo.rsplit(':').next()?.split('.').next()?.to_string();
        let f = s.autorizzazione.clone().unwrap_or_else(|| s.casa.join(".Xauthority"));
        let mut prove = chiavi(&f, &numero);
        prove.push(Vec::new());
        prove.into_iter().find_map(|c| X::collega(&numero, &c))
    }

    fn collega(numero: &str, chiave: &[u8]) -> Option<X> {
        let p = format!("/tmp/.X11-unix/X{numero}");
        let mut s = UnixStream::connect(&p).or_else(|_| UnixStream::connect_addr(&SocketAddr::from_abstract_name(p.as_bytes())?)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
        let nome: &[u8] = if chiave.is_empty() { b"" } else { b"MIT-MAGIC-COOKIE-1" };
        let mut m = vec![b'l', 0, 11, 0, 0, 0];
        m.extend((nome.len() as u16).to_le_bytes());
        m.extend((chiave.len() as u16).to_le_bytes());
        m.extend([0, 0]);
        m.extend(nome);
        riempi(&mut m);
        m.extend(chiave);
        riempi(&mut m);
        s.write_all(&m).ok()?;
        let mut t = [0u8; 8];
        s.read_exact(&mut t).ok()?;
        let mut r = vec![0u8; u16a(&t, 6) as usize * 4];
        s.read_exact(&mut r).ok()?;
        if t[0] != 1 {
            return None;
        }
        let venditore = (u16a(&r, 16) as usize).div_ceil(4) * 4;
        let schermo = 32 + venditore + r[21] as usize * 8;
        Some(X { s, prossimo_id: u32a(&r, 4), seq: 0, radice: u32a(&r, schermo), eventi: VecDeque::new() })
    }

    fn manda(&mut self, codice: u8, dato: u8, corpo: &[u8]) {
        let mut m = vec![codice, dato, 0, 0];
        m.extend(corpo);
        riempi(&mut m);
        let n = (m.len() / 4) as u16;
        m[2..4].copy_from_slice(&n.to_le_bytes());
        self.seq = self.seq.wrapping_add(1);
        let _ = self.s.write_all(&m);
    }

    /// Legge un pacchetto: una risposta (con la sua coda), un errore o un evento.
    fn pacchetto(&mut self) -> Option<Vec<u8>> {
        let mut b = vec![0u8; 32];
        self.s.read_exact(&mut b).ok()?;
        if b[0] == 1 {
            let mut c = vec![0u8; u32a(&b, 4) as usize * 4];
            self.s.read_exact(&mut c).ok()?;
            b.extend(c);
        }
        Some(b)
    }

    fn risposta(&mut self) -> Option<Vec<u8>> {
        loop {
            let b = self.pacchetto()?;
            match b[0] {
                1 if u16a(&b, 2) == self.seq => return Some(b),
                0 if u16a(&b, 2) == self.seq => return None,
                0 | 1 => {}
                _ => self.eventi.push_back(b[..32].try_into().ok()?),
            }
        }
    }

    fn evento(&mut self, entro: Instant) -> Option<[u8; 32]> {
        if let Some(e) = self.eventi.pop_front() {
            return Some(e);
        }
        loop {
            let resta = entro.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
            self.s.set_read_timeout(Some(resta)).ok()?;
            let b = self.pacchetto();
            self.s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
            let b = b?;
            if b[0] > 1 {
                return b[..32].try_into().ok();
            }
        }
    }

    fn atomo(&mut self, nome: &str) -> u32 {
        let mut c = (nome.len() as u32).to_le_bytes().to_vec(); // lunghezza (16 bit) e 2 byte vuoti
        c.extend(nome.as_bytes());
        self.manda(16, 0, &c);
        self.risposta().map(|r| u32a(&r, 8)).unwrap_or(0)
    }

    fn proprieta(&mut self, w: u32, nome: u32) -> Vec<u8> {
        let mut c = Vec::new();
        for v in [w, nome, 0, 0, 1 << 20] {
            c.extend(v.to_le_bytes());
        }
        self.manda(20, 0, &c);
        self.risposta().map(|r| r[32..][..(u32a(&r, 16) as usize * r[1] as usize / 8).min(r.len() - 32)].to_vec()).unwrap_or_default()
    }

    fn finestra(&mut self) -> u32 {
        let id = self.prossimo_id;
        self.prossimo_id += 1;
        let mut c = Vec::new();
        c.extend(id.to_le_bytes());
        c.extend(self.radice.to_le_bytes());
        for v in [0u16, 0, 1, 1, 0, 2] {
            c.extend(v.to_le_bytes()); // x, y, l, a, bordo, solo ingresso
        }
        c.extend(0u32.to_le_bytes()); // aspetto dal genitore
        c.extend(0u32.to_le_bytes()); // nessun attributo
        self.manda(1, 0, &c);
        id
    }

    /// (figlia sotto il puntatore, x, y sullo schermo)
    fn puntatore(&mut self, w: u32) -> Option<(u32, i16, i16)> {
        self.manda(38, 0, &w.to_le_bytes());
        self.risposta().map(|r| (u32a(&r, 12), u16a(&r, 16) as i16, u16a(&r, 18) as i16))
    }

    fn messaggio(&mut self, a: u32, w: u32, tipo: u32, dati: [u32; 5]) {
        let mut c = a.to_le_bytes().to_vec();
        c.extend(0u32.to_le_bytes());
        c.extend([33, 32, 0, 0]);
        c.extend(w.to_le_bytes());
        c.extend(tipo.to_le_bytes());
        for d in dati {
            c.extend(d.to_le_bytes());
        }
        self.manda(25, 0, &c);
    }

    fn scrivi_proprieta(&mut self, w: u32, nome: u32, tipo: u32, bit: u8, dati: &[u8]) {
        let mut c = Vec::new();
        for v in [w, nome, tipo] {
            c.extend(v.to_le_bytes());
        }
        c.extend([bit, 0, 0, 0]);
        c.extend((dati.len() as u32 / (bit as u32 / 8)).to_le_bytes());
        c.extend(dati);
        self.manda(18, 0, &c);
    }
}

// ------------------------------------------------------------------ comandi

/// Dà tutto all'utente: l'agente scrive come root.
fn dai_a(p: &Path, uid: u32, gid: u32) {
    use std::os::unix::ffi::OsStrExt;
    if let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) {
        unsafe { lchown(c.as_ptr(), uid, gid) };
    }
    if fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
        for e in fs::read_dir(p).into_iter().flatten().flatten() {
            dai_a(&e.path(), uid, gid);
        }
    }
}

fn copia(da: &Path, a: &Path) -> std::io::Result<()> {
    if da.is_dir() {
        fs::create_dir_all(a)?;
        for e in fs::read_dir(da)? {
            let e = e?;
            copia(&e.path(), &a.join(e.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(da, a).map(|_| ())
    }
}

/// Un nome che non copra un file già presente: «nome (2).txt».
fn libero(c: &Path, nome: &Path) -> PathBuf {
    let p = c.join(nome);
    if fs::symlink_metadata(&p).is_err() {
        return p;
    }
    let (b, e) = (nome.file_stem().unwrap_or_default().to_string_lossy().into_owned(), nome.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
    (2..).map(|n| c.join(format!("{b} ({n}){e}"))).find(|p| fs::symlink_metadata(p).is_err()).unwrap()
}

/// Trascina i file sulla finestra sotto il puntatore. false se non li accetta.
fn posa(x: &mut X, file: &[PathBuf]) -> bool {
    let nomi = ["XdndAware", "XdndProxy", "XdndSelection", "XdndEnter", "XdndPosition", "XdndStatus", "XdndDrop", "XdndFinished", "XdndLeave", "XdndActionCopy", "text/uri-list", "TARGETS"];
    let a: Vec<u32> = nomi.iter().map(|n| x.atomo(n)).collect();
    let at = |n: &str| a[nomi.iter().position(|m| *m == n).unwrap()];
    // scende dalla radice fino alla prima finestra che accetta trascinamenti
    let (mut w, mut px, mut py, mut trovata) = (x.radice, 0, 0, None);
    for _ in 0..32 {
        let proxy = x.proprieta(w, at("XdndProxy"));
        let destinatario = if proxy.len() >= 4 { u32a(&proxy, 0) } else { w };
        if x.proprieta(destinatario, at("XdndAware")).len() >= 4 {
            trovata = Some((w, destinatario));
            if w != x.radice {
                break;
            }
        }
        let Some((figlia, qx, qy)) = x.puntatore(w) else { break };
        (px, py) = (qx, qy);
        if figlia == 0 {
            break;
        }
        w = figlia;
    }
    let Some((bersaglio, a_chi)) = trovata else { return false };
    let mia = x.finestra();
    let mut c = mia.to_le_bytes().to_vec();
    c.extend(at("XdndSelection").to_le_bytes());
    c.extend(0u32.to_le_bytes());
    x.manda(22, 0, &c);
    let elenco: String = file.iter().map(|f| in_uri(f) + "\r\n").collect();
    x.messaggio(a_chi, bersaglio, at("XdndEnter"), [mia, 5 << 24, at("text/uri-list"), 0, 0]);
    let posizione = [mia, 0, (px as u16 as u32) << 16 | py as u16 as u32, 0, at("XdndActionCopy")];
    x.messaggio(a_chi, bersaglio, at("XdndPosition"), posizione);

    let (inizio, mut rilasciato, mut accettato) = (Instant::now(), false, false);
    let mut entro = inizio + Duration::from_secs(3);
    let mut ripeti = Instant::now() + Duration::from_millis(150);
    loop {
        // alcuni programmi decidono solo dopo qualche movimento
        let Some(e) = x.evento(if rilasciato { entro } else { ripeti.min(entro) }) else {
            if Instant::now() >= entro {
                break;
            }
            ripeti = Instant::now() + Duration::from_millis(150);
            x.messaggio(a_chi, bersaglio, at("XdndPosition"), posizione);
            continue;
        };
        match e[0] & 0x7f {
            33 if u32a(&e, 8) == at("XdndStatus") && !rilasciato => {
                accettato = u32a(&e, 16) & 1 != 0;
                if accettato {
                    rilasciato = true;
                    entro = Instant::now() + Duration::from_secs(20);
                    x.messaggio(a_chi, bersaglio, at("XdndDrop"), [mia, 0, 0, 0, 0]);
                }
            }
            33 if u32a(&e, 8) == at("XdndFinished") => break,
            30 => {
                // il programma chiede i dati
                let (t, chi, sel, tipo, dove) = (u32a(&e, 4), u32a(&e, 12), u32a(&e, 16), u32a(&e, 20), u32a(&e, 24));
                let dove = if dove == 0 { tipo } else { dove };
                let ok = if tipo == at("text/uri-list") {
                    x.scrivi_proprieta(chi, dove, tipo, 8, elenco.as_bytes());
                    true
                } else if tipo == at("TARGETS") {
                    let v: Vec<u8> = [at("TARGETS"), at("text/uri-list")].iter().flat_map(|n| n.to_le_bytes()).collect();
                    x.scrivi_proprieta(chi, dove, 4, 32, &v);
                    true
                } else {
                    false
                };
                let mut c = chi.to_le_bytes().to_vec();
                c.extend(0u32.to_le_bytes());
                c.extend([31, 0, 0, 0]);
                for v in [t, chi, sel, tipo, if ok { dove } else { 0 }, 0, 0] {
                    c.extend(v.to_le_bytes());
                }
                x.manda(25, 0, &c);
            }
            _ => {}
        }
    }
    if !accettato {
        x.messaggio(a_chi, bersaglio, at("XdndLeave"), [mia, 0, 0, 0, 0]);
        let _ = x.atomo("ATOM"); // aspetta che il messaggio sia partito
    }
    accettato
}

fn rilascia(cartella: &Path) -> Result<String, String> {
    let s = sessione();
    if let Some(s) = &s {
        dai_a(cartella, s.uid, s.gid);
        s.diventa();
    }
    let file: Vec<PathBuf> = fs::read_dir(cartella).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
    if let Some(mut x) = s.as_ref().and_then(X::apri) {
        if posa(&mut x, &file) {
            return Ok("finestra".into());
        }
    }
    let dest = s.map(|s| s.scrivania()).ok_or("nessun utente ha aperto una sessione grafica")?;
    for f in &file {
        let nome = f.file_name().unwrap_or_default();
        let a = libero(&dest, Path::new(nome));
        if fs::rename(f, &a).is_err() {
            copia(f, &a).map_err(|e| format!("{}: {e}", a.display()))?;
        }
    }
    let _ = fs::remove_dir_all(cartella);
    Ok(format!("cartella\t{}", dest.display()))
}

fn elenca(p: &Path, relativo: &Path, righe: &mut Vec<String>) {
    let Ok(m) = fs::metadata(p) else { return };
    let tipo = if m.is_dir() { "D" } else if m.is_file() { "F" } else { return };
    righe.push(format!("{tipo}\t{}\t{}\t{}", m.len(), in_uri(relativo), in_uri(p)));
    if m.is_dir() && righe.len() < 20_000 && !fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink()) {
        for e in fs::read_dir(p).into_iter().flatten().flatten() {
            elenca(&e.path(), &relativo.join(e.file_name()), righe);
        }
    }
}

fn lista() -> Result<String, String> {
    let s = sessione().ok_or("nessun utente ha aperto una sessione grafica")?;
    s.diventa();
    let mut x = X::apri(&s).ok_or("schermo X11 non raggiungibile")?;
    let (sel, tipo, dove) = (x.atomo("XdndSelection"), x.atomo("text/uri-list"), x.atomo("BISARCA"));
    x.manda(23, 0, &sel.to_le_bytes());
    if x.risposta().map(|r| u32a(&r, 8)).unwrap_or(0) == 0 {
        return Ok(String::new()); // non si sta trascinando niente
    }
    let mia = x.finestra();
    let mut c = Vec::new();
    for v in [mia, sel, tipo, dove, 0] {
        c.extend(v.to_le_bytes());
    }
    x.manda(24, 0, &c);
    let entro = Instant::now() + Duration::from_secs(2);
    while let Some(e) = x.evento(entro) {
        if e[0] & 0x7f == 31 {
            if u32a(&e, 20) == 0 {
                break; // non sono file
            }
            let testo = String::from_utf8_lossy(&x.proprieta(mia, dove)).into_owned();
            let mut righe = Vec::new();
            for p in testo.lines().filter_map(da_uri) {
                if let Some(n) = p.file_name() {
                    elenca(&p, Path::new(n), &mut righe);
                }
            }
            return Ok(righe.join("\n"));
        }
    }
    Ok(String::new())
}

/// Un utente del sistema: uid, gid, nome e cartella.
fn utente(nome: &str) -> Result<(u32, u32, String, PathBuf), String> {
    let t = fs::read_to_string("/etc/passwd").map_err(|e| e.to_string())?;
    let tutti: Vec<_> = t
        .lines()
        .filter_map(|r| {
            let c: Vec<&str> = r.split(':').collect();
            Some((c.get(2)?.parse().ok()?, c.get(3)?.parse().ok()?, c[0].to_string(), PathBuf::from(c.get(5)?)))
        })
        .collect();
    if !nome.is_empty() {
        return tutti.into_iter().find(|u| u.2 == nome).ok_or(format!("l'utente «{nome}» non esiste nel sistema ospite"));
    }
    // senza nome: chi ha la sessione grafica, poi il primo utente vero, poi root
    let s = sessione().map(|s| s.uid);
    let scelto = tutti.iter().find(|u| Some(u.0) == s).or_else(|| tutti.iter().find(|u| (1000..60000).contains(&u.0) && u.3.is_dir())).or_else(|| tutti.iter().find(|u| u.0 == 0));
    scelto.cloned().ok_or("nessun utente nel sistema ospite".into())
}

/// Comandi del Gestore file, coi permessi dell'utente scelto.
fn gestore(nome: &str, comando: &str, a: &[&str]) -> Result<String, String> {
    let (uid, gid, nome, casa) = utente(nome)?;
    if comando == "sessione" {
        return Ok(format!("{nome}\t{}", in_uri(&casa)));
    }
    let p = a.iter().map(|u| da_uri(u).ok_or(format!("percorso non valido: {u}"))).collect::<Result<Vec<_>, _>>()?;
    if comando == "arriva" {
        dai_a(&p[0], uid, gid);
    }
    let gruppi: Vec<u32> = fs::read_to_string("/etc/group")
        .unwrap_or_default()
        .lines()
        .filter_map(|r| {
            let c: Vec<&str> = r.split(':').collect();
            c.get(3)?.split(',').any(|m| m == nome).then(|| c[2].parse().ok())?
        })
        .collect();
    unsafe {
        if getuid() == 0 && !(setgroups(gruppi.len(), gruppi.as_ptr()) == 0 && setgid(gid) == 0 && setuid(uid) == 0) {
            return Err("cambio di utente non riuscito".into());
        }
    }
    match (comando, p.as_slice()) {
        ("elenco", [c]) => return Ok(file::elenco(c)?.join("\n")),
        ("albero", v) => {
            let mut righe = Vec::new();
            for p in v {
                file::albero(p, Path::new(p.file_name().unwrap_or_default()), &mut righe)?;
            }
            return Ok(righe.join("\n"));
        }
        ("crea", [p]) => file::crea(p)?,
        ("rinomina", [da, a]) => file::rinomina(da, a)?,
        ("elimina", v) => v.iter().try_for_each(|p| file::elimina(p))?,
        ("copia" | "sposta", [dest, v @ ..]) => v.iter().try_for_each(|p| file::trasferisci(p, &dest.join(p.file_name().unwrap_or_default()), comando == "sposta"))?,
        ("arriva", [da, dest]) => {
            for v in fs::read_dir(da).map_err(|e| e.to_string())?.flatten() {
                file::trasferisci(&v.path(), &dest.join(v.file_name()), true)?;
            }
        }
        _ => return Err("comando sconosciuto".into()),
    }
    Ok(String::new())
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["rilascia", c] => rilascia(Path::new(c)),
        ["lista"] => lista(),
        ["file", utente, comando, resto @ ..] => gestore(utente, comando, resto),
        _ => Err("uso: bisarca-ospite rilascia CARTELLA | lista | file UTENTE COMANDO URI...".into()),
    };
    match r {
        Ok(t) => println!("{t}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
