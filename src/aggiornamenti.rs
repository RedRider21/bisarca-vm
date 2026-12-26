// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Controllo delle nuove versioni: legge l'elenco delle release su GitHub. Non
//! manda altro che la richiesta stessa e non scarica né installa nulla.
//!
//! Il collegamento usa GIO (TLS con i certificati del sistema, proxy del
//! sistema o quello scelto in Preferenze → Proxy), quindi nessuna libreria in più.

use crate::config::{Globale, Preferenze};
use gtk::gio;
use gtk::gio::prelude::*;
use serde::Deserialize;
use std::cmp::Ordering;

const ELENCO: &str = "https://api.github.com/repos/RedRider21/bisarca-vm/releases?per_page=30";
const PAGINE: &str = "https://github.com/RedRider21/bisarca-vm/releases/";
pub const VERSIONE: &str = env!("CARGO_PKG_VERSION");
const MASSIMO: usize = 8 << 20;

/// Una versione pubblicata, più recente di questa.
#[derive(Clone, Debug, PartialEq)]
pub struct Nuova {
    pub versione: String,
    /// Pagina con novità e file.
    pub pagina: String,
    /// Pacchetto per questo sistema: nome, indirizzo, byte.
    pub pacchetto: Option<(String, String, u64)>,
}

#[derive(Deserialize)]
struct File {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    html_url: String,
    #[serde(default)]
    assets: Vec<File>,
}

/// Numeri della versione e, per le preliminari, ciò che segue il trattino.
fn numeri(v: &str) -> Option<([u32; 3], Option<&str>)> {
    let v = v.trim().trim_start_matches('v');
    let (n, pre) = v.split_once('-').map_or((v, None), |(n, p)| (n, Some(p)));
    let mut r = [0; 3];
    let parti: Vec<_> = n.split('.').collect();
    if parti.len() > 3 {
        return None;
    }
    for (x, p) in r.iter_mut().zip(parti) {
        *x = p.parse().ok()?;
    }
    Some((r, pre))
}

/// «beta2» prima di «beta10», ed entrambe prima della versione finale.
fn confronta(a: &str, b: &str) -> Option<Ordering> {
    let ((na, pa), (nb, pb)) = (numeri(a)?, numeri(b)?);
    let chiave = |p: &str| {
        let i = p.find(|c: char| c.is_ascii_digit()).unwrap_or(p.len());
        let n: String = p[i..].chars().take_while(char::is_ascii_digit).collect();
        (p[..i].trim_end_matches('.').to_string(), n.parse::<u32>().unwrap_or(0))
    };
    Some(na.cmp(&nb).then_with(|| match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, _) => Ordering::Greater,
        (_, None) => Ordering::Less,
        (Some(x), Some(y)) => chiave(x).cmp(&chiave(y)),
    }))
}

/// La più recente fra quelle ammesse dal canale, come in VirtualBox: 0 = finali
/// con lo stesso primo numero, 1 = tutte le finali, 2 = anche le preliminari.
fn scegli(json: &[u8], canale: u8, attuale: &str) -> Result<Option<Nuova>, String> {
    let tutte: Vec<Release> = serde_json::from_slice(json).map_err(|_| "la risposta di GitHub non è leggibile")?;
    let primo = numeri(attuale).map(|(n, _)| n[0]);
    let suffisso = if cfg!(windows) { "-windows-x86_64" } else { "-linux-x86_64" };
    Ok(tutte
        .into_iter()
        .filter(|r| {
            let Some((n, pre)) = numeri(&r.tag_name) else { return false };
            !r.draft && r.html_url.starts_with(PAGINE) && (canale >= 2 || !r.prerelease && pre.is_none()) && (canale >= 1 || Some(n[0]) == primo)
        })
        .filter(|r| confronta(&r.tag_name, attuale) == Some(Ordering::Greater))
        .max_by(|a, b| confronta(&a.tag_name, &b.tag_name).unwrap_or(Ordering::Equal))
        .map(|r| Nuova {
            versione: r.tag_name.trim_start_matches('v').to_string(),
            pacchetto: r.assets.into_iter().find(|f| f.name.contains(suffisso) && f.browser_download_url.starts_with(PAGINE)).map(|f| (f.name, f.browser_download_url, f.size)),
            pagina: r.html_url,
        }))
}

