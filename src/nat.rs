// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Il NAT delle «Reti con NAT»: l'uscita verso Internet delle macchine e
//! l'inoltro delle porte (IPv4 e IPv6). Usa direttamente libslirp, la libreria
//! su cui si basa anche il NAT di QEMU (inclusa nel pacchetto): nessun permesso
//! speciale, e le regole si cambiano a macchine accese.
//!
//! Tutto gira in un solo thread; gli altri gli mandano ordini su un canale e lo
//! svegliano con un eventfd.

use crate::rete::{Fotogramma, Porte};
use crate::reti::ReteNat;
use crate::vm::InoltroPorta;
use libc::{c_char, c_int, c_void, in6_addr, in_addr, size_t, sockaddr, sockaddr_in, sockaddr_in6, socklen_t, ssize_t};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

type Opaco = *mut c_void;

#[repr(C)]
struct Richiami {
    invia: extern "C" fn(*const u8, size_t, Opaco) -> ssize_t,
    errore: extern "C" fn(*const c_char, Opaco),
    orologio: extern "C" fn(Opaco) -> i64,
    timer_nuovo: extern "C" fn(extern "C" fn(Opaco), Opaco, Opaco) -> Opaco,
    timer_via: extern "C" fn(Opaco, Opaco),
    timer_scadenza: extern "C" fn(Opaco, i64, Opaco),
    registra: extern "C" fn(c_int, Opaco),
    togli: extern "C" fn(c_int, Opaco),
    sveglia: extern "C" fn(Opaco),
    /// Campi delle versioni successive della libreria: con `versione` 1 non li legge.
    altri: [usize; 8],
}

/// `SlirpConfig` versione 1, uguale in tutte le libslirp 4.x.
#[repr(C)]
struct Configurazione {
    versione: u32,
    ristretta: c_int,
    con4: bool,
    rete: in_addr,
    maschera: in_addr,
    computer: in_addr,
    con6: bool,
    prefisso6: in6_addr,
    lunghezza6: u8,
    computer6: in6_addr,
    nome_computer: *const c_char,
    tftp_nome: *const c_char,
    tftp_percorso: *const c_char,
    avvio: *const c_char,
    dhcp: in_addr,
    dns: in_addr,
    dns6: in6_addr,
    cerca: *const *const c_char,
    dominio: *const c_char,
    mtu: size_t,
    mru: size_t,
    senza_loopback: bool,
    emulazione: bool,
    altri: [usize; 8],
}

macro_rules! api {
    ($($nome:ident = $simbolo:literal : $tipo:ty;)*) => {
        #[derive(Clone, Copy)]
        struct Api { $($nome: $tipo,)* }
        impl Api {
            /// Carica la libreria: quella del motore incluso, altrimenti quella del sistema.
            fn carica() -> Result<Api, String> {
                let mut nomi = Vec::new();
                if let Some(m) = crate::motore::cartella() {
                    nomi.push(m.join("lib").join("libslirp.so.0").to_string_lossy().into_owned());
                }
                nomi.push("libslirp.so.0".into());
                for n in nomi {
                    let Ok(c) = std::ffi::CString::new(n) else { continue };
                    let lib = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
                    if lib.is_null() {
                        continue;
                    }
                    return Ok(Api { $($nome: unsafe {
                        let s = libc::dlsym(lib, concat!($simbolo, "\0").as_ptr().cast());
                        if s.is_null() {
                            return Err(concat!("la libreria libslirp è troppo vecchia: manca ", $simbolo).into());
                        }
                        std::mem::transmute::<*mut c_void, $tipo>(s)
                    },)* });
                }
                Err("manca la libreria libslirp (pacchetto libslirp0 o libslirp)".into())
            }
        }
    };
}

api! {
    nuova = "slirp_new": unsafe extern "C" fn(*const Configurazione, *const Richiami, Opaco) -> Opaco;
    chiudi = "slirp_cleanup": unsafe extern "C" fn(Opaco);
    riempi = "slirp_pollfds_fill": unsafe extern "C" fn(Opaco, *mut u32, extern "C" fn(c_int, c_int, Opaco) -> c_int, Opaco);
    esamina = "slirp_pollfds_poll": unsafe extern "C" fn(Opaco, c_int, extern "C" fn(c_int, Opaco) -> c_int, Opaco);
    entra = "slirp_input": unsafe extern "C" fn(Opaco, *const u8, c_int);
    aggiungi = "slirp_add_hostxfwd": unsafe extern "C" fn(Opaco, *const sockaddr, socklen_t, *const sockaddr, socklen_t, c_int) -> c_int;
    rimuovi = "slirp_remove_hostxfwd": unsafe extern "C" fn(Opaco, *const sockaddr, socklen_t, c_int) -> c_int;
}

