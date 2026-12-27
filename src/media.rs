// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Strumento Supporti (il «Media» di VirtualBox) senza interfaccia: elenco dei
//! dischi fissi, ottici e floppy conosciuti, chi li usa e che cosa se ne può
//! fare. Le funzioni lunghe sono bloccanti: vanno chiamate fuori dal thread
//! grafico.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use crate::cifratura::{self, Chiavi};
use crate::config::{self, Globale, Supporto};
use crate::supporti;
use crate::vm::{StatoVm, TipoDispositivo, Vm};

pub const NORMALE: &str = "Normale";
/// La macchina scrive su un differenziale che si azzera a ogni accensione.
pub const INVARIABILE: &str = "Invariabile";
/// Resta fuori dalle istantanee.
pub const WRITETHROUGH: &str = "Writethrough";
/// Come Writethrough, e più macchine accese lo usano insieme.
pub const CONDIVISIBILE: &str = "Condivisibile";
/// Ogni macchina ha il suo differenziale.
pub const MULTIPLO: &str = "Collegamento multiplo";
pub const TIPI: [&str; 5] = [NORMALE, INVARIABILE, WRITETHROUGH, CONDIVISIBILE, MULTIPLO];

#[cfg(test)]
thread_local! {
    pub static TIPI_DI_PROVA: std::cell::RefCell<std::collections::HashMap<String, String>> = Default::default();
}

/// Tipo di un disco secondo il registro. Le basi dei cloni collegati hanno un
/// segno loro («Immutabile»), ma per l'utente sono dischi normali.
pub fn tipo(disco: &str) -> String {
    #[cfg(test)]
    let t = TIPI_DI_PROVA.with(|m| m.borrow().get(disco).cloned());
    #[cfg(not(test))]
    let t = Globale::carica().supporto(disco).map(|s| s.tipo.clone());
    mostrato(t.as_deref().unwrap_or(NORMALE)).into()
}

pub fn mostrato(tipo: &str) -> &str {
    TIPI.iter().find(|t| **t == tipo).copied().unwrap_or(NORMALE)
}

/// Dischi che le istantanee non toccano.
pub fn separato(tipo: &str) -> bool {
    matches!(tipo, WRITETHROUGH | CONDIVISIBILE)
}

/// Una macchina che usa un supporto.
#[derive(Clone, Debug)]
pub struct Uso {
    pub percorso: PathBuf,
    pub nome: String,
    /// Collegato adesso, non solo in un'istantanea.
    pub adesso: bool,
    pub istantanee: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Voce {
    pub s: Supporto,
    pub genere: TipoDispositivo,
    /// Spazio occupato; `None` se il file non c'è più.
    pub effettiva: Option<u64>,
    pub usi: Vec<Uso>,
    /// Il disco di cui è un differenziale.
    pub base: Option<PathBuf>,
    pub cifrato: bool,
}

/// Pulsanti attivi per un supporto, come nell'originale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Puo {
    pub copia: bool,
    pub sposta: bool,
    pub rimuovi: bool,
    pub rilascia: bool,
    pub modifica: bool,
}

fn genere_da_file(p: &Path, formato: &str, byte: u64) -> TipoDispositivo {
    let est = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match est.as_str() {
        "iso" | "dmg" | "cdr" => TipoDispositivo::LettoreOttico,
        "ima" | "flp" | "dsk" | "vfd" => TipoDispositivo::LettoreFloppy,
        _ if formato == "ISO" => TipoDispositivo::LettoreOttico,
        _ if formato == "RAW" && byte > 0 && byte <= 2880 * 1024 => TipoDispositivo::LettoreFloppy,
        _ => TipoDispositivo::DiscoFisso,
    }
}

/// Spazio occupato davvero sul disco del computer.
fn occupato(p: &Path) -> Option<u64> {
    let mut tot = 0;
    for f in parti(p) {
        let m = fs::metadata(&f).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            tot += (m.blocks() * 512).min(m.len().next_multiple_of(4096));
        }
        #[cfg(not(unix))]
        {
            tot += m.len();
        }
    }
    Some(tot)
}

/// Il file del disco e, per un VMDK a pezzi, anche i pezzi.
pub fn parti(p: &Path) -> Vec<PathBuf> {
    let mut v = vec![p.to_path_buf()];
    if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("vmdk")) || fs::metadata(p).map_or(true, |m| m.len() > 1 << 20) {
        return v; // un descrittore è un testo di pochi KB
    }
    let testo = fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    if testo.starts_with("# Disk DescriptorFile") {
        let dir = p.parent().unwrap_or(Path::new(""));
        for r in testo.lines().filter(|r| r.starts_with("RW ") || r.starts_with("RDONLY ")) {
            let nome = r.split('"').nth(1).unwrap_or_default();
            // solo un nome nella stessa cartella: il file può venire da altri
            if !nome.is_empty() && Path::new(nome).components().count() == 1 && Path::new(nome).file_name().is_some() {
                v.push(dir.join(nome));
            }
        }
    }
    v
}

fn collegati(vm: &Vm) -> Vec<(String, TipoDispositivo)> {
    vm.archiviazione
        .iter()
        .flat_map(|c| &c.dispositivi)
        .filter_map(|d| Some((d.supporto.clone().filter(|s| !s.is_empty() && crate::vm::unita_host(s).is_none())?, d.tipo)))
        .collect()
}

