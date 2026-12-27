// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Registri di una macchina (cartella `Logs`): quali sono, come si leggono e
//! come si cerca al loro interno. L'interfaccia è in `ui/registri.rs`.
//!
//! `Bisarca.log`: computer, macchina, riga di comando e messaggi di QEMU.
//! `Eventi.log`: ciò che accade alla macchina, scritto da QEMU stesso (così
//! continua anche a gestore chiuso) in JSON e qui tradotto.
//! `Finestra.log`: messaggi della finestra della macchina.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Copie dei registri precedenti da tenere, come VirtualBox.
const COPIE: usize = 3;
/// Oltre questa misura si mostra solo la fine.
const MASSIMO: u64 = 8 << 20;
pub const EVENTI: &str = "Eventi.log";
pub const NOMI: [&str; 3] = ["Bisarca.log", EVENTI, "Finestra.log"];

fn copia(p: &Path, k: usize) -> PathBuf {
    if k == 0 {
        p.into()
    } else {
        PathBuf::from(format!("{}.{k}", p.display()))
    }
}

/// Prima di un nuovo avvio: `X.log` diventa `X.log.1`, `X.log.1` diventa `X.log.2`…
pub fn ruota(p: &Path) {
    let _ = fs::remove_file(copia(p, COPIE));
    for k in (0..COPIE).rev() {
        let _ = fs::rename(copia(p, k), copia(p, k + 1));
    }
}

/// I registri che ci sono, dal più recente; quelli vuoti non si mostrano.
pub fn elenco(cartella: &Path) -> Vec<PathBuf> {
    (0..=COPIE)
        .flat_map(|k| NOMI.map(|n| copia(&cartella.join(n), k)))
        .filter(|p| fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0))
        .collect()
}

pub fn leggi(p: &Path) -> std::io::Result<String> {
    let mut f = fs::File::open(p)?;
    let lungo = f.metadata()?.len();
    let mut b = Vec::new();
    if lungo > MASSIMO {
        f.seek(SeekFrom::Start(lungo - MASSIMO))?;
    }
    f.take(MASSIMO).read_to_end(&mut b)?;
    let mut t = String::from_utf8_lossy(&b).replace('\0', "").replace("\r\n", "\n");
    if lungo > MASSIMO {
        let da = t.find('\n').map_or(0, |i| i + 1);
        t = format!("[… il registro è molto lungo: qui ci sono solo gli ultimi {} MB …]\n{}", MASSIMO >> 20, &t[da..]);
    }
    if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(EVENTI)) {
        t = t.lines().filter_map(evento).map(|r| r + "\n").collect();
    }
    Ok(t)
}