struct Timer {
    chiama: extern "C" fn(Opaco),
    opaco: Opaco,
    /// Millisecondi dell'orologio; None = fermo.
    scade: Option<i64>,
}

/// Ciò che i richiami della libreria possono toccare.
struct Stato {
    porte: Arc<Mutex<Porte>>,
    porta: u64,
    inizio: Instant,
    fd: Vec<libc::pollfd>,
    timer: Vec<*mut Timer>,
    rotta6: bool,
}

const EVENTI: [(c_int, libc::c_short); 5] = [(1, libc::POLLIN), (2, libc::POLLOUT), (4, libc::POLLPRI), (8, libc::POLLERR), (16, libc::POLLHUP)];

extern "C" fn invia(dati: *const u8, n: size_t, o: Opaco) -> ssize_t {
    let s = unsafe { &*o.cast::<Stato>() };
    let mut f = unsafe { std::slice::from_raw_parts(dati, n) }.to_vec();
    if !s.rotta6 {
        crate::rete_host::togli_rotta6(&mut f);
    }
    s.porte.lock().unwrap().inoltra(s.porta, &f.into(), Instant::now());
    n as ssize_t
}

extern "C" fn errore(_: *const c_char, _: Opaco) {}

extern "C" fn orologio(o: Opaco) -> i64 {
    unsafe { &*o.cast::<Stato>() }.inizio.elapsed().as_nanos() as i64
}

extern "C" fn timer_nuovo(chiama: extern "C" fn(Opaco), opaco: Opaco, o: Opaco) -> Opaco {
    let t = Box::into_raw(Box::new(Timer { chiama, opaco, scade: None }));
    unsafe { &mut *o.cast::<Stato>() }.timer.push(t);
    t.cast()
}

extern "C" fn timer_via(t: Opaco, o: Opaco) {
    let t = t.cast::<Timer>();
    unsafe {
        (*o.cast::<Stato>()).timer.retain(|x| *x != t);
        drop(Box::from_raw(t));
    }
}

extern "C" fn timer_scadenza(t: Opaco, ms: i64, _: Opaco) {
    unsafe { (*t.cast::<Timer>()).scade = Some(ms) };
}

extern "C" fn niente(_: c_int, _: Opaco) {}

extern "C" fn sveglia(_: Opaco) {}

extern "C" fn aggiungi_fd(fd: c_int, eventi: c_int, o: Opaco) -> c_int {
    let v = &mut unsafe { &mut *o.cast::<Stato>() }.fd;
    let events = EVENTI.iter().filter(|(s, _)| eventi & s != 0).fold(0, |a, (_, p)| a | p);
    v.push(libc::pollfd { fd, events, revents: 0 });
    v.len() as c_int - 1
}

extern "C" fn esito_fd(i: c_int, o: Opaco) -> c_int {
    let r = unsafe { &*o.cast::<Stato>() }.fd.get(i as usize).map_or(0, |p| p.revents);
    EVENTI.iter().filter(|(_, p)| r & p != 0).fold(0, |a, (s, _)| a | s)
}

static RICHIAMI: Richiami = Richiami {
    invia,
    errore,
    orologio,
    timer_nuovo,
    timer_via,
    timer_scadenza,
    registra: niente,
    togli: niente,
    sveglia,
    altri: [0; 8],
};

fn v4(ip: Ipv4Addr) -> in_addr {
    in_addr { s_addr: u32::from_ne_bytes(ip.octets()) }
}

fn v6(ip: Ipv6Addr) -> in6_addr {
    in6_addr { s6_addr: ip.octets() }
}

/// Un indirizzo con la sua porta, come lo vuole il sistema.
enum Indirizzo {
    V4(sockaddr_in),
    V6(sockaddr_in6),
}