pub fn usi(macchine: &[(PathBuf, Vm)], disco: &Path) -> Vec<Uso> {
    let usa = |v: &Vm| collegati(v).iter().any(|(s, _)| Path::new(s) == disco);
    let mut out = Vec::new();
    for (p, vm) in macchine {
        let adesso = usa(vm);
        let istantanee: Vec<String> =
            vm.istantanee.iter().flat_map(|r| r.tutte()).filter(|i| i.macchina.as_deref().is_some_and(usa)).map(|i| i.nome.clone()).collect();
        if adesso || !istantanee.is_empty() {
            out.push(Uso { percorso: p.clone(), nome: vm.nome.clone(), adesso, istantanee });
        }
    }
    out
}

/// Aggiunge al registro i supporti collegati alle macchine e le loro basi.
/// Vero se ha aggiunto qualcosa.
pub fn completa(g: &mut Globale, macchine: &[(PathBuf, Vm)]) -> bool {
    let mut nuovi = false;
    for vm in macchine.iter().flat_map(|(_, v)| v.tutte()) {
        for (s, genere) in collegati(vm) {
            let tutti = if genere == TipoDispositivo::DiscoFisso { supporti::strati(&s) } else { vec![s] };
            for f in tutti {
                match g.supporti.iter_mut().find(|x| x.percorso == Path::new(&f)) {
                    Some(x) if x.genere.is_some() => {}
                    // una stessa immagine può stare in un lettore e in un disco: vale il primo
                    Some(x) => {
                        x.genere = Some(genere);
                        nuovi = true;
                    }
                    None => {
                        aggiungi(g, Path::new(&f), Some(genere));
                        nuovi = true;
                    }
                }
            }
        }
    }
    nuovi
}

/// Mette un file nell'elenco dei supporti; se c'è già non cambia niente.
pub fn aggiungi(g: &mut Globale, p: &Path, genere: Option<TipoDispositivo>) {
    if g.supporti.iter().any(|s| s.percorso == p) {
        return;
    }
    let i = supporti::info(p);
    let mut s = Supporto::nuovo(p, &i.formato, i.dimensione_virtuale);
    let genere = genere.unwrap_or_else(|| genere_da_file(p, &i.formato, i.dimensione_virtuale));
    if genere == TipoDispositivo::LettoreOttico {
        s.formato = "ISO".into();
    }
    s.genere = Some(genere);
    g.supporti.push(s);
}

pub fn elenco(g: &Globale, macchine: &[(PathBuf, Vm)]) -> Vec<Voce> {
    g.supporti
        .iter()
        .map(|s| {
            let genere = s.genere.unwrap_or_else(|| genere_da_file(&s.percorso, &s.formato, s.dimensione_virtuale));
            let disco = genere == TipoDispositivo::DiscoFisso;
            Voce {
                genere,
                effettiva: occupato(&s.percorso),
                usi: usi(macchine, &s.percorso),
                base: disco.then(|| supporti::base(&s.percorso)).flatten(),
                cifrato: disco && supporti::strati(&s.percorso.to_string_lossy()).iter().any(|x| cifratura::cifrato(Path::new(x))),
                s: s.clone(),
            }
        })
        .collect()
}

pub fn puo(voci: &[Voce], v: &Voce) -> Puo {
    let c_e = v.effettiva.is_some();
    let figli = voci.iter().any(|x| x.base.as_ref() == Some(&v.s.percorso));
    Puo {
        copia: c_e,
        sposta: c_e,
        rimuovi: v.usi.is_empty() && !figli,
        rilascia: v.usi.iter().any(|u| u.adesso),
        modifica: v.s.iso.is_some(),
    }
}

/// «Collegato a»: «Debian (Prima, Seconda), Windows».
pub fn collegato_a(usi: &[Uso]) -> String {
    let uno = |u: &Uso| if u.istantanee.is_empty() { u.nome.clone() } else { format!("{} ({})", u.nome, u.istantanee.join(", ")) };
    usi.iter().map(uno).collect::<Vec<_>>().join(", ")
}

/// «Archiviazione differenziale allocata dinamicamente».
pub fn dettagli_archiviazione(v: &Voce) -> String {
    let fissa = supporti::info(&v.s.percorso).allocazione.is_some_and(|a| a == "Dimensione fissa");
    let come = if fissa { "a dimensione fissa" } else { "allocata dinamicamente" };
    format!("Archiviazione {}{come}", if v.base.is_some() { "differenziale " } else { "" })
}

/// Tutti i dischi conosciuti che hanno `disco` come base.
fn figli_di(g: &Globale, macchine: &[(PathBuf, Vm)], disco: &Path) -> Vec<PathBuf> {
    let mut tutti: Vec<PathBuf> = g.supporti.iter().map(|s| s.percorso.clone()).collect();
    tutti.extend(macchine.iter().flat_map(|(_, v)| v.tutte()).flat_map(cifratura::dischi).flat_map(|d| supporti::strati(&d)).map(PathBuf::from));
    tutti.sort();
    tutti.dedup();
    tutti.retain(|f| supporti::base(f).as_deref() == Some(disco));
    tutti
}

