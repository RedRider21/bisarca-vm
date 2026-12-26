// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Reti fra le macchine: «Rete interna», «Rete con NAT», «Scheda con bridge» e
//! «Scheda solo host» (le ultime due si collegano al computer in `rete_host.rs`).
//!
//! Ogni rete è uno switch Ethernet in un processo a parte
//! (`bisarca --rete <tipo> <nome>`), avviato dalla prima macchina che la
//! usa e terminato da sé quando non resta collegata nessuna. Le macchine vi si
//! collegano con `-netdev stream` di QEMU su un socket leggibile solo
//! dall'utente: nessun permesso di amministratore e nessun pacchetto sulla rete
//! vera. Nella rete con NAT una porta dello switch è occupata dal NAT di QEMU
//! (DHCP, DNS e uscita verso Internet).

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    Interna,
    Nat,
    Bridge,
    SoloHost,
}

impl Tipo {
    fn testo(self) -> &'static str {
        match self {
            Tipo::Interna => "interna",
            Tipo::Nat => "nat",
            Tipo::Bridge => "bridge",
            Tipo::SoloHost => "solohost",
        }
    }
    /// Nome della rete quando il campo è vuoto (gli stessi di VirtualBox).
    pub fn nome_predefinito(self) -> &'static str {
        match self {
            Tipo::Interna => "intnet",
            Tipo::Nat => "NatNetwork",
            Tipo::Bridge => "",
            Tipo::SoloHost => "bisarca0",
        }
    }
}

/// Indirizzi della rete con NAT, gli stessi di VirtualBox: rete 10.0.2.0/24,
/// router .1, DNS .3, macchine dal .4.
const INDIRIZZI_NAT: &str = "net=10.0.2.0/24,host=10.0.2.1,dns=10.0.2.3,dhcpstart=10.0.2.4";
/// Lo switch termina dopo questo tempo senza macchine.
const ATTESA_VUOTA: Duration = Duration::from_secs(30);
/// Fotogrammi in coda per una macchina che non legge (in pausa): poi si perdono,
/// come in uno switch vero, senza fermare le altre.
const CODA: usize = 1024;
/// Un indirizzo non più visto da tanto si dimentica.
const MEMORIA_MAC: Duration = Duration::from_secs(300);
const MASSIMO_FOTOGRAMMA: usize = 256 * 1024;

pub fn cartella() -> PathBuf {
    gtk::glib::user_runtime_dir().join("bisarca").join("reti")
}

/// Socket dello switch. Il nome può contenere qualunque carattere ed essere
/// lungo: nel file va una sua impronta (FNV-1a).
pub fn socket(cartella: &Path, tipo: Tipo, nome: &str) -> PathBuf {
    let h = nome.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    cartella.join(format!("{}-{h:016x}.sock", tipo.testo()))
}

// ---------------------------------------------------------------- Switch

pub type Fotogramma = Arc<[u8]>;

#[derive(Default)]
pub struct Porte {
    code: HashMap<u64, SyncSender<Fotogramma>>,
    /// Dove si trova ogni indirizzo MAC.
    mac: HashMap<[u8; 6], (u64, Instant)>,
}

impl Porte {
    /// Consegna un fotogramma arrivato dalla porta `da`.
    pub fn inoltra(&mut self, da: u64, f: &Fotogramma, adesso: Instant) {
        if f.len() < 14 {
            return;
        }
        let destinazione: [u8; 6] = f[0..6].try_into().unwrap();
        let sorgente: [u8; 6] = f[6..12].try_into().unwrap();
        if sorgente[0] & 1 == 0 {
            // tetto alla tabella: una macchina che inventa indirizzi non riempie la memoria
            if self.mac.len() >= 4096 && !self.mac.contains_key(&sorgente) {
                self.mac.retain(|_, (_, visto)| adesso.duration_since(*visto) < MEMORIA_MAC);
            }
            if self.mac.len() < 4096 || self.mac.contains_key(&sorgente) {
                self.mac.insert(sorgente, (da, adesso));
            }
        }
        if destinazione[0] & 1 == 0 {
            if let Some((porta, visto)) = self.mac.get(&destinazione) {
                if adesso.duration_since(*visto) < MEMORIA_MAC && self.code.contains_key(porta) {
                    if *porta != da {
                        let _ = self.code[porta].try_send(f.clone());
                    }
                    return;
                }
            }
        }
        // a tutti: broadcast, multicast e destinazioni sconosciute
        for (_, c) in self.code.iter().filter(|(p, _)| **p != da) {
            let _ = c.try_send(f.clone());
        }
    }

