// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Quanto consumano le macchine accese e il computer.
//!
//! - processore: contatori del processo QEMU in `/proc` (tempo passato nel
//!   sistema ospite e tempo speso da QEMU e KVM);
//! - memoria usata dall'ospite: palloncino virtio (`id=memoria`), il cui driver
//!   è già in Linux; in Windows va installato (virtio-win);
//! - dischi e uscite dalla VM: QMP;
//! - rete: il comando `bisarca-rete` del QEMU incluso; con un altro QEMU, che
//!   non la conta, la dice l'agente nell'ospite (`qemu-guest-agent`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::esecuzione;

/// Una lettura: totali dall'accensione e velocità al secondo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Punto {
    /// Percentuali di tutti i processori virtuali insieme: ospite, QEMU e KVM.
    pub cpu: Option<(f64, f64)>,
    /// Byte: totali e liberi.
    pub ram: Option<(u64, u64)>,
    pub rete: Option<Flusso>,
    pub disco: Option<Flusso>,
    pub uscite: Option<Conta>,
}

/// Rete: entrata = scaricati, uscita = inviati. Disco: entrata = scritti, uscita = letti.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flusso {
    pub entrata: Conta,
    pub uscita: Conta,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Conta {
    pub totale: u64,
    pub al_secondo: f64,
}

impl Conta {
    fn da(totale: u64, prima: Option<(u64, f64)>) -> Conta {
        let al_secondo = prima.filter(|(_, s)| *s > 0.0).map_or(0.0, |(p, s)| totale.saturating_sub(p) as f64 / s);
        Conta { totale, al_secondo }
    }
}

/// Tempi del processo in secondi: ospite, utente (che comprende l'ospite), sistema.
fn tempi(stat: &str, tacche: f64) -> Option<(f64, f64, f64)> {
    // il nome fra parentesi può contenere spazi
    let v: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let n = |i: usize| v.get(i).and_then(|x| x.parse::<f64>().ok()).map(|x| x / tacche);
    Some((n(40)?, n(11)?, n(12)?))
}

#[cfg(unix)]
fn tacche() -> f64 {
    // SAFETY: sysconf non ha condizioni
    unsafe { libc::sysconf(libc::_SC_CLK_TCK) as f64 }
}

#[cfg(not(unix))]
fn tacche() -> f64 {
    100.0
}

/// Carico in percentuale fra due letture dei tempi.
fn carico(prima: (f64, f64, f64), ora: (f64, f64, f64), secondi: f64, cpu: u32) -> (f64, f64) {
    let tutto = secondi * f64::from(cpu.max(1)) / 100.0;
    if tutto <= 0.0 {
        return (0.0, 0.0);
    }
    let (g, u, s) = (ora.0 - prima.0, ora.1 - prima.1, ora.2 - prima.2);
    // senza KVM il tempo dell'ospite non è contato a parte: è quello di QEMU
    let (ospite, altro) = if ora.0 == 0.0 { (u, s) } else { (g, (u - g).max(0.0) + s) };
    let ospite = (ospite / tutto).clamp(0.0, 100.0);
    (ospite, (altro / tutto).clamp(0.0, 100.0 - ospite))
}

fn dischi(v: &Value) -> Option<(u64, u64)> {
    let mut t = (0, 0);
    for d in v.as_array()? {
        t.0 += d["stats"]["wr_bytes"].as_u64().unwrap_or(0);
        t.1 += d["stats"]["rd_bytes"].as_u64().unwrap_or(0);
    }
    Some(t)
}

fn uscite(v: &Value) -> Option<u64> {
    let mut t = None;
    for cpu in v.as_array()? {
        for s in cpu["stats"].as_array().into_iter().flatten().filter(|s| s["name"] == "exits") {
            t = Some(t.unwrap_or(0) + s["value"].as_u64()?);
        }
    }
    t
}

/// Memoria detta dal palloncino: totale e disponibile (che comprende la cache).
fn memoria(v: &Value) -> Option<(u64, u64)> {
    if v["last-update"].as_u64()? == 0 {
        return None;
    }
    // un valore che l'ospite non dà è u64::MAX (o -1)
    let n = |k: &str| v["stats"][k].as_u64().filter(|x| *x < 1 << 60);
    let totale = n("stat-total-memory")?;
    Some((totale, n("stat-available-memory").or_else(|| n("stat-free-memory"))?.min(totale)))
}

