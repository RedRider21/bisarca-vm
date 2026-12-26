// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! «Scheda con bridge» e «Scheda solo host»: il collegamento fra lo switch di
//! Bisarca (`rete.rs`) e le interfacce del computer. I descrittori aperti li
//! consegna `bisarca-rete`, l'unico programma con permessi speciali.
//!
//! Bridge: le macchine stanno sulla stessa rete del computer. Sul Wi-Fi si può
//! trasmettere solo con l'indirizzo MAC della scheda, quindi si traduce: fuori
//! esce quello del computer, al ritorno si riconosce la macchina dall'IP (IPv4,
//! ARP, IPv6), come fa VirtualBox.
//!
//! Solo host: interfaccia `bisarcaN` con indirizzo 192.168.x.1 sul computer e
//! server DHCP (.100, macchine da .101 a .254) come VirtualBox.

use std::collections::HashMap;

pub type Mac = [u8; 6];
const IPV4: [u8; 2] = [8, 0];
const ARP: [u8; 2] = [8, 6];
const IPV6: [u8; 2] = [0x86, 0xdd];

fn be16(b: &[u8], i: usize) -> usize {
    u16::from_be_bytes([b[i], b[i + 1]]) as usize
}

fn metti16(b: &mut [u8], i: usize, v: u16) {
    b[i..i + 2].copy_from_slice(&v.to_be_bytes());
}

fn somma(b: &[u8], da: u32) -> u32 {
    b.chunks(2).fold(da, |s, c| s + u32::from(u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])))
}

fn chiudi_somma(mut s: u32) -> u16 {
    while s >> 16 != 0 {
        s = (s & 0xffff) + (s >> 16);
    }
    !(s as u16)
}

/// Somma di controllo di un segmento TCP/UDP/ICMPv6; `ip` è il pacchetto intero.
fn somma_trasporto(ip: &[u8], inizio: usize, protocollo: u8) -> u16 {
    let indirizzi = if ip[0] >> 4 == 4 { &ip[12..20] } else { &ip[8..40] };
    chiudi_somma(somma(&ip[inizio..], somma(indirizzi, protocollo as u32 + (ip.len() - inizio) as u32)))
}

// ------------------------------------------------- Pacchetti del kernel

/// Dimensione dell'intestazione `virtio_net_hdr` che precede ogni pacchetto.
pub const TESTA: usize = 10;

/// Il kernel consegna pacchetti riuniti (fino a 64 KB) e con le somme di
/// controllo da completare: qui tornano fotogrammi normali.
pub fn normalizza(testa: &[u8; TESTA], f: &[u8]) -> Vec<Vec<u8>> {
    let n = |i: usize| u16::from_ne_bytes([testa[i], testa[i + 1]]) as usize;
    let (da_completare, gso, mss, inizio, posto) = (testa[0] & 1 != 0, testa[1] & 0x7f, n(4), n(6), n(8));
    if gso == 0 {
        let mut f = f.to_vec();
        if da_completare && inizio + posto + 2 <= f.len() {
            let s = match chiudi_somma(somma(&f[inizio..], 0)) {
                0 => 0xffff,
                s => s,
            };
            metti16(&mut f, inizio + posto, s);
        }
        return vec![f];
    }
    // 1 = TCP su IPv4, 4 = TCP su IPv6; gli altri tipi non si usano in ricezione
    if (gso != 1 && gso != 4) || mss == 0 {
        return vec![];
    }
    dividi_tcp(f, mss).unwrap_or_default()
}

