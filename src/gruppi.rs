// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Gruppi di macchine dell'elenco del gestore, come in VirtualBox 7.2.
//!
//! Il gruppo di una macchina è un percorso ("/" = nessun gruppo, "/Lavoro",
//! "/Lavoro/Server"). Un gruppo esiste finché contiene almeno una macchina
//! (anche dentro un suo sottogruppo). Comportamento verificato sul programma
//! originale:
//! - a ogni livello prima i gruppi, poi le macchine;
//! - «Nuovo gruppo» crea sempre «Nuovo gruppo N» al primo livello, col primo N
//!   libero, già aperto;
//! - «Separa gruppo» porta sottogruppi e macchine nel gruppo che lo contiene;
//! - un gruppo mai visto parte chiuso.

use serde::{Deserialize, Serialize};

/// Ordine e stato (aperto/chiuso) dei gruppi, salvati nella configurazione.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GruppoSalvato {
    pub percorso: String,
    pub aperto: bool,
}

/// Una riga dell'elenco.
#[derive(Clone, Debug, PartialEq)]
pub enum Voce {
    Gruppo { percorso: String, livello: usize, aperto: bool, sottogruppi: usize, macchine: usize },
    /// Indice nell'elenco delle macchine.
    Macchina { indice: usize, livello: usize },
}

/// Forma canonica: "/" oppure "/a/b" senza barre doppie o finali.
pub fn normalizza(p: &str) -> String {
    let parti: Vec<&str> = p.split('/').map(str::trim).filter(|s| !s.is_empty()).collect();
    format!("/{}", parti.join("/"))
}

/// Nome mostrato (l'ultima parte del percorso).
pub fn nome(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// Gruppo che contiene `p` ("/" per un gruppo di primo livello).
pub fn genitore(p: &str) -> String {
    match p.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => p[..i].into(),
    }
}

/// `p` è `gruppo` stesso o sta al suo interno?
pub fn dentro(p: &str, gruppo: &str) -> bool {
    gruppo == "/" || p == gruppo || p.starts_with(&format!("{gruppo}/"))
}

/// Testo per la riga «Gruppi» dei Dettagli: il percorso senza la barra iniziale.
pub fn etichetta(p: &str) -> &str {
    p.trim_start_matches('/')
}

/// Tutti i gruppi esistenti (con quelli intermedi), nell'ordine dell'elenco.
pub fn tutti(gruppi_vm: &[String], salvati: &[GruppoSalvato]) -> Vec<String> {
    let mut out = Vec::new();
    visita("/", gruppi_vm, salvati, &mut |p| out.push(p.to_string()));
    out
}

/// Sottogruppi diretti di `padre`, nell'ordine salvato (i nuovi in coda, nell'ordine
/// delle macchine).
fn figli(padre: &str, gruppi_vm: &[String], salvati: &[GruppoSalvato]) -> Vec<String> {
    let mut esistenti: Vec<String> = Vec::new();
    for g in gruppi_vm {
        let g = normalizza(g);
        if g == "/" || !dentro(&g, padre) || g == padre {
            continue;
        }
        // il figlio diretto di `padre` sulla strada verso `g`
        let resto = if padre == "/" { &g[1..] } else { &g[padre.len() + 1..] };
        let primo = resto.split('/').next().unwrap_or(resto);
        let figlio = if padre == "/" { format!("/{primo}") } else { format!("{padre}/{primo}") };
        if !esistenti.contains(&figlio) {
            esistenti.push(figlio);
        }
    }
    let mut ordinati: Vec<String> = salvati.iter().map(|s| s.percorso.clone()).filter(|p| esistenti.contains(p)).collect();
    for e in esistenti {
        if !ordinati.contains(&e) {
            ordinati.push(e);
        }
    }
    ordinati
}

fn visita(padre: &str, gruppi_vm: &[String], salvati: &[GruppoSalvato], f: &mut dyn FnMut(&str)) {
    for g in figli(padre, gruppi_vm, salvati) {
        f(&g);
        visita(&g, gruppi_vm, salvati, f);
    }
}

fn aperto(p: &str, salvati: &[GruppoSalvato]) -> bool {
    salvati.iter().find(|s| s.percorso == p).map(|s| s.aperto).unwrap_or(false)
}

