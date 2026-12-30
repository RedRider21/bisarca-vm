// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Configurazione globale: elenco delle VM registrate, supporti conosciuti,
//! cartella predefinita delle macchine. Equivale a VirtualBox.xml.
//!
//! Posizione: `$BISARCA_USER_HOME` se impostata (come VBOX_USER_HOME),
//! altrimenti la cartella di configurazione dell'utente + "BisarcaVM".
//! Ogni VM vive in `<cartella macchine>/<nome>/<nome>.bvm` (JSON).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::reti::{ReteNat, ReteSoloHost};
use crate::vm::Vm;

pub const FILE_GLOBALE: &str = "Bisarca.json";
pub const ESTENSIONE_VM: &str = "bvm";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VoceMacchina {
    pub uuid: String,
    pub percorso: PathBuf,
}

/// Un file di supporto (disco, ISO, floppy) noto al gestore dei supporti.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Supporto {
    pub uuid: String,
    pub percorso: PathBuf,
    /// "VDI", "VMDK", "VHD", "QCOW2", "RAW", "ISO"
    pub formato: String,
    /// Uno di `media::TIPI`; «Immutabile» segna la base di un clone collegato.
    #[serde(default = "normale")]
    pub tipo: String,
    #[serde(default)]
    pub dimensione_virtuale: u64,
    #[serde(default)]
    pub genitore: Option<String>,
    /// Disco fisso, ottico o floppy; `None` finché non si sa.
    #[serde(default)]
    pub genere: Option<crate::vm::TipoDispositivo>,
    #[serde(default)]
    pub descrizione: String,
    /// Solo per le immagini ISO create da file del computer: serve a «Modifica».
    #[serde(default)]
    pub iso: Option<ContenutoIso>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ContenutoIso {
    pub etichetta: String,
    pub voci: Vec<crate::iso_crea::VoceIso>,
}

impl Supporto {
    pub fn nuovo(percorso: &Path, formato: &str, dimensione_virtuale: u64) -> Supporto {
        Supporto {
            uuid: gtk::glib::uuid_string_random().to_string(),
            percorso: percorso.into(),
            formato: formato.into(),
            tipo: normale(),
            dimensione_virtuale,
            genitore: None,
            genere: None,
            descrizione: String::new(),
            iso: None,
        }
    }
}

fn normale() -> String {
    "Normale".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Globale {
    pub cartella_macchine: PathBuf,
    pub macchine: Vec<VoceMacchina>,
    pub supporti: Vec<Supporto>,
    pub lingua: String,
    /// Sezioni dei Dettagli richiuse con la freccia (VirtualBox le ricorda).
    pub dettagli_chiusi: Vec<String>,
    /// Riquadro Proprietà aperto nella scheda Istantanee.
    pub istantanee_proprieta: bool,
    /// Ogni quanti millisecondi si aggiorna l'Anteprima (0 = mai).
    pub anteprima_ms: u32,
    /// Gruppi dell'elenco delle macchine: ordine e stato aperto/chiuso.
    pub gruppi: Vec<crate::gruppi::GruppoSalvato>,
    /// File → Preferenze.
    pub preferenze: Preferenze,
    /// Base o Esperto, per tutto il programma.
    #[serde(default = "modalita_mancante")]
    pub modalita: Modalita,
    /// Ultimo controllo degli aggiornamenti riuscito (secondi Unix, 0 = mai).
    pub ultimo_controllo: i64,
    /// Strumento Rete.
    pub reti_nat: Vec<ReteNat>,
    pub reti_solo_host: Vec<ReteSoloHost>,
    /// Pannello Preferenze del visualizzatore dei registri.
    pub registri: AspettoRegistri,
    /// Grafici e tabella delle risorse.
    pub risorse: AspettoRisorse,
}

/// Come si vedono le risorse.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AspettoRisorse {
    pub colore1: String,
    pub colore2: String,
    /// Chiavi di `ui::risorse::COLONNE`.
    pub colonne_nascoste: Vec<String>,
    /// Nello strumento anche le macchine spente.
    pub tutte: bool,
}

impl Default for AspettoRisorse {
    fn default() -> Self {
        AspettoRisorse { colore1: "#ff00ff".into(), colore2: "#0000ff".into(), colonne_nascoste: Vec::new(), tutte: false }
    }
}