impl Indirizzo {
    fn nuovo(ip: &str, porta: u16, sei: bool) -> Option<Indirizzo> {
        let ip = ip.trim();
        unsafe {
            if sei {
                let mut a: sockaddr_in6 = std::mem::zeroed();
                a.sin6_family = libc::AF_INET6 as _;
                a.sin6_port = porta.to_be();
                a.sin6_addr = v6(if ip.is_empty() { Ipv6Addr::UNSPECIFIED } else { ip.parse().ok()? });
                Some(Indirizzo::V6(a))
            } else {
                let mut a: sockaddr_in = std::mem::zeroed();
                a.sin_family = libc::AF_INET as _;
                a.sin_port = porta.to_be();
                a.sin_addr = v4(if ip.is_empty() { Ipv4Addr::UNSPECIFIED } else { ip.parse().ok()? });
                Some(Indirizzo::V4(a))
            }
        }
    }

    fn parti(&self) -> (*const sockaddr, socklen_t) {
        match self {
            Indirizzo::V4(a) => ((a as *const sockaddr_in).cast(), size_of::<sockaddr_in>() as _),
            Indirizzo::V6(a) => ((a as *const sockaddr_in6).cast(), size_of::<sockaddr_in6>() as _),
        }
    }
}

/// Una rete con NAT in funzione.
struct Attiva {
    api: Api,
    slirp: Opaco,
    /// Regole in ascolto: (regola, IPv6).
    regole: Vec<(InoltroPorta, bool)>,
}

impl Attiva {
    fn nuova(api: Api, rete: &ReteNat, stato: *mut Stato) -> Result<Attiva, String> {
        let (ip, lunghezza) = rete.rete4().ok_or("prefisso IPv4 non valido")?;
        let sei = if rete.ipv6 { Some(rete.rete6().ok_or("prefisso IPv6 non valido")?) } else { None };
        let base6 = sei.unwrap_or(Ipv6Addr::UNSPECIFIED);
        let con = |n: u128| v6(Ipv6Addr::from(u128::from(base6) | n));
        let c = Configurazione {
            versione: 1,
            ristretta: 0,
            con4: true,
            rete: v4(ip),
            maschera: v4(Ipv4Addr::from(u32::MAX << (32 - lunghezza as u32))),
            computer: v4(rete.router().unwrap()),
            con6: sei.is_some(),
            prefisso6: v6(base6),
            lunghezza6: 64,
            computer6: con(1),
            nome_computer: std::ptr::null(),
            tftp_nome: std::ptr::null(),
            tftp_percorso: std::ptr::null(),
            avvio: std::ptr::null(),
            // il DHCP lo fa Bisarca (quello di libslirp serve al massimo 16
            // macchine): lo switch non gli passa le richieste
            dhcp: v4(Ipv4Addr::from(u32::from(ip) + 4)),
            dns: v4(rete.dns().unwrap()),
            dns6: con(3),
            cerca: std::ptr::null(),
            dominio: std::ptr::null(),
            mtu: 0,
            mru: 0,
            senza_loopback: false,
            emulazione: false,
            altri: [0; 8],
        };
        unsafe { (*stato).rotta6 = rete.rotta6 };
        let slirp = unsafe { (api.nuova)(&c, &RICHIAMI, stato.cast()) };
        if slirp.is_null() {
            return Err("libslirp non accetta questi indirizzi".into());
        }
        Ok(Attiva { api, slirp, regole: Vec::new() })
    }

    /// 1 = UDP, 2 = solo IPv6 (così la stessa porta può servire anche in IPv4).
    fn opzioni(r: &InoltroPorta, sei: bool) -> c_int {
        r.protocollo.eq_ignore_ascii_case("UDP") as c_int | (sei as c_int) << 1
    }