/// Le righe visibili dell'elenco (il contenuto dei gruppi chiusi non compare).
pub fn righe(gruppi_vm: &[String], salvati: &[GruppoSalvato]) -> Vec<Voce> {
    let mut out = Vec::new();
    aggiungi("/", 0, gruppi_vm, salvati, &mut out);
    out
}

fn aggiungi(padre: &str, livello: usize, gruppi_vm: &[String], salvati: &[GruppoSalvato], out: &mut Vec<Voce>) {
    for g in figli(padre, gruppi_vm, salvati) {
        let ap = aperto(&g, salvati);
        let sottogruppi = figli(&g, gruppi_vm, salvati).len();
        let macchine = gruppi_vm.iter().filter(|v| normalizza(v) == g).count();
        out.push(Voce::Gruppo { percorso: g.clone(), livello, aperto: ap, sottogruppi, macchine });
        if ap {
            aggiungi(&g, livello + 1, gruppi_vm, salvati, out);
        }
    }
    for (i, v) in gruppi_vm.iter().enumerate() {
        if normalizza(v) == padre {
            out.push(Voce::Macchina { indice: i, livello });
        }
    }
}

/// Indici delle macchine dentro `gruppo`, sottogruppi compresi, nell'ordine
/// dell'elenco.
pub fn macchine_in(gruppo: &str, gruppi_vm: &[String], salvati: &[GruppoSalvato]) -> Vec<usize> {
    let mut ordine = vec![gruppo.to_string()];
    visita(gruppo, gruppi_vm, salvati, &mut |p| ordine.push(p.to_string()));
    let mut out = Vec::new();
    for g in ordine {
        out.extend(gruppi_vm.iter().enumerate().filter(|(_, v)| normalizza(v) == g).map(|(i, _)| i));
    }
    out
}

/// Voci del sottomenu «Sposta nel gruppo» di una macchina: tutti i gruppi tranne
/// quello in cui si trova già.
pub fn destinazioni(attuale: &str, gruppi_vm: &[String], salvati: &[GruppoSalvato]) -> Vec<String> {
    let attuale = normalizza(attuale);
    tutti(gruppi_vm, salvati).into_iter().filter(|g| *g != attuale).collect()
}

/// «Nuovo gruppo N» al primo livello, col primo N libero.
pub fn nuovo_gruppo(gruppi_vm: &[String], salvati: &[GruppoSalvato]) -> String {
    let esistenti = figli("/", gruppi_vm, salvati);
    (1..).map(|n| format!("/Nuovo gruppo {n}")).find(|p| !esistenti.contains(p)).unwrap()
}

/// Ripulisce il nome scritto dall'utente: niente barre (separano i livelli) e
/// niente spazi ai lati. Vuoto = nome non valido.
pub fn nome_valido(testo: &str) -> Option<String> {
    let n = testo.replace('/', "").trim().to_string();
    (!n.is_empty()).then_some(n)
}

/// Nuovo percorso di `p` quando il gruppo `vecchio` diventa `nuovo`.
pub fn sostituisci(p: &str, vecchio: &str, nuovo: &str) -> String {
    let p = normalizza(p);
    if p == vecchio {
        nuovo.to_string()
    } else if let Some(resto) = p.strip_prefix(&format!("{vecchio}/")) {
        normalizza(&format!("{nuovo}/{resto}"))
    } else {
        p
    }
}

/// Percorso finale di `p` dopo «Separa gruppo» su `gruppo`: tutto quello che
/// c'era dentro sale di un livello.
pub fn dopo_separa(p: &str, gruppo: &str) -> String {
    sostituisci(p, gruppo, &genitore(gruppo))
}

/// Applica una rinomina o una separazione anche all'ordine e allo stato salvati.
/// Se due gruppi finiscono con lo stesso percorso si tiene il primo.
pub fn rinomina_salvati(salvati: &mut Vec<GruppoSalvato>, f: impl Fn(&str) -> String) {
    let mut visti: Vec<String> = Vec::new();
    salvati.retain_mut(|s| {
        s.percorso = f(&s.percorso);
        // un gruppo separato al primo livello diventa «/»: non è più un gruppo
        if s.percorso == "/" || visti.contains(&s.percorso) {
            false
        } else {
            visti.push(s.percorso.clone());
            true
        }
    });
}