/// Cerca una versione nuova. Blocca: va chiamata fuori dal thread dell'interfaccia.
pub fn cerca(p: &Preferenze) -> Result<Option<Nuova>, String> {
    // per le prove, un server sul computer
    let indirizzo = std::env::var("BISARCA_AGGIORNAMENTI").unwrap_or(ELENCO.into());
    scegli(&scarica(&indirizzo, p)?, p.canale_aggiornamenti, VERSIONE)
}

fn scarica(indirizzo: &str, p: &Preferenze) -> Result<Vec<u8>, String> {
    let mut indirizzo = indirizzo.to_string();
    for _ in 0..4 {
        match una_richiesta(&indirizzo, p)? {
            Risposta::Corpo(b) => return Ok(b),
            // mai da un collegamento cifrato a uno che non lo è
            Risposta::Altrove(a) if a.starts_with("https://") => indirizzo = a,
            Risposta::Altrove(_) => return Err("GitHub rimanda a un indirizzo non sicuro".into()),
        }
    }
    Err("troppi rimandi".into())
}

#[derive(Debug, PartialEq)]
enum Risposta {
    Corpo(Vec<u8>),
    Altrove(String),
}

fn una_richiesta(indirizzo: &str, p: &Preferenze) -> Result<Risposta, String> {
    let (schema, resto) = indirizzo.split_once("://").ok_or("indirizzo non valido")?;
    let (host, percorso) = resto.split_once('/').unwrap_or((resto, ""));
    let c = gio::SocketClient::new();
    c.set_timeout(20);
    match p.proxy {
        1 => c.set_enable_proxy(false),
        2 => {
            let u = p.proxy_url.trim();
            let u = if u.contains("://") { u.to_string() } else { format!("http://{u}") };
            c.set_proxy_resolver(Some(&gio::SimpleProxyResolver::new(Some(&u), &[] as &[&str])));
        }
        _ => {}
    }
    if schema == "https" {
        if !gio::TlsBackend::default().supports_tls() {
            return Err("mancano le funzioni di rete sicura di GLib: installa il pacchetto «glib-networking»".into());
        }
        c.set_tls(true);
    }
    let porta = if schema == "https" { 443 } else { 80 };
    let nulla = gio::Cancellable::NONE;
    let conn = c.connect_to_uri(indirizzo, porta, nulla).map_err(|e| e.message().to_string())?;
    let domanda = format!("GET /{percorso} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: BisarcaVM/{VERSIONE}\r\nAccept: application/vnd.github+json\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n");
    let e = |e: gtk::glib::Error| e.message().to_string();
    conn.output_stream().write_all(domanda.as_bytes(), nulla).map_err(e)?;
    let entrata = conn.input_stream();
    let mut tutto = Vec::new();
    loop {
        if let Some(r) = interpreta(&tutto, false)? {
            return Ok(r);
        }
        if tutto.len() > MASSIMO {
            return Err("risposta troppo lunga".into());
        }
        let b = entrata.read_bytes(65536, nulla).map_err(e)?;
        if b.is_empty() {
            return interpreta(&tutto, true)?.ok_or("collegamento interrotto".into());
        }
        tutto.extend_from_slice(&b);
    }
}

/// Legge una risposta HTTP; None se non è ancora completa.
fn interpreta(b: &[u8], finita: bool) -> Result<Option<Risposta>, String> {
    let Some(i) = b.windows(4).position(|x| x == b"\r\n\r\n") else { return Ok(None) };
    let testa = String::from_utf8_lossy(&b[..i]);
    let corpo = &b[i + 4..];
    let mut righe = testa.lines();
    let stato: u16 = righe.next().and_then(|r| r.split(' ').nth(1)).and_then(|s| s.parse().ok()).ok_or("risposta non valida")?;
    let campo = |n: &str| righe.clone().filter_map(|r| r.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case(n)).map(|(_, v)| v.trim().to_string());
    match stato {
        200 => {}
        301 | 302 | 303 | 307 | 308 => return campo("location").map(|l| Some(Risposta::Altrove(l))).ok_or("risposta non valida".into()),
        403 | 429 => return Err("GitHub ha ricevuto troppe richieste da questa rete: riprova fra un'ora".into()),
        s => return Err(format!("il server ha risposto con l'errore {s}")),
    }
    if campo("transfer-encoding").is_some_and(|t| t.eq_ignore_ascii_case("chunked")) {
        return pezzi(corpo).map(|c| c.map(Risposta::Corpo));
    }
    Ok(match campo("content-length").and_then(|n| n.parse::<usize>().ok()) {
        Some(n) if corpo.len() >= n => Some(Risposta::Corpo(corpo[..n].to_vec())),
        Some(_) => None,
        None => finita.then(|| Risposta::Corpo(corpo.to_vec())),
    })
}