/// Byte ricevuti e inviati da tutte le schede dell'ospite, tranne quella interna.
fn schede(v: &Value) -> Option<(u64, u64)> {
    let mut t = None;
    for s in v.as_array()? {
        if s["name"] == "lo" || s["hardware-address"].as_str().is_none_or(|m| m == "00:00:00:00:00:00") {
            continue;
        }
        let (Some(r), Some(i)) = (s["statistics"]["rx-bytes"].as_u64(), s["statistics"]["tx-bytes"].as_u64()) else { continue };
        let (a, b) = t.unwrap_or((0, 0));
        t = Some((a + r, b + i));
    }
    t
}

/// Byte ricevuti e inviati dall'ospite, contati dal QEMU incluso.
fn schede_qemu(v: &Value) -> Option<(u64, u64)> {
    v.as_array()?.iter().try_fold((0, 0), |t, s| Some((t.0 + s["received"].as_u64()?, t.1 + s["sent"].as_u64()?)))
}

fn flusso(ora: (u64, u64), prima: Option<(u64, u64)>, secondi: f64) -> Flusso {
    Flusso { entrata: Conta::da(ora.0, prima.map(|p| (p.0, secondi))), uscita: Conta::da(ora.1, prima.map(|p| (p.1, secondi))) }
}

/// Totali dell'ultima lettura da QEMU.
#[derive(Clone, Copy)]
struct Prima {
    quando: Instant,
    disco: Option<(u64, u64)>,
    rete: Option<(u64, u64)>,
    uscite: Option<u64>,
}

#[derive(Default)]
struct Rete {
    in_corso: bool,
    prossima: Option<Instant>,
    letto: Option<(Instant, (u64, u64))>,
    flusso: Option<Flusso>,
}

/// Legge i consumi di una macchina accesa; ricorda la lettura precedente.
pub struct Lettore {
    run: PathBuf,
    pid: u32,
    cpu: u32,
    prima: Option<(Instant, (f64, f64, f64))>,
    qmp: Option<Prima>,
    palloncino: bool,
    /// Questo QEMU non ha `bisarca-rete`: si chiede all'agente.
    solo_agente: bool,
    rete: Arc<Mutex<Rete>>,
}

impl Lettore {
    pub fn nuovo(uuid: &str, cpu: u32) -> Option<Lettore> {
        let run = esecuzione::cartella_run(uuid);
        let pid = fs::read_to_string(run.join("pid")).ok()?.trim().parse().ok()?;
        Some(Lettore { run, pid, cpu, prima: None, qmp: None, palloncino: false, solo_agente: false, rete: Default::default() })
    }

    /// È ancora la stessa accensione della macchina?
    pub fn valido(&self) -> bool {
        fs::read_to_string(self.run.join("pid")).is_ok_and(|p| p.trim() == self.pid.to_string())
    }

    pub fn leggi(&mut self) -> Punto {
        let mut p = Punto::default();
        let ora = Instant::now();
        if let Some(t) = fs::read_to_string(format!("/proc/{}/stat", self.pid)).ok().and_then(|s| tempi(&s, tacche())) {
            p.cpu = self.prima.map(|(q, prima)| carico(prima, t, (ora - q).as_secs_f64(), self.cpu));
            self.prima = Some((ora, t));
        }
        self.leggi_qmp(&mut p);
        if self.solo_agente {
            p.rete = self.leggi_rete();
        }
        p
    }

