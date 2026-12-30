// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Operazioni sui file del Gestore file. Lo stesso codice serve al riquadro
//! del computer (dentro Bisarca) e a quello della macchina (nell'aiutante):
//! solo libreria standard.

use std::fs;
use std::path::{Path, PathBuf};

use sistema::*;

#[cfg(unix)]
mod sistema {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    pub fn byte(p: &Path) -> Vec<u8> {
        p.as_os_str().as_bytes().to_vec()
    }

    pub fn percorso(v: Vec<u8>) -> PathBuf {
        std::ffi::OsString::from_vec(v).into()
    }

    pub fn data(m: &std::fs::Metadata) -> i64 {
        m.mtime()
    }

    pub fn permessi(m: &std::fs::Metadata) -> u32 {
        m.permissions().mode() & 0o7777
    }

    pub fn proprietario(m: &std::fs::Metadata, utenti: &[(u32, String)]) -> String {
        utenti.iter().find(|x| x.0 == m.uid()).map_or_else(|| m.uid().to_string(), |x| x.1.clone())
    }

    pub use std::os::unix::fs::symlink as collega;
}

/// I percorsi viaggiano con le barre di Linux: `file:///C:/Users/...`.
#[cfg(windows)]
mod sistema {
    use std::os::windows::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    pub fn byte(p: &Path) -> Vec<u8> {
        let t = p.to_string_lossy().replace('\\', "/");
        if t.as_bytes().get(1) == Some(&b':') { format!("/{t}").into_bytes() } else { t.into_bytes() }
    }

    pub fn percorso(v: Vec<u8>) -> PathBuf {
        let t = String::from_utf8_lossy(&v).into_owned();
        match t.as_bytes() {
            [b'/', d, b':', ..] if d.is_ascii_alphabetic() => t[1..].replace('/', "\\").into(),
            _ => t.into(),
        }
    }

    pub fn data(m: &std::fs::Metadata) -> i64 {
        m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
    }

    /// Come per gli ospiti Windows: il bit 20 è l'attributo «nascosto».
    pub fn permessi(m: &std::fs::Metadata) -> u32 {
        let scrivibile = if m.permissions().readonly() { 0o555 } else { 0o777 };
        scrivibile | if m.file_attributes() & 2 != 0 { 1 << 20 } else { 0 }
    }

    pub fn proprietario(_m: &std::fs::Metadata, _utenti: &[(u32, String)]) -> String {
        String::new()
    }

    pub fn collega(verso: PathBuf, dove: &Path) -> std::io::Result<()> {
        use std::os::windows::fs::{symlink_dir, symlink_file};
        if dove.parent().is_some_and(|d| d.join(&verso).is_dir()) { symlink_dir(verso, dove) } else { symlink_file(verso, dove) }
    }
}