/// Corpo «chunked»: lunghezza in esadecimale, dati, a capo, fino a una lunghezza zero.
fn pezzi(mut b: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let mut tutto = Vec::new();
    loop {
        let Some(i) = b.windows(2).position(|x| x == b"\r\n") else { return Ok(None) };
        let riga = String::from_utf8_lossy(&b[..i]);
        let n = usize::from_str_radix(riga.split(';').next().unwrap_or("").trim(), 16).map_err(|_| "risposta non valida")?;
        if n == 0 {
            return Ok(Some(tutto));
        }
        if n > MASSIMO {
            return Err("risposta troppo lunga".into());
        }
        if b.len() < i + 2 + n + 2 {
            return Ok(None);
        }
        tutto.extend_from_slice(&b[i + 2..i + 2 + n]);
        b = &b[i + 4 + n..];
    }
}

// ------------------------------------------------ Controllo periodico

pub fn adesso() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Quando tocca al prossimo controllo (secondi Unix). Un ultimo controllo nel
/// futuro (orologio rimesso indietro) non conta.
pub fn prossimo(ultimo: i64, giorni: u32, adesso: i64) -> i64 {
    if ultimo <= 0 || ultimo > adesso { adesso } else { (ultimo + giorni as i64 * 86400).max(adesso) }
}

/// È ora del controllo periodico?
pub fn da_fare(g: &Globale, giorni: u32) -> bool {
    let ora = adesso();
    g.preferenze.controlla_aggiornamenti && prossimo(g.ultimo_controllo, giorni, ora) <= ora
}