fn dividi_tcp(f: &[u8], mss: usize) -> Option<Vec<Vec<u8>>> {
    let v4 = f.get(12..14)? == IPV4;
    let ip = 14;
    let tcp = ip + if v4 { (*f.get(ip)? as usize & 15) * 4 } else { 40 };
    let dati = tcp + (*f.get(tcp + 12)? as usize >> 4) * 4;
    // la lunghezza vera la dice l'IP: in fondo può esserci del riempimento
    let fine = if v4 { ip + be16(f, ip + 2) } else { ip + 40 + be16(f, ip + 4) }.min(f.len());
    if dati > fine || dati < tcp + 20 {
        return None;
    }
    let pezzi: Vec<&[u8]> = f[dati..fine].chunks(mss).collect();
    let quanti = pezzi.len();
    let numero = u32::from_be_bytes(f[tcp + 4..tcp + 8].try_into().ok()?);
    Some(
        pezzi
            .into_iter()
            .enumerate()
            .map(|(i, d)| {
                let mut p = f[..dati].to_vec();
                p.extend_from_slice(d);
                let lungo = p.len() - ip;
                if v4 {
                    metti16(&mut p, ip + 2, lungo as u16);
                    let id = (be16(f, ip + 4) as u16).wrapping_add(i as u16);
                    metti16(&mut p, ip + 4, id);
                    metti16(&mut p, ip + 10, 0);
                    let s = chiudi_somma(somma(&p[ip..tcp], 0));
                    metti16(&mut p, ip + 10, s);
                } else {
                    metti16(&mut p, ip + 4, (lungo - 40) as u16);
                }
                p[tcp + 4..tcp + 8].copy_from_slice(&numero.wrapping_add((i * mss) as u32).to_be_bytes());
                if i + 1 < quanti {
                    p[tcp + 13] &= !0x09; // FIN e PSH solo sull'ultimo
                }
                if i > 0 {
                    p[tcp + 13] &= !0x80; // CWR solo sul primo
                }
                metti16(&mut p, tcp + 16, 0);
                let s = somma_trasporto(&p[ip..], tcp - ip, 6);
                metti16(&mut p, tcp + 16, s);
                p
            })
            .collect(),
    )
}

// ---------------------------------------------------- Traduzione Wi-Fi

/// Posizione dell'intestazione UDP in un fotogramma IPv4 non frammentato.
fn udp(f: &[u8]) -> Option<usize> {
    if f.len() < 34 {
        return None;
    }
    let u = 14 + (f[14] as usize & 15) * 4;
    (f[12..14] == IPV4 && f[23] == 17 && be16(f, 20) & 0x1fff == 0 && f.len() >= u + 8).then_some(u)
}

pub struct Traduzione {
    pub mac: Mac,
    ip4: HashMap<[u8; 4], Mac>,
    ip6: HashMap<[u8; 16], Mac>,
}

impl Traduzione {
    pub fn nuova(mac: Mac) -> Self {
        Traduzione { mac, ip4: HashMap::new(), ip6: HashMap::new() }
    }

    fn impara4(&mut self, ip: &[u8], mac: Mac) {
        if ip != [0; 4] && ip[0] < 224 && (self.ip4.len() < 4096 || self.ip4.contains_key(ip)) {
            self.ip4.insert(ip.try_into().unwrap(), mac);
        }
    }

    /// Da una macchina verso la rete.
    pub fn verso_rete(&mut self, f: &[u8]) -> Vec<u8> {
        let mut f = f.to_vec();
        if f.len() < 14 {
            return f;
        }
        let sorgente: Mac = f[6..12].try_into().unwrap();
        f[6..12].copy_from_slice(&self.mac);
        let tipo = [f[12], f[13]];
        if tipo == ARP && f.len() >= 42 {
            let ip: [u8; 4] = f[28..32].try_into().unwrap();
            self.impara4(&ip, sorgente);
            f[22..28].copy_from_slice(&self.mac);
        } else if tipo == IPV4 && f.len() >= 34 {
            let ip: [u8; 4] = f[26..30].try_into().unwrap();
            self.impara4(&ip, sorgente);
            if let Some(u) = udp(&f) {
                // DHCP: la risposta deve arrivare a tutti, perché l'indirizzo MAC
                // scritto dentro (quello della macchina) sul Wi-Fi non riceve
                if be16(&f, u + 2) == 67 && f.len() >= u + 8 + 12 && f[u + 8] == 1 {
                    f[u + 8 + 10] |= 0x80;
                    metti16(&mut f, u + 6, 0); // in IPv4 la somma UDP è facoltativa
                }
            }
        } else if tipo == IPV6 && f.len() >= 54 {
            let ip: [u8; 16] = f[22..38].try_into().unwrap();
            if ip != [0; 16] && ip[0] != 0xff && (self.ip6.len() < 4096 || self.ip6.contains_key(&ip)) {
                self.ip6.insert(ip, sorgente);
            }
            // ricerca dei vicini: l'indirizzo MAC è anche nelle opzioni
            let mut o = match f.get(54) {
                Some(133) if f[20] == 58 && f.len() >= 58 => 54 + 8,
                Some(135 | 136) if f[20] == 58 && f.len() >= 58 => 54 + 24,
                _ => return f,
            };
            let fine = (54 + be16(&f, 18)).min(f.len());
            while o + 8 <= fine && f[o + 1] != 0 {
                if f[o] == 1 || f[o] == 2 {
                    f[o + 2..o + 8].copy_from_slice(&self.mac);
                }
                o += f[o + 1] as usize * 8;
            }
            metti16(&mut f, 56, 0);
            let s = somma_trasporto(&f[14..fine], 40, 58);
            metti16(&mut f, 56, s);
        }
        f
    }