/// Come si vedono i registri.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AspettoRegistri {
    pub numeri: bool,
    pub a_capo: bool,
    pub dimensione: u32,
    /// Famiglia del carattere («» = quello a spaziatura fissa del sistema).
    pub carattere: String,
}

impl Default for AspettoRegistri {
    fn default() -> Self {
        AspettoRegistri { numeri: true, a_capo: false, dimensione: 10, carattere: String::new() }
    }
}

/// Quanto mostra l'interfaccia. Finché l'utente non sceglie vale Base, come in
/// VirtualBox, e la Home propone la scelta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Modalita {
    #[default]
    NonScelta,
    Base,
    Esperto,
    /// File scritto da una versione che non aveva la scelta: si decide leggendo.
    Mancante,
}

fn modalita_mancante() -> Modalita {
    Modalita::Mancante
}

/// Preferenze globali (File → Preferenze), le stesse di VirtualBox 7.2.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferenze {
    /// Lingua dell'interfaccia ("" = predefinita, cioè quella del sistema).
    pub lingua: String,
    /// Generale: libreria di autenticazione del server di desktop remoto.
    pub libreria_autenticazione: String,
    /// Input: scorciatoie del gestore cambiate dall'utente (azione, tasti GTK;
    /// tasti vuoti = nessuna scorciatoia).
    pub scorciatoie_gestore: Vec<(String, String)>,
    /// Input: scorciatoie della finestra della macchina (nome, tasto dopo Host).
    pub scorciatoie_macchina: Vec<(String, String)>,
    /// Tasto Host, come nome di tasto GDK (VirtualBox: Ctrl destro).
    pub tasto_host: String,
    pub acquisizione_tastiera: bool,
    /// Aggiornamento: 0 versioni finali stabili, 1 tutti i nuovi rilasci,
    /// 2 tutte le versioni finali e preliminari.
    pub canale_aggiornamenti: u8,
    pub controlla_aggiornamenti: bool,
    pub frequenza_aggiornamenti: String,
    /// Schermo: "Automatica", "Nessuna", "Consigliata".
    pub dimensione_massima: String,
    pub larghezza_massima: u32,
    pub altezza_massima: u32,
    pub fattore_scala: u32,
    /// Ridimensionamento dei caratteri del gestore, in percentuale.
    pub caratteri: u32,
    pub alza_finestra_sotto_mouse: bool,
    pub disabilita_salvaschermo: bool,
    /// Proxy: 0 rileva dall'host, 1 connessione diretta, 2 manuale.
    pub proxy: u8,
    pub proxy_url: String,
}

impl Default for Preferenze {
    fn default() -> Self {
        Preferenze {
            lingua: String::new(),
            libreria_autenticazione: "Predefinita".into(),
            scorciatoie_gestore: Vec::new(),
            scorciatoie_macchina: Vec::new(),
            tasto_host: "Control_R".into(),
            acquisizione_tastiera: true,
            canale_aggiornamenti: 0,
            controlla_aggiornamenti: false,
            frequenza_aggiornamenti: "1 giorno".into(),
            dimensione_massima: "Automatica".into(),
            larghezza_massima: 640,
            altezza_massima: 480,
            fattore_scala: 100,
            caratteri: 100,
            alza_finestra_sotto_mouse: false,
            disabilita_salvaschermo: false,
            proxy: 0,
            proxy_url: String::new(),
        }
    }
}

impl Default for Globale {
    fn default() -> Self {
        Globale {
            cartella_macchine: cartella_home().join("Bisarca VMs"),
            macchine: Vec::new(),
            supporti: Vec::new(),
            lingua: "it".into(),
            dettagli_chiusi: Vec::new(),
            istantanee_proprieta: false,
            anteprima_ms: 1000,
            registri: Default::default(),
            risorse: Default::default(),
            gruppi: Vec::new(),
            preferenze: Preferenze::default(),
            modalita: Modalita::NonScelta,
            ultimo_controllo: 0,
            reti_nat: vec![ReteNat::default()],
            reti_solo_host: vec![ReteSoloHost::default()],
        }
    }
}