    /// Un fotogramma della rete vera interessa alle macchine? No se è un loro
    /// pacchetto che torna indietro o se è per qualcun altro.
    pub fn accetta_da_fuori(&self, porta: u64, f: &[u8]) -> bool {
        let di_una_macchina = |mac: &[u8]| self.mac.get(mac).is_some_and(|(p, _)| *p != porta);
        !di_una_macchina(&f[6..12]) && (f[0] & 1 != 0 || di_una_macchina(&f[0..6]))
    }

    fn stacca(&mut self, porta: u64) {
        self.code.remove(&porta);
        self.mac.retain(|_, (p, _)| *p != porta);
    }
}

/// Un fotogramma come lo manda QEMU: lunghezza (32 bit) e dati.
fn leggi_fotogramma(s: &mut impl Read) -> io::Result<Fotogramma> {
    let mut l = [0; 4];
    s.read_exact(&mut l)?;
    let n = u32::from_be_bytes(l) as usize;
    if n > MASSIMO_FOTOGRAMMA {
        return Err(io::Error::other(format!("fotogramma di {n} byte")));
    }
    let mut dati = vec![0; n];
    s.read_exact(&mut dati)?;
    Ok(dati.into())
}

#[cfg(unix)]
mod processo {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::process::{Child, Command, Stdio};

    fn collega(porte: &Arc<Mutex<Porte>>, id: u64, s: UnixStream) -> io::Result<()> {
        let mut lettura = io::BufReader::with_capacity(128 * 1024, s.try_clone()?);
        let mut scrittura = s;
        let (invia, ricevi) = sync_channel::<Fotogramma>(CODA);
        porte.lock().unwrap().code.insert(id, invia);
        std::thread::spawn(move || {
            // più fotogrammi insieme quando ce ne sono: meno chiamate di sistema
            let mut b = Vec::with_capacity(128 * 1024);
            while let Ok(f) = ricevi.recv() {
                b.clear();
                let mut prossimo = Some(f);
                while let Some(f) = prossimo {
                    b.extend((f.len() as u32).to_be_bytes());
                    b.extend_from_slice(&f);
                    prossimo = if b.len() < 64 * 1024 { ricevi.try_recv().ok() } else { None };
                }
                if scrittura.write_all(&b).is_err() {
                    break;
                }
            }
            let _ = scrittura.shutdown(std::net::Shutdown::Both);
        });
        let porte = porte.clone();
        std::thread::spawn(move || {
            while let Ok(f) = leggi_fotogramma(&mut lettura) {
                porte.lock().unwrap().inoltra(id, &f, Instant::now());
            }
            porte.lock().unwrap().stacca(id);
        });
        Ok(())
    }

