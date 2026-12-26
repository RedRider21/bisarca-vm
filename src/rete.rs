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

type Mac = [u8; 6];

/// «Modalità promiscua» di una scheda: che cosa può vedere, oltre ai suoi
/// pacchetti, quando il sistema ospite la chiede.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Promiscua {
    Nega,
    /// Il traffico delle altre macchine, non quello che arriva dal computer o dalla rete vera.
    Macchine,
    Tutto,
}

impl Promiscua {
    pub fn da_testo(t: &str) -> Promiscua {
        match t {
            "Permetti MV" => Promiscua::Macchine,
            "Permetti tutto" => Promiscua::Tutto,
            _ => Promiscua::Nega,
        }
    }
}

/// Una scheda di rete di una macchina, come la conosce lo switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scheda {
    pub mac: Mac,
    pub promiscua: Promiscua,
}

impl Scheda {
    /// `mac` nella forma «08:00:27:aa:bb:cc».
    pub fn nuova(mac: &str, promiscua: Promiscua) -> Option<Scheda> {
        let mac = mac.split(':').map(|x| u8::from_str_radix(x, 16).ok()).collect::<Option<Vec<_>>>()?.try_into().ok()?;
        Some(Scheda { mac, promiscua })
    }

    /// Ogni scheda ha il suo socket: così lo switch sa chi è, qualunque
    /// indirizzo il sistema ospite metta nei pacchetti.
    pub fn socket(&self, rete: &Path) -> PathBuf {
        let m: String = self.mac.iter().map(|b| format!("{b:02x}")).collect();
        rete.with_file_name(format!("{}-{m}-{}.sock", rete.file_stem().unwrap_or_default().to_string_lossy(), self.promiscua as u8))
    }

    /// Il contrario di `socket`, per il nome di un file.
    fn da_file(rete: &Path, nome: &str) -> Option<Scheda> {
        let resto = nome.strip_prefix(&*rete.file_stem()?.to_string_lossy())?.strip_prefix('-')?.strip_suffix(".sock")?;
        let (m, p) = resto.split_once('-')?;
        let m = u64::from_str_radix(m, 16).ok().filter(|_| m.len() == 12)?;
        Self::da_byte(&[&m.to_be_bytes()[2..], &[p.parse().ok()?]].concat())
    }

    /// Richiesta allo switch di aprire il socket della scheda: 7 byte, troppo
    /// pochi per essere un fotogramma.
    fn byte(&self) -> [u8; 7] {
        let mut b = [self.promiscua as u8; 7];
        b[..6].copy_from_slice(&self.mac);
        b
    }

    fn da_byte(b: &[u8]) -> Option<Scheda> {
        let promiscua = [Promiscua::Nega, Promiscua::Macchine, Promiscua::Tutto].into_iter().find(|p| Some(&(*p as u8)) == b.get(6))?;
        (b.len() == 7).then(|| Scheda { mac: b[..6].try_into().unwrap(), promiscua })
    }
}

struct Porta {
    coda: SyncSender<Fotogramma>,
    /// None: il computer, la rete vera, il NAT (lì gli indirizzi si imparano).
    scheda: Option<Scheda>,
    /// Il computer e la rete vera: il loro traffico lo vede solo «Permetti tutto».
    esterna: bool,
}

#[derive(Default)]
pub struct Porte {
    porte: HashMap<u64, Porta>,
    /// Dove si trovano gli indirizzi imparati.
    mac: HashMap<Mac, (u64, Instant)>,
}

impl Porte {
    pub fn aggiungi_esterna(&mut self, id: u64, coda: SyncSender<Fotogramma>) {
        self.porte.insert(id, Porta { coda, scheda: None, esterna: true });
    }

