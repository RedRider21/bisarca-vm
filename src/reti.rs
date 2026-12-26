// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Reti dello strumento Rete: «Reti con NAT» e «Rete solo-host», con i loro
//! indirizzi. Sono salvate in Bisarca.json; le usa lo switch (`rete.rs`).

use crate::vm::InoltroPorta;
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReteNat {
    pub nome: String,
    /// «10.0.2.0/24»: router .1, DNS e DHCP .3, macchine dal .4, come VirtualBox.
    pub ipv4: String,
    pub dhcp: bool,
    pub ipv6: bool,
    pub prefisso6: String,
    /// «Pubblica la rotta predefinita IPv6».
    pub rotta6: bool,
    pub inoltro4: Vec<InoltroPorta>,
    pub inoltro6: Vec<InoltroPorta>,
}

impl Default for ReteNat {
    fn default() -> Self {
        ReteNat {
            nome: "NatNetwork".into(),
            ipv4: "10.0.2.0/24".into(),
            dhcp: true,
            ipv6: false,
            prefisso6: String::new(),
            rotta6: false,
            inoltro4: Vec::new(),
            inoltro6: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReteSoloHost {
    pub nome: String,
    /// Bisarca sceglie una rete 192.168.x.0 libera (da 56, come VirtualBox).
    pub automatica: bool,
    pub ip: String,
    pub maschera: String,
    pub ip6: String,
    pub lunghezza6: u8,
    pub dhcp: bool,
    pub dhcp_ip: String,
    pub dhcp_maschera: String,
    pub dhcp_da: String,
    pub dhcp_a: String,
}

impl Default for ReteSoloHost {
    fn default() -> Self {
        ReteSoloHost::nuova(0)
    }
}

/// Indirizzi di un server DHCP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dhcp4 {
    pub server: Ipv4Addr,
    pub maschera: Ipv4Addr,
    pub da: Ipv4Addr,
    pub a: Ipv4Addr,
    pub router: Option<Ipv4Addr>,
    pub dns: Option<Ipv4Addr>,
}

fn piu(ip: Ipv4Addr, n: u32) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(ip).wrapping_add(n))
}

fn maschera(lunghezza: u8) -> u32 {
    u32::MAX.checked_shl(32 - lunghezza as u32).unwrap_or(0)
}

/// Lunghezza di una maschera come 255.255.255.0; None se non è una maschera.
pub fn lunghezza(m: &str) -> Option<u8> {
    let m = u32::from(m.trim().parse::<Ipv4Addr>().ok()?);
    (maschera(m.leading_ones() as u8) == m && m != 0).then(|| m.leading_ones() as u8)
}

fn stessa_rete(a: Ipv4Addr, b: Ipv4Addr, m: Ipv4Addr) -> bool {
    (u32::from(a) ^ u32::from(b)) & u32::from(m) == 0
}

impl ReteNat {
    /// Rete e lunghezza del prefisso IPv4.
    pub fn rete4(&self) -> Option<(Ipv4Addr, u8)> {
        let (ip, l) = self.ipv4.trim().split_once('/')?;
        let (ip, l): (Ipv4Addr, u8) = (ip.trim().parse().ok()?, l.trim().parse().ok()?);
        // serve posto per router, DNS e almeno una macchina
        (8..=29).contains(&l).then(|| (Ipv4Addr::from(u32::from(ip) & maschera(l)), l))
    }

    pub fn rete6(&self) -> Option<Ipv6Addr> {
        let (ip, l) = self.prefisso6.trim().split_once('/')?;
        let ip: Ipv6Addr = ip.trim().parse().ok()?;
        // con prefissi diversi da /64 le macchine non si configurano da sole
        (l.trim() == "64" && !ip.is_multicast() && !ip.is_loopback() && !ip.is_unspecified()).then(|| Ipv6Addr::from(u128::from(ip) >> 64 << 64))
    }

    /// Prefisso IPv6 proposto, ricavato da quello IPv4 come fa VirtualBox.
    pub fn prefisso6_predefinito(&self) -> String {
        let n = self.rete4().map_or(2, |(ip, _)| ip.octets()[2]);
        format!("fd17:625c:f037:{n:x}::/64")
    }

    pub fn router(&self) -> Option<Ipv4Addr> {
        self.rete4().map(|(ip, _)| piu(ip, 1))
    }