    /// Il NAT: un QEMU senza macchina, solo con la sua rete «user» collegata allo switch.
    fn avvia_nat(sock: &Path) -> Result<Child, String> {
        use std::os::unix::process::CommandExt;
        let percorso = sock.to_string_lossy().replace(',', ",,");
        let mut c = Command::new(crate::motore::programma("qemu-system-x86_64"));
        c.args(["-M", "none", "-nodefaults", "-no-user-config", "-display", "none", "-monitor", "none", "-serial", "none"])
            .args(["-netdev", &format!("user,id=nat,{INDIRIZZI_NAT}")])
            .args(["-netdev", "hubport,id=a,hubid=0,netdev=nat"])
            .args(["-netdev", &format!("stream,id=switch,server=off,addr.type=unix,addr.path={percorso}")])
            .args(["-netdev", "hubport,id=b,hubid=0,netdev=switch"])
            .stdin(Stdio::null());
        // se lo switch viene terminato di forza il NAT non resta acceso da solo
        #[cfg(target_os = "linux")]
        unsafe {
            c.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        c.spawn().map_err(|e| format!("NAT: {e}"))
    }

    /// Fa funzionare la rete finché c'è almeno una macchina. Bloccante.
    pub fn servi(sock: &Path, tipo: Tipo, nome: &str, attesa_vuota: Duration) -> Result<(), String> {
        let errore = |e: io::Error| format!("{}: {e}", sock.display());
        // uno solo per rete: chi arriva secondo termina e lascia il posto al primo
        let blocco = std::fs::File::create(sock.with_extension("lock")).map_err(errore)?;
        if blocco.try_lock().is_err() {
            return Ok(());
        }
        let _ = std::fs::remove_file(sock);
        let porte = Arc::new(Mutex::new(Porte::default()));
        // le porte che non sono macchine hanno numeri alti
        const FISSE: u64 = 1 << 32;
        let coda = |id: u64| {
            let (invia, ricevi) = sync_channel(CODA);
            porte.lock().unwrap().code.insert(id, invia);
            ricevi
        };
        #[cfg(target_os = "linux")]
        match tipo {
            Tipo::Bridge => crate::rete_host::bridge(nome, &porte, FISSE, coda)?,
            Tipo::SoloHost => crate::rete_host::solo_host(nome, &porte, FISSE, coda)?,
            _ => {}
        }
        // il socket nasce quando la rete è pronta: chi aspetta si collega solo allora
        let ascolto = UnixListener::bind(sock).map_err(errore)?;
        ascolto.set_nonblocking(true).map_err(errore)?;
        let mut nat = if tipo == Tipo::Nat { Some(avvia_nat(sock)?) } else { None };
        let mut prossima = 0;
        let mut ultima = Instant::now();
        let esito = loop {
            match ascolto.accept() {
                Ok((s, _)) => {
                    ultima = Instant::now();
                    let _ = s.set_nonblocking(false);
                    if let Err(e) = collega(&porte, prossima, s) {
                        eprintln!("collegamento: {e}");
                    }
                    prossima += 1;
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => break Err(errore(e)),
            }
            if let Some(n) = nat.as_mut() {
                if let Ok(Some(stato)) = n.try_wait() {
                    eprintln!("il NAT si è fermato ({stato}): lo riavvio");
                    std::thread::sleep(Duration::from_secs(1));
                    nat = Some(avvia_nat(sock)?);
                }
            }
            let macchine = porte.lock().unwrap().code.keys().filter(|id| **id < FISSE).count();
            if macchine > nat.is_some() as usize {
                ultima = Instant::now();
            } else if ultima.elapsed() > attesa_vuota {
                break Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let _ = std::fs::remove_file(sock);
        if let Some(mut n) = nat {
            let _ = n.kill();
            let _ = n.wait();
        }
        esito
    }

    /// Si assicura che la rete funzioni; restituisce solo quando è pronta.
    pub fn assicura(tipo: Tipo, nome: &str) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let dir = cartella();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        let sock = socket(&dir, tipo, nome);
        // il collegamento di prova rimanda anche lo spegnimento di uno switch vuoto
        if UnixStream::connect(&sock).is_ok() {
            return Ok(());
        }
        let registro = sock.with_extension("log");
        let mut processo = None;
        if cfg!(test) {
            // nei test l'eseguibile è quello dei test
            let (s, n) = (sock.clone(), nome.to_string());
            std::thread::spawn(move || servi(&s, tipo, &n, Duration::from_secs(5)));
        } else {
            let log = std::fs::File::create(&registro).map_err(|e| e.to_string())?;
            let log2 = log.try_clone().map_err(|e| e.to_string())?;
            let exe = crate::motore::bisarca().map_err(|e| e.to_string())?;
            let figlio = Command::new(exe)
                .args(["--rete", tipo.testo(), nome])
                .stdin(Stdio::null())
                .stdout(log)
                .stderr(log2)
                .spawn()
                .map_err(|e| e.to_string())?;
            processo = Some(figlio);
        }
        let inizio = Instant::now();
        while inizio.elapsed() < Duration::from_secs(5) {
            if UnixStream::connect(&sock).is_ok() {
                if let Some(mut p) = processo {
                    std::thread::spawn(move || p.wait());
                }
                return Ok(());
            }
            if processo.as_mut().is_some_and(|p| matches!(p.try_wait(), Ok(Some(s)) if !s.success())) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(format!("la rete «{nome}» non si è avviata. {}", std::fs::read_to_string(&registro).unwrap_or_default().trim()))
    }
}

#[cfg(unix)]
pub use processo::assicura;

#[cfg(not(unix))]
pub fn assicura(_tipo: Tipo, _nome: &str) -> Result<(), String> {
    Err("Le reti condivise su Windows arriveranno con la tappa 3.".into())
}

/// `bisarca --rete <nat|interna|bridge|solohost> <nome>`.
pub fn da_riga(tipo: &str, nome: &str) -> Result<(), String> {
    let tipo = [Tipo::Interna, Tipo::Nat, Tipo::Bridge, Tipo::SoloHost].into_iter().find(|t| t.testo() == tipo).ok_or("uso: --rete <nat|interna|bridge|solohost> <nome>")?;
    #[cfg(unix)]
    return processo::servi(&socket(&cartella(), tipo, nome), tipo, nome, ATTESA_VUOTA);
    #[cfg(not(unix))]
    assicura(tipo, nome)
}

#[cfg(test)]
mod test {
    use super::*;

    fn fotogramma(a: u8, da: u8) -> Fotogramma {
        let mut f = vec![0u8; 60];
        f[0..6].copy_from_slice(&if a == 255 { [255; 6] } else { [2, 0, 0, 0, 0, a] });
        f[6..12].copy_from_slice(&[2, 0, 0, 0, 0, da]);
        f.into()
    }

    #[test]
    fn switch_impara_gli_indirizzi() {
        let mut p = Porte::default();
        let r: Vec<_> = (1..=3u64)
            .map(|i| {
                let (t, r) = sync_channel(2);
                p.code.insert(i, t);
                r
            })
            .collect();
        let quanti = |r: &[std::sync::mpsc::Receiver<Fotogramma>]| r.iter().map(|r| r.try_iter().count()).collect::<Vec<_>>();
        let ora = Instant::now();
        p.inoltra(1, &fotogramma(255, 1), ora);
        assert_eq!(quanti(&r), [0, 1, 1]);
        p.inoltra(2, &fotogramma(1, 2), ora); // 1 è già noto
        assert_eq!(quanti(&r), [1, 0, 0]);
        p.inoltra(1, &fotogramma(9, 1), ora); // sconosciuto: a tutti
        assert_eq!(quanti(&r), [0, 1, 1]);
        // la 3 non legge: si perdono i suoi, le altre continuano
        for _ in 0..5 {
            p.inoltra(1, &fotogramma(255, 1), ora);
            assert_eq!(r[1].try_iter().count(), 1);
        }
        assert_eq!(quanti(&r), [0, 0, 2]);
        // staccata la 2, il suo indirizzo si dimentica
        p.stacca(2);
        p.inoltra(1, &fotogramma(2, 1), ora);
        assert_eq!(quanti(&r), [0, 0, 1]);
        p.inoltra(1, &vec![0u8; 5].into(), ora);
        assert_eq!(quanti(&r), [0, 0, 0]);
        // la 3 è la rete vera: passano solo i pacchetti per la 1 e quelli a tutti
        assert!(p.accetta_da_fuori(3, &fotogramma(1, 7)));
        assert!(p.accetta_da_fuori(3, &fotogramma(255, 7)));
        assert!(!p.accetta_da_fuori(3, &fotogramma(8, 7)));
        assert!(!p.accetta_da_fuori(3, &fotogramma(255, 1)));
    }

    #[test]
    fn socket_per_rete() {
        let d = Path::new("/run/user/1000/bisarca/reti");
        let a = socket(d, Tipo::Interna, "intnet");
        assert_ne!(a, socket(d, Tipo::Nat, "intnet"));
        assert_ne!(a, socket(d, Tipo::Interna, "altra"));
        // i socket unix hanno al massimo 107 caratteri
        assert!(socket(d, Tipo::Interna, &"x/ù ".repeat(200)).to_string_lossy().len() < 107);
    }
}
