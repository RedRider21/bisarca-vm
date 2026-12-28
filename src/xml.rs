// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Lettore XML essenziale per i file OVF e .vbox: elementi, attributi e testo.
//! I prefissi degli spazi dei nomi si tolgono (`ovf:id` si legge `id`): ogni
//! programma ne sceglie di suoi. Niente DTD né entità definite dal documento,
//! così un file malevolo non può gonfiarsi o far leggere altri file.

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Nodo {
    pub nome: String,
    pub attributi: Vec<(String, String)>,
    pub figli: Vec<Nodo>,
    /// Testo dell'elemento, senza quello dei figli.
    pub testo: String,
}

/// Livelli annidati ammessi: un OVF ne ha una decina, un file .vbox due in più
/// per ogni istantanea.
const PROFONDITA: usize = 1024;

impl Nodo {
    pub fn attr(&self, nome: &str) -> Option<&str> {
        self.attributi.iter().find(|(n, _)| n == nome).map(|(_, v)| v.as_str())
    }
    /// Attributo booleano di VirtualBox ("true", "1"); None se manca.
    pub fn si(&self, nome: &str) -> Option<bool> {
        self.attr(nome).map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"))
    }
    pub fn numero<T: std::str::FromStr>(&self, nome: &str) -> Option<T> {
        self.attr(nome)?.trim().parse().ok()
    }
    pub fn figlio(&self, nome: &str) -> Option<&Nodo> {
        self.figli.iter().find(|f| f.nome == nome)
    }
    pub fn tutti<'a>(&'a self, nome: &'a str) -> impl Iterator<Item = &'a Nodo> {
        self.figli.iter().filter(move |f| f.nome == nome)
    }
    /// Testo del figlio con quel nome, senza spazi ai lati; None se vuoto.
    pub fn testo_di(&self, nome: &str) -> Option<&str> {
        self.figlio(nome).map(|f| f.testo.trim()).filter(|t| !t.is_empty())
    }
}

fn locale(nome: &str) -> String {
    nome.rsplit(':').next().unwrap_or(nome).to_string()
}

fn entita(s: &str) -> Result<String, String> {
    if !s.contains('&') {
        return Ok(s.to_string());
    }
    let mut r = String::with_capacity(s.len());
    let mut resto = s;
    while let Some(i) = resto.find('&') {
        r.push_str(&resto[..i]);
        resto = &resto[i + 1..];
        let f = resto.find(';').ok_or("entità non chiusa")?;
        let e = &resto[..f];
        match e {
            "lt" => r.push('<'),
            "gt" => r.push('>'),
            "amp" => r.push('&'),
            "quot" => r.push('"'),
            "apos" => r.push('\''),
            _ => {
                let n = match e.strip_prefix("#x").or_else(|| e.strip_prefix("#X")) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => e.strip_prefix('#').and_then(|d| d.parse().ok()),
                };
                r.push(n.and_then(char::from_u32).ok_or_else(|| format!("entità sconosciuta «&{e};»"))?);
            }
        }
        resto = &resto[f + 1..];
    }
    r.push_str(resto);
    Ok(r)
}

fn testo_da_byte(b: &[u8]) -> String {
    let sedici = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match b {
        [0xff, 0xfe, ..] => sedici(u16::from_le_bytes),
        [0xfe, 0xff, ..] => sedici(u16::from_be_bytes),
        _ => String::from_utf8_lossy(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b)).into_owned(),
    }
}