/// Cartella predefinita delle macchine quando l'utente non ne ha scelta una.
pub fn cartella_macchine_predefinita() -> PathBuf {
    cartella_home().join("Bisarca VMs")
}

fn cartella_home() -> PathBuf {
    gtk::glib::home_dir()
}

/// Cartella dei dati utente di Bisarca VM.
pub fn cartella_utente() -> PathBuf {
    match std::env::var_os("BISARCA_USER_HOME") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => gtk::glib::user_config_dir().join("BisarcaVM"),
    }
}

/// Il file della configurazione globale, per accorgersi se cambia.
pub fn file_globale() -> gtk::gio::File {
    gtk::gio::File::for_path(cartella_utente().join(FILE_GLOBALE))
}

impl Globale {
    pub fn carica() -> Globale {
        let file = cartella_utente().join(FILE_GLOBALE);
        match fs::read_to_string(&file) {
            Ok(s) => serde_json::from_str(&s).map(Globale::completa).unwrap_or_else(|e| {
                eprintln!("bisarca: {} non leggibile ({e}); uso i valori predefiniti", file.display());
                Globale::default()
            }),
            Err(_) => Globale::default(),
        }
    }

    /// Chi aggiorna e ha già delle macchine continua a vedere tutto (Esperto).
    fn completa(mut self) -> Globale {
        if self.modalita == Modalita::Mancante {
            self.modalita = if self.macchine.is_empty() { Modalita::NonScelta } else { Modalita::Esperto };
        }
        self
    }

    pub fn salva(&self) -> io::Result<()> {
        let dir = cartella_utente();
        fs::create_dir_all(&dir)?;
        scrivi_atomico(&dir.join(FILE_GLOBALE), &serde_json::to_string_pretty(self)?)
    }

    /// Le VM registrate, comprese quelle che non si riescono a leggere: come in
    /// VirtualBox restano in elenco come «inaccessibili», con l'errore nella
    /// descrizione. Servono solo da mostrare: non vanno mai salvate.
    pub fn macchine_da_mostrare(&self) -> Vec<(PathBuf, Vm)> {
        self.macchine
            .iter()
            .map(|voce| {
                let vm = carica_vm(&voce.percorso).unwrap_or_else(|e| Vm {
                    uuid: voce.uuid.clone(),
                    nome: voce.percorso.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    tipo_so: "Other".into(),
                    stato: crate::vm::StatoVm::Inaccessibile,
                    descrizione: e.to_string(),
                    ..Default::default()
                });
                (voce.percorso.clone(), vm)
            })
            .collect()
    }

    /// Carica tutte le VM registrate che si possono leggere.
    pub fn carica_macchine(&self) -> Vec<(PathBuf, Vm)> {
        let mut out = Vec::new();
        for voce in &self.macchine {
            match carica_vm(&voce.percorso) {
                Ok(vm) => out.push((voce.percorso.clone(), vm)),
                Err(e) => eprintln!("bisarca: VM {} non caricata: {e}", voce.percorso.display()),
            }
        }
        out
    }

    pub fn rete_nat(&self, nome: &str) -> Option<&ReteNat> {
        self.reti_nat.iter().find(|r| r.nome == nome)
    }

    /// Conta l'interfaccia: «vboxnet0» di una macchina di VirtualBox è «bisarca0».
    pub fn rete_solo_host(&self, nome: &str) -> Option<&ReteSoloHost> {
        let i = crate::rete_host::interfaccia_solo_host(nome);
        self.reti_solo_host.iter().find(|r| crate::rete_host::interfaccia_solo_host(&r.nome) == i)
    }

    pub fn supporto(&self, percorso: &str) -> Option<&Supporto> {
        self.supporti.iter().find(|s| s.percorso == Path::new(percorso))
    }

    /// Registra una VM nuova (o già esistente su disco) nell'elenco.
    pub fn registra(&mut self, vm: &Vm, percorso: &Path) {
        if !self.macchine.iter().any(|m| m.uuid == vm.uuid) {
            self.macchine.push(VoceMacchina { uuid: vm.uuid.clone(), percorso: percorso.to_path_buf() });
        }
    }
}