    /// Consegna un fotogramma arrivato dalla porta `da`.
    pub fn inoltra(&mut self, da: u64, f: &Fotogramma, adesso: Instant) {
        if f.len() < 14 {
            return;
        }
        let destinazione: Mac = f[0..6].try_into().unwrap();
        let sorgente: Mac = f[6..12].try_into().unwrap();
        let mittente = self.porte.get(&da);
        let da_fuori = mittente.is_some_and(|p| p.esterna);
        if sorgente[0] & 1 == 0 && mittente.is_some_and(|p| p.scheda.is_none()) {
            // tetto alla tabella: una macchina che inventa indirizzi non riempie la memoria
            if self.mac.len() >= 4096 && !self.mac.contains_key(&sorgente) {
                self.mac.retain(|_, (_, visto)| adesso.duration_since(*visto) < MEMORIA_MAC);
            }
            if self.mac.len() < 4096 || self.mac.contains_key(&sorgente) {
                self.mac.insert(sorgente, (da, adesso));
            }
        }
        let a_tutti = destinazione[0] & 1 != 0;
        let imparata = self.mac.get(&destinazione).filter(|(p, visto)| adesso.duration_since(*visto) < MEMORIA_MAC && self.porte.contains_key(p)).map(|(p, _)| *p);
        let nota = imparata.is_some() || self.porte.values().any(|p| p.scheda.is_some_and(|s| s.mac == destinazione));
        for (id, p) in self.porte.iter().filter(|(id, _)| **id != da) {
            let consegna = a_tutti
                || match p.scheda {
                    Some(s) => {
                        s.mac == destinazione
                            || match s.promiscua {
                                Promiscua::Nega => false,
                                Promiscua::Macchine => !da_fuori,
                                Promiscua::Tutto => true,
                            }
                    }
                    // destinazione sconosciuta: può essere là fuori
                    None => imparata == Some(*id) || !nota,
                };
            if consegna {
                let _ = p.coda.try_send(f.clone());
            }
        }
    }

    /// Qualche macchina può vedere tutto il traffico del computer?
    pub fn vede_tutto(&self) -> bool {
        self.porte.values().any(|p| p.scheda.is_some_and(|s| s.promiscua == Promiscua::Tutto))
    }

    /// Un fotogramma della rete vera interessa alle macchine? No se è un loro
    /// pacchetto che torna indietro o se è per qualcun altro.
    pub fn accetta_da_fuori(&self, porta: u64, f: &[u8]) -> bool {
        let di_una_macchina = |mac: &[u8]| {
            self.mac.get(mac).is_some_and(|(p, _)| *p != porta) || self.porte.values().any(|p| p.scheda.is_some_and(|s| s.mac == mac))
        };
        !di_una_macchina(&f[6..12]) && (f[0] & 1 != 0 || di_una_macchina(&f[0..6]) || self.vede_tutto())
    }