/// Segna che il controllo è riuscito.
pub fn segna() {
    // si rilegge dal disco: altre finestre possono aver salvato nel frattempo
    let mut g = Globale::carica();
    g.ultimo_controllo = adesso();
    if let Err(e) = g.salva() {
        eprintln!("ultimo controllo degli aggiornamenti: {e}");
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn ordine_delle_versioni() {
        let v = ["0.7.0-beta2", "0.7.0-beta10", "0.7.0-rc1", "0.7.0", "0.7.1", "0.10.0", "1.0.0"];
        for (i, a) in v.iter().enumerate() {
            for (j, b) in v.iter().enumerate() {
                assert_eq!(confronta(a, &format!("v{b}")), Some(i.cmp(&j)), "{a} {b}");
            }
        }
        assert_eq!(confronta("0.7", "0.7.0"), Some(Ordering::Equal));
        assert_eq!(confronta("ultima", "0.7.0"), None);
    }

    fn release(tag: &str, pre: bool, bozza: bool) -> String {
        format!(r#"{{"tag_name":"{tag}","draft":{bozza},"prerelease":{pre},"html_url":"{PAGINE}tag/{tag}","assets":[{{"name":"SHA256SUMS","browser_download_url":"{PAGINE}x","size":1}},{{"name":"bisarca-vm-linux-x86_64.zip","browser_download_url":"{PAGINE}l.zip","size":5}},{{"name":"bisarca-vm-windows-x86_64.zip","browser_download_url":"{PAGINE}w.zip","size":6}}]}}"#)
    }

    #[test]
    fn scelta_secondo_il_canale() {
        let j = format!("[{}]", [release("v2.0.0-beta1", true, false), release("v1.0.0", false, false), release("v0.9.0", false, true), release("prova", false, false), release("v0.8.0", false, false), release("v0.7.1", false, false)].join(","));
        let v = |canale, attuale| scegli(j.as_bytes(), canale, attuale).unwrap().map(|n| n.versione);
        assert_eq!(v(0, "0.7.0").as_deref(), Some("0.8.0"));
        assert_eq!(v(1, "0.7.0").as_deref(), Some("1.0.0"));
        assert_eq!(v(2, "0.7.0").as_deref(), Some("2.0.0-beta1"));
        assert_eq!(v(0, "0.8.0"), None);
        assert_eq!(v(2, "2.0.0"), None);
        let n = scegli(j.as_bytes(), 0, "0.7.0").unwrap().unwrap();
        assert_eq!(n.pacchetto.unwrap().2, if cfg!(windows) { 6 } else { 5 });
        // un indirizzo che non è del progetto non si propone
        assert_eq!(scegli(j.replace("RedRider21", "altri").as_bytes(), 2, "0.7.0").unwrap(), None);
        assert!(scegli(b"<html>", 0, "0.7.0").is_err());
    }

    #[test]
    fn risposte_http() {
        let r = |t: &str| interpreta(t.as_bytes(), false);
        let corpo = |t: &str| Ok(Some(Risposta::Corpo(t.into())));
        assert_eq!(r("HTTP/1.1 200 OK\r\nContent-Le"), Ok(None));
        assert_eq!(r("HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\ncia"), Ok(None));
        assert_eq!(r("HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\nciao"), corpo("ciao"));
        assert_eq!(r("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\ncia\r\n1;x\r\no\r\n"), Ok(None));
        assert_eq!(r("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\ncia\r\n1;x\r\no\r\n0\r\n\r\n"), corpo("ciao"));
        assert_eq!(r("HTTP/1.1 301 X\r\nLocation: https://y/\r\n\r\n"), Ok(Some(Risposta::Altrove("https://y/".into()))));
        assert!(r("HTTP/1.1 403 X\r\n\r\n").is_err() && r("HTTP/1.1 500 X\r\n\r\n").is_err());
        assert_eq!(interpreta(b"HTTP/1.0 200 OK\r\n\r\nciao", true), corpo("ciao"));
    }

    /// Le tre scelte di Preferenze → Proxy, con server veri sul computer.
    #[test]
    fn collegamento_diretto_e_con_proxy() {
        use std::io::{Read, Write};
        let server = |risposta: &'static str| {
            let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let porta = s.local_addr().unwrap().port();
            let t = std::thread::spawn(move || {
                let (mut c, _) = s.accept().unwrap();
                let mut b = [0; 2000];
                let n = c.read(&mut b).unwrap();
                c.write_all(risposta.as_bytes()).unwrap();
                String::from_utf8_lossy(&b[..n]).to_string()
            });
            (porta, t)
        };
        let mut p = Preferenze { proxy: 1, ..Default::default() };
        let (porta, t) = server("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n[]");
        assert_eq!(scarica(&format!("http://127.0.0.1:{porta}/a?b=1"), &p).unwrap(), b"[]");
        let chiesto = t.join().unwrap();
        assert!(chiesto.starts_with("GET /a?b=1 HTTP/1.1\r\n") && chiesto.contains("User-Agent: BisarcaVM/"));
        // il proxy riceve la richiesta di collegarsi a GitHub, e la rifiuta
        let (porta, t) = server("HTTP/1.0 403 Forbidden\r\n\r\n");
        p.proxy = 2;
        p.proxy_url = format!("127.0.0.1:{porta}");
        assert!(scarica(ELENCO, &p).is_err());
        assert!(t.join().unwrap().starts_with("CONNECT api.github.com:443 "));
        // da non cifrato si può passare solo a cifrato
        p.proxy = 1;
        let (porta, _t) = server("HTTP/1.1 302 X\r\nLocation: http://127.0.0.1/\r\n\r\n");
        assert!(scarica(&format!("http://127.0.0.1:{porta}/"), &p).unwrap_err().contains("non sicuro"));
    }

    #[test]
    fn calendario() {
        let g = 86400;
        assert_eq!(prossimo(0, 7, 100 * g), 100 * g);
        assert_eq!(prossimo(98 * g, 7, 100 * g), 105 * g);
        assert_eq!(prossimo(50 * g, 7, 100 * g), 100 * g);
        assert_eq!(prossimo(200 * g, 7, 100 * g), 100 * g);
    }
}