pub fn carica_vm(percorso: &Path) -> io::Result<Vm> {
    let s = fs::read_to_string(percorso)?;
    let mut vm: Vm = serde_json::from_str(&s).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    // un file scritto a mano può avere meno delle quattro schede e porte
    while vm.rete.len() < 4 {
        vm.rete.push(Default::default());
    }
    while vm.porte_seriali.len() < 4 {
        let n = vm.porte_seriali.len() + 1;
        vm.porte_seriali.push(crate::vm::PortaSeriale::com(n as _));
    }
    vm.separa_mac();
    Ok(vm)
}

pub fn salva_vm(vm: &Vm, percorso: &Path) -> io::Result<()> {
    if let Some(dir) = percorso.parent() {
        fs::create_dir_all(dir)?;
    }
    scrivi_atomico(percorso, &serde_json::to_string_pretty(vm)?)
}

/// Scrive in un file temporaneo e poi lo rinomina: niente file a metà se si spegne il PC.
pub fn scrivi_atomico(percorso: &Path, contenuto: &str) -> io::Result<()> {
    let tmp = percorso.with_extension("tmp");
    fs::write(&tmp, contenuto)?;
    // Solo l'utente legge i file delle VM (possono contenere la password
    // dell'installazione non presidiata, finché non viene usata).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, percorso)
}

/// Dopo un cambio di nome rinomina, come VirtualBox, la cartella della VM
/// (se porta il vecchio nome) e il file .bvm, e aggiorna i percorsi dei dischi
/// che stavano dentro la cartella. Restituisce il nuovo percorso del file.
pub fn rinomina_vm(glob: &mut Globale, percorso: &Path, vm: &mut Vm, vecchio_nome: &str) -> io::Result<PathBuf> {
    if vm.nome == vecchio_nome {
        return Ok(percorso.to_path_buf());
    }
    let Some(dir) = percorso.parent() else { return Ok(percorso.to_path_buf()) };
    let mut nuova_dir = dir.to_path_buf();
    if dir.file_name().map(|n| n == vecchio_nome).unwrap_or(false) {
        if let Some(sopra) = dir.parent() {
            let candidata = sopra.join(&vm.nome);
            if candidata.exists() {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("La cartella {} esiste già", candidata.display())));
            }
            // chi si appoggia a dischi di questa cartella: si cercano prima, finché ci sono
            let mut tutte = glob.carica_macchine();
            tutte.push((percorso.to_path_buf(), vm.clone()));
            let ricollega = crate::spostamento::differenziali_da_ricollegare(&tutte, dir);
            fs::rename(dir, &candidata)?;
            for (disco, base, formato) in ricollega {
                let nuovo = |p: &Path| crate::spostamento::trasla(p, dir, &candidata).unwrap_or(p.to_path_buf());
                crate::spostamento::rebase(&nuovo(&disco), &nuovo(&base), &formato).map_err(|e| io::Error::other(format!("{}: {e}", disco.display())))?;
            }
            nuova_dir = candidata;
        }
    }
    let mut nuovo = nuova_dir.join(percorso.file_name().unwrap_or_default());
    if percorso.file_stem().map(|n| n == vecchio_nome).unwrap_or(false) {
        let rinominato = nuova_dir.join(format!("{}.{ESTENSIONE_VM}", vm.nome));
        fs::rename(&nuovo, &rinominato)?;
        // stato salvato e variabili UEFI si chiamano come la macchina
        for e in ["stato", "stato.json", "nvram"] {
            let f = nuovo.with_extension(e);
            if f.exists() {
                fs::rename(f, rinominato.with_extension(e))?;
            }
        }
        nuovo = rinominato;
    }
    if nuova_dir != dir {
        let sposta = |p: &Path| -> Option<PathBuf> { p.strip_prefix(dir).ok().map(|r| nuova_dir.join(r)) };
        crate::spostamento::aggiorna_vm(vm, dir, &nuova_dir);
        for s in &mut glob.supporti {
            if let Some(n) = sposta(&s.percorso) {
                s.percorso = n;
            }
        }
    }
    for m in &mut glob.macchine {
        if m.percorso == percorso {
            m.percorso = nuovo.clone();
        }
    }
    Ok(nuovo)
}

/// «Rimuovi solo»: toglie la VM dall'elenco, i file restano dove sono.
pub fn rimuovi_dall_elenco(glob: &mut Globale, uuid: &str) {
    glob.macchine.retain(|m| m.uuid != uuid);
}