    fn stacca(&mut self, porta: u64) {
        self.porte.remove(&porta);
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
    use std::collections::HashSet;
    use std::io::Write;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Ciò che serve per accettare nuove macchine.
    struct Switch {
        porte: Arc<Mutex<Porte>>,
        sock: PathBuf,
        prossima: AtomicU64,
        /// Schede che hanno già il loro socket.
        schede: Mutex<HashSet<Scheda>>,
    }

    impl Switch {
        /// Apre il socket di una scheda; resta aperto finché c'è la rete, così
        /// la macchina si può ricollegare.
        fn apri(self: &Arc<Self>, scheda: Scheda) -> io::Result<()> {
            let mut schede = self.schede.lock().unwrap();
            if schede.contains(&scheda) {
                return Ok(());
            }
            let percorso = scheda.socket(&self.sock);
            let _ = std::fs::remove_file(&percorso);
            let ascolto = UnixListener::bind(&percorso)?;
            schede.insert(scheda);
            let switch = self.clone();
            std::thread::spawn(move || {
                for s in ascolto.incoming().flatten() {
                    if let Err(e) = collega(&switch, s, Some(scheda)) {
                        eprintln!("collegamento: {e}");
                    }
                }
            });
            Ok(())
        }

        /// Socket di schede lasciati da uno switch terminato di forza.
        fn rimasti(&self) -> Vec<(PathBuf, Scheda)> {
            let file = self.sock.parent().and_then(|d| std::fs::read_dir(d).ok());
            file.into_iter().flatten().flatten().filter_map(|f| Some((f.path(), Scheda::da_file(&self.sock, &f.file_name().to_string_lossy())?))).collect()
        }
    }

    fn collega(switch: &Arc<Switch>, s: UnixStream, scheda: Option<Scheda>) -> io::Result<()> {
        let id = switch.prossima.fetch_add(1, Ordering::Relaxed);
        let porte = &switch.porte;
        let mut lettura = io::BufReader::with_capacity(128 * 1024, s.try_clone()?);
        let mut scrittura = s;
        let (invia, ricevi) = sync_channel::<Fotogramma>(CODA);
        let risposta = invia.clone();
        porte.lock().unwrap().porte.insert(id, Porta { coda: invia, scheda, esterna: false });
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
        let (switch, porte) = (switch.clone(), porte.clone());
        std::thread::spawn(move || {
            let risposta = scheda.is_none().then_some(risposta);
            while let Ok(f) = leggi_fotogramma(&mut lettura) {
                if let (Some(r), Some(nuova)) = (&risposta, Scheda::da_byte(&f)) {
                    match switch.apri(nuova) {
                        Ok(()) => drop(r.try_send(f)),
                        Err(e) => eprintln!("{}: {e}", nuova.socket(&switch.sock).display()),
                    }
                    continue;
                }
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
            porte.lock().unwrap().aggiungi_esterna(id, invia);
            ricevi
        };
        #[cfg(target_os = "linux")]
        match tipo {
            Tipo::Bridge => crate::rete_host::bridge(nome, &porte, FISSE, coda)?,
            Tipo::SoloHost => crate::rete_host::solo_host(nome, &porte, FISSE, coda)?,
            _ => {}
        }
        let switch = Arc::new(Switch { porte: porte.clone(), sock: sock.to_path_buf(), prossima: AtomicU64::new(0), schede: Default::default() });
        // le macchine rimaste accese dopo uno switch terminato di forza si ricollegano
        for (_, scheda) in switch.rimasti() {
            switch.apri(scheda).map_err(errore)?;
        }
        // il socket nasce quando la rete è pronta: chi aspetta si collega solo allora
        let ascolto = UnixListener::bind(sock).map_err(errore)?;
        ascolto.set_nonblocking(true).map_err(errore)?;
        let mut nat = if tipo == Tipo::Nat { Some(avvia_nat(sock)?) } else { None };
        let mut ultima = Instant::now();
        let esito = loop {
            match ascolto.accept() {
                Ok((s, _)) => {
                    ultima = Instant::now();
                    let _ = s.set_nonblocking(false);
                    if let Err(e) = collega(&switch, s, None) {
                        eprintln!("collegamento: {e}");
                    }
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
            let macchine = porte.lock().unwrap().porte.keys().filter(|id| **id < FISSE).count();
            if macchine > nat.is_some() as usize {
                ultima = Instant::now();
            } else if ultima.elapsed() > attesa_vuota {
                break Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let _ = std::fs::remove_file(sock);
        for (file, _) in switch.rimasti() {
            let _ = std::fs::remove_file(file);
        }
        if let Some(mut n) = nat {
            let _ = n.kill();
            let _ = n.wait();
        }
        esito
    }

    /// Si assicura che la rete funzioni e che aspetti questa scheda;
    /// restituisce solo quando è pronta.
    pub fn assicura(tipo: Tipo, nome: &str, scheda: Option<Scheda>) -> Result<(), String> {
        avvia(tipo, nome)?;
        let Some(scheda) = scheda else { return Ok(()) };
        let chiedi = || -> io::Result<()> {
            let mut s = UnixStream::connect(socket(&cartella(), tipo, nome))?;
            s.set_read_timeout(Some(Duration::from_millis(200)))?;
            s.write_all(&[&7u32.to_be_bytes()[..], &scheda.byte()].concat())?;
            // prima della risposta possono arrivare fotogrammi della rete
            let inizio = Instant::now();
            while inizio.elapsed() < Duration::from_secs(3) {
                match leggi_fotogramma(&mut s) {
                    Ok(f) if f[..] == scheda.byte() => return Ok(()),
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e),
                }
            }
            Err(io::Error::other("nessuna risposta"))
        };
        chiedi().map_err(|e| {
            format!("la rete «{nome}» è ancora quella di una versione precedente di Bisarca o non risponde ({e}). Spegni le macchine che la usano, aspetta mezzo minuto e riprova.")
        })
    }

    fn avvia(tipo: Tipo, nome: &str) -> Result<(), String> {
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
pub fn assicura(_tipo: Tipo, _nome: &str, _scheda: Option<Scheda>) -> Result<(), String> {
    Err("Le reti condivise su Windows arriveranno con la tappa 3.".into())
}

/// `bisarca --rete <nat|interna|bridge|solohost> <nome>`.
pub fn da_riga(tipo: &str, nome: &str) -> Result<(), String> {
    let tipo = [Tipo::Interna, Tipo::Nat, Tipo::Bridge, Tipo::SoloHost].into_iter().find(|t| t.testo() == tipo).ok_or("uso: --rete <nat|interna|bridge|solohost> <nome>")?;
    #[cfg(unix)]
    return processo::servi(&socket(&cartella(), tipo, nome), tipo, nome, ATTESA_VUOTA);
    #[cfg(not(unix))]
    assicura(tipo, nome, None)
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
                p.porte.insert(i, Porta { coda: t, scheda: None, esterna: false });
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

    /// Le tre scelte di «Modalità promiscua», con le regole di VirtualBox.
    #[test]
    fn modalita_promiscua() {
        let mut p = Porte::default();
        // 1 e 2 parlano fra loro, 3 = Nega, 4 = Permetti MV, 5 = Permetti tutto, 9 = rete vera
        let r: Vec<_> = [(1, Promiscua::Nega), (2, Promiscua::Nega), (3, Promiscua::Nega), (4, Promiscua::Macchine), (5, Promiscua::Tutto), (9, Promiscua::Nega)]
            .into_iter()
            .map(|(i, promiscua)| {
                let (t, r) = sync_channel(9);
                if i == 9 {
                    p.aggiungi_esterna(9, t);
                } else {
                    p.porte.insert(i, Porta { coda: t, scheda: Some(Scheda { mac: [2, 0, 0, 0, 0, i as u8], promiscua }), esterna: false });
                }
                r
            })
            .collect();
        let quanti = || r.iter().map(|r| r.try_iter().count()).collect::<Vec<_>>();
        let ora = Instant::now();
        let mut prova = |a, da, porta| {
            p.inoltra(porta, &fotogramma(a, da), ora);
            quanti()
        };
        assert_eq!(prova(2, 1, 1), [0, 1, 0, 1, 1, 0], "fra macchine");
        assert_eq!(prova(77, 1, 1), [0, 0, 0, 1, 1, 1], "da una macchina verso fuori");
        assert_eq!(prova(1, 77, 9), [1, 0, 0, 0, 1, 0], "da fuori verso una macchina");
        assert_eq!(prova(66, 77, 9), [0, 0, 0, 0, 1, 0], "fra computer veri");
        assert_eq!(prova(255, 77, 9), [1, 1, 1, 1, 1, 0], "a tutti");
        // una macchina che finge di essere la 1 non ne riceve i pacchetti
        assert_eq!(prova(255, 1, 3), [1, 1, 0, 1, 1, 1]);
        assert_eq!(prova(1, 2, 2), [1, 0, 0, 1, 1, 0]);
        // dalla rete vera passa tutto solo finché qualcuno può vederlo
        assert!(p.accetta_da_fuori(9, &fotogramma(66, 77)));
        assert!(!p.accetta_da_fuori(9, &fotogramma(66, 1)), "pacchetto di una macchina che torna");
        p.stacca(5);
        assert!(!p.accetta_da_fuori(9, &fotogramma(66, 77)));
        assert!(p.accetta_da_fuori(9, &fotogramma(1, 77)));
    }

    /// Lo switch vero, con i socket: schede registrate, traffico, e di nuovo
    /// collegate dopo uno switch terminato di forza.
    #[cfg(unix)]
    #[test]
    fn schede_sui_socket() {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        let nome = format!("prova-{}", std::process::id());
        let sock = socket(&cartella(), Tipo::Interna, &nome);
        let s = |n: u8, p| Scheda { mac: [2, 0, 0, 0, 0, n], promiscua: p };
        let schede = [s(1, Promiscua::Nega), s(2, Promiscua::Nega), s(3, Promiscua::Nega), s(4, Promiscua::Macchine)];
        // un socket rimasto: chi arriva lo deve riaprire
        std::fs::create_dir_all(cartella()).unwrap();
        drop(std::os::unix::net::UnixListener::bind(schede[0].socket(&sock)).unwrap());
        for x in &schede[1..] {
            assicura(Tipo::Interna, &nome, Some(*x)).unwrap();
        }
        assicura(Tipo::Interna, &nome, Some(schede[1])).unwrap(); // due volte: nessun problema
        let mut c: Vec<_> = schede.iter().map(|x| UnixStream::connect(x.socket(&sock)).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(200));
        let f = fotogramma(2, 1);
        c[0].write_all(&[&(f.len() as u32).to_be_bytes()[..], &f].concat()).unwrap();
        let arrivati: Vec<bool> = c
            .iter_mut()
            .map(|c| {
                c.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
                leggi_fotogramma(c).is_ok_and(|x| x == f)
            })
            .collect();
        assert_eq!(arrivati, [false, true, false, true]);
        // i file di questa prova, nella cartella vera delle reti
        let radice = sock.file_stem().unwrap().to_string_lossy().into_owned();
        for f in std::fs::read_dir(cartella()).unwrap().flatten() {
            if f.file_name().to_string_lossy().starts_with(&radice) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }

    #[test]
    fn nome_del_socket_di_una_scheda() {
        let rete = socket(Path::new("/r"), Tipo::Bridge, "eth0");
        let s = Scheda::nuova("08:00:27:aa:bb:cc", Promiscua::Tutto).unwrap();
        let f = s.socket(&rete);
        assert!(f.to_string_lossy().ends_with("-080027aabbcc-2.sock"));
        assert_eq!(Scheda::da_file(&rete, &f.file_name().unwrap().to_string_lossy()), Some(s));
        assert_eq!(Scheda::da_file(&rete, &rete.file_name().unwrap().to_string_lossy()), None);
        assert!(Scheda::nuova("", Promiscua::Nega).is_none());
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