/// Una riga di QMP in chiaro; `None` per le risposte ai comandi.
fn evento(riga: &str) -> Option<String> {
    let Ok(v) = serde_json::from_str::<Value>(riga) else { return (!riga.trim().is_empty()).then(|| riga.to_string()) };
    if let Some(q) = v.pointer("/QMP/version/qemu") {
        return Some(format!("Registro degli eventi di QEMU {}.{}.{}", q["major"], q["minor"], q["micro"]));
    }
    let nome = v["event"].as_str()?;
    let d = &v["data"];
    let s = |k: &str| d[k].as_str().unwrap_or_default().to_string();
    let testo = match nome {
        "STOP" => "La macchina è in pausa".into(),
        "RESUME" => "La macchina è in esecuzione".into(),
        "RESET" if d["guest"] == true => "Riavvio chiesto dal sistema operativo".into(),
        "RESET" => "Riavvio".into(),
        "POWERDOWN" => "Inviato il segnale di spegnimento ACPI".into(),
        "SHUTDOWN" => match s("reason").as_str() {
            "guest-shutdown" => "Spegnimento chiesto dal sistema operativo".into(),
            "guest-reset" => "Spegnimento al posto del riavvio".into(),
            "guest-panic" => "Spegnimento per un errore grave del sistema operativo".into(),
            "host-signal" => "Spegnimento chiesto dal computer".into(),
            _ => "Spegnimento".to_string(),
        },
        "SUSPEND" | "SUSPEND_DISK" => "Il sistema operativo è in sospensione".into(),
        "WAKEUP" => "Il sistema operativo si è risvegliato".into(),
        "GUEST_PANICKED" => "Errore grave del sistema operativo".into(),
        "GUEST_CRASHLOADED" => "Il sistema operativo salva i dati di un errore grave".into(),
        "WATCHDOG" => "Il sistema operativo non risponde".into(),
        "MEMORY_FAILURE" => "Errore della memoria del computer".into(),
        "BLOCK_IO_ERROR" => format!("Errore di {} sul disco {}: {}", if s("operation") == "read" { "lettura" } else { "scrittura" }, s("device"), s("reason")),
        "BLOCK_IMAGE_CORRUPTED" => format!("Disco rovinato: {}", s("msg")),
        "DEVICE_TRAY_MOVED" => format!("Lettore {}: {}", s("device"), if d["tray-open"] == true { "aperto" } else { "chiuso" }),
        "DEVICE_DELETED" => format!("Dispositivo scollegato: {}", s("device")),
        "DEVICE_UNPLUG_GUEST_ERROR" => format!("Il sistema operativo non ha lasciato il dispositivo {}", s("device")),
        "RTC_CHANGE" => "Il sistema operativo ha cambiato l'orologio".into(),
        "NETDEV_STREAM_CONNECTED" => "Rete collegata".into(),
        "NETDEV_STREAM_DISCONNECTED" => "Rete scollegata".into(),
        "VNC_INITIALIZED" => "Schermo remoto: qualcuno si è collegato".into(),
        "VNC_DISCONNECTED" => "Schermo remoto: collegamento chiuso".into(),
        "MIGRATION" => format!("Stato della macchina: {}", s("status")),
        "BLOCK_JOB_COMPLETED" => format!("Lavoro sul disco {} finito", s("device")),
        "BLOCK_JOB_ERROR" => format!("Errore nel lavoro sul disco {}", s("device")),
        "VSERPORT_CHANGE" => format!("Canale {}: {}", s("id"), if d["open"] == true { "aperto dal sistema operativo" } else { "chiuso" }),
        _ => String::new(),
    };
    let t = &v["timestamp"];
    let ora = gtk::glib::DateTime::from_unix_local(t["seconds"].as_i64()?).and_then(|x| x.format("%d/%m/%Y %H:%M:%S")).map(|x| x.to_string()).unwrap_or_default();
    let dati = if d.is_null() { String::new() } else { format!(" {d}") };
    let testo = if testo.is_empty() { String::new() } else { format!("{testo}  ") };
    Some(format!("{ora}.{:03}  {testo}[{nome}{dati}]", t["microseconds"].as_i64().unwrap_or(0) / 1000))
}

/// Toglie l'ora che QEMU mette davanti ai messaggi («2026-12-27T13:48:42.252113Z »).
pub fn senza_ora(riga: &str) -> &str {
    match riga.split_once("Z ") {
        Some((ora, resto)) if ora.len() == 26 && ora.starts_with(|c: char| c.is_ascii_digit()) && ora.as_bytes()[10] == b'T' => resto,
        _ => riga,
    }
}

/// Che computer è e com'è fatta la macchina, in testa a `Bisarca.log`.
pub fn intestazione(vm: &crate::vm::Vm) -> String {
    let leggi = |p: &str| fs::read_to_string(p).unwrap_or_default();
    let campo = |t: &str, c: &str| t.lines().find(|r| r.starts_with(c)).and_then(|r| r.split_once([':', '='])).map(|(_, v)| v.trim().trim_matches('"').to_string());
    let (m, q) = crate::motore::versione_qemu();
    let ora = gtk::glib::DateTime::now_local().and_then(|d| d.format("%d/%m/%Y %H:%M:%S")).map(|d| d.to_string()).unwrap_or_default();
    let sistema = campo(&leggi("/etc/os-release"), "PRETTY_NAME").unwrap_or_else(|| std::env::consts::OS.into());
    let kernel = leggi("/proc/sys/kernel/osrelease");
    let cpu = campo(&leggi("/proc/cpuinfo"), "model name").unwrap_or_else(|| std::env::consts::ARCH.into());
    let mut t = format!("Avvio: {ora}\nMotore: QEMU {m}.{q}\nComputer: {sistema} {}\nProcessore: {cpu}, {} CPU, {} MB di memoria\n", kernel.trim(), crate::host::cpu(), crate::host::ram_mb());
    t += &format!("Macchina: {} ({}), sistema operativo {}, {} CPU, {} MB, scheda grafica {}\n", vm.nome, vm.uuid, vm.tipo_so, vm.sistema.cpu, vm.sistema.memoria_mb, vm.schermo.scheda.etichetta());
    t
}

/// La riga di comando con un'opzione per riga, che si può ancora incollare in un terminale.
pub fn riga_di_comando(programma: &str, argomenti: &[String]) -> String {
    let mut t = format!("'{programma}'");
    for a in argomenti {
        t.push_str(if a.starts_with('-') { " \\\n  " } else { " " });
        if a.chars().all(|c| c.is_ascii_alphanumeric() || "-_=,.:/+@%".contains(c)) && !a.is_empty() {
            t.push_str(a);
        } else {
            t.push_str(&format!("'{}'", a.replace('\'', "'\\''")));
        }
    }
    t
}