/// Dischi fissi collegati alla VM, adesso o in un'istantanea. I differenziali
/// vengono prima delle loro basi, che cancellate romperebbero la catena.
fn dischi_di(vm: &Vm) -> Vec<PathBuf> {
    let mut v: Vec<String> = vm.tutte().into_iter().flat_map(crate::cifratura::dischi).collect();
    v.sort_by_key(|d| (std::cmp::Reverse(crate::supporti::strati(d).len()), d.clone()));
    v.dedup();
    v.into_iter().map(PathBuf::from).collect()
}

/// «Elimina tutti i file», come VirtualBox: toglie la VM dall'elenco e
/// cancella il suo file, lo stato salvato, la NVRAM, il TPM, i registri e i
/// dischi fissi che nessun'altra macchina registrata usa. Le immagini ISO e
/// floppy restano. Cancella la cartella solo se alla fine è vuota (dentro
/// possono esserci file dell'utente). Restituisce i file che non è riuscita a
/// cancellare.
pub fn elimina_vm(glob: &mut Globale, percorso: &Path, vm: &Vm) -> Vec<(PathBuf, String)> {
    rimuovi_dall_elenco(glob, &vm.uuid);
    // anche le basi dei dischi differenziali (cloni collegati) sono «usate»
    let usati_da_altre: Vec<PathBuf> = glob
        .carica_macchine()
        .iter()
        .flat_map(|(_, v)| dischi_di(v))
        .flat_map(|d| {
            let mut c = crate::supporti::catena(&d);
            c.insert(0, d);
            c
        })
        .collect();
    let mut errori = Vec::new();
    let mut cancella = |f: &Path| {
        let r = if f.is_dir() { fs::remove_dir_all(f) } else { fs::remove_file(f) };
        if let Err(e) = r {
            if e.kind() != io::ErrorKind::NotFound {
                errori.push((f.to_path_buf(), e.to_string()));
            }
        }
    };
    for d in dischi_di(vm) {
        if usati_da_altre.contains(&d) {
            continue;
        }
        // basi create da un clone collegato che nessuno usa più, e il disco
        // Invariabile di questa macchina, che non è fra quelli collegati
        let sua = percorso.parent();
        let basi: Vec<PathBuf> = crate::supporti::catena(&d)
            .into_iter()
            .filter(|b| !usati_da_altre.contains(b) && glob.supporto(&b.to_string_lossy()).is_some_and(|s| s.tipo == "Immutabile" || (s.tipo == crate::media::INVARIABILE && b.parent() == sua)))
            .collect();
        crate::media::parti(&d).iter().for_each(|f| cancella(f));
        glob.supporti.retain(|s| s.percorso != d);
        for b in basi {
            crate::media::parti(&b).iter().for_each(|f| cancella(f));
            glob.supporti.retain(|s| s.percorso != b);
        }
    }
    for i in vm.istantanee.iter().flat_map(|r| r.tutte()) {
        for f in crate::istantanee::accessori(vm, percorso, &i.uuid) {
            cancella(&f);
        }
    }
    let _ = fs::remove_dir(percorso.parent().unwrap_or(Path::new(".")).join(&vm.cartella_istantanee));
    let dir = percorso.parent().unwrap_or(Path::new(".")).to_path_buf();
    for f in [
        crate::esecuzione::file_stato(percorso),
        crate::esecuzione::file_stato(percorso).with_extension("stato.tmp"),
        crate::caldo::file_dello_stato(percorso),
        crate::ui::anteprima::file_salvata(percorso),
        crate::esecuzione::file_nvram(percorso),
        dir.join("tpm"),
        dir.join("Logs"),
        percorso.with_extension("tmp"),
        percorso.to_path_buf(),
    ] {
        cancella(&f);
    }
    // solo se vuota
    let _ = fs::remove_dir(&dir);
    errori
}