/// Il disco o uno che ne dipende è di una macchina non spenta: non si tocca.
fn libero(macchine: &[(PathBuf, Vm)], disco: &Path, anche_salvata: bool) -> Result<(), String> {
    for (_, vm) in macchine {
        let salvata = vm.stato == StatoVm::Salvata;
        if matches!(vm.stato, StatoVm::Spenta | StatoVm::Interrotta | StatoVm::Inaccessibile) || (salvata && !anche_salvata) {
            continue;
        }
        let suoi = collegati(vm).into_iter().flat_map(|(s, t)| if t == TipoDispositivo::DiscoFisso { supporti::strati(&s) } else { vec![s] });
        if suoi.into_iter().any(|s| Path::new(&s) == disco) {
            return Err(if salvata {
                format!("La macchina «{}» ha uno stato salvato che usa questo supporto: avviala e spegnila, oppure scarta lo stato.", vm.nome)
            } else {
                format!("La macchina «{}» è accesa e usa questo supporto: spegnila prima.", vm.nome)
            });
        }
    }
    Ok(())
}

fn errore(p: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", p.display())
}

/// Copia un file seguendone l'avanzamento: basta per i dischi ottici e floppy.
pub fn copia_file(da: &Path, a: &Path, av: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
    use std::io::{Read, Write};
    let copia = || -> Result<(), String> {
        let mut f = fs::File::open(da).map_err(errore(da))?;
        let tutti = f.metadata().map_err(errore(da))?.len().max(1);
        // mai sopra un file che c'è già
        let mut out = fs::OpenOptions::new().write(true).create_new(true).open(a).map_err(errore(a))?;
        let (mut buf, mut fatti) = (vec![0u8; 4 << 20], 0u64);
        loop {
            if annulla.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("Operazione annullata.".into());
            }
            let n = f.read(&mut buf).map_err(errore(da))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(errore(a))?;
            fatti += n as u64;
            av(fatti as f64 / tutti as f64);
        }
        out.sync_all().map_err(errore(a))
    };
    let c_era = a.exists();
    copia().inspect_err(|_| {
        if !c_era {
            let _ = fs::remove_file(a);
        }
    })
}

/// Che cosa creare: formato di qemu-img, dimensione, tutto subito, a pezzi da 2 GB.
#[derive(Clone, Debug)]
pub struct Nuovo {
    pub percorso: PathBuf,
    pub formato: String,
    pub byte: u64,
    pub prealloca: bool,
    pub dividi: bool,
}

/// Copia un disco fisso, con le sue basi, in un file che non dipende da
/// nessuno. Un disco cifrato resta cifrato, con la stessa password.
pub fn copia_disco(macchine: &[(PathBuf, Vm)], da: &Path, n: &Nuovo, chiavi: &Chiavi, av: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
    // la base di una macchina accesa è ferma e si può leggere, il suo disco no
    for (_, vm) in macchine.iter().filter(|(_, v)| matches!(v.stato, StatoVm::InEsecuzione | StatoVm::InPausa)) {
        if cifratura::dischi(vm).iter().any(|d| Path::new(d) == da) {
            return Err(format!("La macchina «{}» sta scrivendo su questo disco: spegnila prima di copiarlo.", vm.nome));
        }
    }
    if n.percorso.exists() {
        return Err(format!("Il file {} esiste già.", n.percorso.display()));
    }
    let origine = da.to_string_lossy().into_owned();
    let virtuale = supporti::info(da).dimensione_virtuale;
    if n.byte < virtuale {
        return Err("La copia non può essere più piccola del disco originale.".into());
    }
    let via = |_: &String| elimina_file(&n.percorso);
    if let Some((strato, bit)) = cifratura::modello(&origine) {
        if n.formato != "qcow2" {
            return Err("Il disco è cifrato: la sua copia può essere solo in formato QCOW2.".into());
        }
        let pw = chiavi.get(&strato).ok_or_else(|| format!("Manca la password del disco «{strato}»."))?;
        cifratura::unisci(&origine, &n.percorso, chiavi, pw, bit, av)?;
        if n.byte > virtuale {
            let c = Chiavi::from([(n.percorso.to_string_lossy().into_owned(), pw.clone())]);
            cifratura::ridimensiona(&n.percorso.to_string_lossy(), n.byte, &c).inspect_err(via)?;
        }
        return Ok(());
    }
    supporti::crea_disco(&n.percorso, &n.formato, n.byte, n.prealloca, n.dividi).inspect_err(via)?;
    let mut c = Command::new(supporti::qemu_img());
    c.args(["convert", "-p", "-U", "-n", "--target-is-zero", "-f", &supporti::formato_qemu(da), "-O", &n.formato]).arg(da).arg(&n.percorso);
    crate::clonazione::con_avanzamento(c, av, Some(annulla)).inspect_err(via)
}

fn elimina_file(p: &Path) {
    for f in parti(p) {
        let _ = fs::remove_file(f);
    }
}