/// Apre o chiude un gruppo (lo aggiunge in coda se non era salvato).
pub fn imposta_aperto(salvati: &mut Vec<GruppoSalvato>, percorso: &str, si: bool) {
    match salvati.iter_mut().find(|s| s.percorso == percorso) {
        Some(s) => s.aperto = si,
        None => salvati.push(GruppoSalvato { percorso: percorso.into(), aperto: si }),
    }
}

/// Riordina sul posto gli elementi scelti da `scelto` (gli altri restano dove
/// sono), in ordine alfabetico senza distinguere maiuscole e minuscole.
pub fn ordina_al_posto<T: Clone>(v: &mut [T], scelto: impl Fn(&T) -> bool, nome: impl Fn(&T) -> String) {
    let posti: Vec<usize> = (0..v.len()).filter(|&i| scelto(&v[i])).collect();
    let mut voci: Vec<T> = posti.iter().map(|&i| v[i].clone()).collect();
    voci.sort_by_cached_key(|x| nome(x).to_lowercase());
    for (p, x) in posti.into_iter().zip(voci) {
        v[p] = x;
    }
}

/// «Ordina» sui gruppi: mette in ordine alfabetico i sottogruppi diretti di
/// `padre` (come VirtualBox, non quelli più in basso).
pub fn ordina_gruppi(salvati: &mut Vec<GruppoSalvato>, padre: &str, gruppi_vm: &[String]) {
    let diretti = figli(padre, gruppi_vm, salvati);
    for f in &diretti {
        if !salvati.iter().any(|s| &s.percorso == f) {
            salvati.push(GruppoSalvato { percorso: f.clone(), aperto: false });
        }
    }
    ordina_al_posto(salvati, |s| diretti.contains(&s.percorso), |s| nome(&s.percorso).to_string());
}

/// Toglie dai salvati i gruppi che non esistono più (rimasti senza macchine).
pub fn pulisci(salvati: &mut Vec<GruppoSalvato>, gruppi_vm: &[String]) {
    let esistenti = tutti(gruppi_vm, salvati);
    salvati.retain(|s| esistenti.contains(&s.percorso));
}

#[cfg(test)]
mod test {
    use super::*;