/// «Aggiungi» (Macchina → Aggiungi / Apri): registra una VM esistente su disco.
pub fn aggiungi_vm(glob: &mut Globale, percorso: &Path) -> Result<Vm, String> {
    let vm = carica_vm(percorso).map_err(|e| format!("Impossibile leggere il file della macchina virtuale {}.\n\n{e}", percorso.display()))?;
    if let Some(m) = glob.macchine.iter().find(|m| m.uuid == vm.uuid) {
        if m.percorso == percorso {
            return Err(format!("La macchina virtuale «{}» è già nell'elenco.", vm.nome));
        }
        return Err(format!(
            "Impossibile aggiungere la macchina virtuale «{}» da {} perché ne esiste già una con lo stesso UUID ({}), registrata da {}.",
            vm.nome,
            percorso.display(),
            vm.uuid,
            m.percorso.display()
        ));
    }
    if let Some((_, altra)) = glob.carica_macchine().iter().find(|(_, v)| v.nome == vm.nome) {
        return Err(format!("Impossibile aggiungere la macchina virtuale: esiste già una macchina chiamata «{}».", altra.nome));
    }
    glob.registra(&vm, percorso);
    Ok(vm)
}

/// Percorso predefinito del file di una nuova VM.
pub fn percorso_nuova_vm(cartella_macchine: &Path, nome: &str) -> PathBuf {
    cartella_macchine.join(nome).join(format!("{nome}.{ESTENSIONE_VM}"))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn modalita_alla_prima_lettura() {
        let leggi = |t: &str| serde_json::from_str::<Globale>(t).unwrap().completa().modalita;
        // chi aggiorna con delle macchine continua a vedere tutto
        assert_eq!(leggi(r#"{"macchine":[{"uuid":"u","percorso":"/a.bvm"}]}"#), Modalita::Esperto);
        assert_eq!(leggi(r#"{"macchine":[]}"#), Modalita::NonScelta);
        // una scelta fatta (o non ancora fatta) resta anche creando macchine
        assert_eq!(leggi(r#"{"modalita":"Base","macchine":[{"uuid":"u","percorso":"/a.bvm"}]}"#), Modalita::Base);
        assert_eq!(leggi(r#"{"modalita":"NonScelta","macchine":[{"uuid":"u","percorso":"/a.bvm"}]}"#), Modalita::NonScelta);
    }

    #[test]
    fn salva_e_ricarica_in_cartella_isolata() {
        let dir = std::env::temp_dir().join(format!("bisarca-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let vm = Vm { uuid: "u1".into(), nome: "Prova".into(), ..Default::default() };
        let p = percorso_nuova_vm(&dir, &vm.nome);
        salva_vm(&vm, &p).unwrap();
        let r = carica_vm(&p).unwrap();
        assert_eq!(r.nome, "Prova");
        let mut g = Globale { cartella_macchine: dir.clone(), ..Default::default() };
        g.registra(&vm, &p);
        g.registra(&vm, &p);
        assert_eq!(g.macchine.len(), 1);
        assert_eq!(g.carica_macchine().len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rinomina_cartella_file_e_dischi() {
        let dir = std::env::temp_dir().join(format!("bisarca-rin-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut vm = Vm { uuid: "u2".into(), nome: "Vecchia".into(), ..Default::default() };
        let p = percorso_nuova_vm(&dir, "Vecchia");
        let disco = dir.join("Vecchia").join("disco.qcow2");
        vm.archiviazione.push(crate::vm::Controller {
            nome: "SATA".into(),
            bus: crate::vm::TipoBus::Sata,
            modello: "AHCI".into(),
            porte: 1,
            cache_host: false,
            dispositivi: vec![crate::vm::Collegamento {
                porta: 0,
                dispositivo: 0,
                tipo: crate::vm::TipoDispositivo::DiscoFisso,
                supporto: Some(disco.to_string_lossy().into_owned()),
                ssd: false,
                collegabile_a_caldo: false,
                live_cd: false,
                passthrough: false,
            }],
        });
        salva_vm(&vm, &p).unwrap();
        fs::write(&disco, b"x").unwrap();
        let mut g = Globale { cartella_macchine: dir.clone(), ..Default::default() };
        g.registra(&vm, &p);
        vm.nome = "Nuova".into();
        let nuovo = rinomina_vm(&mut g, &p, &mut vm, "Vecchia").unwrap();
        assert_eq!(nuovo, dir.join("Nuova").join("Nuova.bvm"));
        assert!(nuovo.exists());
        assert!(dir.join("Nuova").join("disco.qcow2").exists());
        assert_eq!(g.macchine[0].percorso, nuovo);
        let d = vm.archiviazione[0].dispositivi[0].supporto.clone().unwrap();
        assert!(d.contains("Nuova"));
        fs::remove_dir_all(&dir).unwrap();
    }

    fn vm_con_disco(uuid: &str, nome: &str, disco: &Path) -> Vm {
        let mut vm = Vm { uuid: uuid.into(), nome: nome.into(), ..Default::default() };
        vm.archiviazione.push(crate::vm::Controller {
            nome: "SATA".into(),
            bus: crate::vm::TipoBus::Sata,
            modello: "AHCI".into(),
            porte: 1,
            cache_host: false,
            dispositivi: vec![crate::vm::Collegamento {
                porta: 0,
                dispositivo: 0,
                tipo: crate::vm::TipoDispositivo::DiscoFisso,
                supporto: Some(disco.to_string_lossy().into_owned()),
                ssd: false,
                collegabile_a_caldo: false,
                live_cd: false,
                passthrough: false,
            }],
        });
        vm
    }

    #[test]
    fn rimuovi_elimina_e_aggiungi() {
        let dir = std::env::temp_dir().join(format!("bisarca-rim-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut g = Globale { cartella_macchine: dir.clone(), ..Default::default() };
        // A ha un disco suo e uno condiviso con B
        let pa = percorso_nuova_vm(&dir, "A");
        let pb = percorso_nuova_vm(&dir, "B");
        let suo = dir.join("A").join("a.qcow2");
        let comune = dir.join("comune.qcow2");
        let mut a = vm_con_disco("ua", "A", &suo);
        let mut c = a.archiviazione[0].dispositivi[0].clone();
        c.porta = 1;
        c.supporto = Some(comune.to_string_lossy().into_owned());
        a.archiviazione[0].dispositivi.push(c);
        let b = vm_con_disco("ub", "B", &comune);
        salva_vm(&a, &pa).unwrap();
        salva_vm(&b, &pb).unwrap();
        fs::write(&suo, b"x").unwrap();
        fs::write(&comune, b"x").unwrap();
        fs::write(crate::esecuzione::file_nvram(&pa), b"x").unwrap();
        fs::create_dir_all(dir.join("A").join("Logs")).unwrap();
        g.registra(&a, &pa);
        g.registra(&b, &pb);

        // «Rimuovi solo» e poi di nuovo «Aggiungi»
        rimuovi_dall_elenco(&mut g, "ua");
        assert_eq!(g.macchine.len(), 1);
        assert!(pa.exists());
        assert_eq!(aggiungi_vm(&mut g, &pa).unwrap().nome, "A");
        assert!(aggiungi_vm(&mut g, &pa).unwrap_err().contains("già nell'elenco"));
        // una copia del file (stesso UUID) in un altro posto
        let gemella = dir.join("gemella.bvm");
        fs::copy(&pa, &gemella).unwrap();
        assert!(aggiungi_vm(&mut g, &gemella).unwrap_err().contains("stesso UUID"));
        fs::remove_file(&gemella).unwrap();
        // stesso nome con un altro uuid: rifiutata
        let copia = dir.join("copia.bvm");
        salva_vm(&Vm { uuid: "ux".into(), nome: "B".into(), ..Default::default() }, &copia).unwrap();
        assert!(aggiungi_vm(&mut g, &copia).unwrap_err().contains("chiamata «B»"));
        fs::remove_file(&copia).unwrap();

        // «Elimina tutti i file»: il disco condiviso con B resta
        let errori = elimina_vm(&mut g, &pa, &a);
        assert!(errori.is_empty(), "{errori:?}");
        assert!(!suo.exists() && !pa.exists() && !dir.join("A").exists());
        assert!(comune.exists());
        assert_eq!(g.macchine.len(), 1);

        // un file dell'utente nella cartella la salva dalla cancellazione
        fs::write(dir.join("B").join("appunti.txt"), b"mio").unwrap();
        elimina_vm(&mut g, &pb, &b);
        assert!(!comune.exists());
        assert!(dir.join("B").join("appunti.txt").exists());
        assert!(g.macchine.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