    pub fn dns(&self) -> Option<Ipv4Addr> {
        self.rete4().map(|(ip, _)| piu(ip, 3))
    }

    pub fn dhcp4(&self) -> Option<Dhcp4> {
        let (rete, l) = self.rete4().filter(|_| self.dhcp)?;
        Some(Dhcp4 {
            server: piu(rete, 3),
            maschera: maschera(l).into(),
            da: piu(rete, 4),
            a: piu(rete, !maschera(l) - 1),
            router: Some(piu(rete, 1)),
            dns: Some(piu(rete, 3)),
        })
    }

    /// Stessi indirizzi: cambiano al più il nome, il DHCP e le regole.
    pub fn stessi_indirizzi(&self, altra: &ReteNat) -> bool {
        let v6 = |r: &ReteNat| (r.ipv6, r.ipv6.then(|| (r.rete6(), r.rotta6)));
        self.rete4() == altra.rete4() && v6(self) == v6(altra)
    }

    pub fn controlla(&self) -> Result<(), String> {
        let n = &self.nome;
        if n.trim().is_empty() {
            return Err("Non è specificato alcun nome di rete NAT.".into());
        }
        if self.ipv4.trim().is_empty() {
            return Err(format!("Nessun prefisso IPv4 specificato per la rete con NAT {n}."));
        }
        if self.rete4().is_none() {
            return Err(format!("Il prefisso IPv4 della rete con NAT {n} non è valido: scrivilo come 10.0.2.0/24 (da /8 a /29)."));
        }
        if self.ipv6 && self.prefisso6.trim().is_empty() {
            return Err(format!("Nessun prefisso IPv6 specificato per la rete con NAT {n}."));
        }
        if self.ipv6 && self.rete6().is_none() {
            return Err(format!("Il prefisso IPv6 della rete con NAT {n} non è valido: scrivilo come fd17:625c:f037:2::/64 (sempre /64)."));
        }
        controlla_regole(&self.inoltro4, true, false)?;
        controlla_regole(&self.inoltro6, true, true)
    }
}

impl ReteSoloHost {
    /// Rete solo host numero `n`: interfaccia `bisarcaN`.
    pub fn nuova(n: u8) -> Self {
        let mut r = ReteSoloHost {
            nome: format!("bisarca{n}"),
            automatica: true,
            ip: String::new(),
            maschera: "255.255.255.0".into(),
            ip6: String::new(),
            lunghezza6: 64,
            dhcp: true,
            dhcp_ip: String::new(),
            dhcp_maschera: "255.255.255.0".into(),
            dhcp_da: String::new(),
            dhcp_a: String::new(),
        };
        r.imposta(56 + n % 44);
        r
    }

    /// Indirizzi 192.168.`x`: computer .1, DHCP .100, macchine .101-.254.
    pub fn imposta(&mut self, x: u8) {
        let ip = |n: u8| format!("192.168.{x}.{n}");
        (self.ip, self.dhcp_ip, self.dhcp_da, self.dhcp_a) = (ip(1), ip(100), ip(101), ip(254));
        (self.maschera, self.dhcp_maschera) = ("255.255.255.0".into(), "255.255.255.0".into());
    }

    pub fn dhcp4(&self) -> Option<Dhcp4> {
        let v = |t: &str| t.trim().parse().ok();
        Some(Dhcp4 { server: v(&self.dhcp_ip)?, maschera: v(&self.dhcp_maschera)?, da: v(&self.dhcp_da)?, a: v(&self.dhcp_a)?, router: None, dns: None }).filter(|_| self.dhcp)
    }

    /// «192.168.56.1/24», per l'elenco e per `bisarca-rete`.
    pub fn prefisso4(&self) -> String {
        format!("{}/{}", self.ip.trim(), lunghezza(&self.maschera).unwrap_or(24))
    }

    pub fn prefisso6(&self) -> String {
        if self.ip6.trim().is_empty() { String::new() } else { format!("{}/{}", self.ip6.trim(), self.lunghezza6) }
    }