/// Sposta il file di un supporto; poi le macchine, le istantanee, i dischi
/// differenziali e il registro lo cercano nel posto nuovo.
pub fn sposta(g: &mut Globale, macchine: &[(PathBuf, Vm)], da: &Path, a: &Path, av: &dyn Fn(f64)) -> Result<(), String> {
    if a.exists() {
        return Err(format!("Il file {} esiste già.", a.display()));
    }
    libero(macchine, da, true)?;
    let mut mosse: Vec<(PathBuf, PathBuf)> = Vec::new();
    let dir = a.parent().ok_or("Percorso non valido.")?;
    fs::create_dir_all(dir).map_err(errore(dir))?;
    for f in parti(da) {
        let n = if f == da { a.to_path_buf() } else { dir.join(f.file_name().unwrap_or_default()) };
        if n != f {
            if n.exists() {
                return Err(format!("Il file {} esiste già.", n.display()));
            }
            mosse.push((f, n));
        }
    }
    let base = supporti::base(da);
    let figli = figli_di(g, macchine, da);
    let formato = supporti::formato_qemu(da);

    // prima tutte le copie o i nuovi nomi, poi il resto: fin qui si torna indietro
    let mut copiati = Vec::new();
    let mut rinominati: Vec<(PathBuf, PathBuf)> = Vec::new();
    let annulla = AtomicBool::new(false);
    let indietro = |copiati: &[PathBuf], rinominati: &[(PathBuf, PathBuf)]| {
        copiati.iter().for_each(|c| drop(fs::remove_file(c)));
        rinominati.iter().for_each(|(f, n)| drop(fs::rename(n, f)));
    };
    for (k, (f, n)) in mosse.iter().enumerate() {
        if fs::rename(f, n).is_ok() {
            rinominati.push((f.clone(), n.clone()));
            continue;
        }
        // un altro disco del computer
        let r = copia_file(f, n, &|x| av((k as f64 + x) / mosse.len() as f64), &annulla).and_then(|_| {
            fs::metadata(f).and_then(|m| fs::set_permissions(n, m.permissions())).map_err(errore(n))
        });
        if let Err(e) = r {
            indietro(&copiati, &rinominati);
            return Err(e);
        }
        copiati.push(n.clone());
    }
    // una base con percorso relativo si cercherebbe nella cartella sbagliata
    if let Some(b) = base.filter(|b| supporti::base(a).as_ref() != Some(b)) {
        if let Err(e) = supporti::cambia_percorso_base(a, &b) {
            indietro(&copiati, &rinominati);
            return Err(e);
        }
    }
    let mut errori = Vec::new();
    for f in &figli {
        if let Err(e) = crate::spostamento::rebase(f, a, &formato) {
            errori.push(format!("{}: {e}", f.display()));
        }
    }
    let vecchio = da.to_string_lossy();
    for (p, _) in macchine {
        // si rilegge: può essere cambiata
        let Ok(mut vm) = config::carica_vm(p) else { continue };
        let mut cambiata = false;
        vm.per_ogni(&mut |v| {
            for d in v.archiviazione.iter_mut().flat_map(|c| &mut c.dispositivi).filter(|d| d.supporto.as_deref() == Some(&*vecchio)) {
                d.supporto = Some(a.to_string_lossy().into_owned());
                cambiata = true;
            }
        });
        if cambiata {
            if let Err(e) = config::salva_vm(&vm, p) {
                errori.push(format!("{}: {e}", p.display()));
            }
        }
    }
    g.supporti.iter_mut().filter(|s| s.percorso == da).for_each(|s| s.percorso = a.to_path_buf());
    if errori.is_empty() {
        for (f, n) in &mosse {
            if copiati.contains(n) {
                let _ = fs::remove_file(f);
            }
        }
        av(1.0);
        Ok(())
    } else {
        // con una copia il file vecchio resta: chi non si è aggiornato lo trova
        Err(format!("Il supporto è nella nuova posizione, ma non tutto si è potuto aggiornare:\n{}", errori.join("\n")))
    }
}

/// Toglie un supporto dall'elenco e, se richiesto, anche il file.
pub fn rimuovi(g: &mut Globale, macchine: &[(PathBuf, Vm)], p: &Path, file: bool) -> Result<(), String> {
    if let Some(u) = usi(macchine, p).first() {
        return Err(format!("Il supporto è collegato alla macchina «{}».", u.nome));
    }
    if let Some(f) = figli_di(g, macchine, p).first() {
        return Err(format!("Il disco «{}» dipende da questo.", f.display()));
    }
    if file {
        for f in parti(p) {
            match fs::remove_file(&f) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", f.display())),
                _ => {}
            }
        }
    }
    g.supporti.retain(|s| s.percorso != p);
    Ok(())
}

/// Scollega un supporto da tutte le macchine che lo usano adesso: un disco
/// fisso si toglie dal controller, un disco ottico o floppy esce dal lettore.
pub fn rilascia(macchine: &[(PathBuf, Vm)], p: &Path) -> Result<(), String> {
    libero(macchine, p, true)?;
    for u in usi(macchine, p).iter().filter(|u| u.adesso) {
        let mut vm = config::carica_vm(&u.percorso).map_err(|e| e.to_string())?;
        let suo = |s: &Option<String>| s.as_deref().is_some_and(|s| Path::new(s) == p);
        for c in &mut vm.archiviazione {
            c.dispositivi.retain(|d| d.tipo != TipoDispositivo::DiscoFisso || !suo(&d.supporto));
            c.dispositivi.iter_mut().filter(|d| suo(&d.supporto)).for_each(|d| d.supporto = None);
        }
        config::salva_vm(&vm, &u.percorso).map_err(errore(&u.percorso))?;
    }
    Ok(())
}

