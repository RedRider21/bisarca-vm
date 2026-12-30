// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Istantanee, come quelle di VirtualBox: un albero di stati della macchina
//! (impostazioni, dischi, variabili UEFI, TPM e, a macchina accesa, memoria).
//!
//! I dischi di un'istantanea restano fermi e la macchina continua su dischi
//! differenziali QCOW2 nella cartella delle istantanee: funziona con ogni
//! formato e senza le istantanee interne di QEMU, che non hanno un albero e
//! vogliono tutti i dischi QCOW2. Eliminare un'istantanea fonde il disco che
//! ne dipende nel suo; a macchina accesa lo fa QEMU, senza fermarla.
//!
//! Il file della macchina si scrive solo a lavoro finito: se qualcosa non
//! riesce, la macchina è quella di prima.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::caldo;
use crate::cifratura::{self, Chiavi};
use crate::config::{self, Globale, Supporto};
use crate::esecuzione::{file_nvram, file_stato};
use crate::media;
use crate::supporti;
use crate::vm::{Istantanea, StatoVm, TipoDispositivo, Vm};

pub type Avanzamento<'a> = &'a (dyn Fn(f64) + Sync);

/// Una sola operazione per volta sulla stessa macchina: il gestore e la sua
/// finestra sono due programmi.
struct Blocco(#[allow(dead_code)] Option<fs::File>);

/// Si toglie il blocco in modo esplicito: chiudere il file non basta se in quel
/// momento un altro thread sta avviando un programma, che ne eredita una copia.
#[cfg(unix)]
impl Drop for Blocco {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        if let Some(d) = &self.0 {
            unsafe { libc::flock(d.as_raw_fd(), libc::LOCK_UN) };
        }
    }
}

fn blocca(percorso: &Path) -> Result<Blocco, String> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let d = fs::File::open(percorso.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
        if unsafe { libc::flock(d.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err("È già in corso un'operazione sulle istantanee di questa macchina: riprova quando è finita.".into());
        }
        Ok(Blocco(Some(d)))
    }
    #[cfg(not(unix))]
    {
        let _ = percorso;
        Ok(Blocco(None))
    }
}

pub fn cartella(vm: &Vm, percorso: &Path) -> PathBuf {
    percorso.parent().unwrap_or(Path::new(".")).join(&vm.cartella_istantanee)
}

/// File che accompagnano un'istantanea: `<uuid>.stato`, `.nvram`, `.tpm`, `.png`.
pub fn accessorio(vm: &Vm, percorso: &Path, uuid: &str, tipo: &str) -> PathBuf {
    cartella(vm, percorso).join(format!("{{{uuid}}}.{tipo}"))
}

const ACCESSORI: [&str; 5] = ["stato", "stato.json", "nvram", "tpm", "png"];

/// Tutti i file di un'istantanea che non sono dischi.
pub fn accessori(vm: &Vm, percorso: &Path, uuid: &str) -> Vec<PathBuf> {
    ACCESSORI.iter().map(|t| accessorio(vm, percorso, uuid, t)).collect()
}

fn tpm(percorso: &Path) -> PathBuf {
    percorso.parent().unwrap_or(Path::new(".")).join("tpm")
}

fn togli(p: &Path) {
    let _ = if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) };
}

/// Come una copia, ma senza occupare altro spazio se il disco lo permette: gli
/// stati salvati non si modificano mai, si sostituiscono.
fn collega_o_copia(da: &Path, a: &Path) -> std::io::Result<()> {
    togli(a);
    fs::hard_link(da, a).or_else(|_| fs::copy(da, a).map(|_| ()))
}

/// Variabili UEFI e TPM di adesso, messi da parte per l'istantanea.
fn metti_da_parte(vm: &Vm, percorso: &Path, uuid: &str) -> Result<(), String> {
    let errore = |e: std::io::Error| format!("{}: {e}", cartella(vm, percorso).display());
    let nv = file_nvram(percorso);
    if nv.is_file() {
        fs::copy(&nv, accessorio(vm, percorso, uuid, "nvram")).map_err(errore)?;
    }
    if tpm(percorso).is_dir() {
        crate::clonazione::copia_cartella(&tpm(percorso), &accessorio(vm, percorso, uuid, "tpm")).map_err(errore)?;
    }
    Ok(())
}

fn via(vm: &Vm, percorso: &Path, uuid: &str, dischi: &[PathBuf]) {
    for t in ACCESSORI {
        togli(&accessorio(vm, percorso, uuid, t));
    }
    dischi.iter().for_each(|d| togli(d));
    let _ = fs::remove_dir(cartella(vm, percorso));
}

/// Un disco fisso della macchina e il differenziale su cui passa.
struct Nuovo {
    vecchio: String,
    nuovo: PathBuf,
    formato: String,
}

fn nuovi_dischi(vm: &Vm, percorso: &Path) -> Vec<Nuovo> {
    cifratura::dischi(vm)
        .into_iter()
        // i dischi Writethrough e Condivisibili non seguono le istantanee
        .filter(|d| !media::separato(&media::tipo(d)))
        .map(|v| Nuovo {
            formato: supporti::formato_qemu(Path::new(&v)),
            vecchio: v,
            nuovo: cartella(vm, percorso).join(format!("{{{}}}.qcow2", gtk::glib::uuid_string_random())),
        })
        .collect()
}

/// Sostituisce i dischi fissi della sola `vm`, non delle sue istantanee.
fn sostituisci(vm: &mut Vm, cambi: &[(String, String)]) {
    for d in vm.archiviazione.iter_mut().flat_map(|c| &mut c.dispositivi).filter(|d| d.tipo == TipoDispositivo::DiscoFisso) {
        if let Some((_, n)) = cambi.iter().find(|(v, _)| d.supporto.as_ref() == Some(v)) {
            d.supporto = Some(n.clone());
        }
    }
}

fn coppie(n: &[Nuovo]) -> Vec<(String, String)> {
    n.iter().map(|x| (x.vecchio.clone(), x.nuovo.to_string_lossy().into_owned())).collect()
}

/// Dischi di cui serve la password per creare differenziali sopra quelli di `vm`.
pub fn da_aprire(vm: &Vm) -> Vec<String> {
    let mut v: Vec<String> = cifratura::dischi(vm).iter().filter_map(|d| cifratura::modello(d)).map(|(d, _)| d).collect();
    v.dedup();
    v
}