    pub fn controlla(&self) -> Result<(), String> {
        let n = &self.nome;
        if !self.automatica {
            let ip: Ipv4Addr = self.ip.trim().parse().map_err(|_| format!("L'indirizzo IPv4 della rete {n} non è valido."))?;
            let l = lunghezza(&self.maschera).filter(|l| (8..=30).contains(l)).ok_or_else(|| format!("La maschera di rete IPv4 della rete {n} non è valida."))?;
            if !ip.is_private() {
                return Err(format!("L'indirizzo IPv4 della rete {n} deve essere di una rete privata: 10.x.x.x, da 172.16.x.x a 172.31.x.x oppure 192.168.x.x."));
            }
            let resto = u32::from(ip) & !maschera(l);
            if resto == 0 || resto == !maschera(l) {
                return Err(format!("L'indirizzo IPv4 della rete {n} è quello della rete stessa: usa per esempio quello che finisce con 1."));
            }
            if !self.ip6.trim().is_empty() {
                let ip: Ipv6Addr = self.ip6.trim().parse().map_err(|_| format!("L'indirizzo IPv6 della rete {n} non è valido."))?;
                if ip.octets()[0] & 0xfe != 0xfc {
                    return Err(format!("L'indirizzo IPv6 della rete {n} deve essere privato, per esempio fd00::1."));
                }
                if !(8..=126).contains(&self.lunghezza6) {
                    return Err(format!("La lunghezza del prefisso IPv6 della rete {n} deve essere fra 8 e 126."));
                }
            }
        }
        if !self.dhcp || self.automatica {
            return Ok(());
        }
        // i testi sono quelli di VirtualBox
        let ip = |t: &str, che: &str| t.trim().parse::<Ipv4Addr>().map_err(|_| format!("La rete {n} non ha attualmente {che}."));
        let server = ip(&self.dhcp_ip, "un indirizzo server DHCP valido")?;
        lunghezza(&self.dhcp_maschera).ok_or_else(|| format!("La rete {n} non dispone attualmente di una maschera del server DHCP valida."))?;
        let da = ip(&self.dhcp_da, "un indirizzo inferiore del server DHCP valido")?;
        let a = ip(&self.dhcp_a, "un indirizzo superiore valido per il server DHCP")?;
        let m: Ipv4Addr = self.dhcp_maschera.trim().parse().map_err(|_| String::new())?;
        let computer: Ipv4Addr = self.ip.trim().parse().map_err(|_| String::new())?;
        if da > a {
            return Err(format!("Nella rete {n} il limite inferiore del server DHCP è più alto di quello superiore."));
        }
        if [server, da, a].iter().any(|x| !stessa_rete(*x, computer, m)) {
            return Err(format!("Gli indirizzi del server DHCP della rete {n} devono stare nella stessa rete della scheda ({}).", self.prefisso4()));
        }
        if server == computer {
            return Err(format!("Nella rete {n} il server DHCP deve avere un indirizzo diverso da quello della scheda."));
        }
        Ok(())
    }
}

/// Regole di inoltro delle porte, con i messaggi di VirtualBox. `con_ospite`:
/// l'indirizzo del guest è obbligatorio (reti con più macchine).
pub fn controlla_regole(regole: &[InoltroPorta], con_ospite: bool, v6: bool) -> Result<(), String> {
    let valido = |t: &str| t.trim().is_empty() || if v6 { t.trim().parse::<Ipv6Addr>().is_ok() } else { t.trim().parse::<Ipv4Addr>().is_ok() };
    let e = |t: &str| Err(format!("Le regole di inoltro delle porte attuali non sono valide. {t}"));
    for (i, r) in regole.iter().enumerate() {
        if r.porta_host == 0 || r.porta_ospite == 0 {
            return e("Nessun valore di porta dell'host o del guest può essere impostato a zero.");
        }
        if !valido(&r.ip_host) || !valido(&r.ip_ospite) {
            return e("Il valore dell'indirizzo dell'host o del guest deve essere corretto o vuoto.");
        }
        if con_ospite && r.ip_ospite.trim().is_empty() {
            return e("Nessun valore dell'indirizzo del guest dovrebbe essere vuoto.");
        }
        for x in &regole[..i] {
            if x.nome == r.nome {
                return e("I nomi delle regole devono essere univoci.");
            }
            let stesso_ip = x.ip_host.trim() == r.ip_host.trim() || x.ip_host.trim().is_empty() || r.ip_host.trim().is_empty();
            if x.porta_host == r.porta_host && x.protocollo == r.protocollo && stesso_ip {
                return e("Alcune regole hanno le stesse porte host e indirizzi IP in conflitto.");
            }
        }
    }
    Ok(())
}