/// Cambia il tipo di un disco fisso, se le macchine che lo usano lo permettono.
pub fn cambia_tipo(g: &mut Globale, macchine: &[(PathBuf, Vm)], p: &Path, nuovo: &str) -> Result<(), String> {
    let attuale = g.supporto(&p.to_string_lossy()).map(|s| mostrato(&s.tipo).to_string()).ok_or("Il disco non è nell'elenco.")?;
    if attuale == nuovo {
        return Ok(());
    }
    if supporti::base(p).is_some() {
        return Err("Un disco differenziale può essere solo di tipo Normale.".into());
    }
    if !figli_di(g, macchine, p).is_empty() {
        return Err("Da questo disco ne dipendono altri: il tipo non si può cambiare.".into());
    }
    libero(macchine, p, true)?;
    let u = usi(macchine, p);
    if u.len() > 1 {
        return Err(format!("Il disco è collegato a più macchine ({}): rilascialo prima di cambiarne il tipo.", collegato_a(&u)));
    }
    if u.iter().any(|u| !u.istantanee.is_empty()) {
        return Err("Il disco fa parte di un'istantanea: il tipo non si può cambiare.".into());
    }
    if nuovo == CONDIVISIBILE {
        let i = supporti::info(p);
        // due QEMU che scrivono lo stesso QCOW2 ne rovinano gli indici
        if i.formato != "RAW" {
            return Err(format!("Un disco condivisibile deve essere in formato RAW, questo è {}: con gli altri formati due macchine accese insieme lo rovinerebbero. Fanne una copia RAW con «Copia» e rendi condivisibile quella.", i.formato));
        }
    }
    g.supporti.iter_mut().filter(|s| s.percorso == p).for_each(|s| s.tipo = nuovo.into());
    Ok(())
}

/// Ingrandisce un disco. QCOW2 e RAW crescono sul posto; per VDI, VHD e VMDK,
/// che qemu-img non sa ingrandire, si fa una copia più grande che poi prende
/// il posto del disco.
pub fn ridimensiona(g: &mut Globale, macchine: &[(PathBuf, Vm)], p: &Path, byte: u64, chiavi: &Chiavi, av: &dyn Fn(f64), annulla: &AtomicBool) -> Result<(), String> {
    let i = supporti::info(p);
    if byte < i.dimensione_virtuale {
        return Err("Un disco si può solo ingrandire: rimpicciolirlo taglierebbe i dati in fondo.".into());
    }
    if !figli_di(g, macchine, p).is_empty() {
        return Err("Da questo disco ne dipendono altri (istantanee o cloni collegati): ingrandisci quello in uso, non la sua base.".into());
    }
    libero(macchine, p, true)?;
    let u = usi(macchine, p);
    if u.iter().any(|u| !u.istantanee.is_empty()) {
        return Err("Il disco fa parte di un'istantanea: la dimensione non si può cambiare.".into());
    }
    let formato = supporti::formato_qemu(p);
    let disco = p.to_string_lossy().into_owned();
    if cifratura::modello(&disco).is_some() {
        cifratura::ridimensiona(&disco, byte, chiavi)?;
    } else if formato == "qcow2" || formato == "raw" {
        let o = Command::new(supporti::qemu_img()).args(["resize", "-q", "-f", &formato]).arg(p).arg(byte.to_string()).output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).trim().into());
        }
    } else {
        let dir = p.parent().unwrap_or(Path::new("."));
        if let Some(l) = cifratura::spazio_libero(dir).filter(|l| *l < i.dimensione_effettiva) {
            return Err(format!("Per ingrandire un disco {} serve lo spazio di una copia ({} MB): sono liberi {} MB.", i.formato, i.dimensione_effettiva >> 20, l >> 20));
        }
        // stessa estensione, così un VMDK resta riconoscibile
        let est = p.extension().unwrap_or_default().to_string_lossy();
        let provvisorio = p.with_extension(format!("grande.{est}"));
        let n = Nuovo { percorso: provvisorio.clone(), formato, byte, prealloca: i.allocazione.as_deref() == Some("Dimensione fissa"), dividi: false };
        copia_disco(&[], p, &n, chiavi, av, annulla)?;
        // un VMDK fisso ha un pezzo a parte: il nuovo nome sta scritto dentro
        let mut vecchi = parti(p);
        vecchi.retain(|f| f != p);
        fs::rename(&provvisorio, p).map_err(errore(p))?;
        vecchi.iter().filter(|f| !parti(p).contains(f)).for_each(|f| drop(fs::remove_file(f)));
    }
    let nuova = supporti::info(p).dimensione_virtuale;
    g.supporti.iter_mut().filter(|s| s.percorso == p).for_each(|s| s.dimensione_virtuale = nuova);
    Ok(())
}

/// Floppy che VirtualBox sa creare: (nome, KB).
pub const FLOPPY: [(&str, u32); 5] = [("2.88M", 2880), ("1.44M", 1440), ("1.2M", 1200), ("720K", 720), ("360K", 360)];

