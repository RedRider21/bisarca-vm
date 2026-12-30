// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Esecuzione delle VM: avvio di QEMU (ed eventualmente swtpm), comandi via
//! QMP (pausa, reset, spegnimento, salvataggio dello stato), registro.
//!
//! Come in VirtualBox le macchine restano accese anche se si chiude il
//! gestore: il PID e il socket QMP stanno in `$XDG_RUNTIME_DIR/bisarca/<uuid>/`
//! e alla riapertura il gestore si ricollega.

use crate::appunti::Canale;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::non_presidiata::{self, Metodo};
use crate::qemu::{self, Ambiente, Avvio, Schermata};
use crate::vm::{Firmware, Vm};

/// Eseguibile di QEMU.
pub fn qemu_sistema() -> &'static str {
    crate::motore::programma("qemu-system-x86_64")
}

/// Cartella dei file che vivono quanto una macchina accesa. In Windows quella di
/// GLib è così lunga che i socket (al massimo 107 byte) non ci starebbero.
pub fn cartella_runtime() -> PathBuf {
    if cfg!(windows) { gtk::glib::user_data_dir().join("Bisarca").join("run") } else { gtk::glib::user_runtime_dir().join("bisarca") }
}

/// Termina di colpo un processo.
pub fn termina_processo(pid: u32) {
    #[cfg(unix)]
    let _ = unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    #[cfg(windows)]
    crate::sistema_windows::termina(pid);
}

/// Cartella di runtime di una VM (socket e PID).
pub fn cartella_run(uuid: &str) -> PathBuf {
    cartella_runtime().join(uuid)
}

/// Cartella del socket di swtpm: il profilo AppArmor di swtpm (Ubuntu, Mint,
/// Debian) permette i socket in /tmp ma non in /run/user. Cartella privata
/// (0700) dell'utente.
fn cartella_tpm(uuid: &str) -> Result<PathBuf, String> {
    let base = std::env::temp_dir().join(format!("bisarca-{}", gtk::glib::user_name().to_string_lossy()));
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let mio = fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0);
        let m = fs::symlink_metadata(&base).map_err(|e| e.to_string())?;
        if m.uid() != mio || !m.is_dir() {
            return Err(format!("{} non appartiene all'utente: rimuovila e riprova.", base.display()));
        }
        fs::set_permissions(&base, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    let c = base.join(uuid);
    fs::create_dir_all(&c).map_err(|e| e.to_string())?;
    Ok(c)
}

/// File dello stato salvato ("Salva lo stato della macchina").
pub fn file_stato(percorso_vm: &Path) -> PathBuf {
    percorso_vm.with_extension("stato")
}

/// File delle variabili UEFI della VM.
pub fn file_nvram(percorso_vm: &Path) -> PathBuf {
    percorso_vm.with_extension("nvram")
}

/// Registro dell'ultima esecuzione (come Logs/VBox.log).
pub fn file_registro(percorso_vm: &Path) -> PathBuf {
    percorso_vm.parent().unwrap_or(Path::new(".")).join("Logs").join("Bisarca.log")
}

/// Una VM in esecuzione.
pub struct Sessione {
    pub uuid: String,
    pub pid: u32,
    pub qmp: PathBuf,
    pub percorso_vm: PathBuf,
    figlio: Option<Child>,
    tpm: Option<Child>,
    /// virtiofsd delle cartelle condivise (ospiti Windows).
    virtiofsd: Vec<Child>,
    pub avviata: Instant,
    /// Lo spegnimento in corso è un "Salva lo stato": a processo finito la VM è "Salvata".
    pub salvataggio: bool,
    /// Installazione non presidiata in corso.
    pub installazione: Option<Metodo>,
    /// Eventi dell'ospite letti dal secondo socket QMP, es. "RESET:guest-reset".
    pub eventi: Arc<Mutex<Vec<String>>>,
    pub schermata: Schermata,
}

impl Sessione {
    /// Il processo di QEMU è ancora vivo?
    pub fn viva(&mut self) -> bool {
        if let Some(f) = self.figlio.as_mut() {
            return matches!(f.try_wait(), Ok(None));
        }
        processo_vivo(self.pid)
    }

    /// Codice di uscita, se la sessione è stata avviata da questo gestore.
    pub fn uscita(&mut self) -> Option<i32> {
        self.figlio.as_mut().and_then(|f| f.try_wait().ok().flatten()).and_then(|s| s.code())
    }

    /// Ultima risorsa se QEMU non risponde più: termina il processo.
    pub fn termina(&mut self) {
        if let Some(f) = self.figlio.as_mut() {
            let _ = f.kill();
            let _ = f.wait();
        } else if processo_vivo(self.pid) {
            termina_processo(self.pid);
        }
    }

    /// Pulisce socket e PID dopo l'uscita.
    pub fn chiudi(&mut self) {
        if let Some(t) = self.tpm.as_mut() {
            let _ = t.kill();
            let _ = t.wait();
        }
        for v in self.virtiofsd.iter_mut() {
            let _ = v.kill();
            let _ = v.wait();
        }
        if let Ok(c) = cartella_tpm(&self.uuid) {
            let _ = fs::remove_dir_all(c);
        }
        let _ = fs::remove_dir_all(cartella_run(&self.uuid));
    }
}

#[cfg(target_os = "linux")]
fn processo_vivo(pid: u32) -> bool {
    // Un processo "zombie" non conta come vivo.
    match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(s) => !s.rsplit_once(')').map(|(_, r)| r.trim_start().starts_with('Z')).unwrap_or(true),
        Err(_) => false,
    }
}

#[cfg(windows)]
use crate::sistema_windows::processo_vivo;

/// Si ricollega a una VM lasciata accesa da un'apertura precedente del gestore.
pub fn ricollega(vm: &Vm, percorso_vm: &Path) -> Option<Sessione> {
    let run = cartella_run(&vm.uuid);
    let pid: u32 = fs::read_to_string(run.join("pid")).ok()?.trim().parse().ok()?;
    // il numero può essere passato a un altro programma: in Windows lo dice il
    // socket, che risponde solo finché c'è QEMU
    let nostro = if cfg!(windows) {
        crate::presa::UnixStream::connect(run.join("qmp.sock")).is_ok()
    } else {
        fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap_or_default().contains("bisarca-vm")
    };
    if !processo_vivo(pid) || !nostro {
        return None;
    }
    // Installazione in corso: ci si rimette in ascolto degli eventi
    let eventi = Arc::new(Mutex::new(Vec::new()));
    let installazione = fs::read_to_string(run.join("installazione")).ok().and_then(|m| metodo_da_nome(m.trim()));
    if installazione.is_some() {
        ascolta_eventi(run.join("eventi.sock"), eventi.clone());
    }
    Some(Sessione {
        uuid: vm.uuid.clone(),
        pid,
        qmp: run.join("qmp.sock"),
        percorso_vm: percorso_vm.to_path_buf(),
        figlio: None,
        tpm: None,
        virtiofsd: Vec::new(),
        avviata: Instant::now() - Duration::from_secs(60),
        salvataggio: false,
        installazione,
        eventi,
        schermata: Schermata::Finestra,
    })
}

fn metodo_da_nome(n: &str) -> Option<Metodo> {
    [Metodo::Ubuntu, Metodo::Debian, Metodo::Kickstart, Metodo::Windows].into_iter().find(|m| format!("{m:?}") == n)
}

/// Legge in un thread gli eventi QMP dal socket dedicato e conserva i riavvii
/// e gli spegnimenti dell'ospite ("RESET:guest-reset", "SHUTDOWN:guest-shutdown"...).
fn ascolta_eventi(sock: PathBuf, eventi: Arc<Mutex<Vec<String>>>) {
    std::thread::spawn(move || {
        let inizio = Instant::now();
        let s = loop {
            match crate::presa::UnixStream::connect(&sock) {
                Ok(s) => break s,
                Err(_) if inizio.elapsed() < Duration::from_secs(15) => std::thread::sleep(Duration::from_millis(100)),
                Err(_) => return,
            }
        };
        let Ok(mut scrivi) = s.try_clone() else { return };
        let mut leggi = BufReader::new(s);
        let mut riga = String::new();
        let _ = leggi.read_line(&mut riga); // saluto
        if writeln!(scrivi, "{}", json!({"execute": "qmp_capabilities"})).is_err() {
            return;
        }
        loop {
            riga.clear();
            match leggi.read_line(&mut riga) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            let Ok(v) = serde_json::from_str::<Value>(&riga) else { continue };
            let Some(ev) = v.get("event").and_then(|e| e.as_str()) else { continue };
            if matches!(ev, "RESET" | "SHUTDOWN") {
                let motivo = v.pointer("/data/reason").and_then(|r| r.as_str()).unwrap_or("");
                if let Ok(mut e) = eventi.lock() {
                    e.push(format!("{ev}:{motivo}"));
                }
            }
        }
    });
}