    /// Dalla rete, indirizzato alla scheda del computer: se è per una macchina
    /// lo riscrive per lei, altrimenti `false` (è del computer).
    pub fn dalla_rete(&self, f: &mut [u8]) -> bool {
        let tipo = [f[12], f[13]];
        let mac = if tipo == IPV4 && f.len() >= 34 {
            self.ip4.get(&f[30..34])
        } else if tipo == ARP && f.len() >= 42 {
            self.ip4.get(&f[38..42])
        } else if tipo == IPV6 && f.len() >= 54 {
            self.ip6.get(&f[38..54])
        } else {
            None
        };
        let Some(mac) = mac else { return false };
        f[0..6].copy_from_slice(mac);
        if tipo == ARP {
            f[32..38].copy_from_slice(mac);
        }
        true
    }
}

// ----------------------------------------------------------------- DHCP

/// Server DHCP della rete solo host.
pub struct Dhcp {
    rete: [u8; 3],
    mac: Mac,
    assegnati: HashMap<Mac, u8>,
}

impl Dhcp {
    const PRIMO: u8 = 101;
    const ULTIMO: u8 = 254;

    pub fn nuovo(rete: u8) -> Self {
        Dhcp { rete: [192, 168, rete], mac: [0x02, 0x42, 0x49, 0x53, 0x41, rete], assegnati: HashMap::new() }
    }

    fn ip(&self, n: u8) -> [u8; 4] {
        [self.rete[0], self.rete[1], self.rete[2], n]
    }

