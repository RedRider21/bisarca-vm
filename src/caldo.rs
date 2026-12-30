// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Impostazioni con la macchina accesa o con lo stato salvato: quali si
//! possono cambiare (le stesse di VirtualBox 7.2) e come arrivano subito a
//! QEMU, senza riavviare la macchina.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::esecuzione::{self, cartella_run, comando};
use crate::qemu::{self, POSTI};
use crate::vm::{CartellaCondivisa, Collegamento, Connessione, StatoVm, TipoBus, TipoDispositivo, Vm};

/// Quanto si può cambiare di una macchina.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accesso {
    /// Spenta: tutto.
    Pieno,
    /// In esecuzione o in pausa.
    Accesa,
    /// Stato salvato: l'hardware deve restare quello dello stato.
    Salvata,
}

impl Accesso {
    pub fn di(stato: StatoVm) -> Accesso {
        match stato {
            StatoVm::Spenta | StatoVm::Interrotta => Accesso::Pieno,
            StatoVm::Salvata => Accesso::Salvata,
            _ => Accesso::Accesa,
        }
    }
    pub fn pieno(self) -> bool {
        self == Accesso::Pieno
    }
    pub fn accesa(self) -> bool {
        self == Accesso::Accesa
    }
}

/// `disco` (la macchina com'è nel file) con le sole modifiche permesse di
/// `voluta`: le altre si perdono, da qualunque parte arrivino.
pub fn fondi(disco: &Vm, voluta: &Vm, accesso: Accesso) -> Vm {
    if accesso.pieno() {
        return voluta.clone();
    }
    let mut v = disco.clone();
    v.descrizione = voluta.descrizione.clone();
    v.appunti_condivisi = voluta.appunti_condivisi.clone();
    v.trascinamento = voluta.trascinamento.clone();
    v.sistema.cap_esecuzione = voluta.sistema.cap_esecuzione;
    v.interfaccia = voluta.interfaccia.clone();
    v.usb.filtri = voluta.usb.filtri.clone();
    v.cartelle_condivise = voluta.cartelle_condivise.iter().filter(|c| !c.di_passaggio).cloned().collect();
    v.audio.uscita = voluta.audio.uscita;
    v.audio.ingresso = voluta.audio.ingresso;
    let s = v.schermo.clone();
    v.schermo = voluta.schermo.clone();
    v.schermo.memoria_video_mb = s.memoria_video_mb;
    v.schermo.monitor = s.monitor;
    v.schermo.scheda = s.scheda;
    v.schermo.accelerazione_3d = s.accelerazione_3d;
    for (a, b) in v.rete.iter_mut().zip(&voluta.rete).filter(|(a, _)| a.abilitata) {
        a.connessione = b.connessione;
        a.nome = b.nome.clone();
        a.modalita_promiscua = b.modalita_promiscua.clone();
        a.cavo_collegato = b.cavo_collegato;
        a.inoltro_porte = b.inoltro_porte.clone();
    }
    let vm_uuid = v.uuid.clone();
    for (a, b) in v.archiviazione.iter_mut().zip(&voluta.archiviazione) {
        let a_caldo = accesso.accesa() && bus_a_caldo(&vm_uuid, a.bus);
        if a_caldo {
            a.dispositivi.retain(|d| !d.collegabile_a_caldo || trova(&b.dispositivi, d).is_some());
        }
        for n in &b.dispositivi {
            match a.dispositivi.iter_mut().find(|d| stesso_posto(d, n)) {
                Some(d) if d.tipo == n.tipo && d.tipo != TipoDispositivo::DiscoFisso => {
                    d.supporto = n.supporto.clone();
                    d.live_cd = n.live_cd;
                }
                Some(_) => {}
                None if a_caldo => {
                    if a.bus == TipoBus::Sata {
                        a.porte = a.porte.max(n.porta + 1);
                    }
                    a.dispositivi.push(n.clone());
                }
                None => {}
            }
        }
    }
    if accesso == Accesso::Salvata {
        v.nome = voluta.nome.clone();
        v.sistema.ordine_avvio = voluta.sistema.ordine_avvio.clone();
        v.audio.driver = voluta.audio.driver.clone();
    }
    v
}

/// Il file della macchina è cambiato dall'ultima volta? Gestore e finestra
/// della macchina sono due programmi: ognuno segue così le modifiche dell'altro.
pub fn file_cambiato(percorso: &Path, visto: &mut Option<std::time::SystemTime>) -> bool {
    let adesso = fs::metadata(percorso).and_then(|m| m.modified()).ok();
    adesso.is_some() && visto.replace(adesso.unwrap()) != adesso
}

/// Il controller della macchina accesa prende e lascia dischi anche adesso.
pub fn bus_a_caldo(uuid: &str, bus: TipoBus) -> bool {
    qemu::bus_a_caldo(bus) || (bus == TipoBus::Sata && porte_sata(uuid) > 0)
}

/// Porte SATA della macchina accesa utilizzabili a caldo.
pub fn porte_sata(uuid: &str) -> u32 {
    accesa(uuid).map_or(0, |a| a.porte_sata)
}

/// Stesse impostazioni (lo stato non conta).
pub fn stesse_impostazioni(a: &Vm, b: &Vm) -> bool {
    let foto = |v: &Vm| serde_json::to_string(&Vm { stato: StatoVm::Spenta, ..v.clone() }).unwrap_or_default();
    foto(a) == foto(b)
}

fn stesso_posto(a: &Collegamento, b: &Collegamento) -> bool {
    a.porta == b.porta && a.dispositivo == b.dispositivo
}

fn trova<'a>(v: &'a [Collegamento], d: &Collegamento) -> Option<&'a Collegamento> {
    v.iter().find(|x| stesso_posto(x, d))
}

// ------------------------------------------------- quello che QEMU ha adesso

/// Le parti della macchina accesa che possono non essere più quelle del file:
/// si scrive all'avvio, segue i cambi a caldo e accompagna lo stato salvato,
/// che si riapre solo con gli stessi dispositivi.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Accesa {
    /// Anche quelle di passaggio, ognuna col suo posto.
    pub cartelle: Vec<CartellaCondivisa>,
    pub uscita: bool,
    pub ingresso: bool,
    /// Avviata con i posti per le cartelle a caldo.
    pub posti: bool,
    /// Uscita e ingresso si cambiano subito (`esecuzione::applica_audio`).
    pub audio_vivo: bool,
    /// Porte di ogni controller SATA, che allora si usano anche a caldo
    /// (`motore::sata`); 0 = no.
    pub porte_sata: u32,
    /// Processore senza APIC (`qemu::senza_apic`).
    pub senza_apic: bool,
    /// Dispositivi USB su porte fisse (`qemu::porta_disco_usb`).
    pub porte_usb: bool,
    /// Memoria condivisa per virtiofs (ospiti Windows).
    pub memoria_condivisa: bool,
}

pub fn file_accesa(uuid: &str) -> PathBuf {
    cartella_run(uuid).join("accesa.json")
}

/// Accompagna `<macchina>.stato`.
pub fn file_dello_stato(percorso_vm: &Path) -> PathBuf {
    percorso_vm.with_extension("stato.json")
}

fn leggi(f: &Path) -> Option<Accesa> {
    serde_json::from_str(&fs::read_to_string(f).ok()?).ok()
}

/// None se la macchina è spenta o l'ha avviata una versione precedente.
pub fn accesa(uuid: &str) -> Option<Accesa> {
    leggi(&file_accesa(uuid))
}

pub fn dello_stato(percorso_vm: &Path) -> Option<Accesa> {
    leggi(&file_dello_stato(percorso_vm))
}

pub fn scrivi_accesa(uuid: &str, a: &Accesa) -> std::io::Result<()> {
    let f = file_accesa(uuid);
    let tmp = f.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string(a)?)?;
    fs::rename(tmp, f)
}

/// Le cartelle che l'ospite vede adesso.
pub fn cartelle(vm: &Vm) -> Vec<CartellaCondivisa> {
    accesa(&vm.uuid).map_or_else(|| vm.cartelle_condivise.clone(), |a| a.cartelle)
}

/// Posto di ogni cartella: chi ne ha già uno valido lo tiene, le altre
/// prendono il primo libero; oltre l'ultimo, nessuno.
pub fn posti(v: &[CartellaCondivisa]) -> Vec<Option<usize>> {
    let mut usati = [false; POSTI];
    let mut r: Vec<Option<usize>> = v
        .iter()
        .map(|c| c.posto.filter(|p| *p < POSTI && !std::mem::replace(&mut usati[*p], true)))
        .collect();
    for p in r.iter_mut().filter(|p| p.is_none()) {
        *p = usati.iter().position(|u| !u);
        if let Some(k) = *p {
            usati[k] = true;
        }
    }
    r
}

/// Assegna i posti dentro le cartelle.
pub fn con_posti(mut v: Vec<CartellaCondivisa>) -> Vec<CartellaCondivisa> {
    for (c, p) in posti(&v).into_iter().enumerate() {
        v[c].posto = p;
    }
    v
}

fn uguali(a: &CartellaCondivisa, b: &CartellaCondivisa) -> bool {
    a.nome == b.nome && a.percorso == b.percorso && a.sola_lettura == b.sola_lettura
}

// ------------------------------------------------------------- applicare

