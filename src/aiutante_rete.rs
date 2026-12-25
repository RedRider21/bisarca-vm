// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! `bisarca-rete`: l'unica parte di Bisarca con permessi speciali (le capacità
//! di rete CAP_NET_ADMIN e CAP_NET_RAW, non root). Apre l'accesso alla scheda
//! di rete, lo consegna a chi l'ha avviato sul socket dello standard input e
//! termina: tutto il resto lo fa Bisarca senza permessi (`rete_host.rs`).
//!
//! Lo possono usare solo gli utenti scritti in /etc/bisarca/rete-utenti.
//!
//! uso: bisarca-rete bridge <interfaccia>
//!      bisarca-rete solohost <bisarcaN> <terzo numero di 192.168.x.1>

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{Error, Result};
    use std::mem::{size_of, zeroed};

    const UTENTI: &str = "/etc/bisarca/rete-utenti";

    fn ok(r: libc::c_int, cosa: &str) -> std::result::Result<libc::c_int, String> {
        if r < 0 {
            Err(format!("{cosa}: {}", Error::last_os_error()))
        } else {
            Ok(r)
        }
    }

    fn autorizzato() -> bool {
        let uid = unsafe { libc::getuid() };
        uid == 0 || std::fs::read_to_string(UTENTI).is_ok_and(|t| t.lines().any(|r| r.trim() == uid.to_string()))
    }

    fn richiesta(nome: &str) -> libc::ifreq {
        let mut r: libc::ifreq = unsafe { zeroed() };
        // il nome è già controllato: più corto di IFNAMSIZ
        for (d, s) in r.ifr_name.iter_mut().zip(nome.bytes().take(libc::IFNAMSIZ - 1)) {
            *d = s as libc::c_char;
        }
        r
    }

    fn controlla(s: i32, codice: libc::c_ulong, r: &mut libc::ifreq, cosa: &str) -> std::result::Result<(), String> {
        ok(unsafe { libc::ioctl(s, codice as _, r as *mut libc::ifreq) }, cosa).map(|_| ())
    }

    /// Crea un'interfaccia TAP; sparisce da sola quando nessuno la tiene aperta.
    fn tap(nome: &str) -> std::result::Result<(i32, String), String> {
        let fd = ok(unsafe { libc::open(c"/dev/net/tun".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) }, "/dev/net/tun")?;
        let mut r = richiesta(nome);
        r.ifr_ifru.ifru_flags = (libc::IFF_TAP | libc::IFF_NO_PI) as _;
        controlla(fd, libc::TUNSETIFF as _, &mut r, nome)?;
        let vero = r.ifr_name.iter().take_while(|c| **c != 0).map(|c| *c as u8 as char).collect();
        Ok((fd, vero))
    }

    fn accendi(s: i32, nome: &str, altro: i32) -> std::result::Result<(), String> {
        let mut r = richiesta(nome);
        controlla(s, libc::SIOCGIFFLAGS as _, &mut r, nome)?;
        unsafe { r.ifr_ifru.ifru_flags |= (libc::IFF_UP | altro) as libc::c_short };
        controlla(s, libc::SIOCSIFFLAGS as _, &mut r, nome)
    }

    fn indirizzo(ip: [u8; 4]) -> libc::sockaddr {
        let mut a: libc::sockaddr_in = unsafe { zeroed() };
        a.sin_family = libc::AF_INET as _;
        a.sin_addr.s_addr = u32::from_ne_bytes(ip);
        unsafe { std::mem::transmute(a) }
    }

    fn solohost(s: i32, nome: &str, rete: u8) -> std::result::Result<Vec<i32>, String> {
        let (fd, nome) = tap(nome)?;
        for (codice, ip) in [(libc::SIOCSIFADDR, [192, 168, rete, 1]), (libc::SIOCSIFNETMASK, [255, 255, 255, 0])] {
            let mut r = richiesta(&nome);
            r.ifr_ifru.ifru_addr = indirizzo(ip);
            controlla(s, codice as _, &mut r, "indirizzo")?;
        }
        accendi(s, &nome, 0)?;
        Ok(vec![fd])
    }

    // ------------------------------------------------------ tc via netlink

    fn attributo(tipo: u16, dati: &[u8]) -> Vec<u8> {
        let mut v = ((dati.len() + 4) as u16).to_ne_bytes().to_vec();
        v.extend(tipo.to_ne_bytes());
        v.extend(dati);
        v.resize(v.len().next_multiple_of(4), 0);
        v
    }

    fn netlink(tipo: u16, tcm: [u32; 4], attributi: &[u8]) -> std::result::Result<(), String> {
        let mut m = ((36 + attributi.len()) as u32).to_ne_bytes().to_vec();
        m.extend(tipo.to_ne_bytes());
        m.extend(((libc::NLM_F_REQUEST | libc::NLM_F_ACK | libc::NLM_F_CREATE | libc::NLM_F_EXCL) as u16).to_ne_bytes());
        m.extend([0; 12]); // numero, mittente, famiglia
        tcm.iter().for_each(|x| m.extend(x.to_ne_bytes()));
        m.extend(attributi);
        unsafe {
            let s = ok(libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE), "netlink")?;
            ok(libc::send(s, m.as_ptr().cast(), m.len(), 0) as _, "netlink")?;
            let mut b = [0u8; 4096];
            let n = ok(libc::recv(s, b.as_mut_ptr().cast(), b.len(), 0) as _, "netlink")?;
            libc::close(s);
            if n < 20 {
                return Err("netlink: risposta incompleta".into());
            }
            match i32::from_ne_bytes(b[16..20].try_into().unwrap()) {
                0 => Ok(()),
                e => Err(format!("tc: {}", Error::from_raw_os_error(-e))),
            }
        }
    }

    /// Ciò che si scrive nella TAP arriva al computer come se fosse entrato
    /// dall'interfaccia vera: così computer e macchine si parlano anche col bridge.
    fn devia(tap: u32, interfaccia: u32) -> std::result::Result<(), String> {
        const INGRESSO: u32 = 0xffff_0000;
        netlink(libc::RTM_NEWQDISC, [tap, INGRESSO, 0xffff_fff1, 0], &attributo(1, b"ingress\0"))?;
        // tc_mirred: indice, capacità, azione (STOLEN), riferimenti, modo (INGRESS_REDIR), interfaccia
        let p: Vec<u8> = [0u32, 0, 4, 0, 0, 3, interfaccia].iter().flat_map(|x| x.to_ne_bytes()).collect();
        let azione = [attributo(1, b"mirred\0"), attributo(2, &attributo(2, &p))].concat();
        let opzioni = attributo(2, &attributo(1, &azione));
        let tutti = (libc::ETH_P_ALL as u16).to_be() as u32;
        netlink(libc::RTM_NEWTFILTER, [tap, 0, INGRESSO, 1 << 16 | tutti], &[attributo(1, b"matchall\0"), attributo(2, &opzioni)].concat())
    }

    fn opzione<T>(s: i32, livello: i32, nome: i32, v: &T) -> i32 {
        unsafe { libc::setsockopt(s, livello, nome, (v as *const T).cast(), size_of::<T>() as _) }
    }

    fn bridge(s: i32, interfaccia: &str) -> std::result::Result<Vec<i32>, String> {
        let mut r = richiesta(interfaccia);
        controlla(s, libc::SIOCGIFHWADDR as _, &mut r, interfaccia)?;
        if unsafe { r.ifr_ifru.ifru_hwaddr.sa_family } != libc::ARPHRD_ETHER {
            return Err(format!("{interfaccia}: non è una scheda Ethernet o Wi-Fi"));
        }
        let nome_c = std::ffi::CString::new(interfaccia).map_err(|e| e.to_string())?;
        let indice = unsafe { libc::if_nametoindex(nome_c.as_ptr()) };
        let protocollo = (libc::ETH_P_ALL as u16).to_be();
        unsafe {
            let p = ok(libc::socket(libc::AF_PACKET, libc::SOCK_RAW | libc::SOCK_CLOEXEC, 0), "socket")?;
            ok(opzione(p, libc::SOL_PACKET, libc::PACKET_VNET_HDR, &1i32), "PACKET_VNET_HDR")?;
            opzione(p, libc::SOL_SOCKET, libc::SO_RCVBUFFORCE, &(4i32 << 20));
            for tipo in [libc::PACKET_MR_PROMISC, libc::PACKET_MR_ALLMULTI] {
                let mut m: libc::packet_mreq = zeroed();
                m.mr_ifindex = indice as _;
                m.mr_type = tipo as _;
                ok(opzione(p, libc::SOL_PACKET, libc::PACKET_ADD_MEMBERSHIP, &m), "modalità promiscua")?;
            }
            let mut a: libc::sockaddr_ll = zeroed();
            a.sll_family = libc::AF_PACKET as _;
            a.sll_protocol = protocollo;
            a.sll_ifindex = indice as _;
            ok(libc::bind(p, (&raw const a).cast(), size_of::<libc::sockaddr_ll>() as _), interfaccia)?;

            let (t, nome) = tap("bisarcab%d")?;
            let _ = std::fs::write(format!("/proc/sys/net/ipv6/conf/{nome}/disable_ipv6"), "1");
            // stesso indirizzo della scheda, altrimenti il computer scarta i pacchetti come non suoi
            let mac = r.ifr_ifru.ifru_hwaddr;
            let mut rt = richiesta(&nome);
            rt.ifr_ifru.ifru_hwaddr = mac;
            controlla(s, libc::SIOCSIFHWADDR as _, &mut rt, &nome)?;
            accendi(s, &nome, libc::IFF_NOARP)?;
            let nome_t = std::ffi::CString::new(nome).map_err(|e| e.to_string())?;
            devia(libc::if_nametoindex(nome_t.as_ptr()), indice)?;
            Ok(vec![p, t])
        }
    }

    /// Consegna i descrittori sul socket dello standard input.
    fn consegna(fd: &[i32]) -> Result<()> {
        unsafe {
            let mut byte = b'k';
            let mut iov = libc::iovec { iov_base: (&raw mut byte).cast(), iov_len: 1 };
            let mut spazio = [0u64; 8];
            let lung = std::mem::size_of_val(fd) as u32;
            let mut m: libc::msghdr = zeroed();
            m.msg_iov = &mut iov;
            m.msg_iovlen = 1;
            m.msg_control = spazio.as_mut_ptr().cast();
            m.msg_controllen = libc::CMSG_SPACE(lung) as _;
            let c = libc::CMSG_FIRSTHDR(&m);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(lung) as _;
            std::ptr::copy_nonoverlapping(fd.as_ptr().cast::<u8>(), libc::CMSG_DATA(c), lung as usize);
            if libc::sendmsg(0, &m, 0) < 0 {
                return Err(Error::last_os_error());
            }
        }
        Ok(())
    }

    fn nome_valido(n: &str) -> bool {
        !n.is_empty() && n.len() < libc::IFNAMSIZ && n.bytes().all(|b| b.is_ascii_graphic() && !b"/%:".contains(&b)) && n != "lo"
    }

    pub fn esegui(a: &[String]) -> std::result::Result<(), String> {
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        if a == ["--versione"] {
            println!("1");
            return Ok(());
        }
        if !autorizzato() {
            return Err(format!("utente non autorizzato (manca in {UTENTI})"));
        }
        let s = ok(unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) }, "socket")?;
        let fd = match a[..] {
            ["bridge", i] if nome_valido(i) => bridge(s, i)?,
            ["solohost", n, r] => {
                let numero = n.strip_prefix("bisarca").unwrap_or("");
                let rete: u8 = r.parse().map_err(|_| "rete non valida")?;
                if !(1..=2).contains(&numero.len()) || !numero.bytes().all(|b| b.is_ascii_digit()) || !(56..=99).contains(&rete) {
                    return Err("nome o rete non validi".into());
                }
                solohost(s, n, rete)?
            }
            _ => return Err("uso: bisarca-rete bridge <interfaccia> | solohost <bisarcaN> <56-99>".into()),
        };
        consegna(&fd).map_err(|e| format!("consegna: {e}"))
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    if let Err(e) = linux::esegui(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