    /// La stessa macchina riceve di solito lo stesso indirizzo anche la volta
    /// dopo: si parte da un numero ricavato dal suo MAC.
    fn assegna(&mut self, mac: Mac) -> Option<u8> {
        if let Some(n) = self.assegnati.get(&mac) {
            return Some(*n);
        }
        let quanti = (Self::ULTIMO - Self::PRIMO) as u32 + 1;
        let inizio = mac.iter().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(*b as u32)) % quanti;
        let n = (0..quanti).map(|i| Self::PRIMO + ((inizio + i) % quanti) as u8).find(|n| !self.assegnati.values().any(|x| x == n))?;
        self.assegnati.insert(mac, n);
        Some(n)
    }

    /// Risposta a un fotogramma arrivato da una macchina, se lo riguarda.
    pub fn rispondi(&mut self, f: &[u8]) -> Option<Vec<u8>> {
        let io = self.ip(100);
        if f.len() >= 42 && f[12..14] == ARP && f[21] == 1 && f[38..42] == io {
            let mut r = [&f[6..12], &self.mac, &f[12..20], &[0, 2], &self.mac, &io, &f[22..32]].concat();
            r.resize(60, 0);
            return Some(r);
        }
        let u = udp(f)?;
        let b = f.get(u + 8..)?;
        if be16(f, u + 2) != 67 || b.len() < 240 || b[0] != 1 || b[236..240] != [99, 130, 83, 99] {
            return None;
        }
        let cliente: Mac = b[28..34].try_into().unwrap();
        let (mut tipo, mut chiesto, mut server) = (0, None, None);
        let mut o = &b[240..];
        while o.len() >= 2 && o[0] != 255 {
            if o[0] == 0 {
                o = &o[1..];
                continue;
            }
            let v = o.get(2..2 + o[1] as usize)?;
            match (o[0], v.len()) {
                (53, 1) => tipo = v[0],
                (50, 4) => chiesto = Some(v),
                (54, 4) => server = Some(v),
                _ => {}
            }
            o = &o[2 + v.len()..];
        }
        if server.is_some_and(|s| s != io) {
            return None; // ha scelto un altro server
        }
        let attuale = &b[12..16];
        let (risposta, ip) = match tipo {
            1 => {
                let n = self.assegna(cliente)?;
                (2, self.ip(n))
            }
            3 => {
                let n = self.assegna(cliente)?;
                let ip = self.ip(n);
                let vuole = chiesto.unwrap_or(attuale);
                if vuole == ip { (5, ip) } else { (6, [0; 4]) }
            }
            7 => {
                self.assegnati.remove(&cliente);
                return None;
            }
            8 => (5, [0; 4]), // vuole solo le informazioni
            _ => return None,
        };
        let mut d = vec![2, 1, 6, 0];
        d.extend(&b[4..8]); // numero della richiesta
        d.extend([0, 0]);
        d.extend(&b[10..12]);
        d.extend(attuale);
        d.extend(ip);
        d.extend(io);
        d.extend([0; 4]);
        d.extend(&b[28..44]);
        d.resize(236, 0);
        d.extend([99, 130, 83, 99, 53, 1, risposta, 54, 4]);
        d.extend(io);
        if risposta != 6 {
            if tipo != 8 {
                d.extend([51, 4, 0, 1, 0x51, 0x80]); // un giorno
            }
            d.extend([1, 4, 255, 255, 255, 0]);
        }
        d.push(255);
        d.resize(d.len().max(300), 0);
        // a tutti se lo chiede, se non ha ancora un indirizzo o se è un rifiuto
        let (mac, dest) = if attuale != [0; 4] && risposta != 6 {
            (cliente, attuale.try_into().unwrap())
        } else if b[10] & 0x80 != 0 || risposta == 6 {
            ([255; 6], [255; 4])
        } else {
            (cliente, ip)
        };
        let mut r = [&mac[..], &self.mac, &IPV4, &[0x45, 0], &((28 + d.len()) as u16).to_be_bytes(), &[0, 0, 0, 0, 64, 17, 0, 0], &io, &dest].concat();
        let s = chiudi_somma(somma(&r[14..34], 0));
        metti16(&mut r, 24, s);
        r.extend([0, 67, 0, 68]);
        r.extend(((8 + d.len()) as u16).to_be_bytes());
        r.extend([0, 0]);
        r.extend(d);
        Some(r)
    }
}

// ------------------------------------------------- Programma con permessi

/// Versione di `bisarca-rete` richiesta (`--versione`).
#[cfg(target_os = "linux")]
const VERSIONE: &str = "1";
#[cfg(target_os = "linux")]
const INSTALLATO: &str = "/usr/local/lib/bisarca/bisarca-rete";

#[cfg(target_os = "linux")]
fn programma() -> String {
    // nelle prove si usa quello appena compilato
    std::env::var("BISARCA_RETE").unwrap_or_else(|_| INSTALLATO.into())
}

/// Bridge e solo host non si possono usare finché non si concede il permesso.
#[cfg(target_os = "linux")]
pub fn permesso_mancante() -> bool {
    use std::os::unix::fs::MetadataExt;
    if std::env::var_os("BISARCA_RETE").is_some() {
        return false;
    }
    let uid = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0).to_string();
    let utente = std::fs::read_to_string("/etc/bisarca/rete-utenti").is_ok_and(|t| t.lines().any(|r| r.trim() == uid));
    let versione = std::process::Command::new(INSTALLATO).arg("--versione").output();
    !(utente && versione.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == VERSIONE))
}

#[cfg(not(target_os = "linux"))]
pub fn permesso_mancante() -> bool {
    false
}