/// Primo nome libero: NatNetwork, NatNetwork1, NatNetwork2…
pub fn nome_libero(base: &str, usati: &[String]) -> String {
    std::iter::once(base.to_string()).chain((1..).map(|n| format!("{base}{n}"))).find(|n| !usati.contains(n)).unwrap()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn indirizzi_della_rete_con_nat() {
        let mut r = ReteNat::default();
        assert!(r.controlla().is_ok());
        let d = r.dhcp4().unwrap();
        assert_eq!([d.server, d.da, d.a, d.router.unwrap()].map(|x| x.to_string()), ["10.0.2.3", "10.0.2.4", "10.0.2.254", "10.0.2.1"]);
        r.ipv4 = "172.20.5.9/16".into();
        assert_eq!(r.dhcp4().unwrap().a.to_string(), "172.20.255.254");
        for sbagliato in ["", "10.0.2.0", "10.0.2.0/30", "10.0.2.0/7", "10.0.2/24", "x/24"] {
            r.ipv4 = sbagliato.into();
            assert!(r.controlla().is_err(), "{sbagliato}");
        }
        r = ReteNat { ipv6: true, ..Default::default() };
        assert!(r.controlla().is_err());
        r.prefisso6 = r.prefisso6_predefinito();
        assert_eq!(r.prefisso6, "fd17:625c:f037:2::/64");
        assert!(r.controlla().is_ok());
        assert!(!r.stessi_indirizzi(&ReteNat::default()));
        assert!(r.stessi_indirizzi(&ReteNat { nome: "x".into(), dhcp: false, ..r.clone() }));
    }

    #[test]
    fn rete_solo_host() {
        let mut r = ReteSoloHost::nuova(3);
        assert_eq!((r.nome.as_str(), r.ip.as_str()), ("bisarca3", "192.168.59.1"));
        r.automatica = false;
        assert!(r.controlla().is_ok());
        let prova = |f: &dyn Fn(&mut ReteSoloHost)| {
            let mut x = r.clone();
            f(&mut x);
            x.controlla()
        };
        assert!(prova(&|x| x.ip = "8.8.8.8".into()).is_err());
        assert!(prova(&|x| x.ip = "192.168.59.0".into()).is_err());
        assert!(prova(&|x| x.maschera = "255.0.255.0".into()).is_err());
        assert!(prova(&|x| x.dhcp_da = "192.168.60.4".into()).is_err());
        assert!(prova(&|x| x.dhcp_a = "192.168.59.5".into()).is_err());
        assert!(prova(&|x| x.ip6 = "2001:db8::1".into()).is_err());
        assert!(prova(&|x| x.ip6 = "fd00::1".into()).is_ok());
        assert_eq!((lunghezza("255.255.240.0"), lunghezza("255.255.0.255")), (Some(20), None));
    }

    #[test]
    fn regole_di_inoltro() {
        let r = |nome: &str, host: &str, porta, ospite: &str| InoltroPorta { nome: nome.into(), protocollo: "TCP".into(), ip_host: host.into(), porta_host: porta, ip_ospite: ospite.into(), porta_ospite: 22 };
        assert!(controlla_regole(&[r("a", "", 1, "10.0.2.4"), r("b", "", 2, "10.0.2.4")], true, false).is_ok());
        assert!(controlla_regole(&[r("a", "127.0.0.1", 1, "10.0.2.4"), r("b", "", 1, "10.0.2.4")], true, false).is_err());
        assert!(controlla_regole(&[r("a", "127.0.0.1", 1, "10.0.2.4"), r("b", "127.0.0.2", 1, "10.0.2.4")], true, false).is_ok());
        assert!(controlla_regole(&[r("a", "", 1, "")], true, false).is_err());
        assert!(controlla_regole(&[r("a", "", 1, "")], false, false).is_ok());
        assert!(controlla_regole(&[r("a", "", 0, "10.0.2.4")], true, false).is_err());
        assert!(controlla_regole(&[r("a", "::1", 1, "fd17::4")], true, true).is_ok());
        assert!(controlla_regole(&[r("a", "::1", 1, "10.0.2.4")], true, true).is_err());
        assert_eq!(nome_libero("NatNetwork", &["NatNetwork".into(), "NatNetwork1".into()]), "NatNetwork2");
    }
}