/// Nuovo differenziale vuoto sopra `base`, cifrato se lo è lei.
pub fn crea_differenziale(base: &str, formato: &str, a: &Path, chiavi: &Chiavi) -> Result<(), String> {
    if let Some(d) = a.parent() {
        fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    if let Some((d, bit)) = cifratura::modello(base) {
        let pw = chiavi.get(&d).ok_or_else(|| format!("Manca la password del disco «{d}»."))?;
        return cifratura::crea_differenziale(base, formato, a, pw, bit);
    }
    let mut c = Command::new(supporti::qemu_img());
    c.args(["create", "-q", "-f", "qcow2", "-b", base, "-F", formato]).arg(a);
    let o = c.output().map_err(|e| format!("{}: {e}", supporti::qemu_img()))?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

/// «Istantanea 1», «Istantanea 2»: il primo numero mai usato, come VirtualBox.
pub fn nome_proposto(vm: &Vm, modello: &str) -> String {
    let massimo = vm
        .istantanee
        .iter()
        .flat_map(|r| r.tutte())
        .filter_map(|i| i.nome.strip_prefix(modello)?.trim().parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("{modello} {}", massimo + 1)
}

/// L'istantanea nuova diventa quella corrente, figlia della precedente.
/// `prima` è la macchina coi dischi di allora.
pub fn innesta(vm: &mut Vm, prima: &Vm, uuid: &str, nome: &str, descrizione: &str, online: bool) {
    let nuova = Istantanea {
        uuid: uuid.into(),
        nome: nome.into(),
        descrizione: descrizione.into(),
        creata: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0),
        online,
        macchina: Some(Box::new(Vm { istantanee: None, istantanea_corrente: None, non_presidiata: None, stato: StatoVm::Spenta, ..prima.clone() })),
        interrotta: false,
        figli: Vec::new(),
    };
    let corrente = vm.istantanea_corrente.replace(uuid.into());
    match corrente.and_then(|c| vm.istantanee.as_mut()?.trova_mut(&c)) {
        Some(padre) => padre.figli.push(nuova),
        None => vm.istantanee = Some(nuova),
    }
}

/// Le impostazioni di adesso sono diverse da quelle dell'istantanea corrente, o
/// la macchina è stata accesa: «Stato attuale (modificato)».
pub fn modificata(vm: &Vm) -> bool {
    let Some(i) = vm.istantanea_corrente.as_deref().and_then(|u| vm.istantanee.as_ref()?.trova(u)) else { return false };
    let Some(allora) = i.macchina.as_deref() else { return true };
    let mut adesso = vm.clone();
    let cambi: Vec<_> = cifratura::dischi(vm)
        .into_iter()
        .filter_map(|d| supporti::base(Path::new(&d)).map(|b| (d, b.to_string_lossy().into_owned())))
        .collect();
    sostituisci(&mut adesso, &cambi);
    let foto = |v: &Vm| serde_json::to_string(&unisci(v, allora)).unwrap_or_default();
    vm.dischi_modificati || foto(&adesso) != foto(allora)
}

/// Le impostazioni di `allora` con ciò che non fa parte di un'istantanea (nome,
/// gruppo, descrizione, aspetto della finestra) preso da `adesso`.
fn unisci(allora: &Vm, adesso: &Vm) -> Vm {
    Vm {
        uuid: adesso.uuid.clone(),
        nome: adesso.nome.clone(),
        gruppo: adesso.gruppo.clone(),
        descrizione: adesso.descrizione.clone(),
        cartella_istantanee: adesso.cartella_istantanee.clone(),
        interfaccia: adesso.interfaccia.clone(),
        istantanee: adesso.istantanee.clone(),
        istantanea_corrente: adesso.istantanea_corrente.clone(),
        dischi_modificati: false,
        stato: adesso.stato,
        non_presidiata: None,
        ..allora.clone()
    }
}

fn accesa(vm: &Vm) -> bool {
    matches!(vm.stato, StatoVm::InEsecuzione | StatoVm::InPausa)
}

/// Crea un'istantanea della macchina com'è adesso, anche accesa. Bloccante.
/// `chiavi` servono solo a macchina spenta, coi dischi cifrati.
pub fn crea(percorso: &Path, nome: &str, descrizione: &str, chiavi: &Chiavi, av: Avanzamento) -> Result<String, String> {
    let _b = blocca(percorso)?;
    let vm = config::carica_vm(percorso).map_err(|e| e.to_string())?;
    if nome.trim().is_empty() {
        return Err("Il nome dell'istantanea è vuoto".into());
    }
    // la memoria salvata e un disco che va avanti da solo non andrebbero più d'accordo
    if accesa(&vm) || file_stato(percorso).exists() {
        if let Some(d) = cifratura::dischi(&vm).into_iter().find(|d| media::separato(&media::tipo(d))) {
            return Err(format!("Il disco «{d}» è di tipo {} e resta fuori dalle istantanee: per crearne una spegni la macchina.", media::tipo(&d)));
        }
    }
    let uuid = gtk::glib::uuid_string_random().to_string();
    let dischi = nuovi_dischi(&vm, percorso);
    let file: Vec<PathBuf> = dischi.iter().map(|d| d.nuovo.clone()).collect();
    fs::create_dir_all(cartella(&vm, percorso)).map_err(|e| format!("{}: {e}", cartella(&vm, percorso).display()))?;
    let mut senza_memoria = None;
    let online = if accesa(&vm) {
        senza_memoria = vivo::crea(&vm, percorso, &uuid, &dischi, av).inspect_err(|_| via(&vm, percorso, &uuid, &file))?;
        senza_memoria.is_none()
    } else {
        (|| {
            for (i, d) in dischi.iter().enumerate() {
                crea_differenziale(&d.vecchio, &d.formato, &d.nuovo, chiavi).map_err(|e| format!("{}: {e}", d.vecchio))?;
                av((i + 1) as f64 / dischi.len() as f64);
            }
            metti_da_parte(&vm, percorso, &uuid)?;
            let stato = file_stato(percorso);
            if !stato.exists() {
                return Ok(false);
            }
            collega_o_copia(&stato, &accessorio(&vm, percorso, &uuid, "stato")).map_err(|e| e.to_string())?;
            let _ = fs::copy(caldo::file_dello_stato(percorso), accessorio(&vm, percorso, &uuid, "stato.json"));
            Ok(true)
        })()
        .inspect_err(|_: &String| via(&vm, percorso, &uuid, &file))?
    };
    // si rilegge: con la macchina accesa il file può essere cambiato intanto
    let mut dopo = config::carica_vm(percorso).map_err(|e| e.to_string())?;
    let mut prima = dopo.clone();
    prima.dischi_modificati = false;
    sostituisci(&mut dopo, &coppie(&dischi));
    innesta(&mut dopo, &prima, &uuid, nome.trim(), descrizione, online);
    if !accesa(&dopo) {
        dopo.dischi_modificati = false;
    }
    config::salva_vm(&dopo, percorso).map_err(|e| {
        // a macchina accesa i differenziali sono già in uso: restano
        if !accesa(&vm) {
            via(&vm, percorso, &uuid, &file);
        }
        e.to_string()
    })?;
    allinea_supporti(&dopo, &[]);
    match senza_memoria {
        Some(e) => Err(format!("L'istantanea contiene i dischi ma non la memoria della macchina, che non si è potuta salvare: ripristinandola, la macchina ripartirà come dopo uno spegnimento improvviso.\n\n{e}")),
        None => Ok(uuid),
    }
}

/// Rimette la macchina com'era nell'istantanea: lo stato di adesso si perde.
/// Un'istantanea fatta a macchina accesa la lascia «Salvata», come VirtualBox.
pub fn ripristina(percorso: &Path, uuid: &str, chiavi: &Chiavi) -> Result<(), String> {
    let _b = blocca(percorso)?;
    let vm = config::carica_vm(percorso).map_err(|e| e.to_string())?;
    if accesa(&vm) {
        return Err("Spegni la macchina prima di ripristinare un'istantanea.".into());
    }
    let i = vm.istantanee.as_ref().and_then(|r| r.trova(uuid)).ok_or("Impossibile trovare l'istantanea.")?;
    let allora = i.macchina.as_deref().ok_or("L'istantanea non contiene le impostazioni della macchina.")?;
    if i.interrotta {
        return Err("L'eliminazione di questa istantanea si è interrotta a metà e i suoi dischi non sono più quelli di allora: si può solo finire di eliminarla.".into());
    }
    let stato_i = accessorio(&vm, percorso, uuid, "stato");
    if i.online && !stato_i.exists() {
        return Err(format!("Manca il file dello stato salvato con l'istantanea: {}", stato_i.display()));
    }
    let mut dopo = unisci(allora, &vm);
    let dischi = nuovi_dischi(&Vm { cartella_istantanee: vm.cartella_istantanee.clone(), ..allora.clone() }, percorso);
    let file: Vec<PathBuf> = dischi.iter().map(|d| d.nuovo.clone()).collect();
    let stato_nuovo = percorso.with_extension("stato.nuovo");
    let annulla = |_: &String| {
        file.iter().for_each(|f| togli(f));
        togli(&stato_nuovo);
    };
    for d in &dischi {
        crea_differenziale(&d.vecchio, &d.formato, &d.nuovo, chiavi).map_err(|e| format!("{}: {e}", d.vecchio)).inspect_err(annulla)?;
    }
    if i.online {
        collega_o_copia(&stato_i, &stato_nuovo).map_err(|e| e.to_string()).inspect_err(annulla)?;
    }
    sostituisci(&mut dopo, &coppie(&dischi));
    dopo.istantanea_corrente = Some(uuid.into());
    dopo.stato = if i.online { StatoVm::Salvata } else { StatoVm::Spenta };
    // lo stato di adesso va via prima: con i dischi di allora sarebbe un altro computer
    crate::esecuzione::togli_stato(&file_stato(percorso));
    config::salva_vm(&dopo, percorso).map_err(|e| e.to_string()).inspect_err(annulla)?;
    let mut errori = Vec::new();
    let mut prova = |r: std::io::Result<()>, f: &Path| {
        if let Err(e) = r {
            errori.push(format!("{}: {e}", f.display()));
        }
    };
    if i.online {
        prova(fs::rename(&stato_nuovo, file_stato(percorso)), &stato_nuovo);
        let _ = fs::copy(accessorio(&vm, percorso, uuid, "stato.json"), caldo::file_dello_stato(percorso));
        if !vm.cifra_dischi {
            let _ = fs::copy(accessorio(&vm, percorso, uuid, "png"), crate::ui::anteprima::file_salvata(percorso));
        }
    }
    let nv = accessorio(&vm, percorso, uuid, "nvram");
    if nv.is_file() {
        prova(fs::copy(&nv, file_nvram(percorso)).map(|_| ()), &nv);
    } else {
        togli(&file_nvram(percorso));
    }
    togli(&tpm(percorso));
    let t = accessorio(&vm, percorso, uuid, "tpm");
    if t.is_dir() {
        prova(crate::clonazione::copia_cartella(&t, &tpm(percorso)), &t);
    }
    let tolti = scarta_differenziali(&vm, &dopo, percorso);
    allinea_supporti(&dopo, &tolti);
    if errori.is_empty() { Ok(()) } else { Err(errori.join("\n")) }
}

/// Cancella i differenziali di `prima` che nessuno usa più. I dischi veri
/// restano, anche se la macchina non li ha più: come VirtualBox.
fn scarta_differenziali(prima: &Vm, dopo: &Vm, percorso: &Path) -> Vec<String> {
    let usati: Vec<String> = dopo.tutte().iter().flat_map(|v| strati_di(v)).chain(altre_macchine(&prima.uuid).iter().flat_map(|(_, s)| s.clone())).collect();
    let c = cartella(prima, percorso);
    let tolti: Vec<String> = cifratura::dischi(prima)
        .into_iter()
        .filter(|d| !usati.contains(d) && Path::new(d).starts_with(&c) && supporti::base(Path::new(d)).is_some())
        .collect();
    tolti.iter().for_each(|d| togli(Path::new(d)));
    tolti
}

fn strati_di(vm: &Vm) -> Vec<String> {
    cifratura::dischi(vm).iter().flat_map(|d| supporti::strati(d)).collect()
}

/// Le altre macchine registrate e tutti i file di dischi che usano.
fn altre_macchine(uuid: &str) -> Vec<(String, Vec<String>)> {
    let altre = if cfg!(test) { Vec::new() } else { Globale::carica().carica_macchine() };
    altre.iter().filter(|(_, v)| v.uuid != uuid).map(|(_, v)| (v.nome.clone(), v.tutte().iter().flat_map(|x| strati_di(x)).collect())).collect()
}

/// Che cosa succede a un disco dell'istantanea da eliminare.
#[derive(Clone, Debug, PartialEq)]
enum Passo {
    /// Il contenuto di `figlio` va dentro `disco`, che ne prende il posto.
    Fondi { disco: String, figlio: String },
    /// Un differenziale che non serve più a nessuno.
    Cancella(String),
}

#[derive(Debug)]
pub struct Eliminazione {
    passi: Vec<Passo>,
    /// Dischi di cui serve la password (non quelli che fonde QEMU).
    pub da_aprire: Vec<String>,
    /// Spazio che potrebbe servire (file, byte) e quello libero, se non basta.
    pub spazio: Option<(String, u64, u64)>,
}

/// Decide che cosa fare per eliminare un'istantanea, senza toccare niente.
pub fn prepara_eliminazione(vm: &Vm, uuid: &str) -> Result<Eliminazione, String> {
    let i = vm.istantanee.as_ref().and_then(|r| r.trova(uuid)).ok_or("Impossibile trovare l'istantanea.")?;
    let corrente = vm.istantanea_corrente.as_deref() == Some(uuid);
    if i.figli.len() > 1 {
        return Err(format!("L'istantanea «{}» non si può eliminare perché ne ha altre {} che ne dipendono: come in VirtualBox può essercene al massimo una. Elimina prima quelle.", i.nome, i.figli.len()));
    }
    if corrente && !i.figli.is_empty() {
        return Err(format!("L'istantanea «{}» non si può eliminare perché è quella corrente e ne ha un'altra che ne dipende.", i.nome));
    }
    let mie: Vec<Vec<String>> = vm.tutte().iter().flat_map(|v| cifratura::dischi(v)).map(|d| supporti::strati(&d)).collect();
    let altre = altre_macchine(&vm.uuid);
    let vive: Vec<String> = if accesa(vm) { strati_di(vm) } else { Vec::new() };
    let mut e = Eliminazione { passi: Vec::new(), da_aprire: Vec::new(), spazio: None };
    for disco in i.macchina.as_deref().map(cifratura::dischi).unwrap_or_default() {
        if let Some((m, _)) = altre.iter().find(|(_, s)| s.contains(&disco)) {
            return Err(format!("L'istantanea «{}» non si può eliminare: il suo disco «{disco}» serve alla macchina «{m}» (clone collegato).", i.nome));
        }
        // chi sta subito sopra questo disco
        let mut figli: Vec<&String> = mie.iter().flat_map(|c| c.windows(2)).filter(|c| c[1] == disco).map(|c| &c[0]).collect();
        figli.sort();
        figli.dedup();
        let usato_altrove = vm.tutte().iter().filter(|v| cifratura::dischi(v).contains(&disco)).count() > 1;
        match figli[..] {
            [] if !usato_altrove && supporti::base(Path::new(&disco)).is_some() => e.passi.push(Passo::Cancella(disco)),
            [] => {}
            [figlio] if !usato_altrove => {
                if !vive.contains(figlio) {
                    e.da_aprire.extend(supporti::strati(figlio).into_iter().filter(|s| cifratura::cifrato(Path::new(s))));
                }
                e.passi.push(Passo::Fondi { disco, figlio: figlio.clone() });
            }
            _ => return Err(format!("L'istantanea «{}» non si può eliminare: più di un disco dipende da «{disco}».", i.nome)),
        }
    }
    e.da_aprire.sort();
    e.da_aprire.dedup();
    for p in &e.passi {
        let Passo::Fondi { disco, figlio } = p else { continue };
        let serve = supporti::info(Path::new(figlio)).dimensione_effettiva;
        if let Some(libero) = cifratura::spazio_libero(Path::new(disco)).filter(|l| *l < serve) {
            e.spazio = Some((disco.clone(), serve, libero));
        }
    }
    Ok(e)
}

/// Elimina un'istantanea; la macchina può essere accesa. Bloccante.
pub fn elimina(percorso: &Path, uuid: &str, chiavi: &Chiavi, av: Avanzamento) -> Result<(), String> {
    let _b = blocca(percorso)?;
    let mut vm = config::carica_vm(percorso).map_err(|e| e.to_string())?;
    let piano = prepara_eliminazione(&vm, uuid)?;
    let segna = |vm: &mut Vm| {
        if let Some(i) = vm.istantanee.as_mut().and_then(|r| r.trova_mut(uuid)) {
            i.interrotta = true;
        }
    };
    if piano.passi.iter().any(|p| matches!(p, Passo::Fondi { .. })) {
        // da qui i dischi dell'istantanea cambiano
        segna(&mut vm);
        config::salva_vm(&vm, percorso).map_err(|e| e.to_string())?;
    }
    let vive: Vec<String> = if accesa(&vm) { strati_di(&vm) } else { Vec::new() };
    let n = piano.passi.len().max(1) as f64;
    let mut cambi: Vec<(String, String)> = Vec::new();
    let mut tolti: Vec<String> = Vec::new();
    for (k, p) in piano.passi.iter().enumerate() {
        let parziale = |f: f64| av((k as f64 + f.clamp(0.0, 1.0)) / n);
        match p {
            Passo::Cancella(d) => tolti.push(d.clone()),
            Passo::Fondi { disco, figlio } => {
                rendi_scrivibile(Path::new(disco));
                let errore = |e: String| format!("{disco}: {e}");
                if vive.contains(figlio) {
                    vivo::fondi(&vm, disco, figlio, &parziale).map_err(errore)?;
                } else {
                    cifratura::fondi(figlio, disco, chiavi, &parziale).map_err(errore)?;
                }
                cambi.push((figlio.clone(), disco.clone()));
                tolti.push(figlio.clone());
            }
        }
    }
    // chi stava sopra il disco sparito si appoggia a quello che ne ha preso il
    // posto (nella catena accesa lo ha già scritto QEMU)
    let mie: Vec<Vec<String>> = vm.tutte().iter().flat_map(|v| cifratura::dischi(v)).map(|d| supporti::strati(&d)).collect();
    for (figlio, disco) in &cambi {
        let mut sopra: Vec<&String> = mie.iter().flat_map(|c| c.windows(2)).filter(|c| c[1] == *figlio).map(|c| &c[0]).collect();
        sopra.sort();
        sopra.dedup();
        for s in sopra {
            crate::spostamento::rebase(Path::new(s), Path::new(disco), &supporti::formato_qemu(Path::new(disco))).map_err(|e| format!("{s}: {e}"))?;
        }
    }
    let mut dopo = config::carica_vm(percorso).map_err(|e| e.to_string())?;
    dopo.per_ogni(&mut |v| sostituisci(v, &cambi));
    pota(&mut dopo, uuid);
    config::salva_vm(&dopo, percorso).map_err(|e| e.to_string())?;
    tolti.iter().for_each(|d| togli(Path::new(d)));
    for t in ACCESSORI {
        togli(&accessorio(&dopo, percorso, uuid, t));
    }
    let _ = fs::remove_dir(cartella(&dopo, percorso));
    allinea_supporti(&dopo, &tolti);
    av(1.0);
    Ok(())
}

/// Toglie l'istantanea dall'albero: i figli passano a chi la conteneva.
fn pota(vm: &mut Vm, uuid: &str) {
    fn dentro(i: &mut Istantanea, uuid: &str) -> bool {
        if let Some(k) = i.figli.iter().position(|f| f.uuid == uuid) {
            let via = i.figli.remove(k);
            i.figli.splice(k..k, via.figli);
            return true;
        }
        i.figli.iter_mut().any(|f| dentro(f, uuid))
    }
    let padre = vm.istantanee.as_ref().and_then(|r| r.tutte().into_iter().find(|i| i.figli.iter().any(|f| f.uuid == uuid)).map(|i| i.uuid.clone()));
    if let Some(mut r) = vm.istantanee.take() {
        if r.uuid == uuid {
            vm.istantanee = r.figli.pop();
        } else {
            dentro(&mut r, uuid);
            vm.istantanee = Some(r);
        }
    }
    if vm.istantanea_corrente.as_deref() == Some(uuid) {
        vm.istantanea_corrente = padre;
    }
    if vm.istantanea_corrente.is_none() {
        vm.dischi_modificati = false;
    }
}

/// Le basi dei cloni collegati sono in sola lettura.
fn rendi_scrivibile(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = fs::metadata(p).map(|m| m.permissions().mode()) {
            if m & 0o200 == 0 {
                let _ = fs::set_permissions(p, fs::Permissions::from_mode(m | 0o200));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = p;
}

/// Nome e descrizione (scheda Proprietà).
pub fn cambia_testi(percorso: &Path, uuid: &str, nome: &str, descrizione: &str) -> Result<(), String> {
    let _b = blocca(percorso)?;
    let mut vm = config::carica_vm(percorso).map_err(|e| e.to_string())?;
    let i = vm.istantanee.as_mut().and_then(|r| r.trova_mut(uuid)).ok_or("Impossibile trovare l'istantanea.")?;
    if nome.trim().is_empty() {
        return Err("Il nome dell'istantanea è vuoto".into());
    }
    i.nome = nome.trim().into();
    i.descrizione = descrizione.into();
    config::salva_vm(&vm, percorso).map_err(|e| e.to_string())
}

/// Dischi su cui la macchina non deve scrivere direttamente: quelli fermi in
/// un'istantanea, se collegati a mano, e quelli Invariabili o a Collegamento
/// multiplo. Come VirtualBox, ci lavora su un differenziale; quello di un
/// disco Invariabile riparte vuoto a ogni accensione. Va chiamata prima di
/// accendere.
pub fn proteggi_dischi(percorso: &Path, chiavi: &Chiavi) -> Result<bool, String> {
    let mut vm = config::carica_vm(percorso).map_err(|e| e.to_string())?;
    if file_stato(percorso).exists() {
        return Ok(false);
    }
    let fermi: Vec<String> = vm.tutte()[1..].iter().flat_map(|v| strati_di(v)).collect();
    let mut dischi = Vec::new();
    let mut azzerati = Vec::new();
    for d in nuovi_dischi(&vm, percorso) {
        if fermi.contains(&d.vecchio) || matches!(media::tipo(&d.vecchio).as_str(), media::INVARIABILE | media::MULTIPLO) {
            dischi.push((d.vecchio.clone(), d));
            continue;
        }
        // il suo differenziale si rifà vuoto sulla stessa base (il disco, o l'ultima istantanea)
        let strati = supporti::strati(&d.vecchio);
        if strati.len() > 1 && strati[1..].iter().any(|s| media::tipo(s) == media::INVARIABILE) {
            azzerati.push(d.vecchio.clone());
            dischi.push((strati[1].clone(), d));
        }
    }
    for (base, d) in &dischi {
        let formato = supporti::formato_qemu(Path::new(base));
        crea_differenziale(base, &formato, &d.nuovo, chiavi).map_err(|e| format!("{base}: {e}")).inspect_err(|_| dischi.iter().for_each(|(_, d)| togli(&d.nuovo)))?;
    }
    let dischi: Vec<Nuovo> = dischi.into_iter().map(|(_, d)| d).collect();
    if dischi.is_empty() {
        return Ok(false);
    }
    sostituisci(&mut vm, &coppie(&dischi));
    config::salva_vm(&vm, percorso).map_err(|e| e.to_string())?;
    azzerati.iter().for_each(|d| togli(Path::new(d)));
    allinea_supporti(&vm, &azzerati);
    Ok(true)
}

/// Il registro dei supporti segue i dischi della macchina.
fn allinea_supporti(vm: &Vm, tolti: &[String]) {
    if cfg!(test) {
        return; // non quello vero dell'utente
    }
    let mut g = Globale::carica();
    allinea(&mut g, vm, tolti);
    if let Err(e) = g.salva() {
        eprintln!("bisarca: registro dei supporti: {e}");
    }
}

pub fn allinea(g: &mut Globale, vm: &Vm, tolti: &[String]) {
    g.supporti.retain(|s| !tolti.iter().any(|t| s.percorso == Path::new(t)));
    for mut catena in vm.tutte().iter().flat_map(|v| cifratura::dischi(v)).map(|d| supporti::strati(&d)).collect::<Vec<_>>() {
        catena.reverse();
        let mut genitore: Option<(String, u64)> = None;
        for d in catena {
            let p = Path::new(&d);
            let i = g.supporti.iter().position(|s| s.percorso == p).unwrap_or_else(|| {
                let virtuale = genitore.as_ref().map(|(_, v)| *v).unwrap_or_else(|| supporti::info(p).dimensione_virtuale);
                g.supporti.push(Supporto { genere: Some(TipoDispositivo::DiscoFisso), ..Supporto::nuovo(p, &supporti::formato_da_estensione(p), virtuale) });
                g.supporti.len() - 1
            });
            g.supporti[i].genitore = genitore.map(|(u, _)| u);
            genitore = Some((g.supporti[i].uuid.clone(), g.supporti[i].dimensione_virtuale));
        }
    }
}

/// Le parti che chiedono a QEMU di lavorare mentre la macchina va.
#[cfg(unix)]
mod vivo {
    use super::*;
    use crate::esecuzione::{cartella_run, smonta_cartelle};
    use serde_json::{json, Value};
    use std::time::{Duration, Instant};

    fn sock(vm: &Vm) -> PathBuf {
        cartella_run(&vm.uuid).join("qmp.sock")
    }

    /// Una connessione per volta: il canale serve anche al gestore e alla finestra.
    fn q(s: &Path, comando: &str, argomenti: Value) -> Result<Value, String> {
        crate::esecuzione::comando(s, comando, argomenti)
    }

    /// Aspetta un lavoro di QEMU e ne riporta l'errore. `pronto`: lo si completa
    /// quando ha raggiunto la macchina, che intanto continua a scrivere.
    fn lavoro(s: &Path, id: &str, av: &dyn Fn(f64)) -> Result<(), String> {
        loop {
            let tutti = q(s, "query-jobs", json!({}))?;
            let Some(j) = tutti.as_array().and_then(|v| v.iter().find(|j| j["id"] == id)) else { return Ok(()) };
            if let (Some(f), Some(t)) = (j["current-progress"].as_f64(), j["total-progress"].as_f64()) {
                av(f / t.max(1.0));
            }
            match j["status"].as_str().unwrap_or("") {
                "ready" => {
                    q(s, "job-complete", json!({ "id": id }))?;
                }
                "concluded" => {
                    let errore = j["error"].as_str().map(str::to_string);
                    q(s, "job-dismiss", json!({ "id": id }))?;
                    return errore.map_or(Ok(()), Err);
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// File di un nodo: QEMU lo scrive come percorso o, se il disco ha opzioni
    /// sue (la password, la base), come «json:{…}».
    pub(super) fn file_del_nodo(nome: &str) -> String {
        let Some(j) = nome.strip_prefix("json:").and_then(|j| serde_json::from_str::<Value>(j).ok()) else { return nome.to_string() };
        for k in ["/file/filename", "/filename", "/file/file/filename"] {
            if let Some(f) = j.pointer(k).and_then(|f| f.as_str()) {
                return f.to_string();
            }
        }
        j["file.filename"].as_str().unwrap_or(nome).to_string()
    }

    /// Nodo che legge il formato di un disco (non quello del file grezzo sotto).
    fn nodo(s: &Path, disco: &str) -> Result<(String, u64), String> {
        let tutti = q(s, "query-named-block-nodes", json!({ "flat": true }))?;
        tutti
            .as_array()
            .into_iter()
            .flatten()
            .find(|n| !matches!(n["drv"].as_str(), Some("file" | "host_device")) && file_del_nodo(n["file"].as_str().unwrap_or("")) == disco)
            .and_then(|n| Some((n["node-name"].as_str()?.to_string(), n["image"]["virtual-size"].as_u64()?)))
            .ok_or_else(|| format!("QEMU non ha aperto il disco «{disco}»"))
    }

    /// Unità di QEMU che ha in cima, o sotto, un certo disco.
    fn unita(vm: &Vm, disco: &str) -> Option<(String, bool)> {
        vm.archiviazione.iter().enumerate().find_map(|(ci, c)| {
            c.dispositivi
                .iter()
                .filter(|d| d.tipo == TipoDispositivo::DiscoFisso)
                .find(|d| d.supporto.as_ref().is_some_and(|x| supporti::strati(x).iter().any(|s| s == disco)))
                .map(|d| (crate::qemu::nome_unita(ci, d), c.cache_host))
        })
    }

    fn nomi(d: &Nuovo) -> (String, String) {
        let breve: String = d.nuovo.to_string_lossy().rsplit('{').next().unwrap_or("").chars().filter(|c| c.is_ascii_hexdigit()).take(16).collect();
        (format!("i{breve}"), format!("f{breve}"))
    }

    /// Crea e apre in QEMU il differenziale, senza ancora usarlo.
    fn prepara(s: &Path, vm: &Vm, d: &Nuovo) -> Result<(), String> {
        let (_, virtuale) = nodo(s, &d.vecchio)?;
        let (unita, cache_host) = unita(vm, &d.vecchio).ok_or("disco non collegato")?;
        let (nome, file) = nomi(d);
        crate::esecuzione::scrivi_privato(&d.nuovo, b"").map_err(|e| format!("{}: {e}", d.nuovo.display()))?;
        let mut f = json!({ "driver": "file", "node-name": file, "filename": d.nuovo.to_string_lossy(), "cache": { "direct": !cache_host } });
        if crate::motore::io_uring() {
            f["aio"] = "io_uring".into();
        }
        q(s, "blockdev-add", f)?;
        let mut crea = json!({ "driver": "qcow2", "file": file, "size": virtuale, "backing-file": d.vecchio, "backing-fmt": d.formato });
        let mut apri = json!({ "driver": "qcow2", "node-name": nome, "file": file, "backing": null });
        if let Some((_, bit)) = cifratura::modello(&d.vecchio) {
            // la password è già in QEMU, con quella dei dischi che ci sono sotto
            let oggetti = q(s, "qom-list", json!({ "path": "/objects" }))?;
            let pre = format!("chiave-{unita}-");
            let chiave = oggetti.as_array().into_iter().flatten().filter_map(|o| o["name"].as_str()).find(|n| n.starts_with(&pre)).ok_or("manca la password del disco")?.to_string();
            crea["encrypt"] = json!({ "format": "luks", "key-secret": chiave, "cipher-alg": format!("aes-{bit}") });
            if cfg!(test) {
                crea["encrypt"]["iter-time"] = 50.into();
            }
            apri["encrypt"] = json!({ "format": "luks", "key-secret": chiave });
        }
        let id = format!("crea-{nome}");
        q(s, "blockdev-create", json!({ "job-id": id, "options": crea }))?;
        lavoro(s, &id, &|_| ())?;
        q(s, "blockdev-add", apri).map(|_| ())
    }

    fn libera(s: &Path, d: &Nuovo) {
        let (nome, file) = nomi(d);
        for n in [nome, file] {
            let _ = q(s, "blockdev-del", json!({ "node-name": n }));
        }
    }

    /// QEMU non salva la memoria con le cartelle condivise montate: si smontano
    /// (il gestore le rimonta entro pochi secondi).
    fn ostacoli(s: &Path) -> Result<(), String> {
        let leggi = || -> Result<Vec<String>, String> {
            let r = q(s, "query-migrate", json!({}))?;
            Ok(r["blocked-reasons"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect())
        };
        if leggi()?.iter().any(|r| r.contains("VirtFS")) && !smonta_cartelle(&s.with_file_name("qga.sock")) {
            return Err("Le cartelle condivise sono montate nel sistema ospite e QEMU non può salvare la memoria finché lo restano. Bisarca le smonta da sé se nell'ospite c'è qemu-guest-agent; altrimenti smontale tu (umount) e riprova.".into());
        }
        match leggi()?.first() {
            Some(r) => Err(r.clone()),
            None => Ok(()),
        }
    }

    /// Memoria e dischi dello stesso istante. La macchina continua a lavorare
    /// mentre si salva la memoria; si ferma solo per l'ultimo pezzo, e in quel
    /// momento («pre-switchover») i dischi passano ai differenziali.
    ///
    /// Errore = i dischi sono quelli di prima. Se invece ormai sono passati ai
    /// differenziali e non si riesce a tornare indietro, restituisce il motivo
    /// per cui manca la memoria.
    pub fn crea(vm: &Vm, percorso: &Path, uuid: &str, dischi: &[Nuovo], av: Avanzamento) -> Result<Option<String>, String> {
        let s = sock(vm);
        ostacoli(&s)?;
        let andava = q(&s, "query-status", json!({}))?["running"] == true;
        let png = accessorio(vm, percorso, uuid, "png");
        let _ = q(&s, "screendump", json!({ "filename": png.to_string_lossy(), "format": "png" }));
        let r = dischi.iter().try_for_each(|d| prepara(&s, vm, d).map_err(|e| format!("{}: {e}", d.vecchio)));
        let mut passati = false;
        let r = r.and_then(|_| salva(vm, percorso, uuid, dischi, &mut passati, av));
        if r.is_err() {
            // un salvataggio ancora in corso si ferma prima di riprendere
            let _ = q(&s, "migrate_cancel", json!({}));
            std::thread::sleep(Duration::from_millis(300));
            togli(&accessorio(vm, percorso, uuid, "stato.tmp"));
        }
        if q(&s, "query-status", json!({})).is_ok_and(|x| x["status"] != "paused" && x["running"] != true) || r.is_err() && andava {
            let _ = q(&s, "cont", json!({}));
        }
        if !andava {
            let _ = q(&s, "stop", json!({}));
        }
        let _ = capacita(&s, false);
        let Err(e) = r else { return Ok(None) };
        if passati {
            for d in dischi {
                let indietro = unita(vm, &d.vecchio).ok_or("disco non collegato".to_string()).and_then(|(u, _)| fondi_nodi(&s, &u, &d.vecchio, &d.nuovo.to_string_lossy(), &|_| ()));
                if indietro.is_err() {
                    return Ok(Some(e));
                }
            }
        }
        dischi.iter().for_each(|d| libera(&s, d));
        Err(e)
    }

    fn capacita(s: &Path, si: bool) -> Result<Value, String> {
        q(s, "migrate-set-capabilities", json!({ "capabilities": [{ "capability": "pause-before-switchover", "state": si }] }))
    }

    fn salva(vm: &Vm, percorso: &Path, uuid: &str, dischi: &[Nuovo], passati: &mut bool, av: Avanzamento) -> Result<(), String> {
        let s = sock(vm);
        let finale = accessorio(vm, percorso, uuid, "stato");
        let tmp = accessorio(vm, percorso, uuid, "stato.tmp");
        capacita(&s, true)?;
        // senza limite: il file è su questo computer
        let _ = q(&s, "migrate-set-parameters", json!({ "max-bandwidth": 1u64 << 40 }));
        let uri = format!("exec:cat > '{}'", tmp.to_string_lossy().replace('\'', "'\\''"));
        q(&s, "migrate", json!({ "uri": uri }))?;
        let inizio = Instant::now();
        let mut fermata = false;
        loop {
            let r = q(&s, "query-migrate", json!({}))?;
            if let (Some(t), Some(m)) = (r["ram"]["total"].as_u64(), r["ram"]["remaining"].as_u64()) {
                av(t.saturating_sub(m) as f64 / t.max(1) as f64);
            }
            match r["status"].as_str().unwrap_or("") {
                "completed" => break,
                "failed" | "cancelled" => return Err(r["error-desc"].as_str().unwrap_or("salvataggio della memoria non riuscito").to_string()),
                "pre-switchover" if !*passati => {
                    metti_da_parte(vm, percorso, uuid)?;
                    passa(&s, dischi)?;
                    *passati = true;
                    q(&s, "migrate-continue", json!({ "state": "pre-switchover" }))?;
                }
                // scrive in memoria più in fretta di quanto si salvi: si ferma
                _ if !fermata && inizio.elapsed() > Duration::from_secs(20) => {
                    q(&s, "stop", json!({}))?;
                    fermata = true;
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let canale = q(&s, "query-chardev", json!({}))?.as_array().is_some_and(|v| v.iter().any(|c| c["label"] == "appunti"));
        let _ = fs::copy(cartella_run(&vm.uuid).join("accesa.json"), accessorio(vm, percorso, uuid, "stato.json"));
        let r = if canale { crate::appunti::marca_stato(&tmp) } else { Ok(()) };
        r.and_then(|_| fs::rename(&tmp, &finale)).map_err(|e| format!("{}: {e}", finale.display()))
    }

    /// Tutti i dischi passano ai differenziali nello stesso istante, o nessuno.
    fn passa(s: &Path, dischi: &[Nuovo]) -> Result<(), String> {
        if dischi.is_empty() {
            return Ok(());
        }
        let mut azioni = Vec::new();
        for d in dischi {
            azioni.push(json!({ "type": "blockdev-snapshot", "data": { "node": nodo(s, &d.vecchio)?.0, "overlay": nomi(d).0 } }));
        }
        q(s, "transaction", json!({ "actions": azioni })).map(|_| ())
    }

    /// Fonde `figlio` in `disco` mentre la macchina lavora.
    pub fn fondi(vm: &Vm, disco: &str, figlio: &str, av: &dyn Fn(f64)) -> Result<(), String> {
        let (u, _) = unita(vm, figlio).ok_or("disco non collegato")?;
        fondi_nodi(&sock(vm), &u, disco, figlio, av)
    }

    fn fondi_nodi(s: &Path, unita: &str, disco: &str, figlio: &str, av: &dyn Fn(f64)) -> Result<(), String> {
        let (sotto, _) = nodo(s, disco)?;
        let (sopra, _) = nodo(s, figlio)?;
        let blocchi = q(s, "query-block", json!({}))?;
        let cima = blocchi.as_array().into_iter().flatten().find(|b| b["device"] == unita).and_then(|b| b["inserted"]["node-name"].as_str().map(str::to_string)).ok_or("unità non trovata")?;
        let id = format!("fondi-{unita}");
        let mut a = json!({ "job-id": id, "device": unita, "base-node": sotto, "auto-dismiss": false });
        if cima != sopra {
            // un differenziale in mezzo: chi gli sta sopra passa alla base
            a["top-node"] = sopra.clone().into();
            a["backing-file"] = disco.into();
        }
        q(s, "block-commit", a)?;
        lavoro(s, &id, av)?;
        // i dischi aperti da noi restano aperti finché non li chiudiamo
        let grezzi = q(s, "query-named-block-nodes", json!({ "flat": true }))?;
        let _ = q(s, "blockdev-del", json!({ "node-name": sopra }));
        for n in grezzi.as_array().into_iter().flatten().filter(|n| n["drv"] == "file" && n["file"] == figlio) {
            let _ = q(s, "blockdev-del", json!({ "node-name": n["node-name"] }));
        }
        Ok(())
    }
}

#[cfg(not(unix))]
mod vivo {
    use super::*;
    const NO: &str = "Su Windows le istantanee si fanno per ora a macchina spenta.";
    pub fn crea(_vm: &Vm, _p: &Path, _u: &str, _d: &[Nuovo], _av: Avanzamento) -> Result<Option<String>, String> {
        Err(NO.into())
    }
    pub fn fondi(_vm: &Vm, _d: &str, _f: &str, _av: &dyn Fn(f64)) -> Result<(), String> {
        Err(NO.into())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::vm::{Collegamento, Controller, TipoBus};

    const MB: usize = 1 << 20;

    fn macchina(dir: &Path, dischi: &[&Path]) -> (Vm, PathBuf) {
        let mut vm = Vm { uuid: gtk::glib::uuid_string_random().to_string(), nome: "Prova".into(), ..Default::default() };
        let dispositivi = (0..)
            .zip(dischi)
            .map(|(porta, d)| Collegamento { porta, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: Some(d.to_string_lossy().into_owned()), ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false })
            .collect();
        vm.archiviazione.push(Controller { nome: "SATA".into(), bus: TipoBus::Sata, modello: "AHCI".into(), porte: 4, cache_host: true, dispositivi });
        let p = dir.join("Prova.bvm");
        config::salva_vm(&vm, &p).unwrap();
        (vm, p)
    }

    fn cartella_prova(nome: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bisarca-istantanee-{nome}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn img(a: &[&str]) {
        let o = Command::new(supporti::qemu_img()).args(a).output().unwrap();
        assert!(o.status.success(), "{a:?}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    }

    /// Riempie il megabyte `mega` del disco: gli altri restano quelli della base.
    fn scrivi(disco: &str, mega: usize, valore: u8, formato: &str) {
        let atteso = leggi(disco);
        let mut v = atteso;
        v[mega * MB..(mega + 1) * MB].fill(valore);
        let f = Path::new(disco).with_extension("scrivi");
        fs::write(&f, v).unwrap();
        img(&["convert", "-n", "-f", "raw", "-O", formato, &f.to_string_lossy(), disco]);
        fs::remove_file(f).unwrap();
    }

    fn leggi(disco: &str) -> Vec<u8> {
        let f = Path::new(disco).with_extension("leggi");
        img(&["convert", "-O", "raw", disco, &f.to_string_lossy()]);
        let v = fs::read(&f).unwrap();
        fs::remove_file(f).unwrap();
        v
    }

    /// Il primo byte di ogni megabyte.
    fn segni(vm: &Vm) -> Vec<Vec<u8>> {
        cifratura::dischi(vm).iter().map(|d| leggi(d).chunks(MB).map(|c| c[0]).collect()).collect()
    }

    fn albero(i: &Istantanea) -> String {
        format!("{}({})", i.nome, i.figli.iter().map(albero).collect::<Vec<_>>().join(" "))
    }

    fn nudo(_: f64) {}

    /// I tipi di disco di VirtualBox: Invariabile riparte da capo, Collegamento
    /// multiplo lascia ferma la base, Writethrough ignora le istantanee.
    #[test]
    fn tipi_di_disco() {
        let d = cartella_prova("tipi");
        let v: Vec<PathBuf> = ["inv", "multi", "wt"].iter().map(|n| d.join(format!("{n}.qcow2"))).collect();
        for x in &v {
            supporti::crea_disco(x, "qcow2", 4 * MB as u64, false, false).unwrap();
        }
        media::TIPI_DI_PROVA.with(|m| {
            for (x, t) in v.iter().zip([media::INVARIABILE, media::MULTIPLO, media::WRITETHROUGH]) {
                m.borrow_mut().insert(x.to_string_lossy().into_owned(), t.into());
            }
        });
        let k = Chiavi::new();
        let (_, p) = macchina(&d, &[&v[0], &v[1], &v[2]]);
        let vm = || config::carica_vm(&p).unwrap();
        let accendi_e_scrivi = |mega: usize, valore: u8| {
            proteggi_dischi(&p, &k).unwrap();
            for x in cifratura::dischi(&vm()) {
                scrivi(&x, mega, valore, "qcow2");
            }
        };
        accendi_e_scrivi(0, 1);
        assert_eq!(segni(&vm()), [[1, 0, 0, 0], [1, 0, 0, 0], [1, 0, 0, 0]]);
        assert!(v[..2].iter().all(|x| leggi(&x.to_string_lossy()).iter().all(|b| *b == 0)), "le basi non si toccano");
        accendi_e_scrivi(1, 2);
        assert_eq!(segni(&vm()), [[0, 2, 0, 0], [1, 2, 0, 0], [1, 2, 0, 0]]);
        assert_eq!(fs::read_dir(d.join("Snapshots")).unwrap().count(), 2, "il differenziale vecchio se ne va");
        // con un'istantanea l'Invariabile riparte da lei
        let u = crea(&p, "Uno", "", &k, &nudo).unwrap();
        assert_eq!(cifratura::dischi(&vm())[2], v[2].to_string_lossy());
        accendi_e_scrivi(2, 3);
        accendi_e_scrivi(3, 4);
        assert_eq!(segni(&vm()), [[0, 2, 0, 4], [1, 2, 3, 4], [1, 2, 3, 4]]);
        ripristina(&p, &u, &k).unwrap();
        assert_eq!(segni(&vm()), [[0, 2, 0, 0], [1, 2, 0, 0], [1, 2, 3, 4]]);
        elimina(&p, &u, &k, &nudo).unwrap();
        assert_eq!(segni(&vm()), [[0, 2, 0, 0], [1, 2, 0, 0], [1, 2, 3, 4]]);
        // a macchina accesa o salvata non si può
        let mut accesa = vm();
        accesa.stato = StatoVm::InEsecuzione;
        config::salva_vm(&accesa, &p).unwrap();
        assert!(crea(&p, "Due", "", &k, &nudo).unwrap_err().contains("Writethrough"));
        // con la macchina se ne va il suo Invariabile, non il disco di tutti
        let mut g = Globale::default();
        for (x, t) in v.iter().zip([media::INVARIABILE, media::MULTIPLO]) {
            media::aggiungi(&mut g, x, None);
            g.supporti.last_mut().unwrap().tipo = t.into();
        }
        assert!(config::elimina_vm(&mut g, &p, &vm()).is_empty());
        assert!(!v[0].exists() && v[1].exists());
        fs::remove_dir_all(&d).unwrap();
    }

    /// Crea, ripristina, dirama ed elimina con dischi veri di formati diversi,
    /// controllando ogni volta che cosa contengono.
    #[test]
    fn a_macchina_spenta() {
        let dir = cartella_prova("spenta");
        let (a, b) = (dir.join("a.vdi"), dir.join("b.img"));
        supporti::crea_disco(&a, "vdi", 4 * MB as u64, false, false).unwrap();
        supporti::crea_disco(&b, "raw", 4 * MB as u64, false, false).unwrap();
        let (_, p) = macchina(&dir, &[&a, &b]);
        fs::write(file_nvram(&p), "efi 1").unwrap();
        fs::create_dir_all(tpm(&p)).unwrap();
        fs::write(tpm(&p).join("x"), "tpm 1").unwrap();
        let vm = || config::carica_vm(&p).unwrap();
        let nessuna = Chiavi::new();
        let fai = |nome: &str| crea(&p, nome, "", &nessuna, &nudo).unwrap();
        let segna = |mega, v| cifratura::dischi(&vm()).iter().for_each(|d| scrivi(d, mega, v, &supporti::formato_qemu(Path::new(d))));
        let due = |v: [u8; 4]| vec![v.to_vec(), v.to_vec()];

        assert!(!modificata(&vm()));
        segna(0, 1);
        let uno = fai("Uno");
        assert_eq!(nome_proposto(&vm(), "Istantanea"), "Istantanea 1");
        assert!(!modificata(&vm()));
        fs::write(file_nvram(&p), "efi 2").unwrap();
        fs::write(tpm(&p).join("x"), "tpm 2").unwrap();
        let mut v = vm();
        v.sistema.memoria_mb += 100;
        config::salva_vm(&v, &p).unwrap();
        assert!(modificata(&vm()));
        segna(1, 2);
        let secondo = fai("Due");
        segna(2, 3);
        assert_eq!(segni(&vm()), due([1, 2, 3, 0]));
        assert_eq!(vm().nome_istantanea_corrente(), Some("Due"));

        ripristina(&p, &uno, &nessuna).unwrap();
        assert_eq!(segni(&vm()), due([1, 0, 0, 0]));
        assert_eq!(vm().sistema.memoria_mb, v.sistema.memoria_mb - 100);
        assert_eq!((fs::read_to_string(file_nvram(&p)).unwrap(), fs::read_to_string(tpm(&p).join("x")).unwrap()), ("efi 1".into(), "tpm 1".into()));
        segna(3, 9);
        let ramo = fai("Ramo");
        assert_eq!(albero(vm().istantanee.as_ref().unwrap()), "Uno(Due() Ramo())");
        // come VirtualBox: non se ne dipendono due, o una e lo stato attuale
        assert!(elimina(&p, &uno, &nessuna, &nudo).unwrap_err().contains("altre 2"));
        ripristina(&p, &uno, &nessuna).unwrap();
        elimina(&p, &secondo, &nessuna, &nudo).unwrap();
        assert!(elimina(&p, &uno, &nessuna, &nudo).unwrap_err().contains("è quella corrente"));

        ripristina(&p, &ramo, &nessuna).unwrap();
        segna(2, 7);
        let tre = fai("Tre");
        segna(0, 5);
        // in mezzo alla catena: il disco vero prende il contenuto del ramo
        elimina(&p, &uno, &nessuna, &nudo).unwrap();
        assert_eq!(albero(vm().istantanee.as_ref().unwrap()), "Ramo(Tre())");
        assert_eq!(segni(&vm()), due([5, 0, 7, 9]));
        assert_eq!(cifratura::dischi(vm().istantanee.as_ref().unwrap().macchina.as_ref().unwrap()), [a.to_string_lossy(), b.to_string_lossy()]);
        ripristina(&p, &ramo, &nessuna).unwrap();
        assert_eq!(segni(&vm()), due([1, 0, 0, 9]));
        ripristina(&p, &tre, &nessuna).unwrap();
        assert_eq!(segni(&vm()), due([1, 0, 7, 9]));
        elimina(&p, &tre, &nessuna, &nudo).unwrap();
        elimina(&p, &ramo, &nessuna, &nudo).unwrap();
        // tutto come prima della prima istantanea: due dischi e nessun resto
        let fine = vm();
        assert!(fine.istantanee.is_none() && fine.istantanea_corrente.is_none());
        assert_eq!(cifratura::dischi(&fine), [a.to_string_lossy(), b.to_string_lossy()]);
        assert_eq!(segni(&fine), due([1, 0, 7, 9]));
        assert!(!dir.join("Snapshots").exists(), "{:?}", fs::read_dir(dir.join("Snapshots")).unwrap().flatten().map(|f| f.path()).collect::<Vec<_>>());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Rinominare, spostare, clonare ed eliminare una macchina con istantanee.
    #[test]
    fn insieme_agli_altri_comandi() {
        use crate::clonazione::{self, CriterioMac, Opzioni, Quali, TipoClone};
        let radice = cartella_prova("altri");
        let dir = radice.join("Prova");
        fs::create_dir_all(&dir).unwrap();
        let d = dir.join("d.qcow2");
        supporti::crea_disco(&d, "qcow2", 4 * MB as u64, false, false).unwrap();
        let (vm, p) = macchina(&dir, &[&d]);
        let nessuna = Chiavi::new();
        let mut g = Globale { cartella_macchine: radice.clone(), ..Default::default() };
        g.registra(&vm, &p);
        let uno = crea(&p, "Uno", "", &nessuna, &nudo).unwrap();
        scrivi(&cifratura::dischi(&config::carica_vm(&p).unwrap())[0], 0, 1, "qcow2");
        crea(&p, "Due", "", &nessuna, &nudo).unwrap();
        scrivi(&cifratura::dischi(&config::carica_vm(&p).unwrap())[0], 1, 2, "qcow2");

        let mut vm = config::carica_vm(&p).unwrap();
        vm.nome = "Nuovo nome".into();
        let p = config::rinomina_vm(&mut g, &p, &mut vm, "Prova").unwrap();
        config::salva_vm(&vm, &p).unwrap();
        let altrove = radice.join("altrove");
        fs::create_dir_all(&altrove).unwrap();
        let p = crate::spostamento::sposta(&mut g, &p, &altrove, &|_| ()).unwrap();
        let vm = config::carica_vm(&p).unwrap();
        assert!(vm.tutte().iter().flat_map(|v| strati_di(v)).all(|f| Path::new(&f).starts_with(altrove.join("Nuovo nome")) && Path::new(&f).exists()));
        assert_eq!(segni(&vm), [[1, 2, 0, 0]]);

        let clona = |nome: &str, tipo, quali, istantanea: Option<&str>, g: &mut Globale| {
            let vm = config::carica_vm(&p).unwrap();
            let op = Opzioni { nome: nome.into(), cartella: radice.clone(), tipo, quali, istantanea: istantanea.map(str::to_string), mac: CriterioMac::Tutti, mantieni_nomi_dischi: false, mantieni_uuid_hardware: false };
            let piano = clonazione::prepara(&vm, &p, &op, supporti::formato_qemu).unwrap();
            clonazione::esegui(&piano, &|_| ()).unwrap();
            clonazione::registra(g, &piano);
            (piano.percorso_vm.clone(), config::carica_vm(&piano.percorso_vm).unwrap())
        };
        let solo_suoi = |v: &Vm, nome: &str| v.tutte().iter().flat_map(|v| strati_di(v)).all(|f| Path::new(&f).starts_with(radice.join(nome)));
        let (pt, tutto) = clona("Tutto", TipoClone::Completo, Quali::Tutto, None, &mut g);
        assert!(solo_suoi(&tutto, "Tutto"));
        assert_eq!((albero(tutto.istantanee.as_ref().unwrap()), segni(&tutto)), ("Uno(Due())".into(), vec![vec![1, 2, 0, 0]]));
        assert_eq!(tutto.nome_istantanea_corrente(), Some("Due"));
        assert_ne!(tutto.istantanee.as_ref().unwrap().uuid, uno);
        ripristina(&pt, &tutto.istantanee.as_ref().unwrap().uuid, &nessuna).unwrap();
        assert_eq!(segni(&config::carica_vm(&pt).unwrap()), [[0, 0, 0, 0]]);
        let (_, ramo) = clona("Ramo", TipoClone::Completo, Quali::Ramo, Some(&uno), &mut g);
        assert!(solo_suoi(&ramo, "Ramo"));
        assert_eq!((albero(ramo.istantanee.as_ref().unwrap()), segni(&ramo), ramo.nome_istantanea_corrente()), ("Uno(Due())".into(), vec![vec![0; 4]], Some("Uno")));
        let (_, com_era) = clona("Com'era", TipoClone::Completo, Quali::Corrente, Some(&uno), &mut g);
        assert!(com_era.istantanee.is_none() && segni(&com_era) == [[0; 4]] && solo_suoi(&com_era, "Com'era"));
        // collegato: l'origine prende un'istantanea, come in VirtualBox
        let (pc, collegato) = clona("Collegato", TipoClone::Collegato, Quali::Corrente, None, &mut g);
        let vm = config::carica_vm(&p).unwrap();
        assert_eq!(albero(vm.istantanee.as_ref().unwrap()), "Uno(Due(Base collegata per Nuovo nome e Collegato()))");
        assert_eq!((segni(&vm), segni(&collegato)), (vec![vec![1, 2, 0, 0]], vec![vec![1, 2, 0, 0]]));
        // e da un'istantanea l'origine non cambia
        let (_, da_uno) = clona("Da uno", TipoClone::Collegato, Quali::Corrente, Some(&uno), &mut g);
        assert!(stessa(&vm, &config::carica_vm(&p).unwrap()));
        assert_eq!(segni(&da_uno), [[0; 4]]);

        // via il clone collegato, le istantanee dell'origine si possono togliere
        assert!(config::elimina_vm(&mut g, &pc, &collegato).is_empty());
        assert!(config::elimina_vm(&mut g, &radice.join("Da uno").join("Da uno.bvm"), &da_uno).is_empty());
        while let Some(u) = config::carica_vm(&p).unwrap().istantanea_corrente {
            elimina(&p, &u, &nessuna, &nudo).unwrap();
        }
        let vm = config::carica_vm(&p).unwrap();
        assert_eq!((segni(&vm), strati_di(&vm).len()), (vec![vec![1, 2, 0, 0]], 1));
        crea(&p, "Ancora", "", &nessuna, &nudo).unwrap();
        let vm = config::carica_vm(&p).unwrap();
        assert!(config::elimina_vm(&mut g, &p, &vm).is_empty());
        assert!(!p.parent().unwrap().exists());
        fs::remove_dir_all(&radice).unwrap();
    }

    fn stessa(a: &Vm, b: &Vm) -> bool {
        serde_json::to_string(a).unwrap() == serde_json::to_string(b).unwrap()
    }

    /// Dischi cifrati: i differenziali prendono la password dei dischi.
    #[test]
    fn con_i_dischi_cifrati() {
        let dir = cartella_prova("cifrata");
        let d = dir.join("d.qcow2");
        supporti::crea_disco(&d, "qcow2", 4 * MB as u64, false, false).unwrap();
        scrivi(&d.to_string_lossy(), 0, 1, "qcow2");
        let (vm, p) = macchina(&dir, &[&d]);
        crea(&p, "In chiaro", "", &Chiavi::new(), &nudo).unwrap();
        let cambia = |attiva, chiavi: &Chiavi| {
            let vm = config::carica_vm(&p).unwrap();
            let r = cifratura::Richiesta { attiva, bit: None, password: attiva.then(|| "pw".into()) };
            let piano = cifratura::prepara(&vm, &r, &Globale::default()).unwrap();
            cifratura::esegui(&piano, chiavi, &|_| (), &std::sync::atomic::AtomicBool::new(false)).unwrap();
        };
        cambia(true, &Chiavi::new());
        // anche il disco fermo nell'istantanea
        assert!(cifratura::cifrato(&d));
        let chiavi = || -> Chiavi { config::carica_vm(&p).unwrap().tutte().iter().flat_map(|v| strati_di(v)).map(|d| (d, "pw".to_string())).collect() };
        assert!(crea(&p, "Senza password", "", &Chiavi::new(), &nudo).is_err());
        let due = crea(&p, "Due", "", &chiavi(), &nudo).unwrap();
        assert!(cifratura::cifrati(&config::carica_vm(&p).unwrap()).len() == 3);
        assert!(!prepara_eliminazione(&config::carica_vm(&p).unwrap(), &due).unwrap().da_aprire.is_empty());
        ripristina(&p, &due, &chiavi()).unwrap();
        let uno = config::carica_vm(&p).unwrap().istantanee.unwrap().uuid;
        elimina(&p, &uno, &chiavi(), &nudo).unwrap();
        elimina(&p, &due, &chiavi(), &nudo).unwrap();
        assert_eq!(cifratura::dischi(&config::carica_vm(&p).unwrap()), cifratura::dischi(&vm));
        cambia(false, &chiavi());
        assert_eq!(segni(&vm), [[1, 0, 0, 0]]);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Un disco di un'istantanea ricollegato a mano non si rovina.
    #[test]
    fn disco_fermo_ricollegato() {
        let dir = cartella_prova("fermo");
        let d = dir.join("d.qcow2");
        supporti::crea_disco(&d, "qcow2", 4 * MB as u64, false, false).unwrap();
        let (_, p) = macchina(&dir, &[&d]);
        crea(&p, "Uno", "", &Chiavi::new(), &nudo).unwrap();
        assert!(!proteggi_dischi(&p, &Chiavi::new()).unwrap());
        let mut vm = config::carica_vm(&p).unwrap();
        vm.archiviazione[0].dispositivi[0].supporto = Some(d.to_string_lossy().into_owned());
        config::salva_vm(&vm, &p).unwrap();
        assert!(proteggi_dischi(&p, &Chiavi::new()).unwrap());
        let adesso = cifratura::dischi(&config::carica_vm(&p).unwrap())[0].clone();
        assert_eq!(supporti::base(Path::new(&adesso)), Some(d));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn nomi_dei_nodi() {
        for (n, f) in [
            ("/a/b c.qcow2", "/a/b c.qcow2"),
            (r#"json:{"driver":"qcow2","encrypt.key-secret":"k","file":{"driver":"file","filename":"/a/x.qcow2"}}"#, "/a/x.qcow2"),
            (r#"json:{"backing":null,"driver":"qcow2","file.filename":"/a/y.qcow2"}"#, "/a/y.qcow2"),
        ] {
            assert_eq!(vivo::file_del_nodo(n), f);
        }
    }

    /// Una macchina vera (`BISARCA_LINUX_PROVA`, vedi caldo::test): istantanee
    /// da accesa, eliminazioni in cima e in mezzo alla catena mentre scrive sui
    /// dischi, poi il ripristino di memoria e dischi.
    #[cfg(unix)]
    fn dal_vivo(nome: &str, chipset: &str, cifra: bool) {
        use crate::caldo::test::ospite;
        use crate::esecuzione::{self, *};
        use crate::vm::*;
        use serde_json::json;
        use std::time::{Duration, Instant};
        let Ok(iso) = std::env::var("BISARCA_LINUX_PROVA") else { return };
        let dir = cartella_prova(nome);
        let (a, b) = (dir.join("a.qcow2"), dir.join("b, 2.qcow2"));
        for d in [&a, &b] {
            supporti::crea_disco(d, "qcow2", 64 << 20, false, false).unwrap();
        }
        let mut vm = Vm::nuova(nome, "Ubuntu_64", 512, 2, chipset == "ICH9", Some(iso), Some(a.to_string_lossy().into_owned()));
        vm.sistema.chipset = chipset.into();
        vm.sistema.tpm = if chipset == "ICH9" { "2.0" } else { "Nessuno" }.into();
        vm.sistema.secure_boot = false;
        vm.sistema.ordine_avvio = vec![(DispositivoAvvio::Ottico, true)];
        vm.audio.driver = "Audio Null".into();
        let seriale = dir.join("s");
        vm.porte_seriali[0] = PortaSeriale { abilitata: true, modalita: "Pipe host".into(), percorso: seriale.to_string_lossy().into_owned(), connetti_esistente: false, ..PortaSeriale::com(1) };
        vm.archiviazione.push(Controller { nome: "VirtIO".into(), bus: TipoBus::VirtioScsi, modello: "VirtIO".into(), porte: 8, cache_host: false, dispositivi: vec![Collegamento { porta: 0, dispositivo: 0, tipo: TipoDispositivo::DiscoFisso, supporto: Some(b.to_string_lossy().into_owned()), ssd: false, collegabile_a_caldo: false, live_cd: false, passthrough: false }] });
        let p = dir.join("m.bvm");
        config::salva_vm(&vm, &p).unwrap();
        if cifra {
            let r = cifratura::Richiesta { attiva: true, bit: None, password: Some("pw".into()) };
            let piano = cifratura::prepara(&vm, &r, &Globale::default()).unwrap();
            cifratura::esegui(&piano, &Chiavi::new(), &|_| (), &std::sync::atomic::AtomicBool::new(false)).unwrap();
        }
        let leggi_vm = || config::carica_vm(&p).unwrap();
        let chiavi = || -> Chiavi { cifratura::cifrati(&leggi_vm()).into_iter().map(|d| (d, "pw".to_string())).collect() };
        let accendi = || {
            let v = leggi_vm();
            let ripresa = file_stato(&p).exists();
            let (s, _) = avvia(&v, &p, crate::qemu::Schermata::Nessuna, &chiavi()).unwrap();
            config::salva_vm(&Vm { stato: StatoVm::InEsecuzione, dischi_modificati: true, ..v }, &p).unwrap();
            let t = Instant::now();
            while esecuzione::stato(&s.qmp).is_none() {
                assert!(t.elapsed() < Duration::from_secs(20), "{}", coda_registro(&p, 20));
                std::thread::sleep(Duration::from_millis(100));
            }
            if ripresa {
                completa_ripristino(&s.qmp, &file_stato(&p)).unwrap_or_else(|e| panic!("{e}\n{}", coda_registro(&p, 9)));
            }
            s
        };
        let spegni = |mut s: Sessione| {
            let _ = comando(&s.qmp, "quit", json!({}));
            let t = Instant::now();
            while s.viva() && t.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(50));
            }
            s.termina();
            s.chiudi();
            config::salva_vm(&Vm { stato: StatoVm::Spenta, ..leggi_vm() }, &p).unwrap();
        };
        let dentro = |x: &str| ospite(&seriale, x);
        let s = accendi();
        let t = Instant::now();
        while !(seriale.exists() && dentro("echo ci sono").contains("ci sono")) {
            assert!(t.elapsed() < Duration::from_secs(60), "{}", coda_registro(&p, 9));
        }
        // segno in memoria e all'inizio dei due dischi; intanto un programma scrive in fondo
        let segna = |x: &str| dentro(&format!("echo {x} >/tmp/m; for d in /dev/sd[ab]; do echo {x} | dd of=$d bs=512 conv=sync,fsync 2>/dev/null; done"));
        let guarda = || dentro("sync; echo 3 >/proc/sys/vm/drop_caches; echo $(cat /tmp/m) $(for d in /dev/sd[ab]; do dd if=$d bs=512 count=1 2>/dev/null | head -n1; done)");
        dentro("(while :; do dd if=/dev/urandom of=/dev/sdb bs=64k count=64 seek=200 conv=fsync 2>/dev/null; echo x >>/tmp/giri; done) & sleep 1");
        let fai = |n: &str| crea(&p, n, "", &Chiavi::new(), &nudo).unwrap_or_else(|e| panic!("{n}: {e}\n{}", coda_registro(&p, 9)));
        let togli_i = |u: &str| elimina(&p, u, &Chiavi::new(), &nudo).unwrap_or_else(|e| panic!("{e}\n{}", coda_registro(&p, 9)));
        segna("zero");
        let zero = fai("Zero");
        segna("uno");
        let t = Instant::now();
        let uno = fai("Uno");
        eprintln!("{nome}: istantanea in {:?}", t.elapsed());
        segna("due");
        let due = fai("Due");
        segna("tre");
        assert_eq!(guarda(), "tre tre tre");
        togli_i(&due); // in cima: la macchina torna a scrivere sul disco di «Due»
        assert_eq!(guarda(), "tre tre tre");
        let altra = fai("Altra");
        segna("quattro");
        togli_i(&zero); // in fondo alla catena
        assert_eq!(guarda(), "quattro quattro quattro");
        assert_eq!(albero(leggi_vm().istantanee.as_ref().unwrap()), "Uno(Altra())");
        assert_eq!(cifratura::dischi(leggi_vm().istantanee.as_ref().unwrap().macchina.as_ref().unwrap()), [a.to_string_lossy(), b.to_string_lossy()]);
        // in pausa resta in pausa
        comando(&s.qmp, "stop", json!({})).unwrap();
        let pausa = fai("In pausa");
        assert_eq!(esecuzione::stato(&s.qmp).as_deref(), Some("paused"));
        comando(&s.qmp, "cont", json!({})).unwrap();
        togli_i(&pausa);
        let giri = |x: &str| x.trim().parse::<u32>().unwrap_or(0);
        let prima = giri(&dentro("wc -l </tmp/giri"));
        std::thread::sleep(Duration::from_secs(1));
        assert!(giri(&dentro("wc -l </tmp/giri")) > prima, "il programma dell'ospite si è fermato");
        assert_eq!(dentro("dmesg | grep -ciE 'i/o error|blocked for'"), "0");
        // lo stato si salva ancora, e l'istantanea di una macchina salvata ha la sua memoria
        salva_stato(&s.qmp, &file_stato(&p)).unwrap();
        let mut s = s;
        while s.viva() {
            std::thread::sleep(Duration::from_millis(50));
        }
        s.chiudi();
        config::salva_vm(&Vm { stato: StatoVm::Salvata, ..leggi_vm() }, &p).unwrap();
        let salvata = crea(&p, "Salvata", "", &chiavi(), &nudo).unwrap();

        for (u, atteso) in [(&uno, "uno uno uno"), (&altra, "tre tre tre"), (&salvata, "quattro quattro quattro"), (&uno, "uno uno uno")] {
            ripristina(&p, u, &{
                let v = leggi_vm();
                v.tutte().iter().flat_map(|v| cifratura::cifrati(v)).map(|d| (d, "pw".to_string())).collect()
            })
            .unwrap();
            assert_eq!(leggi_vm().stato, StatoVm::Salvata);
            let s = accendi();
            assert_eq!(guarda(), atteso, "{}", coda_registro(&p, 9));
            segna("altro");
            assert_eq!(guarda(), "altro altro altro");
            assert_eq!(dentro("dmesg | grep -ciE 'i/o error|blocked for'"), "0");
            spegni(s);
        }
        for d in leggi_vm().tutte().iter().flat_map(|v| strati_di(v)).filter(|d| !cifratura::cifrato(Path::new(d))) {
            img(&["check", "-q", &d]);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[ignore]
    #[cfg(unix)]
    fn istantanea_viva_piix() {
        dal_vivo("viva-piix", "PIIX3", false);
    }

    #[test]
    #[ignore]
    #[cfg(unix)]
    fn istantanea_viva_efi_tpm() {
        dal_vivo("viva-efi", "ICH9", false);
    }

    #[test]
    #[ignore]
    #[cfg(unix)]
    fn istantanea_viva_cifrata() {
        dal_vivo("viva-cifrata", "PIIX3", true);
    }
}