/// Windows con UEFI: il CD di installazione mostra «Premi un tasto per avviare
/// da CD o DVD» per pochi secondi. Come farebbe l'utente, si preme la barra
/// spaziatrice ogni mezzo secondo per i primi 20 secondi.
fn premi_tasti_avvio(qmp: PathBuf) {
    std::thread::spawn(move || {
        let inizio = Instant::now();
        while inizio.elapsed() < Duration::from_secs(20) {
            if qmp.exists() {
                let _ = comando(&qmp, "send-key", json!({"keys": [{"type": "qcode", "data": "spc"}]}));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

fn aspetta_file(p: &Path, max: Duration) -> bool {
    let inizio = Instant::now();
    while inizio.elapsed() < max {
        if p.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    false
}

/// Avvia la VM. Restituisce la sessione e gli avvisi da mostrare. Se l'avvio
/// non riesce non lascia file temporanei. `chiavi` = password dei dischi cifrati.
pub fn avvia(vm: &Vm, percorso_vm: &Path, schermata: Schermata, chiavi: &crate::cifratura::Chiavi) -> Result<(Sessione, Vec<String>), String> {
    let r = avvia_interno(vm, percorso_vm, schermata, chiavi);
    if r.is_err() {
        let _ = fs::remove_dir_all(cartella_run(&vm.uuid));
        if let Ok(c) = cartella_tpm(&vm.uuid) {
            let _ = fs::remove_dir_all(c);
        }
    }
    r
}

fn egl_disponibile() -> bool {
    crate::egl::disponibile()
}

/// La macchina usa la finestra di Bisarca invece di quella di QEMU?
/// Con BISARCA_FINESTRA=qemu si torna a quella di QEMU.
fn finestra_nostra(vm: &Vm) -> bool {
    cfg!(target_os = "linux") && std::env::var_os("BISARCA_FINESTRA").is_none_or(|v| v != "qemu") && crate::motore::schermo_dbus() && (!vm.schermo.accelerazione_3d || egl_disponibile())
}

/// La macchina accesa ha lo schermo per la finestra di Bisarca? (anche se
/// avviata senza interfaccia)
pub fn finestra_apribile(uuid: &str) -> bool {
    let pid = fs::read_to_string(cartella_run(uuid).join("pid")).unwrap_or_default();
    !pid.trim().is_empty() && fs::read(format!("/proc/{}/cmdline", pid.trim())).is_ok_and(|c| c.windows(12).any(|w| w == b"dbus,p2p=yes"))
}

/// Apre la finestra di una macchina accesa, o la porta davanti se c'è già
/// (un processo per macchina: resta aperta anche chiudendo il gestore).
pub fn apri_finestra(percorso_vm: &Path) {
    let Ok(exe) = crate::motore::bisarca() else { return };
    let registro = file_registro(percorso_vm).with_file_name("Finestra.log");
    let mut c = Command::new(exe);
    c.arg("--finestra").arg(percorso_vm).stdin(Stdio::null());
    if let Some((a, b)) = fs::OpenOptions::new().append(true).create(true).open(registro).ok().and_then(|f| Some((f.try_clone().ok()?, f))) {
        c.stdout(a).stderr(b);
    }
    if let Ok(mut f) = c.spawn() {
        std::thread::spawn(move || f.wait());
    }
}

/// Scrive un file leggibile solo dall'utente.
pub fn scrivi_privato(f: &Path, dati: &[u8]) -> std::io::Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(f)?.write_all(dati)
}

fn avvia_interno(vm: &Vm, percorso_vm: &Path, schermata: Schermata, chiavi: &crate::cifratura::Chiavi) -> Result<(Sessione, Vec<String>), String> {
    let amb = Ambiente::rileva();
    let run = cartella_run(&vm.uuid);
    let _ = fs::remove_dir_all(&run);
    fs::create_dir_all(&run).map_err(|e| format!("{}: {e}", run.display()))?;
    let qmp = run.join("qmp.sock");

    // Installazione non presidiata (non quando si riprende uno stato salvato)
    let prep = if vm.non_presidiata.is_some() && !file_stato(percorso_vm).exists() {
        Some(non_presidiata::prepara(vm, percorso_vm)?)
    } else {
        None
    };
    let schermata = if prep.as_ref().map(|p| p.in_background).unwrap_or(false) { Schermata::Nessuna } else { schermata };

    // Firmware UEFI: ogni VM ha la sua copia delle variabili (come il file .nvram di VirtualBox).
    let nvram = if vm.sistema.firmware == Firmware::Efi {
        let f = file_nvram(percorso_vm);
        if !f.exists() {
            let ovmf = amb.ovmf.as_ref().ok_or("Il firmware UEFI (OVMF) non è installato. Su Debian/Ubuntu/Mint: sudo apt install ovmf")?;
            let modello = if vm.sistema.secure_boot { &ovmf.variabili_ms } else { &ovmf.variabili };
            fs::copy(modello, &f).map_err(|e| format!("Variabili UEFI: {e}"))?;
        }
        Some(f)
    } else {
        None
    };

    // TPM: swtpm con lo stato nella cartella della VM.
    let mut tpm = None;
    let mut sock_tpm = run.join("tpm.sock");
    if vm.sistema.tpm != "Nessuno" && !vm.sistema.tpm.is_empty() {
        sock_tpm = cartella_tpm(&vm.uuid)?.join("tpm.sock");
        let _ = fs::remove_file(&sock_tpm);
        let stato = percorso_vm.parent().unwrap_or(Path::new(".")).join("tpm");
        fs::create_dir_all(&stato).map_err(|e| e.to_string())?;
        let mut c = Command::new(crate::motore::programma("swtpm"));
        c.arg("socket")
            .arg("--tpmstate")
            .arg(format!("dir={}", stato.display()))
            .arg("--ctrl")
            .arg(format!("type=unixio,path={}", sock_tpm.display()))
            .arg("--terminate");
        if vm.sistema.tpm == "2.0" {
            c.arg("--tpm2");
        }
        let log_tpm = run.join("swtpm.log");
        let uscita = fs::File::create(&log_tpm).map_err(|e| e.to_string())?;
        let errori = uscita.try_clone().map_err(|e| e.to_string())?;
        let figlio = c
            .stdout(uscita)
            .stderr(errori)
            .spawn()
            .map_err(|e| format!("Il TPM richiede swtpm (sudo apt install swtpm): {e}"))?;
        tpm = Some(figlio);
        if !aspetta_file(&sock_tpm, Duration::from_secs(3)) {
            let mut t = tpm.take().unwrap();
            let _ = t.kill();
            let _ = t.wait();
            return Err(format!("swtpm non si è avviato: {}", fs::read_to_string(&log_tpm).unwrap_or_default().trim()));
        }
    }

    // password dello schermo remoto: in un file leggibile solo dall'utente,
    // mai nella riga di comando (visibile a tutti) né nel registro
    let mut password_vnc = None;
    if vm.schermo.desktop_remoto && !vm.schermo.password_remota.is_empty() {
        let f = run.join("vnc.pw");
        scrivi_privato(&f, vm.schermo.password_remota.as_bytes()).map_err(|e| format!("{}: {e}", f.display()))?;
        password_vnc = Some(f);
    }

    // password dei dischi: come sopra, e il file sparisce appena QEMU l'ha letto
    let mut file_chiavi = std::collections::HashMap::new();
    for (i, (disco, pw)) in chiavi.iter().enumerate() {
        let f = run.join(format!("disco{i}.pw"));
        scrivi_privato(&f, pw.as_bytes()).map_err(|e| format!("{}: {e}", f.display()))?;
        file_chiavi.insert(disco.clone(), f);
    }

    let stato = file_stato(percorso_vm);
    // uno stato salvato si riapre con i dispositivi che aveva la macchina
    let ripresa = if stato.exists() { Some(crate::caldo::dello_stato(percorso_vm).unwrap_or(caldo_vecchio(vm))) } else { None };
    let mut accesa = ripresa.clone().unwrap_or_else(|| crate::caldo::Accesa {
        cartelle: crate::caldo::con_posti(vm.cartelle_condivise.clone()),
        posti: cfg!(unix),
        porte_usb: true,
        porte_sata: if crate::motore::sata() { qemu::porte_sata(vm) } else { 0 },
        audio_vivo: crate::motore::audio_vivo(),
        senza_apic: qemu::senza_apic(vm, crate::motore::xhci_senza_apic()),
        ..caldo_vecchio(vm)
    });
    let vm = &Vm {
        cartelle_condivise: accesa.cartelle.clone(),
        audio: crate::vm::Audio { uscita: accesa.uscita, ingresso: accesa.ingresso, ..vm.audio.clone() },
        ..vm.clone()
    };
    if vm.schermo.desktop_remoto {
        // detto subito, prima che la macchina parta
        if let Err(e) = qemu::porta_remota(vm).and_then(|p| crate::remoto::porta_libera(p, Duration::from_secs(1))) {
            if let Some(mut t) = tpm {
                let _ = t.kill();
                let _ = t.wait();
            }
            return Err(e);
        }
    }
    let dbus = finestra_nostra(vm);
    let vdagent = run.join("vdagent.sock");
    let appunti = if stato.exists() {
        crate::appunti::canale_dello_stato(&stato, &vdagent)
    } else if dbus {
        Canale::Nostro(vdagent)
    } else if !matches!(vm.appunti_condivisi.as_str(), "" | "Disabilitato") && crate::motore::vdagent() {
        Canale::Qemu
    } else {
        Canale::Nessuno
    };
    // i registri dell'avvio precedente diventano .1, .2 e .3
    let registro = file_registro(percorso_vm);
    if let Some(d) = registro.parent() {
        let _ = fs::create_dir_all(d);
    }
    for nome in crate::registri::NOMI {
        crate::registri::ruota(&registro.with_file_name(nome));
    }
    // «monitor-qmp» come oggetto e «input-path» insieme: solo il motore recente, e non su Windows
    let registro_eventi = (cfg!(unix) && crate::motore::versione_qemu() >= (11, 2))
        .then(|| (registro.with_file_name(crate::registri::EVENTI), run.join("eventi.cmd")))
        .filter(|(_, c)| fs::write(c, "{\"execute\":\"qmp_capabilities\"}\n").is_ok());
    let avvio = Avvio {
        schermata,
        qmp: qmp.clone(),
        nvram,
        tpm: tpm.as_ref().map(|_| sock_tpm.clone()),
        stato_salvato: stato.exists().then_some(stato),
        installazione: prep.as_ref().map(|p| p.installazione.clone()),
        qmp_eventi: prep.as_ref().map(|_| run.join("eventi.sock")),
        registro_eventi,
        qga: Some(run.join("qga.sock")),
        virtiofsd: virtiofsd().is_some(),
        io_uring: crate::motore::io_uring(),
        limite_cpu: crate::motore::limite_cpu(),
        audio_vivo: accesa.audio_vivo,
        senza_apic: accesa.senza_apic,
        multitocco: crate::motore::versione_qemu() >= (8, 0),
        multitocco_windows: crate::motore::multitocco_windows(),
        audio: (!cfg!(windows) && vm.audio.abilitato && (vm.audio.uscita || vm.audio.ingresso)).then(|| crate::motore::audio(&vm.audio.driver)),
        qxl: vm.schermo.scheda != crate::vm::SchedaGrafica::Qxl || crate::motore::qxl(),
        appunti,
        password_vnc,
        chiavi: file_chiavi,
        vnc: cfg!(unix).then(|| run.clone()),
        posti: accesa.posti.then(|| run.join("posti")),
        porte_usb: accesa.porte_usb,
        porte_sata: accesa.porte_sata,
        memoria_condivisa: accesa.memoria_condivisa,
        // «reconnect-ms» esiste dalla 9.2
        reti: (crate::motore::versione_qemu() >= (9, 2)).then(crate::rete::cartella),
        dbus,
    };
    let mut cmd = match qemu::comando(vm, &amb, &avvio) {
        Ok(c) => c,
        Err(e) => {
            if let Some(mut t) = tpm {
                let _ = t.kill();
            }
            return Err(e);
        }
    };

    accesa.memoria_condivisa = cmd.argomenti.iter().any(|a| a.starts_with("memory-backend-memfd,id=mem"));
    if let Err(e) = crate::caldo::scrivi_accesa(&vm.uuid, &accesa) {
        cmd.avvisi.push(e.to_string());
    }
    let configurate = crate::config::Globale::carica();
    for (tipo, nome, _) in &cmd.reti {
        let manca = match tipo {
            crate::rete::Tipo::Nat => configurate.rete_nat(nome).is_none(),
            crate::rete::Tipo::SoloHost => configurate.rete_solo_host(nome).is_none(),
            _ => false,
        };
        if manca {
            cmd.avvisi.push(format!("La rete «{nome}» non è fra quelle dello strumento Rete: funziona con gli indirizzi predefiniti."));
        }
    }
    for (tipo, nome, scheda) in &cmd.reti {
        if let Err(e) = crate::rete::assicura(*tipo, nome, *scheda) {
            if let Some(mut t) = tpm {
                let _ = t.kill();
                let _ = t.wait();
            }
            return Err(e);
        }
    }

    // virtiofsd, uno per cartella condivisa, prima di QEMU (che si collega al socket)
    let mut aiutanti: Vec<Child> = Vec::new();
    for (i, (sock, cartella, sola_lettura)) in cmd.virtiofs.iter().enumerate() {
        let esito = avvia_virtiofsd(&run, i, sock, cartella, *sola_lettura);
        match esito {
            Ok(f) => aiutanti.push(f),
            Err(e) => {
                for mut f in aiutanti.into_iter().chain(tpm.take()) {
                    let _ = f.kill();
                    let _ = f.wait();
                }
                return Err(e);
            }
        }
    }

    // Registro: computer, macchina, riga di comando e uscita di QEMU.
    let mut log = fs::File::create(&registro).map_err(|e| format!("{}: {e}", registro.display()))?;
    let _ = writeln!(log, "Bisarca VM {} — {}", env!("CARGO_PKG_VERSION"), vm.nome);
    let _ = write!(log, "{}", crate::registri::intestazione(vm));
    for a in &cmd.avvisi {
        let _ = writeln!(log, "Avviso: {a}");
    }
    let _ = writeln!(log, "\nRiga di comando:\n{}\n", crate::registri::riga_di_comando(&qemu_sistema().to_string(), &cmd.argomenti));
    let _ = writeln!(log, "----");
    let err = log.try_clone().map_err(|e| e.to_string())?;

    let figlio = Command::new(qemu_sistema())
        .args(&cmd.argomenti)
        .args(["-msg", "timestamp=on"])
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(err)
        .spawn()
        .map_err(|e| {
            if let Some(mut t) = tpm.take() {
                let _ = t.kill();
            }
            for f in aiutanti.iter_mut() {
                let _ = f.kill();
            }
            format!("Impossibile avviare {}: {e}. Su Debian/Ubuntu/Mint: sudo apt install qemu-system-x86", qemu_sistema())
        })?;
    let pid = figlio.id();
    let _ = fs::write(run.join("pid"), pid.to_string());
    // col 3D non ci sono server VNC (l'avviso l'ha già dato la riga di comando)
    if cmd.argomenti.iter().any(|a| a == "-vnc") {
        if vm.schermo.registrazione {
            if let Err(e) = crate::registrazione::avvia_per(vm, percorso_vm, &run) {
                cmd.avvisi.push(e);
            }
        }
        if vm.schermo.desktop_remoto {
            if let Err(e) = crate::remoto::avvia(vm, &run) {
                cmd.avvisi.push(e);
            }
        }
    }
    if matches!(avvio.appunti, Canale::Nostro(_)) {
        if let Err(e) = crate::appunti::avvia(&run) {
            cmd.avvisi.push(e);
        }
    }
    if avvio.dbus && schermata == Schermata::Finestra {
        apri_finestra(percorso_vm);
    }
    if !avvio.chiavi.is_empty() {
        let (sock, file) = (qmp.clone(), avvio.chiavi.values().cloned().collect::<Vec<_>>());
        std::thread::spawn(move || {
            // QMP risponde solo a dischi aperti (LUKS: circa due secondi l'uno)
            let inizio = Instant::now();
            while comando(&sock, "query-status", json!({})).is_err() && processo_vivo(pid) && inizio.elapsed() < Duration::from_secs(120) {
                std::thread::sleep(Duration::from_millis(200));
            }
            for f in file {
                let _ = fs::remove_file(f);
            }
        });
    }
    let eventi = Arc::new(Mutex::new(Vec::new()));
    if let Some(p) = &prep {
        let _ = fs::write(run.join("installazione"), format!("{:?}", p.metodo));
        non_presidiata::segna_avviata(percorso_vm);
        ascolta_eventi(run.join("eventi.sock"), eventi.clone());
        if p.premi_tasti {
            premi_tasti_avvio(qmp.clone());
        }
    }
    Ok((
        Sessione {
            uuid: vm.uuid.clone(),
            pid,
            qmp,
            percorso_vm: percorso_vm.to_path_buf(),
            figlio: Some(figlio),
            tpm,
            virtiofsd: aiutanti,
            avviata: Instant::now(),
            salvataggio: false,
            installazione: prep.as_ref().map(|p| p.metodo),
            eventi,
            schermata,
        },
        cmd.avvisi,
    ))
}

/// virtiofsd scritto in Rust (gitlab.com/virtio-fs/virtiofsd): funziona senza
/// root, a differenza di quello in C di QEMU fino alla 7.x. Si cerca accanto a
/// Bisarca (pacchetto portatile), poi nel PATH e nei posti delle distribuzioni.
pub fn virtiofsd() -> Option<PathBuf> {
    static TROVATO: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    TROVATO
        .get_or_init(|| {
            let mut candidati = Vec::new();
            if let Some(m) = crate::motore::cartella() {
                candidati.push(m.join("bin").join("virtiofsd"));
            }
            if let Some(d) = crate::motore::bisarca().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
                candidati.push(d.join("virtiofsd"));
                candidati.push(d.join("..").join("libexec").join("virtiofsd"));
            }
            if let Some(path) = std::env::var_os("PATH") {
                candidati.extend(std::env::split_paths(&path).map(|d| d.join("virtiofsd")));
            }
            candidati.push("/usr/libexec/virtiofsd".into());
            candidati.push("/usr/lib/qemu/virtiofsd".into());
            candidati.push("/usr/lib/virtiofsd".into()); // Arch
            candidati.into_iter().find(|c| {
                c.is_file()
                    && Command::new(c)
                        .arg("--help")
                        .output()
                        .map(|o| String::from_utf8_lossy(&o.stdout).contains("--shared-dir"))
                        .unwrap_or(false)
            })
        })
        .clone()
}

pub fn avvia_virtiofsd(run: &Path, i: usize, sock: &Path, cartella: &str, sola_lettura: bool) -> Result<Child, String> {
    let programma = virtiofsd().ok_or("virtiofsd non trovato")?;
    let log = run.join(format!("virtiofsd-{i}.log"));
    let uscita = fs::File::create(&log).map_err(|e| e.to_string())?;
    let errori = uscita.try_clone().map_err(|e| e.to_string())?;
    let mut c = Command::new(programma);
    c.arg(format!("--socket-path={}", sock.display()))
        .arg(format!("--shared-dir={cartella}"))
        // senza root non si possono creare namespace: la cartella resta
        // accessibile con i permessi dell'utente, come con virtio-9p
        .arg("--sandbox=none")
        .arg("--cache=auto");
    if sola_lettura {
        c.arg("--readonly");
    }
    let mut f = c.stdin(Stdio::null()).stdout(uscita).stderr(errori).spawn().map_err(|e| format!("virtiofsd: {e}"))?;
    if !aspetta_file(sock, Duration::from_secs(3)) {
        let _ = f.kill();
        let _ = f.wait();
        return Err(format!("virtiofsd non si è avviato: {}", fs::read_to_string(&log).unwrap_or_default().trim()));
    }
    Ok(f)
}

/// Ultime righe del registro, per i messaggi d'errore.
pub fn coda_registro(percorso_vm: &Path, righe: usize) -> String {
    let t = fs::read_to_string(file_registro(percorso_vm)).unwrap_or_default();
    let dopo = t.split_once("\n----\n").map(|(_, d)| d).unwrap_or(&t);
    let v: Vec<&str> = dopo.lines().map(crate::registri::senza_ora).filter(|l| !l.trim().is_empty()).collect();
    v[v.len().saturating_sub(righe)..].join("\n")
}

// ------------------------------------------------------------------ QMP

/// Connessione QMP: una per gruppo di comandi (il socket accetta un client alla volta).
pub struct Qmp {
    lettore: BufReader<crate::presa::UnixStream>,
    scrittore: crate::presa::UnixStream,
    /// Processo di QEMU, dal file accanto al socket.
    #[cfg(windows)]
    pid: Option<u32>,
}

impl Qmp {
    pub fn connetti(sock: &Path) -> Result<Qmp, String> {
        let s = crate::presa::UnixStream::connect(sock).map_err(|e| format!("QMP: {e}"))?;
        s.set_read_timeout(Some(Duration::from_secs(5))).ok();
        let mut q = Qmp { scrittore: s.try_clone().map_err(|e| e.to_string())?, lettore: BufReader::new(s),
            #[cfg(windows)]
            pid: fs::read_to_string(sock.with_file_name("pid")).ok().and_then(|p| p.trim().parse().ok()),
        };
        q.leggi()?; // saluto
        q.esegui("qmp_capabilities", json!({}))?;
        Ok(q)
    }

    fn leggi(&mut self) -> Result<Value, String> {
        let mut riga = String::new();
        if self.lettore.read_line(&mut riga).map_err(|e| format!("QMP: {e}"))? == 0 {
            return Err("QMP: connessione chiusa".into());
        }
        serde_json::from_str(&riga).map_err(|e| format!("QMP: {e}"))
    }

    /// Consegna a QEMU un socket, che lui chiamerà `nome`.
    #[cfg(unix)]
    pub fn consegna(&mut self, nome: &str, s: crate::presa::UnixStream) -> Result<(), String> {
        use std::os::fd::AsRawFd;
        self.esegui_con_fd("getfd", json!({ "fdname": nome }), s.as_raw_fd()).map(drop)
    }

    #[cfg(windows)]
    pub fn consegna(&mut self, nome: &str, s: crate::presa::UnixStream) -> Result<(), String> {
        let info = s.per_processo(self.pid.ok_or("non si sa quale processo è QEMU")?).map_err(|e| e.to_string())?;
        self.esegui("get-win32-socket", json!({ "info": gtk::glib::base64_encode(&info).as_str(), "fdname": nome })).map(drop)
    }

    /// Come `esegui`, consegnando a QEMU anche un descrittore di file.
    #[cfg(unix)]
    fn esegui_con_fd(&mut self, comando: &str, argomenti: Value, fd: std::os::fd::RawFd) -> Result<Value, String> {
        use std::os::fd::AsRawFd;
        let testo = format!("{}\n", json!({ "execute": comando, "arguments": argomenti }));
        let mut spazio = [0u64; 4]; // allineato per cmsghdr
        let mut iov = libc::iovec { iov_base: testo.as_ptr() as *mut _, iov_len: testo.len() };
        let mandati = unsafe {
            let mut m: libc::msghdr = std::mem::zeroed();
            m.msg_iov = &mut iov;
            m.msg_iovlen = 1;
            m.msg_control = spazio.as_mut_ptr().cast();
            m.msg_controllen = libc::CMSG_SPACE(4) as _;
            let c = libc::CMSG_FIRSTHDR(&m);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(4) as _;
            std::ptr::write_unaligned(libc::CMSG_DATA(c).cast::<libc::c_int>(), fd);
            libc::sendmsg(self.scrittore.as_raw_fd(), &m, libc::MSG_NOSIGNAL)
        };
        if mandati != testo.len() as isize {
            return Err(format!("QMP: {}", std::io::Error::last_os_error()));
        }
        self.risposta()
    }

    /// Esegue un comando e restituisce "return" (gli eventi intermedi sono scartati).
    pub fn esegui(&mut self, comando: &str, argomenti: Value) -> Result<Value, String> {
        let mut msg = json!({ "execute": comando });
        if argomenti.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
            msg["arguments"] = argomenti;
        }
        writeln!(self.scrittore, "{msg}").map_err(|e| format!("QMP: {e}"))?;
        self.risposta()
    }

    fn risposta(&mut self) -> Result<Value, String> {
        loop {
            let r = self.leggi()?;
            if let Some(v) = r.get("return") {
                return Ok(v.clone());
            }
            if let Some(e) = r.get("error") {
                return Err(e.get("desc").and_then(|d| d.as_str()).unwrap_or("errore QMP").to_string());
            }
        }
    }
}

/// Esegue un solo comando QMP.
pub fn comando(sock: &Path, nome: &str, argomenti: Value) -> Result<Value, String> {
    Qmp::connetti(sock)?.esegui(nome, argomenti)
}

/// Porta i dispositivi USB passati alla macchina a essere esattamente
/// `voluti` (id QEMU, bus, indirizzo): toglie quelli in più, aggiunge i nuovi
/// sulla prima libera di `porte` (`qemu::porte_host_usb`; finite quelle sceglie QEMU).
pub fn allinea_usb(sock: &Path, voluti: &[(String, u32, u32)], porte: &[usize]) -> Result<(), String> {
    let mut q = Qmp::connetti(sock)?;
    let presenti: Vec<String> = q
        .esegui("qom-list", json!({"path": "/machine/peripheral"}))?
        .as_array()
        .map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).filter(|n| n.starts_with("usbh-")).collect())
        .unwrap_or_default();
    for p in &presenti {
        if !voluti.iter().any(|(i, _, _)| i == p) {
            q.esegui("device_del", json!({"id": p}))?;
        }
    }
    for (i, bus, ind) in voluti {
        if !presenti.contains(i) {
            let base = json!({"driver": "usb-host", "bus": "usb.0", "hostbus": bus, "hostaddr": ind, "id": i});
            let mut fatto = false;
            for p in porte {
                let mut a = base.clone();
                a["port"] = json!(p.to_string());
                match q.esegui("device_add", a) {
                    Ok(_) => fatto = true,
                    // «usb port 15 (bus usb.0) not found (in use?)»
                    Err(e) if e.contains("in use") => continue,
                    Err(e) => return Err(e),
                }
                break;
            }
            if !fatto {
                q.esegui("device_add", base)?;
            }
        }
    }
    Ok(())
}

/// Comando al QEMU Guest Agent dell'ospite (protocollo JSON come QMP, senza
/// saluto). `None` se l'agente non risponde (non installato o sistema non partito).
// per ora usato dalle prove; servirà alla finestra della VM (tappa 2: IP, spegnimento)
#[allow(dead_code)]
pub fn agente(sock: &Path, comando: &str) -> Option<Value> {
    agente_con(sock, comando, json!({}))
}

/// Come [`agente`], con argomenti.
#[allow(dead_code)]
pub fn agente_con(sock: &Path, comando: &str, argomenti: Value) -> Option<Value> {
    let s = crate::presa::UnixStream::connect(sock).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok();
    let mut w = s.try_clone().ok()?;
    let mut r = BufReader::new(s);
    // «guest-sync» scarta risposte vecchie rimaste nel canale
    let id = std::process::id() as u64 * 1000 + Instant::now().elapsed().subsec_millis() as u64;
    writeln!(w, "{}", json!({"execute": "guest-sync", "arguments": {"id": id}})).ok()?;
    let mut riga = String::new();
    loop {
        riga.clear();
        if r.read_line(&mut riga).ok()? == 0 {
            return None;
        }
        if serde_json::from_str::<Value>(&riga).ok()?.get("return").and_then(|v| v.as_u64()) == Some(id) {
            break;
        }
    }
    writeln!(w, "{}", json!({"execute": comando, "arguments": argomenti})).ok()?;
    riga.clear();
    r.read_line(&mut riga).ok()?;
    serde_json::from_str::<Value>(&riga).ok()?.get("return").cloned()
}

#[allow(dead_code)]
#[allow(dead_code)]
/// "running", "paused", "inmigrate", "postmigrate", "shutdown", ...
pub fn stato(sock: &Path) -> Option<String> {
    comando(sock, "query-status", json!({})).ok()?.get("status")?.as_str().map(String::from)
}

/// Limite di esecuzione della CPU: comando aggiunto da Bisarca al suo QEMU
/// (strumenti/patch). Con un QEMU di sistema l'avviso è già stato dato.
pub fn applica_limite_cpu(sock: &Path, vm: &Vm) -> Result<(), String> {
    let p = vm.sistema.cap_esecuzione.clamp(1, 100);
    if p == 100 || !crate::motore::limite_cpu() {
        return Ok(());
    }
    comando(sock, "bisarca-limite-cpu", json!({ "percent": p }))
        .map(|_| ())
        .map_err(|e| format!("Il limite di esecuzione del processore ({p}%) non è stato applicato: {e}"))
}

/// Spegne l'uscita o l'ingresso audio non voluti (tutti e due accesi all'avvio).
/// Solo se la macchina è partita con la scheda completa: vedi `caldo::Accesa`.
pub fn applica_audio(sock: &Path, vm: &Vm) -> Result<(), String> {
    let Some(mut a) = crate::caldo::accesa(&vm.uuid).filter(|a| a.audio_vivo && vm.audio.abilitato) else { return Ok(()) };
    comando(sock, "bisarca-audio", json!({ "audiodev": "snd0", "output": vm.audio.uscita, "input": vm.audio.ingresso }))
        .map_err(|e| format!("Uscita e ingresso audio non sono stati impostati: {e}"))?;
    (a.uscita, a.ingresso) = (vm.audio.uscita, vm.audio.ingresso);
    crate::caldo::scrivi_accesa(&vm.uuid, &a).map_err(|e| e.to_string())
}

/// Stacca il "cavo" delle schede che lo hanno scollegato nelle impostazioni.
pub fn applica_cavi(sock: &Path, vm: &Vm) {
    for (i, n) in vm.rete.iter().enumerate() {
        if n.abilitata && !n.cavo_collegato {
            let _ = comando(sock, "set_link", json!({ "name": format!("nic{i}"), "up": false }));
        }
    }
}

/// Salva lo stato della macchina in un file e chiude QEMU (bloccante: va
/// chiamata fuori dal thread grafico).
pub fn salva_stato(sock: &Path, file: &Path) -> Result<(), String> {
    salva_stato_con(sock, file, &std::sync::atomic::AtomicU32::new(0))
}

/// Come `salva_stato`; in `fatto` la percentuale di memoria già salvata.
pub fn salva_stato_con(sock: &Path, file: &Path, fatto: &std::sync::atomic::AtomicU32) -> Result<(), String> {
    match salva_stato_una_volta(sock, file, fatto) {
        // QEMU non salva lo stato con una cartella virtio-9p montata
        // nell'ospite: come fa VirtualBox (che salva sempre), Bisarca la
        // smonta con l'agente ospite, salva, e alla ripresa il montaggio
        // automatico la rimonta.
        Err(e) if e.contains("VirtFS") => {
            let qga = sock.with_file_name("qga.sock");
            if !smonta_cartelle(&qga) {
                return Err("Le cartelle condivise sono montate nel sistema ospite e QEMU non può salvare lo stato finché lo restano. \
                     Bisarca le smonta da sé se nell'ospite c'è qemu-guest-agent; altrimenti smontale tu (umount) e riprova. \
                     La macchina continua a funzionare."
                    .into());
            }
            salva_stato_una_volta(sock, file, fatto).map_err(|e| {
                if e.contains("VirtFS") {
                    "Una cartella condivisa è ancora in uso nel sistema ospite (un programma vi tiene aperto un file): chiudilo e riprova. La macchina continua a funzionare.".to_string()
                } else {
                    e
                }
            })
        }
        r => r,
    }
}

/// Smonta nell'ospite Linux tutte le cartelle virtio-9p (agente ospite) e
/// aspetta la fine del comando. `false` se l'agente non risponde.
pub fn smonta_cartelle(qga: &Path) -> bool {
    nell_ospite(qga, "for m in $(awk '$3==\"9p\"{print $2}' /proc/mounts); do umount \"$m\" || umount -l \"$m\"; done; sync")
}

/// Smonta una sola cartella, prima di toglierla a macchina accesa.
pub fn smonta_cartella(qga: &Path, nome: &str) -> bool {
    // in /proc/mounts gli spazi sono scritti \\040
    nell_ospite(qga, &format!("n=$(printf %s {} | sed 's/ /\\\\040/g'); awk '$3==\"9p\"{{print $1, $2}}' /proc/mounts | while read -r t m; do [ \"$t\" = \"$n\" ] && umount \"$(printf '%b' \"$m\")\"; done; sync", sh(nome)))
}

/// Esegue uno script nell'ospite Linux e ne aspetta la fine.
fn nell_ospite(qga: &Path, script: &str) -> bool {
    let Some(pid) = agente_con(qga, "guest-exec", json!({"path": "/bin/sh", "arg": ["-c", script]})).and_then(|r| r["pid"].as_i64()) else {
        return false;
    };
    let inizio = Instant::now();
    while inizio.elapsed() < Duration::from_secs(10) {
        if agente_con(qga, "guest-exec-status", json!({"pid": pid})).and_then(|r| r["exited"].as_bool()) == Some(true) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

fn salva_stato_una_volta(sock: &Path, file: &Path, fatto: &std::sync::atomic::AtomicU32) -> Result<(), String> {
    let mut q = Qmp::connetti(sock)?;
    q.esegui("stop", json!({}))?;
    let tmp = file.with_extension("stato.tmp");
    let uri = format!("exec:cat > '{}'", tmp.to_string_lossy().replace('\'', "'\\''"));
    if let Err(e) = q.esegui("migrate", json!({ "uri": uri })) {
        // la macchina riprende da dove era: nulla è andato perso
        let _ = q.esegui("cont", json!({}));
        let _ = fs::remove_file(&tmp);
        if e.contains("vhost-user-fs") {
            return Err("Con le cartelle condivise di Windows (virtiofs) il QEMU in uso non sa salvare lo stato (serve QEMU 8.2 o successivo con virtiofsd 1.10 o successivo, come quelli inclusi nel pacchetto di Bisarca): la macchina continua a funzionare. Per fermarla usa «Spegnimento ACPI», oppure togli le cartelle condivise.".into());
        }
        return Err(e);
    }
    let inizio = Instant::now();
    loop {
        let r = q.esegui("query-migrate", json!({}))?;
        if let (Some(t), Some(m)) = (r["ram"]["total"].as_u64(), r["ram"]["remaining"].as_u64()) {
            fatto.store((t.saturating_sub(m) * 100 / t.max(1)) as u32, std::sync::atomic::Ordering::Relaxed);
        }
        match r.get("status").and_then(|s| s.as_str()) {
            Some("completed") => break,
            Some("failed") | Some("cancelled") => {
                let _ = q.esegui("cont", json!({}));
                let _ = fs::remove_file(&tmp);
                return Err(r.get("error-desc").and_then(|d| d.as_str()).unwrap_or("salvataggio non riuscito").to_string());
            }
            _ if inizio.elapsed() > Duration::from_secs(600) => return Err("salvataggio troppo lungo".into()),
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    // la ripresa deve rifare la macchina con gli stessi dispositivi
    let canale = q.esegui("query-chardev", json!({}))?.as_array().is_some_and(|v| v.iter().any(|c| c["label"] == "appunti"));
    let finito = if canale { crate::appunti::marca_stato(&tmp) } else { Ok(()) }.and_then(|_| fs::rename(&tmp, file));
    if let Err(e) = finito {
        let _ = q.esegui("cont", json!({}));
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    // i dispositivi di adesso, che possono non essere quelli del file
    let run = sock.parent().unwrap_or(Path::new("."));
    let dello_stato = file.with_extension("stato.json");
    if fs::copy(run.join("accesa.json"), &dello_stato).is_err() {
        let _ = fs::remove_file(&dello_stato);
    }
    let _ = q.esegui("quit", json!({}));
    Ok(())
}

/// Dopo un avvio da stato salvato: aspetta il caricamento, rimette in moto la
/// macchina e cancella il file dello stato (come VirtualBox). Bloccante.
pub fn completa_ripristino(sock: &Path, file: &Path) -> Result<(), String> {
    let inizio = Instant::now();
    loop {
        match stato(sock).as_deref() {
            Some("inmigrate") | None if inizio.elapsed() < Duration::from_secs(300) => std::thread::sleep(Duration::from_millis(100)),
            Some("paused") | Some("postmigrate") | Some("prelaunch") => {
                comando(sock, "cont", json!({}))?;
                break;
            }
            Some("running") => break,
            altro => return Err(format!("ripristino dello stato non riuscito ({})", altro.unwrap_or("nessuna risposta"))),
        }
    }
    togli_stato(file);
    Ok(())
}

/// Cancella uno stato salvato (il file `.stato`) e quello che lo accompagna.
pub fn togli_stato(file: &Path) {
    let _ = fs::remove_file(file);
    let _ = fs::remove_file(file.with_extension("stato.json"));
    let _ = fs::remove_file(file.with_extension("stato.png"));
}

/// Una macchina avviata da una versione senza modifiche a caldo.
fn caldo_vecchio(vm: &Vm) -> crate::caldo::Accesa {
    crate::caldo::Accesa { cartelle: vm.cartelle_condivise.clone(), uscita: vm.audio.uscita, ingresso: vm.audio.ingresso, ..Default::default() }
}

// ------------------------------------------------------- cartelle condivise

/// Virgolette per la shell dell'ospite.
fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Dove VirtualBox monta una cartella condivisa automatica in un ospite Linux:
/// il punto scelto, altrimenti /media/sf_NOME.
pub fn punto_montaggio(c: &crate::vm::CartellaCondivisa) -> String {
    let p = c.punto_di_montaggio.trim();
    if p.is_empty() {
        format!("/media/sf_{}", c.nome)
    } else {
        p.to_string()
    }
}

/// Comandi (sh) che montano nell'ospite Linux le cartelle con «Montaggio
/// automatico»; si possono ripetere: una cartella già montata resta com'è.
pub fn script_montaggio(cartelle: &[crate::vm::CartellaCondivisa]) -> Option<String> {
    let mut righe = vec!["modprobe 9pnet_virtio 2>/dev/null; modprobe 9p 2>/dev/null; esito=0".to_string()];
    for c in cartelle.iter().filter(|c| c.montaggio_automatico) {
        let punto = punto_montaggio(c);
        let ro = if c.sola_lettura { ",ro" } else { "" };
        righe.push(format!(
            "mountpoint -q {p} 2>/dev/null || {{ mkdir -p {p} && mount -t 9p -o trans=virtio,version=9p2000.L,msize=262144{ro} {t} {p} || esito=1; }}",
            p = sh(&punto),
            t = sh(&c.nome)
        ));
    }
    (righe.len() > 1).then(|| {
        righe.push("exit $esito".into());
        righe.join("\n")
    })
}

/// Lettera di unità scelta come punto di montaggio in Windows («X», «x:», «X:\\»).
fn lettera(punto: &str) -> Option<char> {
    let p = punto.trim().trim_end_matches('\\').trim_end_matches(':');
    let mut c = p.chars();
    c.next().filter(|x| x.is_ascii_alphabetic() && c.next().is_none()).map(|x| x.to_ascii_uppercase())
}

/// Come `script_montaggio`, ma in PowerShell: il servizio di virtio-win monta una sola
/// cartella, perciò si usa il lanciatore di WinFsp, un programma per cartella. Senza
/// lettera scelta va bene la prima libera da Z: a scendere, come in VirtualBox.
/// L'esito è 0 solo se tutte le cartelle sono montate; ripeterlo non cambia niente.
pub fn script_montaggio_windows(cartelle: &[crate::vm::CartellaCondivisa]) -> Option<String> {
    let ps = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let voci: Vec<String> = cartelle
        .iter()
        .filter(|c| c.montaggio_automatico)
        .map(|c| format!("@{{n={};m='{}'}}", ps(&c.nome), lettera(&c.punto_di_montaggio).map(|l| format!("{l}:")).unwrap_or_default()))
        .collect();
    (!voci.is_empty()).then(|| {
        format!(
            r#"$ProgressPreference='SilentlyContinue'
$w=(Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\WinFsp' -ErrorAction SilentlyContinue).InstallDir
$s=Get-CimInstance Win32_Service -Filter "Name='VirtioFsSvc'"
if(-not $w -or -not $s){{exit 2}}
$k='HKLM:\SOFTWARE\WOW6432Node\WinFsp\Services\BisarcaVM'
if(-not (Test-Path $k)){{
  New-Item $k -Force | Out-Null
  Set-ItemProperty $k Executable $s.PathName.Trim('"')
  Set-ItemProperty $k CommandLine '-t %1 -m %2'
  Set-ItemProperty $k Security 'D:P(A;;RPWPLC;;;SY)(A;;RPWPLC;;;BA)'
  Set-ItemProperty $k JobControl 1 -Type DWord
}}
if($s.State -eq 'Running'){{Stop-Service VirtioFsSvc}}
$l=Join-Path $w 'bin\launchctl-x64.exe'
$v=@({})
$a=@(& $l list | Where-Object {{$_ -like 'BisarcaVM *'}} | ForEach-Object {{$_.Substring(10)}})
foreach($x in $a){{if(@($v | ForEach-Object {{$_.n}}) -notcontains $x){{& $l stop BisarcaVM $x | Out-Null}}}}
$esito=0
foreach($c in $v){{
  if($a -contains $c.n){{continue}}
  $u=@([IO.DriveInfo]::GetDrives() | ForEach-Object {{$_.Name.Substring(0,2)}})
  $m=$c.m
  if(-not $m){{$m=90..68 | ForEach-Object {{"$([char]$_):"}} | Where-Object {{$u -notcontains $_}} | Select-Object -First 1}}
  & $l start BisarcaVM $c.n $c.n $m | Out-Null
  for($i=0;$i -lt 20 -and -not (Test-Path "$m\");$i++){{Start-Sleep -Milliseconds 250}}
  if(-not (Test-Path "$m\")){{$esito=1; & $l stop BisarcaVM $c.n | Out-Null}}
}}
exit $esito"#,
            voci.join(",")
        )
    })
}

/// Quante cartelle ha montato Bisarca nell'ospite Windows (dopo un riavvio, nessuna).
fn montate_in_windows(a: &mut crate::trascina::Agente) -> Option<usize> {
    let t = a.programma_entro("C:\\Program Files (x86)\\WinFsp\\bin\\launchctl-x64.exe", &["list"], 20).ok()?;
    Some(t.lines().filter(|r| r.starts_with("BisarcaVM ")).count())
}

/// Monta le cartelle nell'ospite Windows, se non lo sono già tutte.
pub fn monta_cartelle_windows(qga: &Path, script: &str, quante: usize) -> bool {
    let Ok(mut a) = crate::trascina::Agente::collega(qga) else { return false };
    montate_in_windows(&mut a) == Some(quante)
        || a.programma_entro("powershell.exe", &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script], 90).is_ok()
}

/// Esegue lo script di montaggio con il QEMU Guest Agent. `false` se l'agente
/// non risponde (ospite non ancora partito o agente non installato).
pub fn monta_cartelle(qga: &Path, script: &str) -> bool {
    agente(qga, "guest-ping").is_some() && agente_con(qga, "guest-exec", json!({"path": "/bin/sh", "arg": ["-c", script]})).is_some()
}

#[cfg(test)]
mod test_cartelle {
    use crate::vm::CartellaCondivisa;

    #[test]
    fn montaggio_in_windows() {
        let c = |nome: &str, punto: &str, auto| CartellaCondivisa { nome: nome.into(), punto_di_montaggio: punto.into(), montaggio_automatico: auto, ..Default::default() };
        let s = super::script_montaggio_windows(&[c("L'archivio", "", true), c("Dati", "x:\\", true), c("No", "", false)]).unwrap();
        assert!(s.contains("$v=@(@{n='L''archivio';m=''},@{n='Dati';m='X:'})"), "{s}");
        assert!(super::script_montaggio_windows(&[c("No", "", false)]).is_none());
        assert_eq!(["Z", "z:", "/mnt/x", ""].map(super::lettera), [Some('Z'), Some('Z'), None, None]);
    }

    #[test]
    fn montaggio_come_virtualbox() {
        let c = |nome: &str, auto: bool, ro: bool, punto: &str| CartellaCondivisa {
            nome: nome.into(),
            percorso: "/tmp".into(),
            sola_lettura: ro,
            montaggio_automatico: auto,
            punto_di_montaggio: punto.into(),
            ..Default::default()
        };
        assert_eq!(super::script_montaggio(&[c("a", false, false, "")]), None, "senza montaggio automatico non si monta niente");
        let s = super::script_montaggio(&[c("Dati", true, false, ""), c("l'altra", true, true, "/mnt/prova")]).unwrap();
        assert!(s.contains("mount -t 9p -o trans=virtio,version=9p2000.L,msize=262144 'Dati' '/media/sf_Dati'"));
        assert!(s.contains("msize=262144,ro 'l'\\''altra' '/mnt/prova'"));
        assert!(s.contains("mountpoint -q '/media/sf_Dati'"));
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::vm::*;

    /// Avvio reale di QEMU senza schermo con molte impostazioni insieme:
    /// `cargo test -- --ignored avvio_reale` (serve qemu-system-x86_64).
    #[test]
    #[ignore]
    fn avvio_reale() {
        let dir = std::env::temp_dir().join(format!("bisarca-avvio-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let disco = dir.join("d.qcow2");
        crate::supporti::crea_disco(&disco, "qcow2", 64 << 20, false, false).unwrap();
        let mut vm = Vm::nuova("Prova avvio", "Ubuntu_64", 256, 1, false, None, Some(disco.to_string_lossy().into_owned()));
        vm.audio.driver = "Audio Null".into();
        let percorso = dir.join("Prova avvio.bvm");
        let (mut s, _) = avvia(&vm, &percorso, Schermata::Nessuna, &Default::default()).unwrap();
        assert!(aspetta_file(&s.qmp, Duration::from_secs(5)), "{}", coda_registro(&percorso, 20));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(stato(&s.qmp).as_deref(), Some("running"), "{}", coda_registro(&percorso, 20));
        comando(&s.qmp, "stop", json!({})).unwrap();
        assert_eq!(stato(&s.qmp).as_deref(), Some("paused"));
        comando(&s.qmp, "cont", json!({})).unwrap();
        comando(&s.qmp, "system_reset", json!({})).unwrap();
        // tasto per il «premi un tasto» del CD di Windows
        comando(&s.qmp, "send-key", json!({"keys": [{"type": "qcode", "data": "spc"}]})).unwrap();
        salva_stato(&s.qmp, &file_stato(&percorso)).unwrap();
        let inizio = Instant::now();
        while s.viva() && inizio.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!s.viva());
        s.chiudi();
        assert!(file_stato(&percorso).exists());
        // ripristino dello stato salvato
        let (mut s, _) = avvia(&vm, &percorso, Schermata::Nessuna, &Default::default()).unwrap();
        assert!(aspetta_file(&s.qmp, Duration::from_secs(5)));
        completa_ripristino(&s.qmp, &file_stato(&percorso)).unwrap();
        assert_eq!(stato(&s.qmp).as_deref(), Some("running"), "{}", coda_registro(&percorso, 20));
        assert!(!file_stato(&percorso).exists());
        comando(&s.qmp, "quit", json!({})).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        s.chiudi();
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Avvia davvero QEMU con ogni variante di ogni impostazione e controlla
    /// che la macchina parta: `cargo test -- --ignored tutte_le_impostazioni`.
    #[test]
    #[ignore]
    fn tutte_le_impostazioni() {
        let dir = std::env::temp_dir().join(format!("bisarca-varianti-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let disco = dir.join("d.qcow2");
        crate::supporti::crea_disco(&disco, "qcow2", 64 << 20, false, false).unwrap();
        let d = disco.to_string_lossy().into_owned();
        let floppy = dir.join("f.img");
        crate::supporti::crea_disco(&floppy, "raw", 1474560, false, false).unwrap();
        let condivisa = dir.join("condivisa");
        fs::create_dir_all(&condivisa).unwrap();

        let base = |nome: &str| {
            let mut vm = Vm::nuova(nome, "Ubuntu_64", 256, 1, false, None, Some(d.clone()));
            let n = nome.bytes().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64));
            vm.uuid = format!("00000000-0000-4000-8000-{:012x}", n & 0xffff_ffff_ffff);
            vm.audio.driver = "Audio Null".into();
            vm
        };
        let coll = |porta, tipo, supporto: Option<String>| Collegamento {
            porta,
            dispositivo: 0,
            tipo,
            supporto,
            ssd: true,
            collegabile_a_caldo: false,
            live_cd: false,
            passthrough: false,
        };
        let mut varianti: Vec<Vm> = Vec::new();
        for chipset in ["PIIX3", "ICH9"] {
            let mut v = base(&format!("chipset {chipset}"));
            v.sistema.chipset = chipset.into();
            varianti.push(v);
            // tutti i bus di archiviazione con questo chipset
            let mut v = base(&format!("bus {chipset}"));
            v.sistema.chipset = chipset.into();
            for (bus, modello) in [
                (TipoBus::Scsi, "LsiLogic"),
                (TipoBus::Scsi, "MegaRAID SAS"),
                (TipoBus::Scsi, "LsiLogic SAS"),
                (TipoBus::Nvme, "NVMe"),
                (TipoBus::VirtioScsi, "VirtIO"),
                (TipoBus::Usb, "USB"),
            ] {
                let copia = dir.join(format!("{}-{}.qcow2", chipset, v.archiviazione.len()));
                crate::supporti::crea_disco(&copia, "qcow2", 16 << 20, false, false).unwrap();
                v.archiviazione.push(Controller {
                    nome: format!("{modello}"),
                    bus,
                    modello: modello.into(),
                    porte: 2,
                    cache_host: true,
                    dispositivi: vec![coll(0, TipoDispositivo::DiscoFisso, Some(copia.to_string_lossy().into_owned()))],
                });
            }
            // lettori ottici USB, vuoto e col disco, su USB 2.0 e 3.0
            v.usb.abilitato = true;
            v.usb.controller = if chipset == "ICH9" { ControllerUsb::Ehci } else { ControllerUsb::Xhci };
            let iso = v.archiviazione.iter().flat_map(|c| &c.dispositivi).find(|d| d.tipo == TipoDispositivo::LettoreOttico).and_then(|d| d.supporto.clone());
            v.archiviazione.last_mut().unwrap().dispositivi.extend([coll(1, TipoDispositivo::LettoreOttico, None), coll(2, TipoDispositivo::LettoreOttico, iso)]);
            v.archiviazione.push(Controller {
                nome: "Floppy".into(),
                bus: TipoBus::Floppy,
                modello: "I82078".into(),
                porte: 1,
                cache_host: true,
                dispositivi: vec![coll(0, TipoDispositivo::LettoreFloppy, Some(floppy.to_string_lossy().into_owned()))],
            });
            varianti.push(v);
        }
        for (nome, sb, tpm) in [("uefi", false, "Nessuno"), ("uefi secure boot tpm2", true, "2.0"), ("uefi tpm12", false, "1.2")] {
            let mut v = base(nome);
            v.sistema.firmware = Firmware::Efi;
            v.sistema.chipset = "ICH9".into();
            v.sistema.secure_boot = sb;
            v.sistema.tpm = tpm.into();
            varianti.push(v);
        }
        for p in ["Nessuna", "Hyper-V", "KVM", "Minimale"] {
            let mut v = base(&format!("paravirt {p}"));
            v.sistema.paravirtualizzazione = p.into();
            v.sistema.vt_nidificata = p == "KVM";
            v.sistema.pae_nx = p != "Nessuna";
            v.sistema.orologio_utc = p != "Hyper-V";
            varianti.push(v);
        }
        {
            let mut v = base("emulazione tcg");
            v.sistema.acceleratore = Acceleratore::Tcg;
            varianti.push(v);
        }
        for (nome, efi, pv) in [("senza apic", false, "KVM"), ("senza apic uefi", true, "Hyper-V")] {
            let mut v = base(nome);
            v.sistema.io_apic = false;
            v.sistema.paginazione_nidificata = false;
            v.usb.controller = if efi { crate::vm::ControllerUsb::Xhci } else { crate::vm::ControllerUsb::Ehci };
            v.sistema.firmware = if efi { Firmware::Efi } else { Firmware::Bios };
            v.sistema.paravirtualizzazione = pv.into();
            varianti.push(v);
        }
        {
            let mut v = base("senza apic né usb");
            v.sistema.io_apic = false;
            v.sistema.puntamento = "Mouse PS/2".into();
            v.usb.abilitato = false;
            varianti.push(v);
        }
        for g in SchedaGrafica::TUTTE {
            let mut v = base(&format!("grafica {}", g.etichetta()));
            v.schermo.scheda = g;
            v.schermo.monitor = if matches!(g, SchedaGrafica::VirtioGpu | SchedaGrafica::Qxl) { 2 } else { 1 };
            varianti.push(v);
        }
        {
            let mut v = base("schermo remoto");
            v.schermo.desktop_remoto = true;
            v.schermo.porta_remota = "5977".into();
            varianti.push(v);
        }
        for m in ModelloScheda::TUTTI {
            let mut v = base(&format!("scheda {}", m.breve()));
            v.rete[0].modello = m;
            v.rete[0].inoltro_porte.push(InoltroPorta {
                nome: "ssh".into(),
                protocollo: "TCP".into(),
                ip_host: "127.0.0.1".into(),
                porta_host: 22000 + varianti.len() as u16,
                ip_ospite: String::new(),
                porta_ospite: 22,
            });
            v.rete[0].cavo_collegato = false;
            varianti.push(v);
        }
        {
            let mut v = base("reti varie");
            v.rete[1].abilitata = true;
            v.rete[1].connessione = Connessione::ReteInterna;
            v.rete[1].nome = "intnet".into();
            v.rete[2].abilitata = true;
            v.rete[2].connessione = Connessione::NonConnessa;
            v.rete[2].connessione = Connessione::ReteNat;
            v.rete[3].abilitata = true;
            v.rete[3].connessione = Connessione::Generico;
            v.rete[3].nome = "socket,listen=127.0.0.1:23999".into();
            v.sistema.ordine_avvio = vec![(DispositivoAvvio::Rete, true), (DispositivoAvvio::DiscoFisso, true)];
            varianti.push(v);
        }
        for c in ControllerAudio::TUTTI {
            let mut v = base(&format!("audio {}", c.etichetta()));
            v.audio.controller = c;
            v.audio.ingresso = true;
            varianti.push(v);
        }
        {
            let mut v = base("porte seriali");
            let modi = [("Non connessa", String::new()), ("File raw", dir.join("com2.txt").to_string_lossy().into_owned()),
                        ("TCP", "127.0.0.1:23998".to_string()), ("Pipe host", dir.join("com4.sock").to_string_lossy().into_owned())];
            for (i, (modo, perc)) in modi.into_iter().enumerate() {
                v.porte_seriali[i].abilitata = true;
                v.porte_seriali[i].modalita = modo.into();
                v.porte_seriali[i].percorso = perc;
                v.porte_seriali[i].connetti_esistente = false;
            }
            varianti.push(v);
        }
        for (c, punt) in [(ControllerUsb::Ohci, "Mouse PS/2"), (ControllerUsb::Ehci, "Tavoletta USB"), (ControllerUsb::Xhci, "Tavoletta USB multitocco")] {
            let mut v = base(&format!("usb {}", c.breve()));
            v.usb.abilitato = true;
            v.usb.controller = c;
            v.sistema.puntamento = punt.into();
            v.usb.filtri.push(FiltroUsb { nome: "assente".into(), attivo: true, id_produttore: "dead".into(), id_prodotto: "beef".into(), ..Default::default() });
            varianti.push(v);
        }
        {
            let mut v = base("limite cpu e vnc con password");
            v.sistema.cap_esecuzione = 40;
            v.schermo.desktop_remoto = true;
            v.schermo.porta_remota = "5987".into();
            v.schermo.autenticazione_remota = "Password".into();
            v.schermo.password_remota = "segreta1".into();
            varianti.push(v);
        }
        for (nome, modo, audio) in [("registrazione completa", "Video/Audio", true), ("registrazione solo video", "Solo video", false), ("registrazione solo audio", "Solo audio", true)] {
            let mut v = base(nome);
            v.audio.abilitato = audio;
            v.schermo.registrazione = true;
            v.schermo.modalita_registrazione = modo.into();
            // insieme allo schermo remoto: sono due server VNC distinti
            v.schermo.desktop_remoto = modo == "Video/Audio";
            v.schermo.porta_remota = "5988".into();
            varianti.push(v);
        }
        {
            let mut v = base("cartelle e appunti");
            v.cartelle_condivise.push(CartellaCondivisa {
                nome: "condivisa".into(),
                percorso: condivisa.to_string_lossy().into_owned(),
                sola_lettura: true,
                montaggio_automatico: true,
                ..Default::default()
            });
            v.appunti_condivisi = "Bidirezionale".into();
            varianti.push(v);
        }
        {
            let mut v = base("windows 11 completa");
            v = Vm { uuid: v.uuid.clone(), audio: v.audio.clone(), ..Vm::nuova("windows 11", "Windows11_64", 512, 2, true, None, Some(d.clone())) };
            varianti.push(v);
        }

        let mut fallite: Vec<String> = Vec::new();
        for vm in &varianti {
            let percorso = dir.join(&vm.nome).join(format!("{}.bvm", vm.nome));
            fs::create_dir_all(percorso.parent().unwrap()).unwrap();
            match avvia(vm, &percorso, Schermata::Nessuna, &Default::default()) {
                Err(e) => fallite.push(format!("{}: {e}", vm.nome)),
                Ok((mut s, avvisi)) => {
                    // un ripiego non deve nascondere un motore incompleto
                    for a in avvisi.iter().filter(|a| a.contains("Il QEMU in uso non ha")) {
                        fallite.push(format!("{}: {a}", vm.nome));
                    }
                    let pronto = aspetta_file(&s.qmp, Duration::from_secs(5));
                    std::thread::sleep(Duration::from_millis(400));
                    let st = if pronto { stato(&s.qmp) } else { None };
                    if st.as_deref() != Some("running") {
                        fallite.push(format!("{}: stato {:?}\n{}", vm.nome, st, coda_registro(&percorso, 6)));
                    } else {
                        applica_cavi(&s.qmp, vm);
                        if let Err(e) = applica_limite_cpu(&s.qmp, vm) {
                            fallite.push(format!("{}: {e}", vm.nome));
                        }
                    }
                    let _ = comando(&s.qmp, "quit", json!({}));
                    let inizio = Instant::now();
                    while s.viva() && inizio.elapsed() < Duration::from_secs(10) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    if s.viva() {
                        // difetto noto di QEMU: «quit» mentre il firmware parla
                        // con il TPM a volte non chiude; il gestore lo termina
                        if vm.sistema.tpm == "Nessuno" {
                            fallite.push(format!("{}: non si chiude con quit", vm.nome));
                        } else {
                            println!("{}: terminata (TPM occupato)", vm.nome);
                        }
                        s.termina();
                    }
                    s.chiudi();
                }
            }
        }
        println!("varianti provate: {}", varianti.len());
        let _ = fs::remove_dir_all(&dir);
        assert!(fallite.is_empty(), "varianti non avviate:\n{}", fallite.join("\n\n"));
    }

    /// Installazione non presidiata «a secco»: una finta ISO di Ubuntu con un
    /// kernel Linux vero. `prepara` estrae kernel e initrd e crea il CD CIDATA;
    /// QEMU avvia il kernel direttamente, che senza sistema va in panico e
    /// riavvia: con -no-reboot QEMU esce e l'evento «SHUTDOWN:guest-reset»
    /// (la fine dell'installazione per Bisarca) deve arrivare.
    /// `BISARCA_ISO_PROVA=<iso Linux> BISARCA_KERNEL_PROVA=<kernel nel CD> cargo test -- --ignored installazione`
    #[test]
    #[ignore]
    fn installazione_kernel_e_eventi() {
        let (Some(iso_vera), Ok(kernel)) = (std::env::var_os("BISARCA_ISO_PROVA"), std::env::var("BISARCA_KERNEL_PROVA")) else {
            eprintln!("BISARCA_ISO_PROVA non impostata: prova saltata");
            return;
        };
        let dir = std::env::temp_dir().join(format!("bisarca-inst-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let albero = dir.join("albero").join("casper");
        fs::create_dir_all(&albero).unwrap();
        let mut k = fs::File::create(albero.join("vmlinuz")).unwrap();
        crate::iso9660::Iso::apri(Path::new(&iso_vera)).unwrap().copia(&kernel, &mut k).unwrap();
        fs::write(albero.join("initrd"), b"").unwrap();
        let iso = dir.join("ubuntu-finta.iso");
        assert!(Command::new("genisoimage").args(["-quiet", "-R", "-J", "-V", "Ubuntu", "-o"]).arg(&iso).arg(dir.join("albero")).status().unwrap().success());

        let mut vm = Vm::nuova("installa", "Ubuntu_64", 512, 1, false, Some(iso.to_string_lossy().into_owned()), None);
        vm.uuid = "00000000-0000-4000-8000-00000000abcd".into();
        vm.audio.abilitato = false;
        vm.non_presidiata = Some(NonPresidiata {
            iso: iso.to_string_lossy().into_owned(),
            utente: "prova".into(),
            password: "segreta".into(),
            nome_host: "prova".into(),
            dominio: "lan".into(),
            ..Default::default()
        });
        let percorso = dir.join("installa").join("installa.bvm");
        crate::config::salva_vm(&vm, &percorso).unwrap();
        let prep = non_presidiata::prepara(&vm, &percorso).unwrap();
        let cartella = non_presidiata::cartella(&percorso);
        let ud = crate::iso9660::Iso::apri(&cartella.join("cidata.iso")).unwrap().leggi("user-data").unwrap();
        let ud = String::from_utf8(ud).unwrap();
        assert!(ud.contains("autoinstall:") && ud.contains("$6$") && !ud.contains("segreta"));
        assert_eq!(prep.installazione.append, "autoinstall ds=nocloud ---");

        let run = cartella_run(&vm.uuid);
        let _ = fs::remove_dir_all(&run);
        fs::create_dir_all(&run).unwrap();
        let mut inst = prep.installazione.clone();
        inst.append = "panic=1 console=ttyS0".into();
        let avvio = Avvio {
            schermata: Schermata::Nessuna,
            qmp: run.join("qmp.sock"),
            nvram: None,
            tpm: None,
            chiavi: Default::default(),
            dbus: false,
            audio: None,
            qxl: false,
            appunti: Canale::Nessuno,
            stato_salvato: None,
            installazione: Some(inst),
            qmp_eventi: Some(run.join("eventi.sock")),
            registro_eventi: None,
            qga: None,
            virtiofsd: false,
            io_uring: false,
            limite_cpu: false,
            audio_vivo: false,
            senza_apic: false,
            multitocco: false,
            multitocco_windows: false,
            password_vnc: None,
            vnc: None,
            posti: None,
            porte_usb: true,
            porte_sata: 0,
            memoria_condivisa: false,
            reti: None,
        };
        let cmd = qemu::comando(&vm, &Ambiente::rileva(), &avvio).unwrap();
        let mut figlio = Command::new(qemu_sistema()).args(&cmd.argomenti).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let eventi = Arc::new(Mutex::new(Vec::new()));
        ascolta_eventi(run.join("eventi.sock"), eventi.clone());
        let inizio = Instant::now();
        let uscita = loop {
            if let Some(s) = figlio.try_wait().unwrap() {
                break Some(s);
            }
            if inizio.elapsed() > Duration::from_secs(60) {
                let _ = figlio.kill();
                break None;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        std::thread::sleep(Duration::from_millis(300));
        let visti = eventi.lock().unwrap().clone();
        let _ = fs::remove_dir_all(&run);
        let _ = fs::remove_dir_all(&dir);
        assert!(uscita.is_some(), "QEMU non è uscito da solo: eventi {visti:?}");
        assert!(visti.contains(&"SHUTDOWN:guest-reset".to_string()), "eventi: {visti:?}");
    }

    fn decodifica64(t: &str) -> String {
        let mut bit = 0u32;
        let mut n = 0;
        let mut out = Vec::new();
        for c in t.bytes() {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => continue,
            };
            bit = bit << 6 | v as u32;
            n += 6;
            if n >= 8 {
                n -= 8;
                out.push((bit >> n) as u8);
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Installazione vera di Windows, fino a quando risponde il Guest Agent; la
    /// macchina resta in BISARCA_FUORI (`w/w.bvm`) per altre prove.
    /// `BISARCA_ISO_REALE=<iso> BISARCA_DRIVER=<virtio-win.iso> BISARCA_TIPO=Windows11_64
    ///  BISARCA_FUORI=<cartella> cargo test -- --ignored --nocapture installazione_di_windows`
    #[test]
    #[ignore]
    fn installazione_di_windows() {
        let v = |n: &str| std::env::var(n).unwrap_or_default();
        let (iso, tipo, fuori) = (v("BISARCA_ISO_REALE"), v("BISARCA_TIPO"), PathBuf::from(v("BISARCA_FUORI")));
        if iso.is_empty() || tipo.is_empty() || !fuori.is_dir() {
            eprintln!("variabili non impostate: prova saltata");
            return;
        }
        let percorso = fuori.join("w").join("w.bvm");
        fs::create_dir_all(percorso.parent().unwrap()).unwrap();
        let disco = fuori.join("w").join("w.qcow2");
        crate::supporti::crea_disco(&disco, "qcow2", 64 << 30, false, false).unwrap();
        let mut vm = Vm::nuova("w", &tipo, 6144, 4, true, Some(iso.clone()), Some(disco.to_string_lossy().into_owned()));
        vm.uuid = "00000000-0000-4000-8000-0000000e2a00".into();
        println!("{:?} {:?} tpm {} sb {}", vm.sistema.chipset, vm.sistema.paravirtualizzazione, vm.sistema.tpm, vm.sistema.secure_boot);
        vm.audio.abilitato = false;
        vm.non_presidiata = Some(NonPresidiata {
            iso,
            utente: "prova".into(),
            password: "Bisarca-prova1".into(),
            nome_host: "bisarca-prova".into(),
            strumenti_ospite: true,
            iso_driver: v("BISARCA_DRIVER"),
            in_background: true,
            ..Default::default()
        });
        crate::config::salva_vm(&vm, &percorso).unwrap();
        let (mut s, avvisi) = avvia(&vm, &percorso, Schermata::Nessuna, &Default::default()).unwrap();
        println!("avvisi: {avvisi:?}");
        let qga = cartella_run(&vm.uuid).join("qga.sock");
        let inizio = Instant::now();
        while agente(&qga, "guest-get-osinfo").is_none() {
            assert!(s.viva(), "la macchina si è spenta: {:?}", s.eventi.lock().unwrap());
            assert!(inizio.elapsed() < Duration::from_secs(120 * 60), "installazione troppo lunga");
            if inizio.elapsed().as_secs() % 30 < 5 {
                let _ = comando(&s.qmp, "screendump", json!({"filename": fuori.join("schermo.ppm").to_string_lossy()}));
                println!("… {} min, eventi {:?}", inizio.elapsed().as_secs() / 60, s.eventi.lock().unwrap());
            }
            std::thread::sleep(Duration::from_secs(5));
        }
        println!("INSTALLATO dopo {} min: {:?}", inizio.elapsed().as_secs() / 60, agente(&qga, "guest-get-osinfo"));
        // la si guarda ancora un po', poi si spegne come farebbe l'utente
        while s.viva() && !fuori.join("spegni").exists() {
            std::thread::sleep(Duration::from_secs(1));
        }
        let _ = agente(&qga, "guest-shutdown");
        let t = Instant::now();
        while s.viva() && t.elapsed() < Duration::from_secs(180) {
            std::thread::sleep(Duration::from_millis(500));
        }
        assert!(!s.viva(), "Windows non si è spento");
        s.chiudi();
        let vm2 = non_presidiata::concludi(&percorso).unwrap();
        assert!(vm2.non_presidiata.is_none() && !fs::read_to_string(&percorso).unwrap().contains("Bisarca-prova1"));
    }

    /// Installazione VERA con la ISO di una distribuzione, dall'inizio al primo
    /// avvio del sistema installato (che deve rispondere al Guest Agent).
    /// `BISARCA_ISO_REALE=<iso> BISARCA_TIPO=Debian_64 [BISARCA_EFI=1]
    ///  [BISARCA_SCHERMATE=<cartella>] cargo test -- --ignored --nocapture installazione_reale`
    #[test]
    #[ignore]
    fn installazione_reale() {
        let (Some(iso), Ok(tipo)) = (std::env::var_os("BISARCA_ISO_REALE"), std::env::var("BISARCA_TIPO")) else {
            eprintln!("BISARCA_ISO_REALE non impostata: prova saltata");
            return;
        };
        let efi = std::env::var("BISARCA_EFI").is_ok();
        let schermate = std::env::var_os("BISARCA_SCHERMATE").map(PathBuf::from);
        let dir = std::env::temp_dir().join(format!("bisarca-reale-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let percorso = dir.join("reale").join("reale.bvm");
        fs::create_dir_all(percorso.parent().unwrap()).unwrap();
        let disco = dir.join("reale").join("reale.qcow2");
        crate::supporti::crea_disco(&disco, "qcow2", 40 << 30, false, false).unwrap();
        let iso_s = iso.to_string_lossy().into_owned();
        let mut vm = Vm::nuova("reale", &tipo, 4096, 2, efi, Some(iso_s.clone()), Some(disco.to_string_lossy().into_owned()));
        vm.audio.abilitato = false;
        // BISARCA_SB=1: con Secure Boot (passa dal grub firmato della ISO)
        vm.sistema.secure_boot = efi && std::env::var("BISARCA_SB").is_ok();
        // diverso per ogni variante: si possono provare insieme
        // BISARCA_SENZA_RETE=1: nessuna scheda di rete
        let senza_rete = std::env::var("BISARCA_SENZA_RETE").is_ok();
        vm.rete[0].abilitata = !senza_rete;
        vm.uuid = format!("00000000-0000-4000-8000-0000000e{:x}a{}{}", senza_rete as u8, efi as u8, vm.sistema.secure_boot as u8);
        vm.non_presidiata = Some(NonPresidiata {
            iso: iso_s,
            utente: "prova".into(),
            password: "Bisarca-prova1".into(),
            nome_host: "bisarca-prova".into(),
            dominio: "myguest.bisarca.lan".into(),
            strumenti_ospite: true,
            in_background: true,
            ..Default::default()
        });
        crate::config::salva_vm(&vm, &percorso).unwrap();
        let foto = |s: &Sessione, n: &str| {
            if let Some(d) = &schermate {
                let _ = fs::create_dir_all(d);
                let _ = comando(&s.qmp, "screendump", json!({"filename": d.join(format!("{n}.ppm")).to_string_lossy()}));
            }
        };

        // 1) installazione
        let (mut s, avvisi) = avvia(&vm, &percorso, Schermata::Nessuna, &Default::default()).unwrap();
        println!("installazione avviata ({:?}), avvisi: {avvisi:?}", s.installazione);
        let inizio = Instant::now();
        let mut ultimo = Instant::now();
        while s.viva() {
            if ultimo.elapsed() > Duration::from_secs(30) {
                ultimo = Instant::now();
                foto(&s, "installazione");
                println!("… {} min, eventi {:?}", inizio.elapsed().as_secs() / 60, s.eventi.lock().unwrap());
            }
            assert!(inizio.elapsed() < Duration::from_secs(150 * 60), "installazione troppo lunga");
            std::thread::sleep(Duration::from_secs(2));
        }
        let eventi = s.eventi.lock().unwrap().clone();
        s.chiudi();
        println!("installatore uscito dopo {} min, eventi {eventi:?}", inizio.elapsed().as_secs() / 60);
        assert!(eventi.iter().any(|e| e == "SHUTDOWN:guest-reset"), "l'installatore non ha riavviato: {eventi:?}");

        // 2) fine installazione come fa il gestore, poi avvio dal disco
        let vm2 = non_presidiata::concludi(&percorso).unwrap();
        assert!(vm2.non_presidiata.is_none());
        assert!(!non_presidiata::cartella(&percorso).exists());
        assert!(!fs::read_to_string(&percorso).unwrap().contains("Bisarca-prova1"), "password rimasta nel file della VM");
        let (mut s, _) = avvia(&vm2, &percorso, Schermata::Nessuna, &Default::default()).unwrap();
        assert!(s.installazione.is_none());
        let qga = cartella_run(&vm2.uuid).join("qga.sock");
        let inizio = Instant::now();
        let info = loop {
            if let Some(i) = agente(&qga, "guest-get-osinfo") {
                break i;
            }
            assert!(s.viva(), "il sistema installato si è fermato");
            assert!(inizio.elapsed() < Duration::from_secs(10 * 60), "il sistema installato non risponde al Guest Agent");
            if inizio.elapsed().as_secs() % 30 < 3 {
                foto(&s, "primo-avvio");
            }
            std::thread::sleep(Duration::from_secs(3));
        };
        let host = agente(&qga, "guest-get-host-name");
        // lingua e tastiera del sistema installato (lette dentro l'ospite)
        let esegui = |prog: &str, args: &[&str]| -> String {
            let Some(pid) = agente_con(&qga, "guest-exec", json!({"path": prog, "arg": args, "capture-output": true})).and_then(|r| r["pid"].as_i64()) else {
                return "guest-exec non disponibile".into();
            };
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(200));
                if let Some(r) = agente_con(&qga, "guest-exec-status", json!({"pid": pid})) {
                    if r["exited"].as_bool() == Some(true) {
                        return r["out-data"].as_str().map(decodifica64).unwrap_or_default();
                    }
                }
            }
            String::new()
        };
        // Ubuntu finisce di configurarsi (lingua, fuso) al primo avvio
        for _ in 0..60 {
            let c = esegui("/bin/sh", &["-c", "command -v cloud-init >/dev/null || echo done; cloud-init status 2>&1"]);
            if ["done", "disabled", "error"].iter().any(|x| c.contains(x)) {
                println!("--- cloud-init\n{c}");
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        println!("--- /etc/default/keyboard\n{}", esegui("/bin/cat", &["/etc/default/keyboard"]));
        println!("--- /etc/default/locale\n{}", esegui("/bin/sh", &["-c", "cat /etc/default/locale /etc/locale.conf; locale -a | tr '\\n' ' '"]));
        println!("--- timedatectl\n{}", esegui("/bin/readlink", &["/etc/localtime"]));
        println!("--- gruppi\n{}", esegui("/usr/bin/id", &["prova"]));
        if vm2.sistema.secure_boot {
            // la variabile EFI «SecureBoot»: 4 byte di attributi + 1 = attivo
            let sb = esegui("/bin/sh", &["-c", "od -An -tu1 /sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"]);
            println!("--- SecureBoot (efivars)\n{sb}");
            assert_eq!(sb.split_whitespace().last(), Some("1"), "Secure Boot non attivo nell'ospite");
        }
        // il desktop ha il tempo di comparire
        std::thread::sleep(Duration::from_secs(90));
        foto(&s, "primo-avvio");
        println!("SISTEMA INSTALLATO: {info}\nnome host: {host:?}");
        let _ = comando(&s.qmp, "quit", json!({}));
        let t = Instant::now();
        while s.viva() && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
        }
        if s.viva() {
            s.termina();
        }
        s.chiudi();
        assert_eq!(host.and_then(|h| h.get("host-name").and_then(|n| n.as_str().map(String::from))).as_deref(), Some("bisarca-prova"));
        let _ = fs::remove_dir_all(&dir);
    }
}