/// Le righe che contengono uno (o tutti) i termini, senza badare alle maiuscole.
pub fn filtra(testo: &str, termini: &[String], tutti: bool) -> Vec<usize> {
    let termini: Vec<String> = termini.iter().map(|t| t.to_lowercase()).collect();
    let tiene = |r: &str| {
        let r = r.to_lowercase();
        termini.is_empty() || if tutti { termini.iter().all(|t| r.contains(t)) } else { termini.iter().any(|t| r.contains(t)) }
    };
    testo.split('\n').enumerate().filter(|(_, r)| tiene(r)).map(|(i, _)| i).collect()
}

/// Dove si trova `cerca`: inizio e fine, in caratteri.
pub fn trova(testo: &str, cerca: &str, maiuscole: bool, parola: bool) -> Vec<(i32, i32)> {
    let piatto = |s: &str| -> Vec<char> { s.chars().map(|c| if maiuscole { c } else { c.to_lowercase().next().unwrap_or(c) }).collect() };
    let (t, c) = (piatto(testo), piatto(cerca));
    let mut v = Vec::new();
    if c.is_empty() {
        return v;
    }
    let di_parola = |x: Option<&char>| x.is_some_and(|x| x.is_alphanumeric() || *x == '_');
    let mut i = 0;
    while i + c.len() <= t.len() {
        let f = i + c.len();
        if t[i..f] == c[..] && !(parola && (i > 0 && di_parola(t.get(i - 1)) || di_parola(t.get(f)))) {
            v.push((i as i32, f as i32));
            i = f;
        } else {
            i += 1;
        }
    }
    v
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn rotazione_ed_elenco() {
        let d = std::env::temp_dir().join(format!("bisarca-registri-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let p = d.join("Bisarca.log");
        for i in 0..6 {
            ruota(&p);
            fs::write(&p, format!("avvio {i}")).unwrap();
        }
        fs::write(d.join("Finestra.log"), "").unwrap();
        fs::write(d.join("altro.log"), "x").unwrap();
        let nomi: Vec<String> = elenco(&d).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(nomi, ["Bisarca.log", "Bisarca.log.1", "Bisarca.log.2", "Bisarca.log.3"]);
        assert_eq!(leggi(&copia(&p, 3)).unwrap(), "avvio 2");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn eventi_in_chiaro() {
        assert_eq!(evento(r#"{"return": {}}"#), None);
        assert_eq!(evento(r#"{"QMP": {"version": {"qemu": {"micro": 0, "minor": 2, "major": 11}, "package": ""}, "capabilities": ["oob"]}}"#).unwrap(), "Registro degli eventi di QEMU 11.2.0");
        let e = evento(r#"{"timestamp": {"seconds": 1798379324, "microseconds": 743164}, "event": "SHUTDOWN", "data": {"guest": true, "reason": "guest-shutdown"}}"#).unwrap();
        assert!(e.contains(".743  Spegnimento chiesto dal sistema operativo  [SHUTDOWN {"), "{e}");
        assert!(evento(r#"{"timestamp": {"seconds": 1, "microseconds": 0}, "event": "NUOVO"}"#).unwrap().ends_with(".000  [NUOVO]"));
    }

    #[test]
    fn cerca_e_filtra() {
        let t = "Errore USB\nusb pronta\nperché no\nusbredir";
        assert_eq!(trova(t, "usb", false, false), [(7, 10), (11, 14), (32, 35)]);
        assert_eq!(trova(t, "usb", true, false), [(11, 14), (32, 35)]);
        assert_eq!(trova(t, "usb", false, true), [(7, 10), (11, 14)]);
        assert_eq!(trova(t, "", false, false), []);
        assert_eq!(filtra(t, &["USB".into(), "errore".into()], false), [0, 1, 3]);
        assert_eq!(filtra(t, &["USB".into(), "errore".into()], true), [0]);
        assert_eq!(filtra(t, &[], false).len(), 4);
    }

    #[test]
    fn ora_dei_messaggi() {
        assert_eq!(senza_ora("2026-12-27T13:48:42.252113Z qemu: errore"), "qemu: errore");
        assert_eq!(senza_ora("Z errore"), "Z errore");
        assert_eq!(senza_ora("qemu: perché Z x"), "qemu: perché Z x");
    }

    #[test]
    fn comando_da_incollare() {
        let v: Vec<String> = ["-name", "La mia", "-m", "4096", "-x", "l'altro"].map(String::from).into();
        assert_eq!(riga_di_comando("/a b/qemu", &v), "'/a b/qemu' \\\n  -name 'La mia' \\\n  -m 4096 \\\n  -x 'l'\\''altro'");
    }
}