pub fn in_uri(p: &Path) -> String {
    let mut s = String::from("file://");
    for b in &byte(p) {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(b) {
            s.push(*b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// Toglie le codifiche %XX.
pub fn decodifica(r: &str) -> PathBuf {
    let b = r.as_bytes();
    let (mut v, mut i) = (Vec::new(), 0);
    while i < b.len() {
        match (b[i], b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())) {
            (b'%', Some(n)) => {
                v.push(n);
                i += 3;
            }
            (c, _) => {
                v.push(c);
                i += 1;
            }
        }
    }
    percorso(v)
}

pub fn da_uri(u: &str) -> Option<PathBuf> {
    let r = u.trim().strip_prefix("file://")?;
    Some(decodifica(&r[r.find('/')?..])) // salta il nome del computer
}

fn e(p: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| {
        #[cfg(windows)]
        let t = match e.raw_os_error() {
            Some(5 | 19) => "permesso negato".into(),
            Some(2 | 3) => "il file o la cartella non esiste".into(),
            Some(80 | 183) => "esiste già".into(),
            Some(32) => "è aperto in un altro programma".into(),
            Some(112) => "spazio su disco esaurito".into(),
            _ => e.to_string(),
        };
        #[cfg(unix)]
        let t = match e.raw_os_error() {
            Some(1 | 13) => "permesso negato".into(),
            Some(2) => "il file o la cartella non esiste".into(),
            Some(17) => "esiste già".into(),
            Some(20) => "non è una cartella".into(),
            Some(26) => "è un programma in esecuzione".into(),
            Some(28 | 122) => "spazio su disco esaurito".into(),
            Some(30) => "il disco è in sola lettura".into(),
            _ => e.to_string(),
        };
        format!("{}: {t}", p.display())
    }
}

fn utenti() -> Vec<(u32, String)> {
    let t = fs::read_to_string("/etc/passwd").unwrap_or_default();
    t.lines().filter_map(|r| Some((r.split(':').nth(2)?.parse().ok()?, r.split(':').next()?.to_string()))).collect()
}

/// Una riga per voce: tipo, byte, data, proprietario, permessi, nome,
/// destinazione del collegamento. Tipi: D cartella, F file, LD e LF
/// collegamenti, X altro.
pub fn elenco(cartella: &Path) -> Result<Vec<String>, String> {
    let u = utenti();
    let mut righe = Vec::new();
    for v in fs::read_dir(cartella).map_err(e(cartella))?.flatten() {
        let p = v.path();
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        let vero = if m.is_symlink() { fs::metadata(&p).ok() } else { Some(m.clone()) };
        let tipo = match (m.is_symlink(), vero.as_ref().is_some_and(|m| m.is_dir())) {
            (true, true) => "LD",
            (true, false) => "LF",
            (false, true) => "D",
            _ if m.is_file() => "F",
            _ => "X",
        };
        let chi = proprietario(&m, &u);
        let dove = if m.is_symlink() { fs::read_link(&p).map(|d| in_uri(&d)).unwrap_or_default() } else { String::new() };
        let mm = vero.unwrap_or(m);
        righe.push(format!("{tipo}\t{}\t{}\t{chi}\t{:o}\t{}\t{dove}", mm.len(), data(&mm), permessi(&mm), in_uri(Path::new(&v.file_name()))));
    }
    Ok(righe)
}

/// Tutto ciò che sta sotto `p`, per copiarlo dall'altra parte: tipo, byte,
/// percorso relativo e assoluto. Un file illeggibile è un errore, subito.
pub fn albero(p: &Path, relativo: &Path, righe: &mut Vec<String>) -> Result<(), String> {
    let m = fs::metadata(p).map_err(e(p))?;
    if m.is_dir() {
        righe.push(format!("D\t0\t{}\t{}", in_uri(relativo), in_uri(p)));
        for v in fs::read_dir(p).map_err(e(p))? {
            let q = v.map_err(e(p))?.path();
            // i collegamenti a cartelle potrebbero girare in tondo; quelli rotti non portano a niente
            let salta = fs::symlink_metadata(&q).is_ok_and(|m| m.is_symlink()) && fs::metadata(&q).map_or(true, |m| m.is_dir());
            if !salta {
                albero(&q, &relativo.join(q.file_name().unwrap_or_default()), righe)?;
            }
        }
    } else if m.is_file() {
        fs::File::open(p).map_err(e(p))?;
        righe.push(format!("F\t{}\t{}\t{}", m.len(), in_uri(relativo), in_uri(p)));
    }
    Ok(())
}

pub fn crea(p: &Path) -> Result<(), String> {
    fs::create_dir(p).map_err(e(p))
}

pub fn rinomina(da: &Path, a: &Path) -> Result<(), String> {
    if fs::symlink_metadata(a).is_ok() {
        return Err(format!("{}: esiste già", a.display()));
    }
    fs::rename(da, a).map_err(e(da))
}

pub fn elimina(p: &Path) -> Result<(), String> {
    // un collegamento a una cartella si toglie, senza toccare la cartella
    if fs::symlink_metadata(p).map_err(e(p))?.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }.map_err(e(p))
}

/// Copia (o sposta) `da` nel percorso `a`. Le cartelle già presenti si
/// completano, i file già presenti si sostituiscono.
pub fn trasferisci(da: &Path, a: &Path, sposta: bool) -> Result<(), String> {
    let m = fs::symlink_metadata(da).map_err(e(da))?;
    if da == a {
        return Err(format!("{}: origine e destinazione coincidono", da.display()));
    }
    let c = |p: &Path| p.parent().and_then(|d| fs::canonicalize(d).ok()).map(|d| d.join(p.file_name().unwrap_or_default()));
    if m.is_dir() && c(a).zip(fs::canonicalize(da).ok()).is_some_and(|(a, da)| a.starts_with(da)) {
        return Err(format!("{}: non si può mettere una cartella dentro sé stessa", da.display()));
    }
    let presente = fs::symlink_metadata(a).ok();
    if presente.is_none() && sposta && fs::rename(da, a).is_ok() {
        return Ok(());
    }
    if m.is_dir() {
        match presente {
            Some(p) if !p.is_dir() => return Err(format!("{}: esiste già e non è una cartella", a.display())),
            Some(_) => {}
            None => fs::create_dir(a).map_err(e(a))?,
        }
        for v in fs::read_dir(da).map_err(e(da))? {
            let v = v.map_err(e(da))?;
            trasferisci(&v.path(), &a.join(v.file_name()), sposta)?;
        }
        if sposta {
            fs::remove_dir(da).map_err(e(da))?;
        }
        return Ok(());
    }
    if let Some(p) = presente {
        if p.is_dir() {
            return Err(format!("{}: esiste già ed è una cartella", a.display()));
        }
        fs::remove_file(a).map_err(e(a))?;
        if sposta && fs::rename(da, a).is_ok() {
            return Ok(());
        }
    }
    if m.is_symlink() {
        collega(fs::read_link(da).map_err(e(da))?, a).map_err(e(a))?;
    } else if m.is_file() {
        fs::copy(da, a).map_err(e(a))?;
    } else {
        return Err(format!("{}: non è un file che si può copiare", da.display()));
    }
    if sposta { fs::remove_file(da).map_err(e(da)) } else { Ok(()) }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn operazioni() {
        let d = std::env::temp_dir().join(format!("bisarca-file-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("a/b")).unwrap();
        fs::write(d.join("a/b/città 1.txt"), "uno").unwrap();
        std::os::unix::fs::symlink("b", d.join("a/verso")).unwrap();
        std::os::unix::fs::symlink("manca", d.join("a/rotto")).unwrap();
        let mut r = elenco(&d.join("a")).unwrap();
        r.sort();
        assert!(r[0].starts_with("D\t") && r[1].starts_with("LD\t") && r[2].starts_with("LF\t"), "{r:?}");
        assert!(r[2].ends_with("file://rotto\tfile://manca"));
        // l'albero salta collegamenti a cartelle e collegamenti rotti
        let mut r = Vec::new();
        albero(&d.join("a"), Path::new("a"), &mut r).unwrap();
        assert_eq!(r.len(), 3);
        assert!(r[2].starts_with("F\t3\tfile://a/b/citt%C3%A0%201.txt\tfile:///"));
        assert_eq!(decodifica("citt%C3%A0%201%zz"), Path::new("città 1%zz"));
        // copia, poi copia di nuovo sopra: completa e sostituisce
        trasferisci(&d.join("a"), &d.join("c"), false).unwrap();
        fs::write(d.join("a/b/città 1.txt"), "due").unwrap();
        fs::write(d.join("c/resta"), "").unwrap();
        trasferisci(&d.join("a"), &d.join("c"), false).unwrap();
        assert_eq!(fs::read_to_string(d.join("c/b/città 1.txt")).unwrap(), "due");
        assert!(d.join("c/resta").exists() && fs::read_link(d.join("c/verso")).unwrap() == Path::new("b"));
        // dentro sé stessa, su sé stessa, sopra un tipo diverso
        assert!(trasferisci(&d.join("a"), &d.join("a/b/a"), true).is_err());
        assert!(trasferisci(&d.join("a"), &d.join("a"), true).is_err());
        assert!(trasferisci(&d.join("a"), &d.join("c/resta"), false).is_err());
        // sposta
        trasferisci(&d.join("a"), &d.join("c"), true).unwrap();
        assert!(!d.join("a").exists());
        // rinomina non copre; elimina un collegamento e non la cartella a cui porta
        assert!(rinomina(&d.join("c/b"), &d.join("c/resta")).is_err());
        elimina(&d.join("c/verso")).unwrap();
        assert!(d.join("c/b/città 1.txt").exists());
        elimina(&d.join("c")).unwrap();
        fs::remove_dir(&d).unwrap();
    }
}