/// Porta la macchina accesa da `prima` a `dopo` (già fuse e salvate);
/// `cartelle` comprende quelle di passaggio. Bloccante: fuori dal thread
/// grafico. Restituisce quello che non è andato o che vale dal prossimo avvio.
pub fn applica(prima: &Vm, dopo: &Vm, cartelle: &[CartellaCondivisa], percorso: &Path) -> Vec<String> {
    let run = cartella_run(&dopo.uuid);
    let sock = run.join("qmp.sock");
    let mut avvisi = Vec::new();
    if let Err(e) = comando(&sock, "query-status", json!({})) {
        // si è spenta con la finestra aperta: vale dal prossimo avvio
        eprintln!("bisarca: impostazioni non applicate subito: {e}");
        return avvisi;
    }
    let mut nota = |r: Result<(), String>| avvisi.extend(r.err());
    if prima.sistema.cap_esecuzione != dopo.sistema.cap_esecuzione {
        nota(limite_cpu(&sock, dopo.sistema.cap_esecuzione));
    }
    for (i, (a, b)) in prima.rete.iter().zip(&dopo.rete).enumerate().filter(|(_, (a, _))| a.abilitata) {
        nota(rete(&sock, i, a, b));
    }
    for r in unita(&sock, prima, dopo) {
        nota(Err(r));
    }
    for r in condivise(&run, &sock, dopo, cartelle) {
        nota(Err(r));
    }
    nota(remoto(&run, &sock, prima, dopo));
    nota(registrazione(&run, prima, dopo, percorso));
    nota(esecuzione::applica_audio(&sock, dopo));
    let audio = accesa(&dopo.uuid).unwrap_or(Accesa { uscita: prima.audio.uscita, ingresso: prima.audio.ingresso, ..Default::default() });
    let cambiato = (prima.audio.uscita, prima.audio.ingresso) != (dopo.audio.uscita, dopo.audio.ingresso);
    if dopo.audio.abilitato && cambiato && (audio.uscita, audio.ingresso) != (dopo.audio.uscita, dopo.audio.ingresso) {
        nota(Err("Uscita e ingresso audio cambieranno quando spegnerai e riaccenderai la macchina.".into()));
    }
    avvisi
}

/// Un comando del monitor di QEMU: risponde con un testo, vuoto se va bene.
fn monitor(sock: &Path, riga: &str) -> Result<String, String> {
    let r = comando(sock, "human-monitor-command", json!({ "command-line": riga }))?;
    let t = r.as_str().unwrap_or_default().trim().to_string();
    // chi riesce non dice niente, «OK» o «… removed»: il resto è un errore
    let problema = t.lines().filter(|l| !l.starts_with("warning:")).collect::<Vec<_>>().join(" ");
    if problema.is_empty() || problema == "OK" || problema.ends_with("removed") {
        Ok(problema)
    } else {
        Err(problema.trim_start_matches("Error: ").to_string())
    }
}