    /// Applica le regole; restituisce quelle che non si possono usare. Le
    /// connessioni già aperte restano.
    fn applica(&mut self, rete: &ReteNat) -> Vec<String> {
        let mut volute: Vec<_> = rete.inoltro4.iter().map(|r| (r.clone(), false)).collect();
        if rete.ipv6 {
            volute.extend(rete.inoltro6.iter().map(|r| (r.clone(), true)));
        }
        self.regole.retain(|(r, sei)| {
            let resta = volute.contains(&(r.clone(), *sei));
            if let (false, Some(h)) = (resta, Indirizzo::nuovo(&r.ip_host, r.porta_host, *sei)) {
                let (h, n) = h.parti();
                unsafe { (self.api.rimuovi)(self.slirp, h, n, Self::opzioni(r, *sei)) };
            }
            resta
        });
        let mut errori = Vec::new();
        for (r, sei) in volute {
            if self.regole.contains(&(r.clone(), sei)) {
                continue;
            }
            let e = match (Indirizzo::nuovo(&r.ip_host, r.porta_host, sei), Indirizzo::nuovo(&r.ip_ospite, r.porta_ospite, sei)) {
                (Some(h), Some(g)) => {
                    let ((h, nh), (g, ng)) = (h.parti(), g.parti());
                    if unsafe { (self.api.aggiungi)(self.slirp, h, nh, g, ng, Self::opzioni(&r, sei)) } == 0 {
                        self.regole.push((r, sei));
                        continue;
                    }
                    let e = std::io::Error::last_os_error();
                    match e.raw_os_error() {
                        Some(libc::EADDRINUSE) => "porta già usata da un altro programma".to_string(),
                        Some(libc::EACCES) => "le porte sotto la 1024 sono riservate all'amministratore".to_string(),
                        Some(libc::EADDRNOTAVAIL) => "il computer non ha questo indirizzo".to_string(),
                        _ => e.to_string(),
                    }
                }
                _ => "indirizzo non valido".to_string(),
            };
            errori.push(format!("«{}», porta {}: {e}", r.nome, r.porta_host));
        }
        errori
    }
}

impl Drop for Attiva {
    fn drop(&mut self) {
        unsafe { (self.api.chiudi)(self.slirp) };
    }
}

enum Ordine {
    Fotogramma(Fotogramma),
    Configura(Box<ReteNat>, SyncSender<Vec<String>>),
}

/// Il NAT in funzione, visto dallo switch.
#[derive(Clone)]
pub struct Nat {
    ordini: SyncSender<Ordine>,
    evento: Arc<OwnedFd>,
}

fn suona(evento: &OwnedFd) {
    let uno = 1u64;
    unsafe { libc::write(evento.as_raw_fd(), (&raw const uno).cast(), 8) };
}

impl Nat {
    /// Cambia indirizzi e regole; restituisce le regole che non funzionano.
    pub fn configura(&self, rete: &ReteNat) -> Vec<String> {
        let (r, risposta) = sync_channel(1);
        if self.ordini.send(Ordine::Configura(Box::new(rete.clone()), r)).is_err() {
            return vec!["il NAT si è fermato".into()];
        }
        suona(&self.evento);
        risposta.recv().unwrap_or_else(|_| vec!["il NAT si è fermato".into()])
    }
}

/// Avvia il NAT sulla porta `porta` dello switch, che riceve da `coda`.
pub fn avvia(rete: &ReteNat, porte: &Arc<Mutex<Porte>>, porta: u64, coda: Receiver<Fotogramma>) -> Result<(Nat, Vec<String>), String> {
    let api = Api::carica()?;
    let evento = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
    if evento < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let evento = Arc::new(unsafe { OwnedFd::from_raw_fd(evento) });
    let (ordini, ricevi) = sync_channel(1024);
    let nat = Nat { ordini: ordini.clone(), evento: evento.clone() };
    {
        let evento = evento.clone();
        std::thread::spawn(move || {
            while let Ok(f) = coda.recv() {
                if ordini.send(Ordine::Fotogramma(f)).is_err() {
                    break;
                }
                // i successivi già arrivati con una sola sveglia
                while let Ok(f) = coda.try_recv() {
                    if ordini.try_send(Ordine::Fotogramma(f)).is_err() {
                        break;
                    }
                }
                suona(&evento);
            }
        });
    }
    let (pronto, esito) = sync_channel(1);
    let (rete, porte) = (rete.clone(), porte.clone());
    std::thread::spawn(move || {
        let stato = Box::into_raw(Box::new(Stato { porte, porta, inizio: Instant::now(), fd: Vec::new(), timer: Vec::new(), rotta6: false }));
        match Attiva::nuova(api, &rete, stato) {
            Err(e) => drop(pronto.send(Err(e))),
            Ok(mut attiva) => {
                let _ = pronto.send(Ok(attiva.applica(&rete)));
                ciclo(&mut attiva, rete, stato, &ricevi, &evento);
            }
        }
        drop(unsafe { Box::from_raw(stato) });
    });
    let errori = esito.recv().map_err(|_| "il NAT non si è avviato")??;
    Ok((nat, errori))
}