    #[cfg(unix)]
    fn leggi_qmp(&mut self, p: &mut Punto) {
        let Ok(mut q) = esecuzione::Qmp::connetti(&self.run.join("qmp.sock")) else { return };
        let d = q.esegui("query-blockstats", json!({})).ok().and_then(|v| dischi(&v));
        let u = q.esegui("query-stats", json!({"target": "vcpu", "providers": [{"provider": "kvm", "names": ["exits"]}]})).ok().and_then(|v| uscite(&v));
        let r = if self.solo_agente { None } else { q.esegui("bisarca-rete", json!({})).ok().and_then(|v| schede_qemu(&v)) };
        // macchina che si sta spegnendo: QEMU non risponde a niente
        self.solo_agente |= r.is_none() && d.is_some();
        const PALLONCINO: &str = "/machine/peripheral/memoria";
        if !self.palloncino {
            self.palloncino = q.esegui("qom-set", json!({"path": PALLONCINO, "property": "guest-stats-polling-interval", "value": 1})).is_ok();
        }
        if self.palloncino {
            p.ram = q.esegui("qom-get", json!({"path": PALLONCINO, "property": "guest-stats"})).ok().and_then(|v| memoria(&v));
        }
        let ora = Instant::now();
        let prima = self.qmp.take();
        let passati = prima.map_or(0.0, |x| (ora - x.quando).as_secs_f64());
        p.disco = d.map(|d| flusso(d, prima.and_then(|x| x.disco), passati));
        p.rete = r.map(|r| flusso(r, prima.and_then(|x| x.rete), passati));
        p.uscite = u.map(|n| Conta::da(n, prima.and_then(|x| x.uscite).map(|q| (q, passati))));
        self.qmp = Some(Prima { quando: ora, disco: d, rete: r, uscite: u });
    }

    #[cfg(not(unix))]
    fn leggi_qmp(&mut self, _p: &mut Punto) {}

    /// L'agente può mancare o essere occupato: si chiede a parte, senza far
    /// aspettare il resto, e più di rado se non risponde.
    fn leggi_rete(&self) -> Option<Flusso> {
        let mut r = self.rete.lock().unwrap();
        if !r.in_corso && r.prossima.is_none_or(|t| Instant::now() >= t) {
            r.in_corso = true;
            let (rete, sock) = (Arc::clone(&self.rete), self.run.join("qga.sock"));
            std::thread::spawn(move || {
                let v = esecuzione::agente(&sock, "guest-network-get-interfaces").and_then(|v| schede(&v));
                let ora = Instant::now();
                let mut r = rete.lock().unwrap();
                r.flusso = v.map(|v| flusso(v, r.letto.map(|x| x.1), r.letto.map_or(0.0, |x| (ora - x.0).as_secs_f64())));
                r.letto = v.map(|v| (ora, v));
                r.prossima = Some(ora + Duration::from_millis(if v.is_some() { 900 } else { 10_000 }));
                r.in_corso = false;
            });
        }
        r.flusso
    }
}

/// Il computer: percentuali del processore, frequenza, memoria e disco delle macchine.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Computer {
    pub utente: f64,
    pub kernel: f64,
    pub mhz: u32,
    /// Byte: totali e liberi.
    pub ram: (u64, u64),
    pub disco: (u64, u64),
}

/// Contatori di `/proc/stat`: utente, sistema, tutto.
type Tempi = (u64, u64, u64);

fn cpu_computer(stat: &str) -> Option<Tempi> {
    let v: Vec<u64> = stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    // user nice system idle iowait irq softirq steal (guest sta già in user)
    (v.len() >= 8).then(|| (v[0] + v[1], v[2] + v[5] + v[6], v[..8].iter().sum()))
}

fn ram_computer(meminfo: &str) -> (u64, u64) {
    let n = |k: &str| meminfo.lines().find_map(|r| r.strip_prefix(k)).and_then(|r| r.split_whitespace().next()).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0) * 1024;
    (n("MemTotal:"), n("MemAvailable:"))
}

fn mhz(cpuinfo: &str) -> u32 {
    let v: Vec<f64> = cpuinfo.lines().filter(|r| r.starts_with("cpu MHz")).filter_map(|r| r.split(':').nth(1)?.trim().parse().ok()).collect();
    if v.is_empty() { 0 } else { (v.iter().sum::<f64>() / v.len() as f64) as u32 }
}

#[cfg(unix)]
fn spazio(p: &Path) -> (u64, u64) {
    use std::os::unix::ffi::OsStrExt;
    // la cartella può non esserci ancora
    let Some(p) = p.ancestors().find(|p| p.exists()) else { return (0, 0) };
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else { return (0, 0) };
    // SAFETY: stringa terminata e struttura della misura giusta
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut s) != 0 {
            return (0, 0);
        }
        (s.f_blocks as u64 * s.f_frsize as u64, s.f_bavail as u64 * s.f_frsize as u64)
    }
}

#[cfg(not(unix))]
fn spazio(_p: &Path) -> (u64, u64) {
    (0, 0)
}

#[derive(Default)]
pub struct LettoreComputer {
    prima: Option<Tempi>,
}