    fn g(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn percorsi() {
        assert_eq!(normalizza(""), "/");
        assert_eq!(normalizza("//Lavoro//Server/"), "/Lavoro/Server");
        assert_eq!(nome("/Lavoro/Server"), "Server");
        assert_eq!(genitore("/Lavoro/Server"), "/Lavoro");
        assert_eq!(genitore("/Lavoro"), "/");
        assert!(dentro("/Lavoro/Server", "/Lavoro"));
        assert!(!dentro("/Lavoro2", "/Lavoro"));
        assert_eq!(etichetta("/Lavoro/Server"), "Lavoro/Server");
        assert_eq!(nome_valido(" a/b "), Some("ab".into()));
        assert_eq!(nome_valido(" / "), None);
    }

    #[test]
    fn elenco_come_virtualbox() {
        // Alfa, Beta in /Lavoro; Gamma in /Lavoro/Server; Delta fuori dai gruppi
        let vm = g(&["/Lavoro", "/Lavoro", "/Lavoro/Server", "/"]);
        // all'inizio i gruppi sono chiusi: si vede il gruppo, poi Delta
        assert_eq!(
            righe(&vm, &[]),
            vec![
                Voce::Gruppo { percorso: "/Lavoro".into(), livello: 0, aperto: false, sottogruppi: 1, macchine: 2 },
                Voce::Macchina { indice: 3, livello: 0 },
            ]
        );
        let mut s = Vec::new();
        imposta_aperto(&mut s, "/Lavoro", true);
        // aperto: prima il sottogruppo, poi le macchine
        assert_eq!(
            righe(&vm, &s),
            vec![
                Voce::Gruppo { percorso: "/Lavoro".into(), livello: 0, aperto: true, sottogruppi: 1, macchine: 2 },
                Voce::Gruppo { percorso: "/Lavoro/Server".into(), livello: 1, aperto: false, sottogruppi: 0, macchine: 1 },
                Voce::Macchina { indice: 0, livello: 1 },
                Voce::Macchina { indice: 1, livello: 1 },
                Voce::Macchina { indice: 3, livello: 0 },
            ]
        );
        assert_eq!(macchine_in("/Lavoro", &vm, &s), vec![0, 1, 2]);
        assert_eq!(macchine_in("/Lavoro/Server", &vm, &s), vec![2]);
        assert_eq!(tutti(&vm, &s), g(&["/Lavoro", "/Lavoro/Server"]));
        // il sottomenu di Alfa non propone il gruppo in cui sta già
        assert_eq!(destinazioni("/Lavoro", &vm, &s), g(&["/Lavoro/Server"]));
        assert_eq!(destinazioni("/", &vm, &s), g(&["/Lavoro", "/Lavoro/Server"]));
    }

    #[test]
    fn ordina_un_livello_solo() {
        // gruppi Zulu, Casa, Ape al primo livello; dentro Zulu il sottogruppo Ruby e Kilo
        let vm = g(&["/Zulu", "/Casa", "/Ape", "/Zulu/Ruby", "/Zulu/Kilo", "/"]);
        let mut s = Vec::new();
        ordina_gruppi(&mut s, "/", &vm);
        assert_eq!(tutti(&vm, &s), g(&["/Ape", "/Casa", "/Zulu", "/Zulu/Ruby", "/Zulu/Kilo"]));
        ordina_gruppi(&mut s, "/Zulu", &vm);
        assert_eq!(tutti(&vm, &s), g(&["/Ape", "/Casa", "/Zulu", "/Zulu/Kilo", "/Zulu/Ruby"]));
        // le macchine: solo quelle del livello scelto cambiano posto
        let mut m = vec![("Gamma", "/Zulu"), ("zeta", "/"), ("Alfa", "/Zulu"), ("beta", "/"), ("Beta", "/Zulu")];
        ordina_al_posto(&mut m, |x| x.1 == "/Zulu", |x| x.0.to_string());
        assert_eq!(m, vec![("Alfa", "/Zulu"), ("zeta", "/"), ("Beta", "/Zulu"), ("beta", "/"), ("Gamma", "/Zulu")]);
    }

    #[test]
    fn nuovo_rinomina_separa() {
        let mut vm = g(&["/Lavoro", "/Lavoro", "/Lavoro/Server", "/"]);
        let mut s = vec![GruppoSalvato { percorso: "/Lavoro".into(), aperto: true }];
        // Delta → Nuovo gruppo: al primo livello, aperto
        let nuovo = nuovo_gruppo(&vm, &s);
        assert_eq!(nuovo, "/Nuovo gruppo 1");
        vm[3] = nuovo.clone();
        imposta_aperto(&mut s, &nuovo, true);
        assert_eq!(nuovo_gruppo(&vm, &s), "/Nuovo gruppo 2");
        // rinomina in «Casa»
        for v in vm.iter_mut() {
            *v = sostituisci(v, "/Nuovo gruppo 1", "/Casa");
        }
        rinomina_salvati(&mut s, |p| sostituisci(p, "/Nuovo gruppo 1", "/Casa"));
        assert_eq!(vm[3], "/Casa");
        assert_eq!(s[1], GruppoSalvato { percorso: "/Casa".into(), aperto: true });
        // separa «Lavoro»: Alfa e Beta fuori dai gruppi, Server al primo livello
        for v in vm.iter_mut() {
            *v = dopo_separa(v, "/Lavoro");
        }
        rinomina_salvati(&mut s, |p| dopo_separa(p, "/Lavoro"));
        assert!(s.iter().all(|x| x.percorso != "/"));
        pulisci(&mut s, &vm);
        assert_eq!(vm, g(&["/", "/", "/Server", "/Casa"]));
        // «Lavoro» diventa «/» e sparisce dai salvati
        assert_eq!(s, vec![GruppoSalvato { percorso: "/Casa".into(), aperto: true }]);
        // Casa (salvato) prima di Server (nuovo, in coda)
        assert_eq!(tutti(&vm, &s), g(&["/Casa", "/Server"]));
    }
}