/// Legge il documento e ne restituisce la radice.
pub fn leggi(byte: &[u8]) -> Result<Nodo, String> {
    let tutto = testo_da_byte(byte);
    let mut s = tutto.as_str();
    // il primo della pila raccoglie la radice
    let mut pila: Vec<(String, Nodo)> = vec![(String::new(), Nodo::default())];
    let dopo = |s: &str, fine: &str| s.find(fine).map(|i| i + fine.len()).ok_or_else(|| "documento troncato".to_string());
    while let Some(i) = s.find('<') {
        let t = entita(&s[..i])?;
        pila.last_mut().unwrap().1.testo.push_str(&t);
        s = &s[i..];
        if s.starts_with("<!--") {
            s = &s[dopo(s, "-->")?..];
        } else if let Some(r) = s.strip_prefix("<![CDATA[") {
            let f = r.find("]]>").ok_or("documento troncato")?;
            pila.last_mut().unwrap().1.testo.push_str(&r[..f]);
            s = &r[f + 3..];
        } else if s.starts_with("<?") {
            s = &s[dopo(s, "?>")?..];
        } else if s.starts_with("<!") {
            return Err("il documento contiene una DTD, che non è ammessa".into());
        } else if let Some(r) = s.strip_prefix("</") {
            let f = r.find('>').ok_or("documento troncato")?;
            let (nome, nodo) = pila.pop().unwrap();
            if pila.is_empty() || nome != r[..f].trim() {
                return Err(format!("chiusura inattesa «{}»", r[..f].trim()));
            }
            pila.last_mut().unwrap().1.figli.push(nodo);
            s = &r[f + 1..];
        } else {
            let r = &s[1..];
            let fine_nome = r.find(|c: char| c.is_whitespace() || c == '>' || c == '/').ok_or("documento troncato")?;
            let nome = r[..fine_nome].to_string();
            let mut nodo = Nodo { nome: locale(&nome), ..Default::default() };
            let mut r = &r[fine_nome..];
            let vuoto = loop {
                r = r.trim_start();
                if let Some(x) = r.strip_prefix("/>") {
                    r = x;
                    break true;
                }
                if let Some(x) = r.strip_prefix('>') {
                    r = x;
                    break false;
                }
                let u = r.find('=').ok_or("attributo senza valore")?;
                let a = r[..u].trim();
                r = r[u + 1..].trim_start();
                let v = r.chars().next().filter(|c| matches!(c, '"' | '\'')).ok_or("attributo senza virgolette")?;
                let f = r[1..].find(v).ok_or("documento troncato")?;
                if !a.starts_with("xmlns") {
                    nodo.attributi.push((locale(a), entita(&r[1..1 + f])?));
                }
                r = &r[f + 2..];
            };
            s = r;
            if vuoto {
                pila.last_mut().unwrap().1.figli.push(nodo);
            } else if pila.len() > PROFONDITA {
                return Err("documento con troppi livelli".into());
            } else {
                pila.push((nome, nodo));
            }
        }
    }
    let mut radice = pila.pop().unwrap().1;
    if !pila.is_empty() {
        return Err("documento troncato".into());
    }
    if radice.figli.len() != 1 {
        return Err("non è un documento XML".into());
    }
    Ok(radice.figli.remove(0))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn legge_elementi_attributi_ed_entita() {
        let n = leggi(b"\xef\xbb\xbf<?xml version=\"1.0\"?><!-- x --><a:R xmlns:a='u' a:id='1 &lt; 2'>ci&#224;o<b v=\"&quot;\"/><b>due</b><![CDATA[<z>]]></a:R>").unwrap();
        assert_eq!((n.nome.as_str(), n.attr("id")), ("R", Some("1 < 2")));
        assert_eq!(n.testo, "ciào<z>");
        assert_eq!(n.tutti("b").count(), 2);
        assert_eq!(n.figli[0].attr("v"), Some("\""));
        assert_eq!(n.attributi.len(), 1);
        let sedici: Vec<u8> = [0xff, 0xfe].into_iter().chain("<à/>".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(leggi(&sedici).unwrap().nome, "à");
    }

    #[test]
    fn rifiuta_documenti_rotti_o_pericolosi() {
        let profondo = "<a>".repeat(100_000);
        for x in ["", "ciao", "<a>", "<a></b>", "</a>", "<a/><b/>", "<a b/>", "<a b=c/>", "<a>&x;</a>", "<a", "<!DOCTYPE a [<!ENTITY x SYSTEM 'file:///etc/passwd'>]><a>&x;</a>", &profondo] {
            assert!(leggi(x.as_bytes()).is_err(), "{}", &x[..x.len().min(40)]);
        }
    }
}