impl LettoreComputer {
    pub fn leggi(&mut self, cartella: &Path) -> Computer {
        let leggi = |p: &str| fs::read_to_string(p).unwrap_or_default();
        let mut c = Computer { mhz: mhz(&leggi("/proc/cpuinfo")), ram: ram_computer(&leggi("/proc/meminfo")), disco: spazio(cartella), ..Default::default() };
        if let Some(t) = cpu_computer(&leggi("/proc/stat")) {
            if let Some(p) = self.prima {
                let tutto = t.2.saturating_sub(p.2).max(1) as f64 / 100.0;
                c.utente = t.0.saturating_sub(p.0) as f64 / tutto;
                c.kernel = t.1.saturating_sub(p.1) as f64 / tutto;
            }
            self.prima = Some(t);
        }
        c
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn processore() {
        let s = format!("12 (qemu (a) b) S {} 300 100 {} 200 0", vec!["0"; 10].join(" "), vec!["0"; 27].join(" "));
        assert_eq!(tempi(&s, 100.0), Some((2.0, 3.0, 1.0)));
        // 2 processori per 1 secondo: 1 s nell'ospite, 0,2 s di QEMU, 0,2 s di sistema
        let (o, v) = carico((1.0, 1.0, 0.0), (2.0, 2.2, 0.2), 1.0, 2);
        assert!((o - 50.0).abs() < 1e-6 && (v - 20.0).abs() < 1e-6, "{o} {v}");
        // senza KVM
        assert_eq!(carico((0.0, 1.0, 0.0), (0.0, 1.5, 0.0), 1.0, 1), (50.0, 0.0));
        assert_eq!(carico((0.0, 0.0, 0.0), (9.0, 9.0, 9.0), 1.0, 1), (100.0, 0.0));
    }

    #[test]
    fn risposte_di_qemu() {
        assert_eq!(dischi(&json!([{"stats": {"rd_bytes": 5, "wr_bytes": 7}}, {"stats": {"rd_bytes": 1, "wr_bytes": 1}}])), Some((8, 6)));
        assert_eq!(uscite(&json!([{"stats": [{"name": "exits", "value": 4}]}, {"stats": [{"name": "exits", "value": 6}]}])), Some(10));
        assert_eq!(uscite(&json!([])), None);
        let m = |agg: u64, disp: Value| json!({"last-update": agg, "stats": {"stat-total-memory": 100, "stat-free-memory": 10, "stat-available-memory": disp}});
        assert_eq!(memoria(&m(0, json!(60))), None);
        assert_eq!(memoria(&m(9, json!(60))), Some((100, 60)));
        assert_eq!(memoria(&m(9, json!(u64::MAX))), Some((100, 10)));
        let s = json!([{"name": "lo", "hardware-address": "00:00:00:00:00:00", "statistics": {"rx-bytes": 9, "tx-bytes": 9}},
            {"name": "eth0", "hardware-address": "08:00:27:00:00:01", "statistics": {"rx-bytes": 3, "tx-bytes": 2}}]);
        assert_eq!(schede(&s), Some((3, 2)));
        let q = json!([{"name": "net0", "received": 10, "sent": 1}, {"name": "net1", "received": 5, "sent": 2}]);
        assert_eq!(schede_qemu(&q), Some((15, 3)));
        assert_eq!(schede_qemu(&json!([])), Some((0, 0))); // nessuna scheda
        let f = flusso((30, 9), Some((10, 9)), 2.0);
        assert_eq!((f.entrata.al_secondo, f.uscita.al_secondo, f.uscita.totale), (10.0, 0.0, 9));
        assert_eq!(Conta::da(30, Some((10, 2.0))), Conta { totale: 30, al_secondo: 10.0 });
        assert_eq!(Conta::da(5, Some((10, 2.0))).al_secondo, 0.0);
    }

    #[test]
    fn computer() {
        assert_eq!(cpu_computer("cpu  10 5 20 100 1 2 3 0 9 0\ncpu0 1"), Some((15, 25, 141)));
        assert_eq!(ram_computer("MemTotal:  10 kB\nMemFree: 1 kB\nMemAvailable: 4 kB\n"), (10240, 4096));
        assert_eq!(mhz("cpu MHz : 1000.5\nx\ncpu MHz : 2000.5\n"), 1500);
        assert!(spazio(Path::new("/tmp/non/esiste")).0 > 0);
    }
}