/// Installa `bisarca-rete` (chiede la password di amministratore con pkexec).
#[cfg(target_os = "linux")]
pub fn concedi_permesso() -> Result<(), String> {
    let origine = crate::motore::bisarca().map_err(|e| e.to_string())?.with_file_name("bisarca-rete");
    if !origine.is_file() {
        return Err(format!("manca il file {}", origine.display()));
    }
    const SCRIPT: &str = r#"set -e
PATH=/usr/sbin:/usr/bin:/sbin:/bin
command -v setcap >/dev/null || { echo "manca il programma setcap (pacchetto libcap2-bin o libcap)" >&2; exit 1; }
[ -n "$PKEXEC_UID" ]
install -d -o root -g root -m 755 /usr/local/lib/bisarca /etc/bisarca
install -o root -g root -m 755 -- "$1" /usr/local/lib/bisarca/bisarca-rete
setcap cap_net_admin,cap_net_raw+ep /usr/local/lib/bisarca/bisarca-rete
touch /etc/bisarca/rete-utenti
chmod 644 /etc/bisarca/rete-utenti
grep -qx "$PKEXEC_UID" /etc/bisarca/rete-utenti || echo "$PKEXEC_UID" >> /etc/bisarca/rete-utenti"#;
    let esito = std::process::Command::new("pkexec").args(["/bin/sh", "-c", SCRIPT, "bisarca"]).arg(&origine).output().map_err(|e| format!("pkexec: {e}"))?;
    if !esito.status.success() {
        let e = String::from_utf8_lossy(&esito.stderr).trim().to_string();
        return Err(if e.is_empty() { "operazione annullata".into() } else { e });
    }
    if permesso_mancante() {
        return Err("il programma di rete è installato ma non risponde".into());
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn concedi_permesso() -> Result<(), String> {
    Err("Bridge e solo host su Windows arriveranno con la tappa 3.".into())
}

/// Nome dell'interfaccia solo host: `bisarca0`, `bisarca1`… Le macchine che
/// arrivano da VirtualBox hanno `vboxnet0`: conta il numero in fondo.
pub fn interfaccia_solo_host(nome: &str) -> String {
    let cifre: String = nome.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    format!("bisarca{}", cifre.parse::<u8>().unwrap_or(0).min(99))
}

// ------------------------------------------- Collegamento allo switch

#[cfg(target_os = "linux")]
pub use linux::{bridge, solo_host};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::rete::{Fotogramma, Porte};
    use std::fs::File;
    use std::io::{self, Error, Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};
    use std::sync::mpsc::Receiver;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// Avvia `bisarca-rete` e riceve i descrittori aperti.
    fn chiedi<const N: usize>(argomenti: &[&str]) -> Result<[File; N], String> {
        let (io_, altro) = UnixStream::pair().map_err(|e| e.to_string())?;
        let figlio = Command::new(programma())
            .args(argomenti)
            .stdin(OwnedFd::from(altro))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("bisarca-rete: {e}"))?;
        let mut fd = Vec::new();
        unsafe {
            let mut byte = 0u8;
            let mut iov = libc::iovec { iov_base: (&raw mut byte).cast(), iov_len: 1 };
            let mut spazio = [0u64; 8];
            let mut m: libc::msghdr = std::mem::zeroed();
            m.msg_iov = &mut iov;
            m.msg_iovlen = 1;
            m.msg_control = spazio.as_mut_ptr().cast();
            m.msg_controllen = std::mem::size_of_val(&spazio) as _;
            if libc::recvmsg(io_.as_raw_fd(), &mut m, libc::MSG_CMSG_CLOEXEC) == 1 {
                let c = libc::CMSG_FIRSTHDR(&m);
                if !c.is_null() && (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                    let quanti = ((*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / 4;
                    for i in 0..quanti {
                        fd.push(File::from_raw_fd(libc::CMSG_DATA(c).cast::<i32>().add(i).read_unaligned()));
                    }
                }
            }
        }
        let uscita = figlio.wait_with_output().map_err(|e| e.to_string())?;
        fd.try_into().map_err(|_| String::from_utf8_lossy(&uscita.stderr).trim().to_string())
    }

    /// Errori di passaggio (scheda spenta, Wi-Fi che si ricollega): si riprova.
    fn riprova(e: &Error) -> bool {
        matches!(e.raw_os_error(), Some(libc::ENETDOWN | libc::EINTR | libc::EAGAIN | libc::ENOBUFS | libc::EIO)) && {
            std::thread::sleep(Duration::from_millis(100));
            true
        }
    }

    /// Prima rete 192.168.x.0 libera (x da 56, come VirtualBox).
    fn rete_libera(numero: u8) -> u8 {
        let usate: Vec<[u8; 4]> = indirizzi_host();
        let prima = 56 + numero % 44;
        (prima..=99).chain(56..prima).find(|x| !usate.iter().any(|ip| ip[..3] == [192, 168, *x])).unwrap_or(prima)
    }

    fn indirizzi_host() -> Vec<[u8; 4]> {
        let mut v = Vec::new();
        unsafe {
            let mut lista: *mut libc::ifaddrs = std::ptr::null_mut();
            if libc::getifaddrs(&mut lista) == 0 {
                let mut p = lista;
                while let Some(i) = p.as_ref() {
                    if !i.ifa_addr.is_null() && (*i.ifa_addr).sa_family as i32 == libc::AF_INET {
                        v.push((*i.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr.to_ne_bytes());
                    }
                    p = i.ifa_next;
                }
                libc::freeifaddrs(lista);
            }
        }
        v
    }

    /// Collega la rete solo host: porta `id` = computer, `id + 1` = DHCP.
    pub fn solo_host(nome: &str, porte: &Arc<Mutex<Porte>>, id: u64, coda: impl Fn(u64) -> Receiver<Fotogramma>) -> Result<(), String> {
        let interfaccia = interfaccia_solo_host(nome);
        let numero = interfaccia["bisarca".len()..].parse().unwrap_or(0);
        let rete = rete_libera(numero);
        let [mut tap] = chiedi(&["solohost", &interfaccia, &rete.to_string()])?;
        let mut scrittura = tap.try_clone().map_err(|e| e.to_string())?;
        let ricevi = coda(id);
        std::thread::spawn(move || ricevi.iter().for_each(|f| drop(scrittura.write_all(&f))));
        {
            let porte = porte.clone();
            std::thread::spawn(move || {
                let mut b = vec![0; 65536];
                loop {
                    match tap.read(&mut b) {
                        Ok(n) => porte.lock().unwrap().inoltra(id, &b[..n].into(), Instant::now()),
                        Err(e) if riprova(&e) => {}
                        Err(e) => return eprintln!("{interfaccia}: {e}"),
                    }
                }
            });
        }
        let (ricevi, porte) = (coda(id + 1), porte.clone());
        std::thread::spawn(move || {
            let mut dhcp = Dhcp::nuovo(rete);
            for f in ricevi {
                if let Some(r) = dhcp.rispondi(&f) {
                    porte.lock().unwrap().inoltra(id + 1, &r.into(), Instant::now());
                }
            }
        });
        Ok(())
    }

    fn mac_di(interfaccia: &str) -> Option<Mac> {
        let t = std::fs::read_to_string(format!("/sys/class/net/{interfaccia}/address")).ok()?;
        t.trim().split(':').map(|x| u8::from_str_radix(x, 16).ok()).collect::<Option<Vec<_>>>()?.try_into().ok()
    }

    /// Collega un'interfaccia vera del computer alla porta `id`.
    pub fn bridge(nome: &str, porte: &Arc<Mutex<Porte>>, id: u64, coda: impl Fn(u64) -> Receiver<Fotogramma>) -> Result<(), String> {
        let mac = mac_di(nome).ok_or_else(|| format!("l'interfaccia «{nome}» non c'è"))?;
        let wifi = std::path::Path::new(&format!("/sys/class/net/{nome}/wireless")).exists() || std::env::var_os("BISARCA_COME_WIFI").is_some();
        let traduzione = wifi.then(|| Arc::new(Mutex::new(Traduzione::nuova(mac))));
        let [scheda, mut tap] = chiedi(&["bridge", nome])?;
        let mut computer = tap.try_clone().map_err(|e| e.to_string())?;
        // ciò che il computer manda sulla TAP non serve: va solo tolto dalla coda
        std::thread::spawn(move || {
            let mut b = [0; 2048];
            while tap.read(&mut b).map_or_else(|e| riprova(&e), |_| true) {}
        });

        let mut uscita = scheda.try_clone().map_err(|e| e.to_string())?;
        let ricevi = coda(id);
        {
            let traduzione = traduzione.clone();
            std::thread::spawn(move || {
                let mut b = Vec::with_capacity(2048);
                for f in ricevi {
                    let gruppo = f[0] & 1 != 0;
                    if gruppo || f[0..6] == mac {
                        let _ = computer.write_all(&f);
                    }
                    if gruppo || f[0..6] != mac {
                        b.clear();
                        b.extend([0; TESTA]);
                        match &traduzione {
                            Some(t) => b.extend(t.lock().unwrap().verso_rete(&f)),
                            None => b.extend_from_slice(&f),
                        }
                        let _ = uscita.write_all(&b);
                    }
                }
            });
        }

        let (porte, nome) = (porte.clone(), nome.to_string());
        std::thread::spawn(move || {
            let mut b = vec![0u8; TESTA + 65536 + 64];
            let (mut miei, mut letti) = (indirizzi_host(), Instant::now());
            loop {
                let mut da: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
                let mut lungo = std::mem::size_of_val(&da) as libc::socklen_t;
                let n = unsafe { libc::recvfrom(scheda.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), 0, (&raw mut da).cast(), &mut lungo) };
                if n < 0 {
                    let e = io::Error::last_os_error();
                    if riprova(&e) {
                        continue;
                    }
                    return eprintln!("{nome}: {e}");
                }
                let n = n as usize;
                if n < TESTA + 14 {
                    continue;
                }
                let testa: [u8; TESTA] = b[..TESTA].try_into().unwrap();
                let f = &mut b[TESTA..n];
                let dal_computer = da.sll_pkttype == libc::PACKET_OUTGOING;
                if dal_computer {
                    // un computer che inoltra (ip_forward) rimanderebbe alle
                    // macchine una seconda copia dei loro pacchetti
                    if f[12..14] == IPV4 && f.len() >= 34 && f[0] & 1 == 0 {
                        if letti.elapsed() > Duration::from_secs(5) {
                            (miei, letti) = (indirizzi_host(), Instant::now());
                        }
                        if !miei.iter().any(|ip| f[26..30] == *ip) {
                            continue;
                        }
                    }
                } else if f[0..6] == mac {
                    match &traduzione {
                        Some(t) if t.lock().unwrap().dalla_rete(f) => {}
                        // è per il computer: lo vede solo «Permetti tutto»
                        _ if porte.lock().unwrap().vede_tutto() => {}
                        _ => continue,
                    }
                }
                if !porte.lock().unwrap().accetta_da_fuori(id, f) {
                    continue;
                }
                for f in normalizza(&testa, f) {
                    porte.lock().unwrap().inoltra(id, &f.into(), Instant::now());
                }
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const HOST: Mac = [2, 9, 9, 9, 9, 9];
    const VM: Mac = [8, 0, 0x27, 1, 2, 3];
    const ROUTER: Mac = [2, 1, 1, 1, 1, 1];

    fn ipv4(da: [u8; 4], a: [u8; 4], protocollo: u8, dati: &[u8]) -> Vec<u8> {
        let mut f = [&ROUTER[..], &VM, &IPV4, &[0x45, 0], &((20 + dati.len()) as u16).to_be_bytes(), &[0, 7, 0x40, 0, 64, protocollo, 0, 0], &da, &a, dati].concat();
        let s = chiudi_somma(somma(&f[14..34], 0));
        metti16(&mut f, 24, s);
        f
    }

    #[test]
    fn tcp_riunito_si_divide() {
        let mut tcp = vec![0, 80, 4, 0, 0, 0, 0, 100, 0, 0, 0, 0, 0x50, 0x19, 0, 0, 0, 0, 0, 0];
        tcp.extend((0..2500u32).map(|i| i as u8));
        let f = ipv4([10, 0, 0, 1], [10, 0, 0, 2], 6, &tcp);
        let mut testa = [0; TESTA];
        testa[0] = 1;
        testa[1] = 1;
        testa[4..6].copy_from_slice(&1000u16.to_ne_bytes());
        let p = normalizza(&testa, &f);
        assert_eq!(p.iter().map(Vec::len).collect::<Vec<_>>(), [1054, 1054, 554]);
        for (i, x) in p.iter().enumerate() {
            assert_eq!(chiudi_somma(somma(&x[14..34], 0)), 0, "somma IP");
            assert_eq!(somma_trasporto(&x[14..], 20, 6), 0, "somma TCP");
            assert_eq!(u32::from_be_bytes(x[38..42].try_into().unwrap()), 100 + 1000 * i as u32);
            assert_eq!(x[47], if i == 2 { 0x19 } else { 0x10 });
        }
        assert_eq!(p.iter().flat_map(|x| x[54..].to_vec()).collect::<Vec<_>>(), f[54..]);
    }

    #[test]
    fn traduzione_wifi() {
        let mut t = Traduzione::nuova(HOST);
        let f = t.verso_rete(&ipv4([192, 168, 1, 50], [192, 168, 1, 1], 17, &[0; 8]));
        assert_eq!(f[6..12], HOST);
        // la risposta alla macchina torna a lei, quella al computer no
        let mut r = ipv4([192, 168, 1, 1], [192, 168, 1, 50], 17, &[0; 8]);
        r[0..6].copy_from_slice(&HOST);
        assert!(t.dalla_rete(&mut r));
        assert_eq!(r[0..6], VM);
        assert!(!t.dalla_rete(&mut ipv4([192, 168, 1, 1], [192, 168, 1, 14], 17, &[0; 8])));
        // IPv6: annuncio del vicino, MAC riscritto anche nell'opzione e somma giusta
        let mut n = [&ROUTER[..], &VM, &IPV6, &[0x60, 0, 0, 0, 0, 32, 58, 255], &[0xfe; 16], &[0xfd; 16], &[136, 0, 0, 0, 0x60, 0, 0, 0], &[0xfe; 16], &[2, 1], &VM].concat();
        let s = somma_trasporto(&n[14..], 40, 58);
        metti16(&mut n, 56, s);
        let f = t.verso_rete(&n);
        assert_eq!(f[80..86], HOST);
        assert_eq!(somma_trasporto(&f[14..], 40, 58), 0);
        // pacchetti troncati: nessun errore
        let mut d = Dhcp::nuovo(56);
        for mut p in [n, ipv4([0; 4], [255; 4], 17, &[0, 68, 0, 67, 0, 50, 0, 0, 1, 1, 6, 0]), ipv4([1; 4], [2; 4], 6, &[0x50; 40])] {
            for i in 14..p.len() {
                t.verso_rete(&p[..i]);
                t.dalla_rete(&mut p[..i]);
                d.rispondi(&p[..i]);
                for gso in [0, 1, 4] {
                    normalizza(&[1, gso, 0, 0, 1, 0, 34, 0, 16, 0], &p[..i]);
                }
            }
        }
    }

    #[test]
    fn dhcp_solo_host() {
        let mut d = Dhcp::nuovo(56);
        let richiesta = |opzioni: &[u8]| {
            let mut b = vec![1, 1, 6, 0, 1, 2, 3, 4, 0, 0, 0, 0];
            b.resize(28, 0);
            b.extend(VM);
            b.resize(236, 0);
            b.extend([99, 130, 83, 99]);
            b.extend(opzioni);
            b.push(255);
            ipv4([0; 4], [255; 4], 17, &[&[0, 68, 0, 67][..], &((8 + b.len()) as u16).to_be_bytes(), &[0, 0], &b].concat())
        };
        let offerta = d.rispondi(&richiesta(&[53, 1, 1])).unwrap();
        let ip: [u8; 4] = offerta[42 + 16..42 + 20].try_into().unwrap();
        assert_eq!(ip[..3], [192, 168, 56]);
        assert!(ip[3] >= 101);
        assert_eq!(offerta[42 + 242], 2);
        assert_eq!(chiudi_somma(somma(&offerta[14..34], 0)), 0);
        let conferma = d.rispondi(&richiesta(&[&[53, 1, 3, 50, 4][..], &ip].concat())).unwrap();
        assert_eq!(conferma[42 + 242], 5);
        let rifiuto = d.rispondi(&richiesta(&[53, 1, 3, 50, 4, 10, 0, 0, 9])).unwrap();
        assert_eq!(rifiuto[42 + 242], 6);
        // un altro server, opzioni rovinate
        assert!(d.rispondi(&richiesta(&[53, 1, 3, 54, 4, 1, 2, 3, 4])).is_none());
        assert!(d.rispondi(&richiesta(&[53, 200, 3])).is_none());
    }

    #[test]
    fn nomi_solo_host() {
        assert_eq!(interfaccia_solo_host("vboxnet3"), "bisarca3");
        assert_eq!(interfaccia_solo_host(""), "bisarca0");
        assert_eq!(interfaccia_solo_host("rete999"), "bisarca0");
    }
}