/// Crea un'immagine di floppy vuota, se richiesto già formattata FAT12.
pub fn crea_floppy(p: &Path, kb: u32, fat12: bool) -> Result<(), String> {
    use std::io::Write;
    let mut b = vec![0u8; kb as usize * 1024];
    if fat12 {
        // settori per gruppo, voci della radice, tipo, settori per FAT e per traccia
        let (gruppo, voci, tipo, fat, traccia): (u8, u16, u8, u16, u16) = match kb {
            2880 => (2, 240, 0xf0, 9, 36),
            1440 => (1, 224, 0xf0, 9, 18),
            1200 => (1, 224, 0xf9, 7, 15),
            720 => (2, 112, 0xf9, 3, 9),
            360 => (2, 112, 0xfd, 2, 9),
            _ => return Err("Dimensione del floppy non valida.".into()),
        };
        b[..3].copy_from_slice(&[0xeb, 0x3c, 0x90]);
        b[3..11].copy_from_slice(b"BISARCA ");
        b[11..13].copy_from_slice(&512u16.to_le_bytes());
        b[13] = gruppo;
        b[14] = 1; // settori riservati
        b[16] = 2; // copie della FAT
        b[17..19].copy_from_slice(&voci.to_le_bytes());
        b[19..21].copy_from_slice(&((kb * 2) as u16).to_le_bytes());
        b[21] = tipo;
        b[22..24].copy_from_slice(&fat.to_le_bytes());
        b[24..26].copy_from_slice(&traccia.to_le_bytes());
        b[26] = 2; // facce
        b[38] = 0x29;
        let numero = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(1);
        b[39..43].copy_from_slice(&numero.to_le_bytes());
        b[43..54].copy_from_slice(b"NO NAME    ");
        b[54..62].copy_from_slice(b"FAT12   ");
        // non è un floppy di avvio: chi ci prova lo dice e aspetta un tasto
        let testo = b"Questo floppy non contiene un sistema operativo.\r\nToglilo e premi un tasto.\r\n\0";
        let codice = [0x31, 0xc0, 0x8e, 0xd8, 0xbe, 0x5c, 0x7c, 0xac, 0x84, 0xc0, 0x74, 0x06, 0xb4, 0x0e, 0xcd, 0x10, 0xeb, 0xf5, 0x98, 0xcd, 0x16, 0xcd, 0x19];
        b[62..62 + codice.len()].copy_from_slice(&codice);
        b[0x5c..0x5c + testo.len()].copy_from_slice(testo);
        b[510..512].copy_from_slice(&[0x55, 0xaa]);
        for copia in 0..2usize {
            let da = 512 * (1 + copia * fat as usize);
            b[da..da + 3].copy_from_slice(&[tipo, 0xff, 0xff]);
        }
    }
    let mut f = fs::OpenOptions::new().write(true).create_new(true).open(p).map_err(errore(p))?;
    f.write_all(&b).map_err(errore(p))
}