/// Un argomento fra virgolette per il monitor, che le riconosce solo se
/// racchiudono tutto l'argomento.
fn fra_virgolette(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn limite_cpu(sock: &Path, percento: u32) -> Result<(), String> {
    if !crate::motore::limite_cpu() {
        return Err("Il limite di esecuzione del processore richiede il QEMU incluso nel pacchetto di Bisarca.".into());
    }
    comando(sock, "bisarca-limite-cpu", json!({ "percent": percento.clamp(1, 100) })).map(drop)
}

// ------------------------------------------------------------------ rete

fn rete(sock: &Path, i: usize, a: &crate::vm::SchedaRete, b: &crate::vm::SchedaRete) -> Result<(), String> {
    let cavo = |su: bool| comando(sock, "set_link", json!({ "name": format!("nic{i}"), "up": su })).map(drop);
    let problema = |e: String| format!("Scheda {}: {e}", i + 1);
    let stessa = a.connessione == b.connessione
        && (matches!(b.connessione, Connessione::Nat | Connessione::NonConnessa) || (a.nome == b.nome && a.modalita_promiscua == b.modalita_promiscua));
    if stessa {
        if b.connessione == Connessione::Nat {
            // una regola alla volta: i collegamenti aperti restano
            for r in a.inoltro_porte.iter().filter(|r| !b.inoltro_porte.contains(r)) {
                monitor(sock, &format!("hostfwd_remove net{i} {}", qemu::inoltro_host(r))).or_else(|e| if e.contains("not found") { Ok(e) } else { Err(problema(e)) })?;
            }
            for r in b.inoltro_porte.iter().filter(|r| !a.inoltro_porte.contains(r)) {
                monitor(sock, &format!("hostfwd_add net{i} {}", qemu::regola_inoltro(r))).map_err(|e| {
                    problema(format!("la regola di inoltro «{}» non si può attivare; forse la porta {} è già in uso ({e}).", r.nome, r.porta_host))
                })?;
            }
        }
        return if a.cavo_collegato != b.cavo_collegato { cavo(b.cavo_collegato).map_err(problema) } else { Ok(()) };
    }

    let cartella = (crate::motore::versione_qemu() >= (9, 2)).then(crate::rete::cartella);
    let mut avvisi = Vec::new();
    let mut prepara = |n: &crate::vm::SchedaRete| -> Result<Option<String>, String> {
        let mut reti = Vec::new();
        let c = qemu::collegamento_rete(n, i, cartella.as_deref(), &mut reti, &mut avvisi)?;
        for (tipo, nome, scheda) in &reti {
            crate::rete::assicura(*tipo, nome, *scheda)?;
        }
        Ok(c)
    };
    if crate::rete_host::versione_richiesta(std::slice::from_ref(b)).is_some_and(crate::rete_host::permesso_mancante) {
        // la stessa richiesta (con la password) dell'avvio
        crate::rete_host::concedi_permesso().map_err(|e| problema(format!("permesso per usare la rete del computer non concesso: {e}")))?;
    }
    // prima si prepara la rete nuova: se non si può, quella di adesso resta
    let nuova = prepara(b).map_err(|e| if e.starts_with("Scheda") { e } else { problema(e) })?;
    let collega = |c: &Option<String>| -> Result<(), String> {
        let Some(c) = c else { return Ok(()) };
        aggiungi_rete(sock, c)?;
        monitor(sock, &format!("netdev_add {}", qemu::porta_hub(i))).map(drop)
    };
    let stacca = || {
        for n in ["hub", "net"] {
            let _ = comando(sock, "netdev_del", json!({ "id": format!("{n}{i}") }));
        }
    };
    // l'ospite vede il cavo staccarsi e, riattaccato, chiede un indirizzo nuovo
    cavo(false).map_err(problema)?;
    stacca();
    let esito = collega(&nuova);
    if esito.is_err() {
        stacca();
        let _ = prepara(a).and_then(|c| collega(&c));
    }
    std::thread::sleep(Duration::from_millis(800));
    cavo(b.cavo_collegato).map_err(problema)?;
    esito.map_err(|e| problema(format!("la nuova rete non si può collegare, resta quella di prima ({e}).")))?;
    avvisi.into_iter().next().map_or(Ok(()), Err)
}

/// Il monitor non conosce le proprietà annidate (`addr.path=…`) di «stream» e
/// «dgram»: per quelle si passa dal comando JSON.
fn aggiungi_rete(sock: &Path, riga: &str) -> Result<(), String> {
    if riga.starts_with("stream,") || riga.starts_with("dgram,") {
        comando(sock, "netdev_add", in_json(riga)).map(drop)
    } else {
        monitor(sock, &format!("netdev_add {}", fra_virgolette(riga))).map(drop)
    }
}

/// «tipo,chiave=valore,a.b=valore» della riga di comando → argomenti JSON.
fn in_json(riga: &str) -> serde_json::Value {
    let mut pezzi = vec![String::new()];
    let mut c = riga.chars().peekable();
    while let Some(x) = c.next() {
        if x == ',' && c.next_if_eq(&',').is_none() {
            pezzi.push(String::new());
        } else {
            pezzi.last_mut().unwrap().push(x);
        }
    }
    let mut r = json!({ "type": pezzi.remove(0) });
    for p in &pezzi {
        let (chiave, valore) = p.split_once('=').unwrap_or((p, "on"));
        let valore = match valore {
            "on" => json!(true),
            "off" => json!(false),
            v if chiave.starts_with("reconnect") => v.parse::<i64>().map_or_else(|_| json!(v), |n| json!(n)),
            v => json!(v),
        };
        let mut dove = &mut r;
        for k in chiave.split('.') {
            if !dove.is_object() {
                *dove = json!({});
            }
            dove = &mut dove[k];
        }
        *dove = valore;
    }
    r
}

// ---------------------------------------------------------- dischi e lettori

fn unita(sock: &Path, prima: &Vm, dopo: &Vm) -> Vec<String> {
    let mut errori = Vec::new();
    for (ci, (a, b)) in prima.archiviazione.iter().zip(&dopo.archiviazione).enumerate() {
        for d in a.dispositivi.iter().filter(|d| trova(&b.dispositivi, d).is_none()) {
            if let Err(e) = togli_dispositivo(sock, &format!("x{}", qemu::nome_unita(ci, d))) {
                errori.push(format!("{} ({}): {e}", b.nome, b.nome_posizione(d.porta, d.dispositivo)));
            }
        }
        for d in &b.dispositivi {
            let r = match trova(&a.dispositivi, d) {
                Some(v) if v.supporto != d.supporto && d.tipo != TipoDispositivo::DiscoFisso => cambia_supporto(sock, &qemu::nome_unita(ci, d), d.supporto.as_deref()),
                Some(_) => Ok(()),
                None => aggiungi_unita(sock, dopo, ci, b, d),
            };
            if let Err(e) = r {
                errori.push(format!("{} ({}): {e}", b.nome, b.nome_posizione(d.porta, d.dispositivo)));
            }
        }
    }
    errori
}

/// Mette (o toglie, con None) il disco di un lettore ottico o floppy.
pub fn cambia_supporto(sock: &Path, unita: &str, supporto: Option<&str>) -> Result<(), String> {
    match supporto.filter(|s| !s.is_empty()) {
        None => comando(sock, "eject", json!({ "device": unita, "force": true })),
        Some(f) => {
            let mut a = json!({ "device": unita, "filename": f, "format": "raw", "force": true });
            // un lettore del computer: è QEMU a riconoscerlo
            if let Some(dev) = crate::vm::unita_host(f) {
                a["filename"] = json!(dev);
            }
            comando(sock, "blockdev-change-medium", a)
        }
    }
    .map(drop)
}

fn aggiungi_unita(sock: &Path, vm: &Vm, ci: usize, c: &crate::vm::Controller, d: &Collegamento) -> Result<(), String> {
    let nome = qemu::nome_unita(ci, d);
    let ottico = d.tipo == TipoDispositivo::LettoreOttico;
    let mut spec = format!("if=none,id={nome}");
    match d.supporto.as_deref().filter(|s| !s.is_empty()) {
        Some(f) if ottico => match crate::vm::unita_host(f) {
            Some(dev) => spec.push_str(&format!(",file={},driver=host_cdrom", qemu::esc(dev))),
            None => spec.push_str(&format!(",file={},format=raw", qemu::esc(f))),
        },
        Some(f) => {
            if crate::supporti::strati(f).iter().any(|s| crate::cifratura::cifrato(Path::new(s))) {
                return Err("un disco cifrato si collega solo a macchina spenta: sarà collegato dal prossimo avvio, che ne chiederà la password.".into());
            }
            let tipo = crate::media::tipo(f);
            if matches!(tipo.as_str(), crate::media::INVARIABILE | crate::media::MULTIPLO) {
                return Err(format!("un disco di tipo {tipo} si collega solo a macchina spenta: sarà collegato dal prossimo avvio."));
            }
            let aio = if crate::motore::io_uring() { ",aio=io_uring" } else { "" };
            let cache = if c.cache_host { "writeback" } else { "none" };
            spec.push_str(&format!(",file={},format={},cache={cache}{aio}", qemu::esc(f), qemu::formato(f)));
        }
        None if ottico => {}
        None => return Err("manca il file del disco.".into()),
    }
    if ottico {
        spec.push_str(",media=cdrom,readonly=on");
    }
    let ssd = if d.ssd { ",rotation_rate=1" } else { "" };
    let insieme = qemu::condiviso(d);
    let dev = match c.bus {
        TipoBus::VirtioScsi if ottico => format!("scsi-cd,drive={nome},bus=ctl{ci}.0,scsi-id={}", d.porta),
        TipoBus::VirtioScsi => format!("scsi-hd{ssd}{insieme},drive={nome},bus=ctl{ci}.0,scsi-id={}", d.porta),
        TipoBus::Sata if porte_sata(&vm.uuid) == 0 => return Err("il controller SATA di questa macchina non accetta dischi a caldo: sarà collegato dal prossimo avvio.".into()),
        TipoBus::Sata if d.porta >= porte_sata(&vm.uuid) => return Err("la macchina è partita con meno porte SATA: sarà collegato dal prossimo avvio.".into()),
        TipoBus::Sata => {
            let (tipo, ssd) = if ottico { ("ide-cd", "") } else { ("ide-hd", ssd) };
            format!("{tipo}{ssd}{insieme},drive={nome},bus=ctl{ci}.{}{}", d.porta, qemu::SATA_REMOVIBILE)
        }
        TipoBus::Usb => format!("usb-storage{insieme},drive={nome},serial={},{}", qemu::serie_usb(ci, d.porta), qemu::porta_disco_usb(vm, ci, d.porta, accesa(&vm.uuid).is_some_and(|a| a.porte_usb))),
        _ => return Err("QEMU collega a macchina accesa solo dischi e lettori SATA, USB e virtio-scsi: sarà collegato dal prossimo avvio.".into()),
    };
    // «drive_add» dice OK, oppure il motivo
    monitor(sock, &format!("drive_add 0 {}", fra_virgolette(&spec)))?;
    monitor(sock, &format!("device_add {dev},id=x{nome}")).map(drop).inspect_err(|_| {
        let _ = monitor(sock, &format!("drive_del {nome}"));
    })
}

/// Toglie un dispositivo e aspetta che l'ospite lo lasci.
fn togli_dispositivo(sock: &Path, id: &str) -> Result<(), String> {
    comando(sock, "device_del", json!({ "id": id }))?;
    let inizio = Instant::now();
    loop {
        let c_e = comando(sock, "qom-list", json!({ "path": "/machine/peripheral" }))?.as_array().is_some_and(|v| v.iter().any(|x| x["name"] == id));
        if !c_e {
            break;
        }
        if inizio.elapsed() > Duration::from_secs(8) {
            return Err("il sistema ospite non lo ha ancora lasciato (in pausa, non ancora avviato o in uso): sparirà appena lo lascia, al più tardi allo spegnimento.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // l'immagine si chiude un attimo dopo: prima di allora non si può ricollegare
    if let Some(unita) = id.strip_prefix('x') {
        while comando(sock, "query-block", json!({}))?.as_array().is_some_and(|v| v.iter().any(|b| b["device"] == unita)) {
            if inizio.elapsed() > Duration::from_secs(12) {
                return Err("il dispositivo è stato tolto, ma il suo file è ancora in uso.".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}

// ------------------------------------------------------- cartelle condivise

fn condivise(run: &Path, sock: &Path, vm: &Vm, volute: &[CartellaCondivisa]) -> Vec<String> {
    let Some(mut adesso) = accesa(&vm.uuid) else {
        return if vm.cartelle_condivise.is_empty() { Vec::new() } else { vec!["Le cartelle condivise cambieranno quando spegnerai e riaccenderai la macchina, avviata con una versione precedente di Bisarca.".into()] };
    };
    let mut errori = Vec::new();
    let windows = vm.tipo().famiglia == "Microsoft Windows";
    let q35 = qemu::usa_q35(vm);
    let mut restano: Vec<CartellaCondivisa> = Vec::new();
    for c in std::mem::take(&mut adesso.cartelle) {
        if let Some(v) = volute.iter().find(|v| uguali(v, &c)) {
            // montaggio automatico e punto non riguardano QEMU
            restano.push(CartellaCondivisa { posto: c.posto, ..v.clone() });
            continue;
        }
        let esito = match c.posto.filter(|_| adesso.posti) {
            None => Err("si potrà togliere solo spegnendo la macchina.".to_string()),
            Some(k) => {
                if !windows {
                    esecuzione::smonta_cartella(&run.join("qga.sock"), &c.nome);
                }
                togli_dispositivo(sock, &format!("cartella{k}")).inspect(|_| {
                    if windows {
                        let _ = comando(sock, "chardev-remove", json!({ "id": format!("vfs{k}") }));
                    }
                })
            }
        };
        if let Err(e) = esito {
            errori.push(format!("Cartella condivisa «{}»: {e}", c.nome));
            restano.push(c);
        }
    }
    for v in volute {
        if restano.iter().any(|r| uguali(v, r)) {
            continue;
        }
        let k = (0..POSTI).find(|k| !restano.iter().any(|r| r.posto == Some(*k)));
        let esito = match k {
            _ if !adesso.posti => Err("sarà disponibile dal prossimo avvio della macchina.".to_string()),
            _ if windows && !adesso.memoria_condivisa => {
                Err("in Windows la prima cartella condivisa si può aggiungere solo a macchina spenta (virtiofs vuole la memoria condivisa fin dall'avvio): sarà disponibile dal prossimo avvio.".to_string())
            }
            None => Err(format!("a macchina accesa si arriva a {POSTI} cartelle: sarà disponibile dal prossimo avvio.")),
            Some(k) => aggiungi_cartella(run, sock, v, k, windows, q35).map(|_| k),
        };
        match esito {
            Ok(k) => restano.push(CartellaCondivisa { posto: Some(k), ..v.clone() }),
            Err(e) => errori.push(format!("Cartella condivisa «{}»: {e}", v.nome)),
        }
    }
    adesso.cartelle = restano;
    if let Err(e) = scrivi_accesa(&vm.uuid, &adesso) {
        errori.push(e.to_string());
    }
    errori
}

fn aggiungi_cartella(run: &Path, sock: &Path, c: &CartellaCondivisa, k: usize, windows: bool, q35: bool) -> Result<(), String> {
    if !Path::new(&c.percorso).is_dir() {
        return Err(format!("{} non esiste.", c.percorso));
    }
    let dove = qemu::bus_del_posto(q35, k);
    let tag = qemu::esc(&c.nome);
    if windows {
        let s = run.join(format!("vfs{k}.sock"));
        let _ = fs::remove_file(&s);
        let mut figlio = esecuzione::avvia_virtiofsd(run, k, &s, &c.percorso, c.sola_lettura)?;
        let id = format!("vfs{k}");
        let indirizzo = json!({ "type": "unix", "data": { "path": s.to_string_lossy() } });
        let esito = comando(sock, "chardev-add", json!({ "id": id, "backend": { "type": "socket", "data": { "addr": indirizzo, "server": false } } }))
            .and_then(|_| monitor(sock, &format!("device_add {}", fra_virgolette(&format!("vhost-user-fs-pci,chardev={id},id=cartella{k},{dove},tag={tag}")))));
        if esito.is_err() {
            let _ = comando(sock, "chardev-remove", json!({ "id": id }));
            let _ = figlio.kill();
        }
        // finisce da solo quando QEMU lascia il socket
        std::thread::spawn(move || figlio.wait());
        return esito.map(drop);
    }
    collega_posto(run, k, &c.percorso).map_err(|e| e.to_string())?;
    let ro = if c.sola_lettura { "ro" } else { "" };
    monitor(sock, &format!("device_add {}", fra_virgolette(&format!("virtio-9p-pci,fsdev=caldo{k}{ro},id=cartella{k},{dove},mount_tag={tag}")))).map(drop)
}

/// Il posto `k` di QEMU porta a `cartella`.
fn collega_posto(run: &Path, k: usize, cartella: &str) -> std::io::Result<()> {
    let dir = run.join("posti");
    fs::create_dir_all(&dir)?;
    let l = dir.join(k.to_string());
    if l.symlink_metadata().is_ok() {
        fs::remove_file(&l)?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(cartella, &l)?;
    #[cfg(not(unix))]
    let _ = cartella;
    Ok(())
}

// ------------------------------------------- schermo remoto e registrazione

const CON_3D: &str = "QEMU non può usare l'accelerazione 3D insieme allo schermo remoto o alla registrazione: funzioneranno dal prossimo avvio, senza 3D.";

fn remoto(run: &Path, sock: &Path, prima: &Vm, dopo: &Vm) -> Result<(), String> {
    let chiave = |v: &Vm| {
        let s = &v.schermo;
        s.desktop_remoto.then(|| (s.porta_remota.clone(), s.autenticazione_remota.clone(), s.password_remota.clone(), s.connessioni_multiple))
    };
    if chiave(prima) == chiave(dopo) {
        return Ok(());
    }
    crate::remoto::ferma(run);
    let s = &dopo.schermo;
    if !s.desktop_remoto {
        return Ok(());
    }
    if !run.join("remoto.sock").exists() {
        return Err(CON_3D.into());
    }
    if s.autenticazione_remota != "Nessuna" {
        if s.password_remota.is_empty() {
            return Err(qemu::SENZA_PASSWORD.into());
        }
        comando(sock, "set_password", json!({ "protocol": "vnc", "password": s.password_remota, "display": "remoto" }))
            .map_err(|e| format!("Schermo remoto: la password non è stata accettata ({e})."))?;
    }
    crate::remoto::avvia(dopo, run)
}

fn registrazione(run: &Path, prima: &Vm, dopo: &Vm, percorso: &Path) -> Result<(), String> {
    match (prima.schermo.registrazione, dopo.schermo.registrazione) {
        (true, false) => {
            crate::registrazione::ferma(run);
            Ok(())
        }
        (false, true) => {
            if !run.join("registra.sock").exists() {
                return Err(CON_3D.into());
            }
            let mut vm = dopo.clone();
            if let Some(a) = accesa(&vm.uuid) {
                vm.audio.uscita = a.uscita;
                vm.audio.ingresso = a.ingresso;
            }
            crate::registrazione::avvia_per(&vm, percorso, run)
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
pub mod test {
    use super::*;
    use crate::vm::*;

    fn cartella(nome: &str, posto: Option<usize>) -> CartellaCondivisa {
        CartellaCondivisa { nome: nome.into(), percorso: "/tmp".into(), posto, ..Default::default() }
    }

    #[test]
    fn posti_stabili() {
        let v = [cartella("a", None), cartella("b", Some(0)), cartella("c", Some(0)), cartella("d", Some(99))];
        assert_eq!(posti(&v), [Some(1), Some(0), Some(2), Some(3)]);
        let tante: Vec<_> = (0..POSTI + 1).map(|_| cartella("x", None)).collect();
        assert_eq!(posti(&tante).last(), Some(&None));
        // togliere la prima non sposta le altre
        let mut v = con_posti(v.to_vec());
        v.remove(0);
        assert_eq!(posti(&v), [Some(0), Some(2), Some(3)]);
    }

    fn disco(porta: u32, tipo: TipoDispositivo, a_caldo: bool) -> Collegamento {
        Collegamento { porta, dispositivo: 0, tipo, supporto: Some(format!("/d{porta}")), ssd: false, collegabile_a_caldo: a_caldo, live_cd: false, passthrough: false }
    }

    #[test]
    fn solo_le_modifiche_permesse() {
        let mut a = Vm { nome: "A".into(), ..Default::default() };
        let ctl = |bus, dispositivi| Controller { nome: "c".into(), bus, modello: String::new(), porte: 8, cache_host: false, dispositivi };
        a.archiviazione = vec![
            ctl(TipoBus::Sata, vec![disco(0, TipoDispositivo::DiscoFisso, true), disco(1, TipoDispositivo::LettoreOttico, false)]),
            ctl(TipoBus::VirtioScsi, vec![disco(0, TipoDispositivo::DiscoFisso, false), disco(1, TipoDispositivo::DiscoFisso, true)]),
        ];
        let mut b = a.clone();
        b.nome = "B".into();
        b.descrizione = "x".into();
        b.sistema.memoria_mb += 100;
        b.sistema.cap_esecuzione = 40;
        b.schermo.monitor = 5;
        b.schermo.desktop_remoto = true;
        b.audio.driver = "OSS".into();
        b.rete[0].cavo_collegato = false;
        b.rete[0].mac = "000000000000".into();
        b.rete[1].abilitata = true;
        b.rete[1].nome = "y".into();
        b.cartelle_condivise = vec![cartella("fissa", None), CartellaCondivisa { di_passaggio: true, ..cartella("breve", None) }];
        b.archiviazione[0].dispositivi = vec![disco(1, TipoDispositivo::LettoreOttico, false), disco(2, TipoDispositivo::DiscoFisso, false)];
        b.archiviazione[0].dispositivi[0].supporto = None;
        b.archiviazione[1].dispositivi = vec![disco(4, TipoDispositivo::DiscoFisso, true)];

        let f = fondi(&a, &b, Accesso::Accesa);
        assert_eq!((f.nome.as_str(), f.descrizione.as_str(), f.sistema.cap_esecuzione), ("A", "x", 40));
        assert_eq!((f.sistema.memoria_mb, f.schermo.monitor, f.schermo.desktop_remoto), (a.sistema.memoria_mb, a.schermo.monitor, true));
        assert_eq!(f.audio.driver, a.audio.driver);
        assert!(!f.rete[0].cavo_collegato && f.rete[0].mac == a.rete[0].mac && !f.rete[1].abilitata && f.rete[1].nome.is_empty());
        assert_eq!(f.cartelle_condivise.iter().map(|c| c.nome.as_str()).collect::<Vec<_>>(), ["fissa"]);
        let porte = |v: &Vm, c: usize| v.archiviazione[c].dispositivi.iter().map(|d| d.porta).collect::<Vec<_>>();
        // SATA: solo il disco nel lettore; virtio-scsi: via quello a caldo, dentro il nuovo
        assert_eq!((porte(&f, 0), porte(&f, 1)), (vec![0, 1], vec![0, 4]));
        assert_eq!(f.archiviazione[0].dispositivi[1].supporto, None);

        let s = fondi(&a, &b, Accesso::Salvata);
        assert_eq!((s.nome.as_str(), s.audio.driver.as_str(), s.sistema.memoria_mb), ("B", "OSS", a.sistema.memoria_mb));
        assert_eq!((porte(&s, 0), porte(&s, 1)), (vec![0, 1], vec![0, 1]));
        assert_eq!(fondi(&a, &b, Accesso::Pieno).nome, "B");
    }

    #[test]
    fn virgolette_del_monitor() {
        assert_eq!(
            in_json("stream,id=net0,server=off,addr.type=unix,addr.path=/r/a,,b.sock,reconnect-ms=1000"),
            json!({ "type": "stream", "id": "net0", "server": false, "addr": { "type": "unix", "path": "/r/a,b.sock" }, "reconnect-ms": 1000 })
        );
        assert_eq!(fra_virgolette(r#"a "b" \c"#), r#""a \"b\" \\c""#);
    }

    /// Un comando nel terminale seriale del Linux di prova.
    #[cfg(unix)]
    pub fn ospite(s: &Path, comando: &str) -> String {
        use std::io::{Read, Write};
        let mut c = std::os::unix::net::UnixStream::connect(s).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        c.write_all(format!("echo INI\"\"ZIO; {comando}; echo FI\"\"NE\n").as_bytes()).unwrap();
        let (mut r, mut b) = (Vec::new(), [0u8; 4096]);
        while !r.windows(4).any(|w| w == b"FINE") {
            match c.read(&mut b) {
                Ok(n) if n > 0 => r.extend(&b[..n]),
                _ => break,
            }
        }
        let t = String::from_utf8_lossy(&r).replace('\r', "");
        // dopo l'eco di quello che si è scritto
        t.rsplit_once("INIZIO").map(|(_, d)| d.split("FINE").next().unwrap_or_default().trim().to_string()).unwrap_or(t)
    }

    #[cfg(unix)]
    fn pagina(porta: u16) -> String {
        use std::io::{Read, Write};
        let mut s = String::new();
        if let Ok(mut c) = std::net::TcpStream::connect(("127.0.0.1", porta)) {
            let _ = c.set_read_timeout(Some(Duration::from_secs(4)));
            let _ = c.write_all(b"GET / HTTP/1.0\r\n\r\n");
            let _ = c.read_to_string(&mut s);
        }
        s
    }

    /// Cambia tutto quello che si può con un Linux vero acceso, salva lo stato e
    /// lo riprende. `BISARCA_LINUX_PROVA=<iso>`: un Linux con 9p, virtiofs,
    /// virtio-scsi e usb-storage, una shell su ttyS0, «udhcpc» e un server web
    /// sulla porta 80; scrive PRONTO sulla console quando è partito.
    #[cfg(unix)]
    fn a_caldo(nome: &str, chipset: &str, so: &str, base: u16) {
        use crate::esecuzione::*;
        let Ok(iso) = std::env::var("BISARCA_LINUX_PROVA") else {
            eprintln!("BISARCA_LINUX_PROVA non impostata: prova saltata");
            return;
        };
        let windows = so.starts_with("Windows");
        let dir = std::env::temp_dir().join(format!("bisarca-caldo-{nome}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (c, f) in [("una", "uno"), ("due ,\"x", "due"), ("tre", "tre")] {
            fs::create_dir_all(dir.join(c)).unwrap();
            fs::write(dir.join(c).join("file"), f).unwrap();
        }
        let percorso_disco = |n: &str| dir.join(n).to_string_lossy().into_owned();
        for n in ["a b.qcow2", "c,d.qcow2", "s,a ta.qcow2"] {
            crate::supporti::crea_disco(Path::new(&percorso_disco(n)), "qcow2", 32 << 20, false, false).unwrap();
        }
        let mut vm = Vm::nuova(nome, so, 512, 1, false, Some(iso.clone()), None);
        vm.uuid = format!("00000000-0000-4000-8000-0000ca1d{base:04x}");
        vm.sistema.chipset = chipset.into();
        let senza_apic = nome.contains("apic");
        vm.sistema.io_apic = !senza_apic;
        vm.sistema.tpm = "Nessuno".into();
        vm.sistema.firmware = Firmware::Bios;
        vm.sistema.secure_boot = false;
        vm.sistema.ordine_avvio = vec![(DispositivoAvvio::Ottico, true)];
        vm.usb.abilitato = true;
        // un controller USB diverso per prova
        vm.usb.controller = match base {
            27900 => ControllerUsb::Ehci,
            27920 => ControllerUsb::Ohci,
            _ => ControllerUsb::Xhci,
        };
        vm.audio.driver = "Audio Null".into();
        vm.rete[0].modello = ModelloScheda::Virtio;
        vm.porte_seriali[0].abilitata = true;
        vm.porte_seriali[0].modalita = "Pipe host".into();
        vm.porte_seriali[0].connetti_esistente = false;
        let seriale = dir.join("s");
        vm.porte_seriali[0].percorso = seriale.to_string_lossy().into_owned();
        // la ISO dell'avvio può stare sull'IDE: serve comunque un controller SATA
        if !vm.archiviazione.iter().any(|c| c.bus == TipoBus::Sata) {
            vm.archiviazione.push(Controller { nome: "SATA".into(), bus: TipoBus::Sata, modello: "AHCI".into(), porte: 9, cache_host: false, dispositivi: vec![] });
        }
        for (bus, m) in [(TipoBus::VirtioScsi, "VirtIO"), (TipoBus::Usb, "USB")] {
            vm.archiviazione.push(Controller { nome: m.into(), bus, modello: m.into(), porte: 8, cache_host: true, dispositivi: vec![] });
        }
        let c = |nome: &str, d: &str| CartellaCondivisa { nome: nome.into(), percorso: percorso_disco(d), ..Default::default() };
        vm.cartelle_condivise = vec![c("prima", "una")];
        let percorso = dir.join("m.bvm");
        let (mut s, _) = avvia(&vm, &percorso, crate::qemu::Schermata::Nessuna, &Default::default()).unwrap();
        let dentro = |x: &str| ospite(&seriale, x);
        let inizio = Instant::now();
        while !(seriale.exists() && dentro("echo ci sono").contains("ci sono")) {
            assert!(inizio.elapsed() < Duration::from_secs(60), "{}", coda_registro(&percorso, 9));
        }
        assert_eq!(dentro("grep -c XT-PIC /proc/interrupts").trim() != "0", senza_apic, "controller degli interrupt");
        let monta = |tag: &str| {
            let tipo = if windows { "virtiofs" } else { "9p" };
            let o = if windows { "" } else { "-o trans=virtio,version=9p2000.L" };
            dentro(&format!("mkdir -p '/mnt/{tag}'; mount -t {tipo} {o} '{tag}' '/mnt/{tag}'; cat '/mnt/{tag}/file'"))
        };
        assert_eq!(monta("prima"), "uno");
        dentro("umount /mnt/prima");

        // tutto insieme
        let mut v2 = vm.clone();
        let ctl = |v: &Vm, b: TipoBus| v.archiviazione.iter().position(|c| c.bus == b).unwrap();
        let (vs, usb) = (ctl(&v2, TipoBus::VirtioScsi), ctl(&v2, TipoBus::Usb));
        let nuovo = |porta, tipo, supporto| Collegamento { supporto, ..disco(porta, tipo, true) };
        v2.archiviazione[vs].dispositivi.push(nuovo(2, TipoDispositivo::DiscoFisso, Some(percorso_disco("a b.qcow2"))));
        v2.archiviazione[vs].dispositivi.push(nuovo(3, TipoDispositivo::LettoreOttico, Some(iso.clone())));
        v2.archiviazione[usb].dispositivi.push(nuovo(0, TipoDispositivo::DiscoFisso, Some(percorso_disco("c,d.qcow2"))));
        // SATA: un disco sulla porta 4 e un lettore vuoto sulla 5
        let sata = ctl(&v2, TipoBus::Sata);
        v2.archiviazione[sata].dispositivi.push(nuovo(4, TipoDispositivo::DiscoFisso, Some(percorso_disco("s,a ta.qcow2"))));
        v2.archiviazione[sata].dispositivi.push(nuovo(5, TipoDispositivo::LettoreOttico, None));
        // due lettori USB: uno col disco, uno vuoto
        v2.archiviazione[usb].dispositivi.push(nuovo(1, TipoDispositivo::LettoreOttico, Some(iso.clone())));
        v2.archiviazione[usb].dispositivi.push(nuovo(2, TipoDispositivo::LettoreOttico, None));
        v2.cartelle_condivise = vec![c("seconda, \"x", "due ,\"x"), CartellaCondivisa { sola_lettura: true, ..c("terza", "tre") }];
        let regola = |p: u16| InoltroPorta { nome: "web".into(), protocollo: "TCP".into(), ip_host: "127.0.0.1".into(), porta_host: p, ip_ospite: String::new(), porta_ospite: 80 };
        v2.rete[0].inoltro_porte = vec![regola(base)];
        v2.schermo.desktop_remoto = true;
        v2.schermo.porta_remota = (base - 2000).to_string();
        v2.schermo.registrazione = true;
        v2.schermo.modalita_registrazione = "Solo video".into();
        v2.sistema.cap_esecuzione = 60;
        (v2.audio.uscita, v2.audio.ingresso) = (false, true);
        let v2 = fondi(&vm, &v2, Accesso::Accesa);
        assert_eq!(applica(&vm, &v2, &v2.cartelle_condivise, &percorso), Vec::<String>::new());
        let a = accesa(&vm.uuid).unwrap();
        assert_eq!((a.uscita, a.ingresso), (false, true));
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(monta("seconda, \"x"), "due");
        assert_eq!(monta("terza"), "tre");
        assert!(dentro("touch /mnt/terza/no 2>&1").contains("Read-only"));
        assert!(!monta("prima").contains("uno"), "la prima non c'è più");
        let d = dentro("cat /proc/partitions; ls /sys/class/block");
        assert!(d.contains("sda") && d.contains("sdb") && d.contains("sr1"), "{d}");
        // sr0 dell'avvio, sr1 su virtio-scsi, poi i due USB
        let usb_ottici = |dentro: &dyn Fn(&str) -> String| dentro("for s in /sys/class/block/sr*; do readlink -f $s | grep -q usb && echo ${s##*/}; done; true").split_whitespace().map(String::from).collect::<Vec<_>>();
        // con USB 1.1 il riconoscimento è più lento
        let inizio = Instant::now();
        while usb_ottici(&dentro).len() < 2 && inizio.elapsed() < Duration::from_secs(12) {
            std::thread::sleep(Duration::from_millis(500));
        }
        let lettori = usb_ottici(&dentro);
        assert_eq!(lettori.len(), 2, "{d}");
        let firma = |l: &str| dentro(&format!("dd if=/dev/{l} bs=2048 skip=16 count=1 2>/dev/null | dd bs=1 skip=1 count=5 2>/dev/null; true"));
        let mut lette: Vec<String> = lettori.iter().map(|l| firma(l)).collect();
        lette.sort();
        assert_eq!(lette, ["", "CD001"]);
        assert!(pagina(base).contains("ciao-dalla-macchina"), "inoltro");
        let vnc = |p: u16| {
            use std::io::Read;
            let mut b = [0u8; 4];
            std::net::TcpStream::connect(("127.0.0.1", p)).and_then(|mut s| s.read_exact(&mut b)).is_ok() && &b == b"RFB "
        };
        assert!(vnc(base - 2000), "schermo remoto");

        // rete diversa, via il disco SCSI, basta filmato e schermo remoto
        let mut v3 = v2.clone();
        v3.rete[0].connessione = Connessione::ReteNat;
        v3.rete[0].nome = format!("prova{base}");
        v3.archiviazione[vs].dispositivi.retain(|d| d.porta != 2);
        v3.archiviazione[vs].dispositivi.iter_mut().find(|d| d.porta == 3).unwrap().supporto = None;
        // SATA: il disco ricorda quello che si scrive; poi il lettore riceve un disco
        let ata = |dentro: &dyn Fn(&str) -> String, classe: &str| dentro(&format!("for s in /sys/class/block/{classe}*; do readlink -f $s | grep -q /ata && echo ${{s##*/}}; done; true")).split_whitespace().map(String::from).collect::<Vec<_>>();
        let dischi = ata(&dentro, "sd");
        assert_eq!(dischi.len(), 1, "disco SATA");
        dentro(&format!("echo segno-sata | dd of=/dev/{} 2>/dev/null; sync", dischi[0]));
        let letto = |dentro: &dyn Fn(&str) -> String, d: &str| dentro(&format!("dd if=/dev/{d} bs=10 count=1 2>/dev/null"));
        v3.archiviazione[sata].dispositivi.iter_mut().find(|d| d.porta == 5).unwrap().supporto = Some(iso.clone());
        // nei lettori USB: via il disco dal primo, dentro nel secondo
        v3.archiviazione[usb].dispositivi.iter_mut().find(|d| d.porta == 1).unwrap().supporto = None;
        v3.archiviazione[usb].dispositivi.iter_mut().find(|d| d.porta == 2).unwrap().supporto = Some(iso.clone());
        v3.schermo.desktop_remoto = false;
        v3.schermo.registrazione = false;
        dentro("umount '/mnt/terza'");
        v3.cartelle_condivise.pop();
        let v3 = fondi(&v2, &v3, Accesso::Accesa);
        assert_eq!(applica(&v2, &v3, &v3.cartelle_condivise, &percorso), Vec::<String>::new());
        assert!(!pagina(base).contains("ciao") && !vnc(base - 2000));
        std::thread::sleep(Duration::from_secs(1));
        let dopo: Vec<String> = lettori.iter().map(|l| firma(l)).collect();
        assert!(dopo.iter().any(|x| x == "CD001") && dopo.iter().any(|x| x.is_empty()) && firma(&lettori[0]) == dopo[0], "{dopo:?}");
        let filmati = || fs::read_dir(&dir).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "webm")).map(|f| f.metadata().unwrap().len()).collect::<Vec<_>>();
        assert!(filmati().len() == 1 && filmati()[0] > 500, "{:?}", filmati());
        let ip = dentro("udhcpc -i eth0 -n -q -s /bin/dhcp -t 5 -T 1 | grep IP");
        assert!(ip.contains("IP 10.") && !ip.contains("10.0.2.15"), "{ip}");
        // con il computer occupato l'ospite può metterci qualche secondo
        let t = Instant::now();
        loop {
            let d = dentro("ls /sys/class/block");
            if !(d.contains("sda") && d.contains("sdb")) {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "{d}");
        }
        // e di nuovo NAT, con un'altra regola
        let mut v4 = v3.clone();
        v4.rete[0].connessione = Connessione::Nat;
        v4.archiviazione[usb].dispositivi.retain(|d| d.porta != 1);
        // il lettore SATA aveva il disco; ora il disco cambia porta
        assert!(ata(&dentro, "sr").iter().any(|l| firma(l) == "CD001"), "lettore SATA");
        v4.archiviazione[sata].dispositivi.iter_mut().find(|d| d.porta == 4).unwrap().porta = 3;
        v4.rete[0].inoltro_porte = vec![regola(base + 1)];
        assert_eq!(applica(&v3, &v4, &v4.cartelle_condivise, &percorso), Vec::<String>::new());
        dentro("udhcpc -i eth0 -n -q -s /bin/dhcp -t 5 -T 1");
        assert!(pagina(base + 1).contains("ciao-dalla-macchina"));
        assert_eq!(usb_ottici(&dentro).len(), 1);
        let aspetta_sata = |n: usize| {
            let inizio = Instant::now();
            while ata(&dentro, "sd").len() != n || (n > 0 && letto(&dentro, &ata(&dentro, "sd")[0]) != "segno-sata") {
                assert!(inizio.elapsed() < Duration::from_secs(25), "dischi SATA: {:?}", ata(&dentro, "sd"));
                std::thread::sleep(Duration::from_millis(500));
            }
        };
        // la porta vecchia sparisce dopo qualche secondo, la nuova c'è già
        std::thread::sleep(Duration::from_secs(1));
        aspetta_sata(1);

        // lo stato si salva e si riprende con i dispositivi di adesso
        dentro("umount '/mnt/seconda, \"x'; echo memoria > /tmp/segno");
        let chiudi = |s: &mut Sessione| {
            let inizio = Instant::now();
            while s.viva() && inizio.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(!s.viva());
            s.chiudi();
        };
        salva_stato(&s.qmp, &file_stato(&percorso)).unwrap();
        chiudi(&mut s);
        assert!(file_dello_stato(&percorso).exists());
        // cambiata ancora mentre lo stato era salvato
        let mut v5 = v4.clone();
        v5.cartelle_condivise.push(c("quarta", "tre"));
        let (mut s, _) = avvia(&v5, &percorso, crate::qemu::Schermata::Nessuna, &Default::default()).unwrap();
        while !s.qmp.exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        completa_ripristino(&s.qmp, &file_stato(&percorso)).unwrap_or_else(|e| panic!("{e}\n{}", coda_registro(&percorso, 9)));
        assert!(!file_dello_stato(&percorso).exists());
        assert_eq!(applica(&v5, &v5, &v5.cartelle_condivise, &percorso), Vec::<String>::new());
        assert_eq!(dentro("cat /tmp/segno"), "memoria", "{}", coda_registro(&percorso, 9));
        assert_eq!(firma(&usb_ottici(&dentro)[0]), "CD001", "lettore USB dopo il ripristino");
        assert_eq!(dentro("grep -c XT-PIC /proc/interrupts").trim() != "0", senza_apic, "controller degli interrupt");
        aspetta_sata(1);
        let mut v6 = v5.clone();
        v6.archiviazione[sata].dispositivi.retain(|d| d.porta != 3);
        assert_eq!(applica(&v5, &v6, &v6.cartelle_condivise, &percorso), Vec::<String>::new());
        aspetta_sata(0);
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!((monta("seconda, \"x"), monta("quarta")), ("due".into(), "tre".into()));
        let _ = comando(&s.qmp, "quit", json!({}));
        chiudi(&mut s);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Un Windows vero già installato, con gli strumenti di virtio-win (vedi
    /// `esecuzione::test::installazione_di_windows`): `BISARCA_BVM=<file.bvm> BISARCA_ISO_REALE=<iso>`.
    /// Il disco non cambia: si lavora su un differenziale.
    #[test]
    #[ignore]
    #[cfg(unix)]
    fn windows_vero() {
        use crate::esecuzione::*;
        let (Ok(bvm), Ok(iso)) = (std::env::var("BISARCA_BVM"), std::env::var("BISARCA_ISO_REALE")) else { return };
        let dir = std::env::temp_dir().join(format!("bisarca-windows-{}", std::process::id()));
        fs::create_dir_all(dir.join("cartella è")).unwrap();
        fs::write(dir.join("cartella è").join("file.txt"), "dal computer").unwrap();
        let mut vm = crate::config::carica_vm(Path::new(&bvm)).unwrap();
        let percorso = dir.join("w.bvm");
        for e in ["nvram"] {
            fs::copy(Path::new(&bvm).with_extension(e), percorso.with_extension(e)).unwrap();
        }
        let base = vm.archiviazione.iter().flat_map(|c| &c.dispositivi).find(|d| d.tipo == TipoDispositivo::DiscoFisso).and_then(|d| d.supporto.clone()).unwrap();
        let sopra = dir.join("sopra.qcow2").to_string_lossy().into_owned();
        let esito = std::process::Command::new(crate::motore::programma("qemu-img")).args(["create", "-q", "-f", "qcow2", "-F", "qcow2", "-b", &base, &sopra]).status();
        assert!(esito.unwrap().success());
        for d in vm.archiviazione.iter_mut().flat_map(|c| &mut c.dispositivi).filter(|d| d.tipo == TipoDispositivo::DiscoFisso) {
            d.supporto = Some(sopra.clone());
        }
        for (bus, m) in [(TipoBus::VirtioScsi, "VirtIO"), (TipoBus::Usb, "USB")] {
            vm.archiviazione.push(Controller { nome: m.into(), bus, modello: m.into(), porte: 8, cache_host: true, dispositivi: vec![] });
        }
        vm.sistema.puntamento = "Tavoletta USB multitocco".into();
        vm.sistema.memoria_mb = 4096;
        vm.archiviazione.iter_mut().filter(|c| c.bus == TipoBus::Sata).for_each(|c| c.porte = 12);
        vm.audio.abilitato = true;
        vm.audio.driver = "Audio Null".into();
        vm.audio.ingresso = true;
        vm.cartelle_condivise = vec![CartellaCondivisa { nome: "prima".into(), percorso: dir.join("cartella è").to_string_lossy().into_owned(), ..Default::default() }];
        let file = |n: &str| dir.join(n).to_string_lossy().into_owned();
        for n in ["sata.qcow2", "scsi.qcow2", "usb.qcow2"] {
            crate::supporti::crea_disco(Path::new(&file(n)), "qcow2", 256 << 20, false, false).unwrap();
        }
        let (mut s, avvisi) = avvia(&vm, &percorso, crate::qemu::Schermata::Nessuna, &Default::default()).unwrap();
        println!("avvisi: {avvisi:?}");
        let qga = cartella_run(&vm.uuid).join("qga.sock");
        let aspetta_agente = || {
            let inizio = Instant::now();
            while agente(&qga, "guest-get-osinfo").is_none() {
                assert!(inizio.elapsed() < Duration::from_secs(240), "{}", coda_registro(&percorso, 9));
                std::thread::sleep(Duration::from_secs(2));
            }
        };
        aspetta_agente();
        // subito dopo un cambio di dispositivi Windows può metterci qualche secondo a rispondere
        let ps = |t: &str| {
            let inizio = Instant::now();
            let mut a = loop {
                match crate::trascina::Agente::collega(&qga) {
                    Ok(a) => break a,
                    Err(e) => assert!(inizio.elapsed() < Duration::from_secs(60), "{e}"),
                }
            };
            crate::gestore_file::powershell(&mut a, t).unwrap_or_else(|e| format!("ERRORE {e}")).replace('\r', "").trim().to_string()
        };
        println!("{}", ps("Get-PnpDevice -PresentOnly | ? {$_.Status -ne 'OK' -or $_.FriendlyName -match 'virtio|touch|tocco|xhci|usb.*estens|audio'} | ft Status,Class,FriendlyName -h | out-string -w 150"));
        println!("tocchi: {}", ps("Add-Type -Name U -Namespace W -MemberDefinition '[DllImport(\"user32.dll\")] public static extern int GetSystemMetrics(int i);'; [W.U]::GetSystemMetrics(95)"));

        let ctl = |v: &Vm, b: TipoBus| v.archiviazione.iter().position(|c| c.bus == b).unwrap();
        let (sata, scsi, usb) = (ctl(&vm, TipoBus::Sata), ctl(&vm, TipoBus::VirtioScsi), ctl(&vm, TipoBus::Usb));
        let nuovo = |porta, tipo, supporto| Collegamento { supporto, ..disco(porta, tipo, true) };
        let mut v2 = vm.clone();
        v2.archiviazione[sata].dispositivi.push(nuovo(8, TipoDispositivo::DiscoFisso, Some(file("sata.qcow2"))));
        v2.archiviazione[sata].dispositivi.push(nuovo(9, TipoDispositivo::LettoreOttico, Some(iso.clone())));
        v2.archiviazione[scsi].dispositivi.push(nuovo(1, TipoDispositivo::DiscoFisso, Some(file("scsi.qcow2"))));
        v2.archiviazione[usb].dispositivi.push(nuovo(1, TipoDispositivo::DiscoFisso, Some(file("usb.qcow2"))));
        // BISARCA_SOLO_CARTELLE: salta dischi e stato salvato
        let (mut s, v4) = if std::env::var_os("BISARCA_SOLO_CARTELLE").is_some() {
            (s, vm.clone())
        } else {
            println!("a caldo: {:?}", applica(&vm, &v2, &v2.cartelle_condivise, &percorso));
            let dischi = || ps("Get-Disk | sort Number | % { \"$($_.BusType) $([int]($_.Size/1MB))\" }; Get-CimInstance Win32_CDROMDrive | % { \"CD $($_.VolumeName)\" }");
            let aspetta = |che: &str, si: &dyn Fn(&str) -> bool| {
                let inizio = Instant::now();
                loop {
                    let d = dischi();
                    if si(&d) {
                        println!("{che} dopo {:.0} s: {}", inizio.elapsed().as_secs_f32(), d.replace('\n', ", "));
                        return;
                    }
                    assert!(inizio.elapsed() < Duration::from_secs(60), "{che}: {d}");
                    std::thread::sleep(Duration::from_secs(1));
                }
            };
            aspetta("collegati", &|d| d.matches(" 256").count() == 3 && d.contains("SATA 256") && d.contains("USB 256"));
            std::thread::sleep(Duration::from_secs(3));
            let volumi = ps("Get-Disk | ? { $_.Size -lt 1GB } | % { $n=$_.Number; if ($_.IsOffline) { Set-Disk $n -IsOffline $false }; $l=\"$($_.BusType)\".Substring(0,3); for ($i=0; $i -lt 10; $i++) { try { Initialize-Disk $n -PartitionStyle MBR; break } catch { if ($i -eq 9) { throw }; Start-Sleep 1 } }; $p=New-Partition $n -UseMaximumSize -AssignDriveLetter; Format-Volume -Partition $p -NewFileSystemLabel $l -Confirm:$false | out-null; \"ciao $l\" | out-file \"$($p.DriveLetter):\\segno.txt\" }; Start-Sleep 1; Get-Volume | ? DriveLetter | sort FileSystemLabel | % { \"$($_.DriveLetter) $($_.FileSystemLabel) $($_.DriveType)\" }");
            println!("{volumi}");
            assert!(["SAT", "SAS", "USB"].iter().all(|v| volumi.contains(v)) && !volumi.contains("ERRORE"));
            // via tutti i dischi, poi il SATA torna su un'altra porta con i suoi dati
            ps("Get-Volume | ? DriveLetter | % { Write-VolumeCache $_.DriveLetter -ea 0 }");
            let mut v3 = v2.clone();
            v3.archiviazione[sata].dispositivi.retain(|d| d.porta < 8);
            v3.archiviazione[scsi].dispositivi.clear();
            v3.archiviazione[usb].dispositivi.clear();
            println!("tolti: {:?}", applica(&v2, &v3, &v3.cartelle_condivise, &percorso));
            aspetta("tolti", &|d| !d.contains(" 256"));
            let mut v4 = v3.clone();
            v4.archiviazione[sata].dispositivi.push(nuovo(10, TipoDispositivo::DiscoFisso, Some(file("sata.qcow2"))));
            println!("di nuovo: {:?}", applica(&v3, &v4, &v4.cartelle_condivise, &percorso));
            aspetta("SATA su un'altra porta", &|d| d.contains("SATA 256"));
            std::thread::sleep(Duration::from_secs(2));
            let segno = || ps("Get-Volume -FileSystemLabel SAT | % { Get-Content \"$($_.DriveLetter):\\segno.txt\" }");
            assert_eq!(segno(), "ciao SAT");

            // stato salvato e ripreso
            ps("'memoria' | out-file C:\\Windows\\Temp\\segno.txt");
            let prima = ps("(Get-CimInstance Win32_OperatingSystem).LastBootUpTime.Ticks");
            salva_stato(&s.qmp, &file_stato(&percorso)).unwrap_or_else(|e| panic!("{e}"));
            let inizio = Instant::now();
            while s.viva() && inizio.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(50));
            }
            s.chiudi();
            let (s, _) = avvia(&v4, &percorso, crate::qemu::Schermata::Nessuna, &Default::default()).unwrap();
            while !s.qmp.exists() {
                std::thread::sleep(Duration::from_millis(50));
            }
            completa_ripristino(&s.qmp, &file_stato(&percorso)).unwrap_or_else(|e| panic!("{e}\n{}", coda_registro(&percorso, 9)));
            aspetta_agente();
            assert_eq!((segno().as_str(), ps("(Get-CimInstance Win32_OperatingSystem).LastBootUpTime.Ticks")), ("ciao SAT", prima));
            println!("stato salvato e ripreso");
            (s, v4)
        };
        // cartelle condivise: WinFsp come nell'installazione non presidiata, poi montate da Bisarca
        let cd = dir.join("winfsp.iso");
        crate::iso9660::crea(&cd, "BISARCA", &[("winfsp.msi", &fs::read(crate::motore::winfsp().unwrap()).unwrap())]).unwrap();
        let mut v5 = v4.clone();
        v5.archiviazione[sata].dispositivi.push(nuovo(11, TipoDispositivo::LettoreOttico, Some(cd.to_string_lossy().into_owned())));
        fs::create_dir(dir.join("due")).unwrap();
        fs::write(dir.join("due/file.txt"), "sola lettura").unwrap();
        v5.cartelle_condivise[0].montaggio_automatico = true;
        v5.cartelle_condivise.push(CartellaCondivisa {
            nome: "L'altra è".into(),
            percorso: dir.join("due").to_string_lossy().into_owned(),
            sola_lettura: true,
            montaggio_automatico: true,
            punto_di_montaggio: "X:".into(),
            ..Default::default()
        });
        println!("seconda cartella a caldo: {:?}", applica(&v4, &v5, &v5.cartelle_condivise, &percorso));
        let script = script_montaggio_windows(&v5.cartelle_condivise).unwrap();
        assert!(!monta_cartelle_windows(&qga, &script, 2), "senza WinFsp");
        std::thread::sleep(Duration::from_secs(5));
        let installa = crate::non_presidiata::INSTALLA_WINFSP.strip_prefix("cmd.exe /c ").unwrap();
        println!("WinFsp: {}", ps(&format!("cmd.exe /c '{installa}'; (Get-Service WinFsp.Launcher).Status")));
        let monta = || {
            let inizio = Instant::now();
            while !monta_cartelle_windows(&qga, &script, 2) {
                assert!(inizio.elapsed() < Duration::from_secs(150), "cartelle non montate: {}", ps("& 'C:\\Program Files (x86)\\WinFsp\\bin\\launchctl-x64.exe' list; Get-PSDrive -PSProvider FileSystem | % Root"));
                std::thread::sleep(Duration::from_secs(3));
            }
            println!("montate dopo {:.0} s", inizio.elapsed().as_secs_f32());
            assert_eq!(ps("Get-Content Z:\\file.txt; Get-Content X:\\file.txt"), "dal computer\nsola lettura");
        };
        monta();
        let inizio = Instant::now();
        assert!(monta_cartelle_windows(&qga, &script, 2));
        println!("controllo ripetuto in {} ms", inizio.elapsed().as_millis());
        ps("'da Windows' | out-file -encoding ascii Z:\\scritto.txt; New-Item -ItemType Directory Z:\\nuova | out-null");
        assert_eq!(fs::read_to_string(dir.join("cartella è").join("scritto.txt")).unwrap().trim(), "da Windows");
        assert!(dir.join("cartella è").join("nuova").is_dir());
        ps("'no' | out-file X:\\no.txt");
        assert!(!dir.join("due/no.txt").exists(), "sola lettura");
        // le vede anche l'utente collegato, non solo il sistema
        println!("unità: {}", ps("Get-CimInstance Win32_LogicalDisk | % { \"$($_.DeviceID) $($_.VolumeName)\" }"));
        // dopo un riavvio tornano al loro posto
        ps("Restart-Computer -Force");
        std::thread::sleep(Duration::from_secs(25));
        aspetta_agente();
        monta();
        // stato salvato con le cartelle montate
        let prima = ps("(Get-CimInstance Win32_OperatingSystem).LastBootUpTime.Ticks");
        salva_stato(&s.qmp, &file_stato(&percorso)).unwrap_or_else(|e| panic!("{e}"));
        let inizio = Instant::now();
        while s.viva() && inizio.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(50));
        }
        s.chiudi();
        let (mut s, _) = avvia(&v5, &percorso, crate::qemu::Schermata::Nessuna, &Default::default()).unwrap();
        while !s.qmp.exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        completa_ripristino(&s.qmp, &file_stato(&percorso)).unwrap_or_else(|e| panic!("{e}\n{}", coda_registro(&percorso, 9)));
        aspetta_agente();
        assert_eq!(ps("(Get-CimInstance Win32_OperatingSystem).LastBootUpTime.Ticks"), prima);
        monta();
        println!("stato ripreso con le cartelle");
        if let Ok(f) = std::env::var("BISARCA_FUORI") {
            // resta accesa per altre prove, finché non compare il file «basta»
            println!("PRONTA");
            while s.viva() && !Path::new(&f).join("basta").exists() {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        let _ = agente(&qga, "guest-shutdown");
        let inizio = Instant::now();
        while s.viva() && inizio.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(!s.viva(), "non si è spento");
        s.chiudi();
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Il resto delle funzioni con Windows (stesse variabili di `windows_vero`; serve
    /// l'accesso automatico): Gestore file, trascinamento, RAM delle Risorse,
    /// registrazione, istantanee a macchina accesa.
    #[test]
    #[ignore]
    #[cfg(unix)]
    fn windows_funzioni() {
        use crate::esecuzione::*;
        use crate::gestore_file::{powershell, verso_computer, verso_ospite, Lato, Ospite};
        use crate::trascina::{Agente, Avanzamento};
        use crate::{config, istantanee, registrazione};
        let Ok(bvm) = std::env::var("BISARCA_BVM") else { return };
        let dir = std::env::temp_dir().join(format!("bisarca-funzioni-{}", std::process::id()));
        fs::create_dir_all(dir.join("filmati")).unwrap();
        let mut vm = config::carica_vm(Path::new(&bvm)).unwrap();
        let percorso = dir.join("w.bvm");
        fs::copy(Path::new(&bvm).with_extension("nvram"), percorso.with_extension("nvram")).unwrap();
        let sopra = dir.join("sopra.qcow2").to_string_lossy().into_owned();
        for d in vm.archiviazione.iter_mut().flat_map(|c| &mut c.dispositivi).filter(|d| d.tipo == TipoDispositivo::DiscoFisso) {
            let base = d.supporto.replace(sopra.clone()).unwrap();
            let esito = std::process::Command::new(crate::motore::programma("qemu-img")).args(["create", "-q", "-f", "qcow2", "-F", "qcow2", "-b", &base, &sopra]).status();
            assert!(esito.unwrap().success());
        }
        vm.sistema.memoria_mb = 3072;
        vm.audio.abilitato = true;
        vm.audio.driver = "Audio Null".into();
        vm.schermo.percorso_registrazione = dir.join("filmati/film.webm").to_string_lossy().into_owned();
        config::salva_vm(&vm, &percorso).unwrap();
        let qga = cartella_run(&vm.uuid).join("qga.sock");
        let nessuna = crate::cifratura::Chiavi::new();
        let accendi = || {
            let v = config::carica_vm(&percorso).unwrap();
            let ripresa = file_stato(&percorso).exists();
            let (s, avvisi) = avvia(&v, &percorso, crate::qemu::Schermata::Nessuna, &nessuna).unwrap();
            println!("avvisi: {avvisi:?}");
            config::salva_vm(&Vm { stato: StatoVm::InEsecuzione, dischi_modificati: true, ..v }, &percorso).unwrap();
            if ripresa {
                while !s.qmp.exists() {
                    std::thread::sleep(Duration::from_millis(50));
                }
                completa_ripristino(&s.qmp, &file_stato(&percorso)).unwrap_or_else(|e| panic!("{e}\n{}", coda_registro(&percorso, 9)));
            }
            s
        };
        let ps = |t: &str| {
            let inizio = Instant::now();
            loop {
                match Agente::collega(&qga) {
                    Ok(mut a) => break powershell(&mut a, t).unwrap_or_else(|e| format!("ERRORE {e}")).replace('\r', "").trim().to_string(),
                    Err(e) => assert!(inizio.elapsed() < Duration::from_secs(120), "{e}"),
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        };
        let s = accendi();
        let inizio = Instant::now();
        let ospite = loop {
            match Ospite::apri(&qga, "") {
                Ok(o) => break o,
                Err(e) => assert!(inizio.elapsed() < Duration::from_secs(240), "{e}"),
            }
            std::thread::sleep(Duration::from_secs(2));
        };
        println!("sessione: {ospite:?} dopo {:.0} s", inizio.elapsed().as_secs_f32());
        let ospite = std::sync::Arc::new(ospite);
        let lato = Lato::Ospite(ospite.clone());

        // Gestore file: un albero con nomi scomodi, avanti e indietro
        let av = Avanzamento::default();
        let da = dir.join("Città d'arte [1] 100%");
        fs::create_dir_all(da.join("sotto è/vuota")).unwrap();
        let dati: Vec<u8> = (0..20_000_000u32).map(|i| (i * 31 >> 3) as u8).collect();
        fs::write(da.join("sotto è/grande.bin"), &dati).unwrap();
        fs::write(da.join("l'uno & due $x `y.txt"), "ciao è €").unwrap();
        fs::write(da.join("vuoto.txt"), "").unwrap();
        let qui = lato.unisci(&ospite.casa, Path::new("Prova d'è [2]"));
        lato.crea(&qui).unwrap();
        let t = Instant::now();
        verso_ospite(&ospite, std::slice::from_ref(&da), &qui, &av).unwrap();
        println!("verso Windows: 20 MB in {:.1} s", t.elapsed().as_secs_f32());
        let nomi = |p: &Path| {
            let mut v: Vec<(String, bool, u64)> = lato.elenca(p).unwrap().into_iter().map(|v| (v.nome.to_string_lossy().into_owned(), v.cartella, v.byte)).collect();
            v.sort();
            v
        };
        let copia = lato.unisci(&qui, Path::new("Città d'arte [1] 100%"));
        println!("{:?}", nomi(&copia));
        assert_eq!(nomi(&copia).iter().map(|v| v.0.as_str()).collect::<Vec<_>>(), ["l'uno & due $x `y.txt", "sotto è", "vuoto.txt"]);
        let nuovo = lato.unisci(&qui, Path::new("Rinominata [x] è"));
        lato.rinomina(&copia, &nuovo).unwrap();
        let altra = lato.unisci(&qui, Path::new("altra"));
        lato.crea(&altra).unwrap();
        lato.trasferisci(std::slice::from_ref(&nuovo), &altra, false).unwrap();
        assert_eq!(nomi(&altra).len(), 1);
        lato.elimina(std::slice::from_ref(&nuovo)).unwrap();
        lato.trasferisci(&[lato.unisci(&altra, Path::new("Rinominata [x] è"))], &qui, true).unwrap();
        assert_eq!(nomi(&qui).iter().map(|v| v.0.as_str()).collect::<Vec<_>>(), ["Rinominata [x] è", "altra"]);
        let arrivo = dir.join("arrivo");
        let t = Instant::now();
        verso_computer(&ospite, std::slice::from_ref(&nuovo), &arrivo, &av).unwrap();
        println!("verso il computer: 20 MB in {:.1} s", t.elapsed().as_secs_f32());
        let r = arrivo.join("Rinominata [x] è");
        assert!(fs::read(r.join("sotto è/grande.bin")).unwrap() == dati && r.join("sotto è/vuota").is_dir());
        assert_eq!(fs::read_to_string(r.join("l'uno & due $x `y.txt")).unwrap(), "ciao è €");
        assert_eq!(fs::read(r.join("vuoto.txt")).unwrap(), b"");
        // una risposta di oltre un milione di caratteri
        assert_eq!(ps("1..40000 | % { \"riga numero $_ è lunga\" }").lines().count(), 40000);
        println!("dischi: {:?}", lato.elenca(Path::new("")).map(|v| v.into_iter().map(|v| v.nome).collect::<Vec<_>>()));
        println!("C:\\ {} voci", lato.elenca(Path::new("C:\\")).unwrap().len());
        println!("proprietario dei file: {}", ps("(Get-Acl -LiteralPath (Get-ChildItem C:\\Users\\prova -Filter 'Prova*').FullName).Owner"));
        lato.elimina(std::slice::from_ref(&qui)).unwrap();
        println!("GESTORE FILE OK");

        // trascinamento: due volte lo stesso file non si sovrascrive
        for _ in 0..2 {
            println!("posati in {:?}", crate::trascina::invia(&qga, &[da.join("l'uno & due $x `y.txt"), da.join("sotto è")], &av).unwrap());
        }
        let scrivania = lato.unisci(&ospite.casa, Path::new("Desktop"));
        let v = nomi(&scrivania);
        println!("{v:?}");
        assert!(["l'uno & due $x `y.txt", "l'uno & due $x `y (2).txt", "sotto è", "sotto è (2)"].iter().all(|n| v.iter().any(|x| x.0 == *n)));
        // con l'aiutante acceso li prende la finestra sotto il puntatore: qui la Scrivania
        crate::trascina::prepara_windows(&qga).unwrap();
        let t = Instant::now();
        while ps("Test-Path C:\\ProgramData\\Bisarca\\t-*\\vivo") != "True" {
            assert!(t.elapsed() < Duration::from_secs(60), "aiutante spento: {}", ps("Get-ScheduledTaskInfo BisarcaTrascina | out-string"));
        }
        println!("aiutante acceso in {:.0} s", t.elapsed().as_secs_f32());
        fs::write(da.join("preso.txt"), "dal puntatore").unwrap();
        assert_eq!(crate::trascina::trascinati(&qga).unwrap(), []);
        let t = Instant::now();
        let r = crate::trascina::invia(&qga, &[da.join("preso.txt")], &av).unwrap();
        println!("rilasciato in {:.1} s: {r:?}", t.elapsed().as_secs_f32());
        std::thread::sleep(Duration::from_secs(2));
        println!("{:?}", nomi(&scrivania));
        assert!(r.is_none() && nomi(&scrivania).iter().any(|x| x.0 == "preso.txt"));
        println!("TRASCINAMENTO OK");

        // Risorse
        let mut l = crate::risorse::Lettore::nuovo(&vm.uuid, vm.sistema.cpu).unwrap();
        let t = Instant::now();
        let p = loop {
            let p = l.leggi();
            if p.ram.is_some() && p.cpu.is_some() {
                break p;
            }
            assert!(t.elapsed() < Duration::from_secs(30), "RAM: {p:?}");
            std::thread::sleep(Duration::from_secs(1));
        };
        println!("RISORSE dopo {:.0} s: {p:?}\nvista da Windows: {}", t.elapsed().as_secs_f32(), ps("$o=Get-CimInstance Win32_OperatingSystem; \"$($o.TotalVisibleMemorySize*1KB) $($o.FreePhysicalMemory*1KB)\""));

        // registrazione, con una finestra che si apre
        let mut v = config::carica_vm(&percorso).unwrap();
        v.schermo.registrazione = true;
        v.schermo.modalita_registrazione = "Video/Audio".into();
        let run = cartella_run(&vm.uuid);
        registrazione::avvia_per(&v, &percorso, &run).unwrap();
        std::thread::sleep(Duration::from_secs(12));
        registrazione::ferma(&run);
        let f = dir.join("filmati/film.webm");
        println!("FILMATO {} byte", f.metadata().unwrap().len());
        if let Ok(d) = std::env::var("BISARCA_FUORI") {
            fs::copy(&f, Path::new(&d).join("windows.webm")).unwrap();
        }

        // istantanee a macchina accesa
        let avvio = || ps("(Get-CimInstance Win32_OperatingSystem).LastBootUpTime.Ticks");
        let segna = |x: &str| assert_eq!(ps(&format!("Set-Content C:\\segno.txt {x}; Write-VolumeCache C")), "");
        let segno = || ps("Get-Content C:\\segno.txt");
        let prima = avvio();
        segna("uno");
        let t = Instant::now();
        let uno = istantanee::crea(&percorso, "Uno", "", &nessuna, &|_| ()).unwrap();
        println!("istantanea in {:.1} s", t.elapsed().as_secs_f32());
        segna("due");
        let due = istantanee::crea(&percorso, "Due", "", &nessuna, &|_| ()).unwrap();
        segna("tre");
        istantanee::elimina(&percorso, &due, &nessuna, &|_| ()).unwrap();
        assert_eq!((segno().as_str(), avvio()), ("tre", prima.clone()));
        println!("disco occupato: {}", String::from_utf8_lossy(&std::process::Command::new("du").arg("-sh").arg(&dir).output().unwrap().stdout));
        let mut s = s;
        let _ = comando(&s.qmp, "quit", serde_json::json!({}));
        while s.viva() {
            std::thread::sleep(Duration::from_millis(50));
        }
        s.chiudi();
        config::salva_vm(&Vm { stato: StatoVm::Spenta, ..config::carica_vm(&percorso).unwrap() }, &percorso).unwrap();
        istantanee::ripristina(&percorso, &uno, &nessuna).unwrap();
        let mut s = accendi();
        assert_eq!((segno().as_str(), avvio()), ("uno", prima));
        println!("ISTANTANEE OK");
        let _ = agente(&qga, "guest-shutdown");
        let t = Instant::now();
        while s.viva() && t.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(!s.viva(), "non si è spento");
        s.chiudi();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[ignore]
    #[cfg(unix)]
    fn a_caldo_piix() {
        a_caldo("piix", "PIIX3", "Ubuntu_64", 27900);
    }

    #[test]
    #[ignore]
    #[cfg(unix)]
    fn a_caldo_senza_apic() {
        a_caldo("senza apic", "PIIX3", "Ubuntu_64", 27930);
    }

    #[test]
    #[ignore]
    #[cfg(unix)]
    fn a_caldo_q35() {
        a_caldo("q35", "ICH9", "Ubuntu_64", 27910);
    }

    #[test]
    #[ignore]
    #[cfg(unix)]
    fn a_caldo_virtiofs() {
        a_caldo("virtiofs", "ICH9", "Windows11_64", 27920);
    }
}