fn ciclo(attiva: &mut Attiva, mut rete: ReteNat, stato: *mut Stato, ricevi: &Receiver<Ordine>, evento: &OwnedFd) {
    let opaco: Opaco = stato.cast();
    let ms = move || orologio(opaco) / 1_000_000;
    // `stato` è condiviso con i richiami: qui si tocca solo fra una chiamata e l'altra
    loop {
        let mut attesa = 10_000u32;
        unsafe {
            (*stato).fd.clear();
            (*stato).fd.push(libc::pollfd { fd: evento.as_raw_fd(), events: libc::POLLIN, revents: 0 });
            for t in &(*stato).timer {
                if let Some(s) = (**t).scade {
                    attesa = attesa.min((s - ms()).clamp(0, 10_000) as u32);
                }
            }
            (attiva.api.riempi)(attiva.slirp, &mut attesa, aggiungi_fd, stato.cast());
            let n = {
                let fd = &mut (*stato).fd;
                libc::poll(fd.as_mut_ptr(), fd.len() as _, attesa.min(10_000) as c_int)
            };
            (attiva.api.esamina)(attiva.slirp, (n < 0) as c_int, esito_fd, stato.cast());
            // un timer può crearne o toglierne altri: si riparte dall'elenco ogni volta
            while let Some(t) = (*stato).timer.iter().copied().find(|t| (**t).scade.is_some_and(|s| s <= ms())) {
                (*t).scade = None;
                let (chiama, opaco) = ((*t).chiama, (*t).opaco);
                chiama(opaco);
            }
            let mut quanti = 0u64;
            libc::read(evento.as_raw_fd(), (&raw mut quanti).cast(), 8);
        }
        for i in 0.. {
            if i == 256 {
                suona(evento); // il resto dopo aver servito le connessioni
                break;
            }
            match ricevi.try_recv() {
                Ok(Ordine::Fotogramma(f)) => unsafe { (attiva.api.entra)(attiva.slirp, f.as_ptr(), f.len() as c_int) },
                Ok(Ordine::Configura(nuova, risposta)) => {
                    let mut errori = Vec::new();
                    if !nuova.stessi_indirizzi(&rete) {
                        match Attiva::nuova(attiva.api, &nuova, stato) {
                            Ok(a) => {
                                *attiva = a; // quella vecchia si chiude qui
                                // le macchine accese lo sanno subito, senza aspettare
                                // l'annuncio periodico
                                let f = crate::rete_host::sollecita_annuncio();
                                unsafe { (attiva.api.entra)(attiva.slirp, f.as_ptr(), f.len() as c_int) };
                            }
                            Err(e) => {
                                let _ = risposta.send(vec![e]);
                                continue;
                            }
                        }
                    }
                    errori.extend(attiva.applica(&nuova));
                    rete = *nuova;
                    let _ = risposta.send(errori);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => return,
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::rete_host::fotogramma_udp;
    use std::net::{SocketAddr, UdpSocket};
    use std::time::Duration;

    const VM: [u8; 6] = [8, 0, 0x27, 1, 2, 3];

    /// Traffico vero con libslirp: dalla macchina al computer e, con l'inoltro
    /// delle porte, dal computer alla macchina; in IPv4 e in IPv6.
    #[test]
    fn uscita_e_inoltro_delle_porte() {
        let porte = Arc::new(Mutex::new(Porte::default()));
        let (t, nat_riceve) = sync_channel(64);
        porte.lock().unwrap().aggiungi_nat(1, t);
        let (t, vm_riceve) = sync_channel::<Fotogramma>(64);
        porte.lock().unwrap().aggiungi_esterna(2, t);
        let libera = |ip: &str| UdpSocket::bind((ip, 0)).unwrap().local_addr().unwrap().port();
        let regola = |ip: &str, ospite: &str| InoltroPorta { nome: ip.into(), protocollo: "UDP".into(), ip_host: ip.into(), porta_host: libera(ip), ip_ospite: ospite.into(), porta_ospite: 53 };
        let mut rete = ReteNat { ipv4: "10.9.0.0/16".into(), ipv6: true, prefisso6: "fd17:9::/64".into(), ..Default::default() };
        let (nat, errori) = match avvia(&rete, &porte, 1, nat_riceve) {
            Err(e) if e.contains("manca la libreria") => return eprintln!("saltato: {e}"),
            x => x.unwrap(),
        };
        assert!(errori.is_empty());
        rete.inoltro4.push(regola("127.0.0.1", "10.9.0.4"));
        rete.inoltro6.push(regola("::1", "fd17:9::4"));
        // le altre prove avviano programmi: fra fork ed exec tengono aperta per
        // un attimo una copia delle porte appena chiuse
        let riprova = |f: &dyn Fn() -> bool| (0..50).any(|_| f() || { std::thread::sleep(Duration::from_millis(20)); false });
        assert!(riprova(&|| nat.configura(&rete).is_empty()));
        let aspetta = |testo: &[u8]| {
            let inizio = Instant::now();
            while inizio.elapsed() < Duration::from_secs(3) {
                if let Ok(f) = vm_riceve.recv_timeout(Duration::from_millis(100)) {
                    if f.windows(testo.len()).any(|x| x == testo) {
                        return f;
                    }
                }
            }
            panic!("non arriva «{}»", String::from_utf8_lossy(testo));
        };
        for (computer, vm, router, r) in [("127.0.0.1", "10.9.0.4", "10.9.0.1", &rete.inoltro4[0]), ("::1", "fd17:9::4", "fd17:9::1", &rete.inoltro6[0])] {
            let s = UdpSocket::bind((computer, 0)).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let porta = s.local_addr().unwrap().port();
            // come una macchina vera: prima cerca il router, che così impara il suo indirizzo
            let f = crate::rete_host::cerca_router(VM, vm.parse().unwrap(), router.parse().unwrap());
            porte.lock().unwrap().inoltra(2, &f.into(), Instant::now());
            let f = fotogramma_udp(VM, vm.parse().unwrap(), 4000, router.parse().unwrap(), porta, b"dalla macchina");
            porte.lock().unwrap().inoltra(2, &f.into(), Instant::now());
            let mut b = [0; 100];
            let (n, da) = s.recv_from(&mut b).unwrap();
            assert_eq!(&b[..n], b"dalla macchina");
            s.send_to(b"risposta", da).unwrap();
            assert_eq!(aspetta(b"risposta")[..6], VM);
            s.send_to(b"dal computer", SocketAddr::new(computer.parse().unwrap(), r.porta_host)).unwrap();
            assert_eq!(aspetta(b"dal computer")[..6], VM);
        }
        // porta occupata: lo dice; regola tolta: la porta torna libera
        let porta = rete.inoltro4[0].porta_host;
        let occupata = UdpSocket::bind("127.0.0.1:0").unwrap();
        rete.inoltro4[0].porta_host = occupata.local_addr().unwrap().port();
        assert!(nat.configura(&rete)[0].contains("già usata"));
        assert!(riprova(&|| UdpSocket::bind(("127.0.0.1", porta)).is_ok()));
        // indirizzi nuovi a rete accesa
        rete.inoltro4.clear();
        rete.ipv4 = "10.8.0.0/24".into();
        assert!(riprova(&|| nat.configura(&rete).is_empty()));
        // e l'annuncio IPv6 parte subito, senza rotta perché l'opzione è spenta
        let annuncio = || {
            let inizio = Instant::now();
            while inizio.elapsed() < Duration::from_secs(3) {
                match vm_riceve.recv_timeout(Duration::from_millis(100)) {
                    Ok(f) if f.len() > 62 && f[12..14] == [0x86, 0xdd] && f[20] == 58 && f[54] == 134 => return u16::from_be_bytes([f[60], f[61]]),
                    _ => {}
                }
            }
            panic!("nessun annuncio");
        };
        assert_eq!(annuncio(), 0);
        rete.rotta6 = true;
        assert!(riprova(&|| nat.configura(&rete).is_empty()));
        assert!(annuncio() > 0);
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let f = fotogramma_udp(VM, "10.8.0.9".parse().unwrap(), 4000, "10.8.0.1".parse().unwrap(), s.local_addr().unwrap().port(), b"ancora");
        porte.lock().unwrap().inoltra(2, &f.into(), Instant::now());
        assert_eq!(s.recv(&mut [0; 100]).unwrap(), 6);
    }
}