/// Un nome libero nella cartella: «Nuovo disco.qcow2», «Nuovo disco 2.qcow2»…
pub fn nome_libero(cartella: &Path, nome: &str, est: &str) -> PathBuf {
    let con = |n: String| cartella.join(if est.is_empty() { n } else { format!("{n}.{est}") });
    (1..).map(|k| con(if k == 1 { nome.into() } else { format!("{nome} {k}") })).find(|p| !p.exists()).unwrap()
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::vm::{Collegamento, Controller, TipoBus};

    fn cartella(nome: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bisarca-media-{nome}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn collega(vm: &mut Vm, porta: u32, tipo: TipoDispositivo, p: &Path) {
        if vm.archiviazione.is_empty() {
            vm.archiviazione.push(Controller { nome: "SATA".into(), bus: TipoBus::Sata, modello: "AHCI".into(), porte: 4, cache_host: false, dispositivi: vec![] });
        }
        vm.archiviazione[0].dispositivi.push(Collegamento {
            porta,
            dispositivo: 0,
            tipo,
            supporto: Some(p.to_string_lossy().into_owned()),
            ssd: false,
            collegabile_a_caldo: false,
            live_cd: false,
            passthrough: false,
        });
    }

    fn macchina(dir: &Path, nome: &str, disco: &Path) -> (PathBuf, Vm) {
        let mut vm = Vm { uuid: gtk::glib::uuid_string_random().to_string(), nome: nome.into(), ..Default::default() };
        collega(&mut vm, 0, TipoDispositivo::DiscoFisso, disco);
        let p = dir.join(format!("{nome}.bvm"));
        config::salva_vm(&vm, &p).unwrap();
        (p, vm)
    }

    fn scrivi(disco: &Path, formato: &str, byte: u8) {
        let o = Command::new("qemu-io").args(["-f", formato, "-c", &format!("write -P {byte} 1M 64k")]).arg(disco).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }

    fn legge(disco: &Path, formato: &str, byte: u8) -> bool {
        let o = Command::new("qemu-io").args(["-r", "-f", formato, "-c", &format!("read -P {byte} 1M 64k")]).arg(disco).output().unwrap();
        o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("failed")
    }

    const NO: AtomicBool = AtomicBool::new(false);

    #[test]
    fn elenco_uso_e_pulsanti() {
        let d = cartella("elenco");
        let (base, figlio, solo) = (d.join("base.qcow2"), d.join("figlio.qcow2"), d.join("solo.qcow2"));
        supporti::crea_disco(&base, "qcow2", 64 << 20, false, false).unwrap();
        supporti::crea_disco(&solo, "qcow2", 64 << 20, false, false).unwrap();
        crate::istantanee::crea_differenziale(&base.to_string_lossy(), "qcow2", &figlio, &Chiavi::new()).unwrap();
        let mut m = macchina(&d, "A", &figlio);
        collega(&mut m.1, 1, TipoDispositivo::LettoreOttico, &d.join("manca.iso"));
        let mut g = Globale::default();
        aggiungi(&mut g, &solo, None);
        assert!(completa(&mut g, std::slice::from_ref(&m)));
        assert!(!completa(&mut g, std::slice::from_ref(&m)), "la seconda volta non c'è niente di nuovo");
        let v = elenco(&g, std::slice::from_ref(&m));
        assert_eq!(v.len(), 4);
        let di = |p: &Path| v.iter().find(|x| x.s.percorso == p).unwrap();
        assert_eq!(di(&figlio).base.as_deref(), Some(base.as_path()));
        assert_eq!(collegato_a(&di(&figlio).usi), "A");
        assert_eq!(puo(&v, di(&figlio)), Puo { copia: true, sposta: true, rilascia: true, ..Default::default() });
        assert_eq!(puo(&v, di(&base)), Puo { copia: true, sposta: true, ..Default::default() });
        assert_eq!(puo(&v, di(&solo)), Puo { copia: true, sposta: true, rimuovi: true, ..Default::default() });
        let iso = di(&d.join("manca.iso"));
        assert_eq!((iso.genere, iso.effettiva), (TipoDispositivo::LettoreOttico, None));
        assert_eq!(dettagli_archiviazione(di(&figlio)), "Archiviazione differenziale allocata dinamicamente");
        assert!(rimuovi(&mut g, std::slice::from_ref(&m), &base, true).is_err() && base.exists());
        rimuovi(&mut g, std::slice::from_ref(&m), &solo, true).unwrap();
        assert!(!solo.exists() && g.supporti.len() == 3);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn copia_e_ingrandisce_ogni_formato() {
        let d = cartella("copia");
        let da = d.join("da.qcow2");
        supporti::crea_disco(&da, "qcow2", 64 << 20, false, false).unwrap();
        scrivi(&da, "qcow2", 0x5a);
        for (_, f, est) in supporti::FORMATI_DISCO {
            for prealloca in [false, true] {
                let a = d.join(format!("{f}-{prealloca}.{est}"));
                let n = Nuovo { percorso: a.clone(), formato: f.into(), byte: 96 << 20, prealloca, dividi: f == "vmdk" };
                copia_disco(&[], &da, &n, &Chiavi::new(), &|_| (), &NO).unwrap_or_else(|e| panic!("{f} {prealloca}: {e}"));
                assert!(legge(&a, f, 0x5a) && supporti::info(&a).dimensione_virtuale >= 96 << 20, "{f} {prealloca}");
                assert!(copia_disco(&[], &da, &n, &Chiavi::new(), &|_| (), &NO).is_err(), "non si copia sopra un file");
                let mut g = Globale::default();
                aggiungi(&mut g, &a, None);
                ridimensiona(&mut g, &[], &a, 128 << 20, &Chiavi::new(), &|_| (), &NO).unwrap_or_else(|e| panic!("{f} {prealloca}: {e}"));
                assert!(legge(&a, f, 0x5a) && g.supporti[0].dimensione_virtuale >= 128 << 20, "{f} {prealloca} ingrandito");
                assert!(ridimensiona(&mut g, &[], &a, 64 << 20, &Chiavi::new(), &|_| (), &NO).is_err());
                rimuovi(&mut g, &[], &a, true).unwrap();
            }
        }
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "nessun pezzo dimenticato");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn disco_cifrato() {
        let d = cartella("cifrato");
        let (chiaro, a, b) = (d.join("chiaro.qcow2"), d.join("a.qcow2"), d.join("b.qcow2"));
        supporti::crea_disco(&chiaro, "qcow2", 8 << 20, false, false).unwrap();
        cifratura::unisci(&chiaro.to_string_lossy(), &a, &Chiavi::new(), "segreta", 256, &|_| ()).unwrap();
        let k = Chiavi::from([(a.to_string_lossy().into_owned(), "segreta".to_string())]);
        let mut n = Nuovo { percorso: b.clone(), formato: "vdi".into(), byte: 16 << 20, prealloca: false, dividi: false };
        assert!(copia_disco(&[], &a, &n, &k, &|_| (), &NO).unwrap_err().contains("QCOW2"));
        n.formato = "qcow2".into();
        assert!(copia_disco(&[], &a, &n, &Chiavi::new(), &|_| (), &NO).is_err() && !b.exists());
        copia_disco(&[], &a, &n, &k, &|_| (), &NO).unwrap();
        assert!(cifratura::cifrato(&b) && cifratura::password_giusta(&b.to_string_lossy(), "segreta").unwrap());
        assert_eq!(supporti::info(&b).dimensione_virtuale, 16 << 20);
        let mut g = Globale::default();
        aggiungi(&mut g, &a, None);
        ridimensiona(&mut g, &[], &a, 32 << 20, &k, &|_| (), &NO).unwrap();
        assert_eq!(g.supporti[0].dimensione_virtuale, 32 << 20);
        fs::remove_dir_all(&d).unwrap();
    }

    /// Due QEMU veri aprono insieme un disco Condivisibile, e solo quello.
    #[test]
    #[cfg(unix)]
    fn condiviso_fra_due_qemu() {
        use std::io::{BufRead, BufReader};
        let d = cartella("condiviso");
        let r = d.join("r.img");
        supporti::crea_disco(&r, "raw", 8 << 20, false, false).unwrap();
        let c = Collegamento { porta: 0, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: Some(r.to_string_lossy().into_owned()), ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false };
        for (tipo, insieme) in [(NORMALE, false), (CONDIVISIBILE, true)] {
            TIPI_DI_PROVA.with(|m| m.borrow_mut().insert(r.to_string_lossy().into_owned(), tipo.into()));
            for dispositivo in ["ide-hd", "scsi-hd,bus=s.0", "nvme,serial=x", "usb-storage,bus=u.0"] {
                let avvia = || {
                    let mut p = Command::new(crate::motore::programma("qemu-system-x86_64"))
                        .args(["-S", "-nodefaults", "-display", "none", "-machine", "pc,accel=tcg", "-qmp", "stdio", "-device", "virtio-scsi-pci,id=s", "-device", "qemu-xhci,id=u"])
                        .args(["-drive", &format!("if=none,id=x,file={},format=raw,cache=none", r.display())])
                        .args(["-device", &format!("{dispositivo},drive=x{}", crate::qemu::condiviso(&c))])
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                        .unwrap();
                    let mut riga = String::new();
                    // il saluto di QMP arriva prima dei dischi: si aspetta una risposta
                    use std::io::Write;
                    let _ = p.stdin.as_mut().unwrap().write_all(b"{\"execute\":\"qmp_capabilities\"}\n");
                    let mut l = BufReader::new(p.stdout.take().unwrap());
                    let _ = l.read_line(&mut riga);
                    riga.clear();
                    let _ = l.read_line(&mut riga);
                    (p, riga.contains("return"))
                };
                let (mut uno, si1) = avvia();
                let (mut due, si2) = avvia();
                for p in [&mut uno, &mut due] {
                    let _ = p.kill();
                    let _ = p.wait();
                }
                assert_eq!((si1, si2), (true, insieme), "{tipo} {dispositivo}");
            }
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sposta_con_chi_ne_dipende() {
        let d = cartella("sposta");
        let (base, figlio) = (d.join("base.qcow2"), d.join("figlio.qcow2"));
        supporti::crea_disco(&base, "qcow2", 64 << 20, false, false).unwrap();
        scrivi(&base, "qcow2", 0x33);
        crate::istantanee::crea_differenziale(&base.to_string_lossy(), "qcow2", &figlio, &Chiavi::new()).unwrap();
        let mut m = vec![macchina(&d, "A", &figlio), macchina(&d, "B", &base)];
        let mut g = Globale::default();
        completa(&mut g, &m);
        let nuova = d.join("altrove").join("altro nome.qcow2");
        m[0].1.stato = StatoVm::InEsecuzione;
        assert!(sposta(&mut g, &m, &base, &nuova, &|_| ()).unwrap_err().contains("«A»"), "la base di una macchina accesa non si sposta");
        m[0].1.stato = StatoVm::Spenta;
        sposta(&mut g, &m, &base, &nuova, &|_| ()).unwrap();
        assert!(!base.exists() && legge(&figlio, "qcow2", 0x33));
        assert_eq!(supporti::base(&figlio).as_deref(), Some(nuova.as_path()));
        assert_eq!(cifratura::dischi(&config::carica_vm(&m[1].0).unwrap()), [nuova.to_string_lossy()]);
        assert!(g.supporto(&nuova.to_string_lossy()).is_some() && g.supporto(&base.to_string_lossy()).is_none());

        // un VMDK a pezzi si porta dietro i pezzi
        let v = d.join("v.vmdk");
        supporti::crea_disco(&v, "vmdk", 5 << 30, false, true).unwrap();
        assert_eq!(parti(&v).len(), 4);
        let v2 = d.join("altrove").join("v2.vmdk");
        sposta(&mut g, &[], &v, &v2, &|_| ()).unwrap();
        assert_eq!(supporti::info(&v2).dimensione_virtuale, 5 << 30);
        rimuovi(&mut g, &[], &v2, true).unwrap();
        assert_eq!(fs::read_dir(d.join("altrove")).unwrap().count(), 1);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn rilascia_e_cambia_tipo() {
        let d = cartella("tipo");
        let (q, r) = (d.join("q.qcow2"), d.join("r.img"));
        supporti::crea_disco(&q, "qcow2", 64 << 20, false, false).unwrap();
        supporti::crea_disco(&r, "raw", 64 << 20, false, false).unwrap();
        let mut m = macchina(&d, "A", &q);
        collega(&mut m.1, 1, TipoDispositivo::LettoreOttico, &d.join("x.iso"));
        config::salva_vm(&m.1, &m.0).unwrap();
        let m = [m];
        let mut g = Globale::default();
        completa(&mut g, &m);
        aggiungi(&mut g, &r, Some(TipoDispositivo::DiscoFisso));
        assert!(cambia_tipo(&mut g, &m, &q, CONDIVISIBILE).unwrap_err().contains("RAW"));
        cambia_tipo(&mut g, &m, &r, CONDIVISIBILE).unwrap();
        cambia_tipo(&mut g, &m, &q, INVARIABILE).unwrap();
        assert_eq!(g.supporto(&q.to_string_lossy()).unwrap().tipo, INVARIABILE);
        rilascia(&m, &q).unwrap();
        rilascia(&m, &d.join("x.iso")).unwrap();
        let vm = config::carica_vm(&m[0].0).unwrap();
        assert_eq!(vm.archiviazione[0].dispositivi.len(), 1, "il lettore ottico resta, vuoto");
        assert!(vm.archiviazione[0].dispositivi[0].supporto.is_none());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn floppy_fat12() {
        let d = cartella("floppy");
        for (nome, kb) in FLOPPY {
            let p = d.join(format!("{nome}.img"));
            crea_floppy(&p, kb, true).unwrap();
            assert_eq!(fs::metadata(&p).unwrap().len(), kb as u64 * 1024);
            assert!(crea_floppy(&p, kb, true).is_err(), "non si scrive sopra un file");
            assert_eq!(genere_da_file(&p, "RAW", kb as u64 * 1024), TipoDispositivo::LettoreFloppy);
            // giudici esterni, se ci sono
            if let Ok(o) = Command::new("/sbin/fsck.fat").arg("-n").arg(&p).output() {
                assert!(o.status.success(), "{nome}: {}", String::from_utf8_lossy(&o.stdout));
            }
        }
        crea_floppy(&d.join("vuoto.img"), 1440, false).unwrap();
        assert!(fs::read(d.join("vuoto.img")).unwrap().iter().all(|b| *b == 0));
        assert_eq!(nome_libero(&d, "vuoto", "img"), d.join("vuoto 2.img"));
        fs::remove_dir_all(&d).unwrap();
    }
}
