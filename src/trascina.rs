// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Trascinamento di file fra il computer e la macchina, nei due sensi. I dati
//! passano dall'agente QEMU (qemu-guest-agent) installato nel sistema ospite;
//! negli ospiti Linux un aiutante (ospite/bisarca-ospite.rs, incorporato qui)
//! fa il trascinamento vero e proprio sullo schermo; in Windows lo fa uno script
//! (ospite/trascina.ps1) nella sessione dell'utente. Tutto bloccante: va
//! chiamato fuori dal thread grafico.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use crate::presa::UnixStream;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gtk::glib;
use serde_json::{json, Value};

/// Vuoto se in compilazione non si è potuto creare (non serve per il resto).
const AIUTANTE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bisarca-ospite"));
/// Cartella di lavoro negli ospiti Linux, scrivibile solo da root.
const LAVORO: &str = "/var/lib/bisarca";
const AIUTANTE_WINDOWS: &str = include_str!("../ospite/trascina.ps1");
const MUTO: &str = "l'agente nel sistema ospite non risponde più";
/// Il driver seriale di Windows (vioser) perde le risposte da 1 MB in su.
const PEZZO: usize = 1 << 18;

/// Quanto è stato trasferito, e la richiesta di fermarsi.
#[derive(Default)]
pub struct Avanzamento {
    pub fatti: AtomicU64,
    pub totale: AtomicU64,
    pub ferma: AtomicBool,
}

impl Avanzamento {
    fn piu(&self, n: u64) -> Result<(), String> {
        self.fatti.fetch_add(n, Ordering::Relaxed);
        if self.ferma.load(Ordering::Relaxed) { Err("annullato".into()) } else { Ok(()) }
    }
}

pub(crate) struct Agente {
    /// L'agente serve un solo programma alla volta: gli altri aspettano qui.
    turno: fs::File,
    da: Instant,
    sock: PathBuf,
    w: UnixStream,
    r: BufReader<UnixStream>,
}

#[cfg(unix)]
fn eseguibile(p: &Path) -> bool {
    fs::metadata(p).is_ok_and(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0)
}

/// Windows non ha il permesso di esecuzione: si guarda se è un programma o uno script di Linux.
#[cfg(windows)]
fn eseguibile(p: &Path) -> bool {
    let mut b = [0; 4];
    fs::File::open(p).and_then(|mut f| f.read(&mut b)).is_ok_and(|n| n >= 2 && (b.starts_with(b"#!") || &b == b"\x7fELF"))
}

/// Aspetta il proprio turno fra processi.
fn blocca(f: &fs::File) {
    while f.lock().is_err_and(|e| e.kind() == std::io::ErrorKind::Interrupted) {}
}

impl Agente {
    pub(crate) fn collega(sock: &Path) -> Result<Agente, String> {
        let apri = |e: &str| fs::OpenOptions::new().create(true).append(true).open(sock.with_extension(e)).map_err(|e| e.to_string());
        let (turno, coda) = (apri("turno")?, apri("coda")?);
        // chi aspetta tiene la coda: così chi ha il canale sa se deve cederlo
        blocca(&coda);
        blocca(&turno);
        let _ = coda.unlock();
        let muto = || "Il sistema ospite non risponde: per copiare i file vi deve essere installato e attivo l'agente QEMU (pacchetto qemu-guest-agent; in Windows è nel CD virtio-win).".to_string();
        let s = UnixStream::connect(sock).map_err(|e| e.to_string())?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
        let mut a = Agente { turno, da: Instant::now(), sock: sock.into(), w: s.try_clone().map_err(|e| e.to_string())?, r: BufReader::new(s) };
        // guest-sync scarta le risposte vecchie rimaste nel canale
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64 >> 12).unwrap_or(1);
        // Windows a volte perde il primo messaggio dopo un ricollegamento: si ripete
        let mut risponde = false;
        for id in id..id + 3 {
            // 0xFF azzera l'agente se un altro programma è stato chiuso a metà di un comando
            a.w.write_all(b"\xff").map_err(|_| muto())?;
            writeln!(a.w, "{}", json!({ "execute": "guest-sync", "arguments": { "id": id } })).map_err(|_| muto())?;
            risponde = loop {
                match a.riga() {
                    Ok(r) if r["return"].as_u64() == Some(id) => break true,
                    Ok(_) => {}
                    Err(_) => break false,
                }
            };
            if risponde {
                break;
            }
        }
        if !risponde {
            return Err(muto());
        }
        let _ = a.w.set_read_timeout(Some(Duration::from_secs(30)));
        Ok(a)
    }

    /// Nei lavori lunghi, più volte al secondo, lascia passare chi aspetta: il
    /// Gestore file resta usabile durante una copia. File aperti e programmi
    /// avviati restano validi, perché l'agente non li lega al collegamento.
    fn cedi(&mut self) -> Result<(), String> {
        if self.da.elapsed() < Duration::from_millis(300) {
            return Ok(());
        }
        self.da = Instant::now();
        // nessuno aspetta: scollegarsi costa tempo, e in Windows a volte una risposta
        let libera = fs::File::open(self.sock.with_extension("coda")).is_ok_and(|f| f.try_lock().is_ok());
        if libera {
            return Ok(());
        }
        self.ricollega()
    }

    fn ricollega(&mut self) -> Result<(), String> {
        let _ = self.w.shutdown(std::net::Shutdown::Both);
        let _ = self.turno.unlock();
        std::thread::sleep(Duration::from_millis(5));
        let sock = self.sock.clone();
        *self = Agente::collega(&sock).or_else(|_| Agente::collega(&sock))?;
        Ok(())
    }

    fn riga(&mut self) -> Result<Value, String> {
        let mut t = String::new();
        match self.r.read_line(&mut t) {
            Ok(0) => Err("canale dell'agente chiuso".into()),
            Ok(_) => serde_json::from_str(&t).or(Ok(Value::Null)),
            Err(e) => Err(format!("{MUTO} ({e})")),
        }
    }

    fn chiedi(&mut self, comando: &str, argomenti: Value) -> Result<Value, String> {
        writeln!(self.w, "{}", json!({ "execute": comando, "arguments": argomenti })).map_err(|e| e.to_string())?;
        let r = self.riga()?;
        match r.get("return") {
            Some(v) => Ok(v.clone()),
            None => Err(format!("{comando}: {}", r["error"]["desc"].as_str().unwrap_or("errore dell'agente"))),
        }
    }

    /// Lettura o scrittura nel punto `pos` di un file aperto. Se la risposta si perde
    /// (in Windows capita) ci si ricollega e si rifà dallo stesso punto.
    fn nel_file(&mut self, comando: &str, h: &Value, pos: u64, mut argomenti: Value) -> Result<Value, String> {
        argomenti["handle"] = h.clone();
        let mut esito = Err(String::new());
        for attesa in [8, 15, 30] {
            let _ = self.w.set_read_timeout(Some(Duration::from_secs(attesa)));
            esito = self.chiedi(comando, argomenti.clone());
            // un errore detto dall'agente è un errore vero
            if !esito.as_ref().is_err_and(|e| e.contains(MUTO)) {
                break;
            }
            self.ricollega()?;
            self.chiedi("guest-file-seek", json!({ "handle": h, "offset": pos, "whence": "set" }))?;
        }
        let _ = self.w.set_read_timeout(Some(Duration::from_secs(30)));
        esito
    }

    /// Esegue un programma nell'ospite e ne restituisce l'uscita.
    pub(crate) fn programma(&mut self, percorso: &str, argomenti: &[&str]) -> Result<String, String> {
        self.programma_entro(percorso, argomenti, 60)
    }

    pub(crate) fn programma_entro(&mut self, percorso: &str, argomenti: &[&str], secondi: u64) -> Result<String, String> {
        let pid = self.chiedi("guest-exec", json!({ "path": percorso, "arg": argomenti, "capture-output": true }))?["pid"].clone();
        let inizio = Instant::now();
        loop {
            let r = self.chiedi("guest-exec-status", json!({ "pid": pid }))?;
            let testo = |c: &str| r[c].as_str().map(|t| String::from_utf8_lossy(&glib::base64_decode(t)).trim_end().to_string()).unwrap_or_default();
            if r["exited"] == true {
                if r["out-truncated"] == true {
                    return Err("troppi file in una volta sola: scegline di meno".into());
                }
                return if r["exitcode"].as_i64() == Some(0) { Ok(testo("out-data")) } else { Err(testo("err-data")) };
            }
            if inizio.elapsed() > Duration::from_secs(secondi) {
                return Err("il sistema ospite impiega troppo tempo".into());
            }
            std::thread::sleep(Duration::from_millis(30));
            self.cedi()?;
        }
    }

    pub(crate) fn windows(&mut self) -> bool {
        self.chiedi("guest-get-osinfo", json!({})).is_ok_and(|r| r["id"] == "mswindows")
    }

    fn scrivi(&mut self, dove: &str, dati: &mut dyn Read, av: &Avanzamento) -> Result<(), String> {
        let h = self.chiedi("guest-file-open", json!({ "path": dove, "mode": "wb" }))?;
        let mut b = vec![0u8; PEZZO];
        let mut pos = 0;
        let r = loop {
            let n = match dati.read(&mut b) {
                Ok(0) => break Ok(()),
                Ok(n) => n,
                Err(e) => break Err(e.to_string()),
            };
            let mut inizio = 0;
            let esito = loop {
                match self.nel_file("guest-file-write", &h, pos, json!({ "buf-b64": glib::base64_encode(&b[inizio..n]).as_str() })) {
                    Ok(r) => {
                        let scritti = r["count"].as_u64().unwrap_or(0);
                        inizio += scritti as usize;
                        pos += scritti;
                    }
                    Err(e) => break Err(e),
                }
                if inizio >= n {
                    break av.piu(n as u64).and_then(|_| self.cedi());
                }
            };
            if esito.is_err() {
                break esito;
            }
        };
        let chiuso = self.chiedi("guest-file-close", json!({ "handle": h })).map(|_| ());
        r.and(chiuso)
    }

    pub(crate) fn leggi(&mut self, da: &str, a: &mut dyn Write, av: &Avanzamento) -> Result<(), String> {
        let h = self.chiedi("guest-file-open", json!({ "path": da, "mode": "rb" }))?;
        let mut pos = 0;
        let r = loop {
            let r = match self.nel_file("guest-file-read", &h, pos, json!({ "count": PEZZO })) {
                Ok(r) => r,
                Err(e) => break Err(e),
            };
            let d = glib::base64_decode(r["buf-b64"].as_str().unwrap_or_default());
            pos += d.len() as u64;
            if let Err(e) = a.write_all(&d).map_err(|e| e.to_string()).and_then(|_| av.piu(d.len() as u64)).and_then(|_| self.cedi()) {
                break Err(e);
            }
            if r["eof"] == true {
                break Ok(());
            }
        };
        let _ = self.chiedi("guest-file-close", json!({ "handle": h }));
        r
    }

    /// Copia l'aiutante nell'ospite, se non c'è già questa versione.
    pub(crate) fn aiutante(&mut self) -> Result<String, String> {
        if AIUTANTE.is_empty() {
            return Err("aiutante non incluso in questa compilazione".into());
        }
        // il nome cambia col contenuto: mai una versione vecchia
        let p = format!("{LAVORO}/ospite-{}", &glib::compute_checksum_for_data(glib::ChecksumType::Sha256, AIUTANTE).unwrap_or_default().as_str()[..12]);
        if self.programma("/bin/sh", &["-c", &format!("test -x {p}")]).is_err() {
            self.programma("/bin/sh", &["-c", &format!("mkdir -p {LAVORO} && chmod 755 {LAVORO} && rm -f {LAVORO}/ospite-*")])?;
            self.scrivi(&format!("{p}.tmp"), &mut &AIUTANTE[..], &Avanzamento::default())?;
            self.programma("/bin/sh", &["-c", &format!("chmod 755 {p}.tmp && mv {p}.tmp {p}")])?;
        }
        // resti di copie interrotte chiudendo tutto a metà
        let _ = self.programma("/bin/sh", &["-c", &format!("find {LAVORO} -mindepth 1 -maxdepth 1 -type d -mtime +0 -exec rm -rf {{}} +")]);
        Ok(p)
    }
}

// ------------------------------------------------------------------ dal computer alla macchina

/// File e cartelle sotto `p`, coi percorsi relativi a chi li contiene.
fn raccogli(p: &Path, relativo: PathBuf, v: &mut Vec<(PathBuf, PathBuf, bool)>, byte: &mut u64) -> Result<(), String> {
    let m = fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
    if m.is_dir() {
        v.push((p.into(), relativo.clone(), true));
        for e in fs::read_dir(p).map_err(|e| format!("{}: {e}", p.display()))?.flatten() {
            // un collegamento a una cartella superiore girerebbe in tondo
            if e.path().is_dir() && e.file_type().is_ok_and(|t| t.is_symlink()) {
                continue;
            }
            raccogli(&e.path(), relativo.join(e.file_name()), v, byte)?;
        }
    } else if m.is_file() {
        *byte += m.len();
        v.push((p.into(), relativo, false));
    }
    Ok(())
}

/// Copia i file in una cartella di lavoro dell'ospite e ne dà il percorso.
pub(crate) fn deposita(a: &mut Agente, windows: bool, file: &[PathBuf], av: &Avanzamento) -> Result<String, String> {
    let (mut voci, mut byte) = (Vec::new(), 0);
    for f in file {
        raccogli(f, PathBuf::from(f.file_name().unwrap_or_default()), &mut voci, &mut byte)?;
    }
    av.totale.store(byte, Ordering::Relaxed);
    let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let (lavoro, sep) = if windows { (format!("C:\\ProgramData\\Bisarca\\{id}"), "\\") } else { (format!("{LAVORO}/{id}"), "/") };
    let nell_ospite = |r: &Path| {
        let mut s = lavoro.clone();
        for c in r.components() {
            s.push_str(sep);
            let c = c.as_os_str().to_string_lossy();
            // caratteri che Windows non ammette nei nomi
            s.push_str(&if windows { c.replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_") } else { c.into_owned() });
        }
        s
    };
    let cartelle = std::iter::once(lavoro.clone()).chain(voci.iter().filter(|v| v.2).map(|v| nell_ospite(&v.1)));
    if windows {
        for c in cartelle {
            a.programma("cmd.exe", &["/c", "mkdir", &c])?;
        }
    } else {
        // via gli avanzi dei trascinamenti di prima
        let _ = a.programma("/bin/sh", &["-c", &format!("find {LAVORO} -mindepth 1 -maxdepth 1 -type d -mmin +60 -exec rm -rf {{}} +")]);
        let tutte: Vec<String> = std::iter::once("-p".to_string()).chain(std::iter::once("--".into())).chain(cartelle).collect();
        for gruppo in tutte[2..].chunks(200) {
            let mut v = vec!["-p", "--"];
            v.extend(gruppo.iter().map(String::as_str));
            a.programma("/bin/mkdir", &v)?;
        }
    }
    let copiati = voci.iter().filter(|v| !v.2).try_for_each(|(da, r, _)| {
        let mut f = fs::File::open(da).map_err(|e| format!("{}: {e}", da.display()))?;
        a.scrivi(&nell_ospite(r), &mut f, av)
    });
    if let Err(e) = copiati {
        sgombera(a, windows, &lavoro);
        return Err(e);
    }
    if windows {
        return Ok(lavoro);
    }
    // l'agente crea i file aperti a tutti: permessi normali, e gli eseguibili restano tali
    a.programma("/bin/chmod", &["-R", "u=rwX,go=rX", &lavoro])?;
    let eseguibili: Vec<String> = voci
        .iter()
        .filter(|v| !v.2 && eseguibile(&v.0))
        .map(|v| nell_ospite(&v.1))
        .collect();
    for gruppo in eseguibili.chunks(200) {
        let mut v = vec!["755", "--"];
        v.extend(gruppo.iter().map(String::as_str));
        a.programma("/bin/chmod", &v)?;
    }
    Ok(lavoro)
}

/// Toglie una cartella di lavoro.
pub(crate) fn sgombera(a: &mut Agente, windows: bool, lavoro: &str) {
    let _ = if windows { a.programma("cmd.exe", &["/c", "rmdir", "/s", "/q", lavoro]) } else { a.programma("/bin/rm", &["-rf", lavoro]) };
}

/// Copia i file nella macchina e li posa dove sta il puntatore. Restituisce la
/// cartella dell'ospite se la finestra sotto il puntatore non li ha presi.
pub fn invia(qga: &Path, file: &[PathBuf], av: &Avanzamento) -> Result<Option<String>, String> {
    let mut a = Agente::collega(qga)?;
    let windows = a.windows();
    let lavoro = deposita(&mut a, windows, file, av)?;
    if windows {
        // sul programma sotto il puntatore, se accetta file; la cartella di lavoro
        // resta perché chi li riceve può copiarli con calma (la toglie `prepara_windows`)
        if windows::ordina(&mut a, "posa", &lavoro, Duration::from_secs(8)).is_some_and(|r| ["Copy", "Move", "Link"].iter().any(|e| r.contains(e))) {
            return Ok(None);
        }
        return a.programma("powershell.exe", &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &sulla_scrivania_windows(&lavoro)]).map(Some);
    }
    let aiutante = a.aiutante()?;
    let r = a.programma(&aiutante, &["rilascia", &lavoro])?;
    Ok(r.strip_prefix("cartella\t").map(String::from))
}

/// Sposta i file sulla Scrivania dell'utente collegato, senza sovrascrivere.
fn sulla_scrivania_windows(lavoro: &str) -> String {
    format!(
        "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; \
         $u=(Get-CimInstance Win32_ComputerSystem).UserName; if(-not $u){{throw 'nessun utente collegato'}}; \
         $sid=(New-Object Security.Principal.NTAccount $u).Translate([Security.Principal.SecurityIdentifier]).Value; \
         $k=\"Registry::HKEY_USERS\\$sid\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Shell Folders\"; \
         $d=(Get-ItemProperty $k).Desktop; \
         foreach($f in Get-ChildItem -Force -LiteralPath '{lavoro}'){{ $n=$f.Name; $i=2; \
         while(Test-Path -LiteralPath (Join-Path $d $n)){{ $n=$f.BaseName+\" ($i)\"+$f.Extension; $i++ }}; \
         Copy-Item -Recurse -LiteralPath $f.FullName -Destination (Join-Path $d $n) }}; \
         Remove-Item -Recurse -Force -LiteralPath '{lavoro}'; Write-Output $d"
    )
}

// ------------------------------------------------------------------ dalla macchina al computer

#[derive(Clone, Debug, PartialEq)]
pub struct Voce {
    pub cartella: bool,
    pub byte: u64,
    pub relativo: PathBuf,
    pub nell_ospite: String,
}

fn decodifica(u: &str) -> Option<String> {
    glib::Uri::unescape_string(u.strip_prefix("file://")?, None).map(|s| s.to_string())
}

/// L'elenco arriva dall'ospite: si accettano solo percorsi che restano nella
/// cartella di arrivo.
pub(crate) fn leggi_elenco(testo: &str) -> Vec<Voce> {
    testo
        .lines()
        .filter_map(|r| {
            let c: Vec<&str> = r.split('\t').collect();
            let [tipo, byte, relativo, assoluto] = c[..] else { return None };
            let relativo = PathBuf::from(decodifica(relativo)?);
            let sicuro = relativo.components().count() > 0 && relativo.components().all(|c| matches!(c, Component::Normal(_)));
            sicuro.then_some(Voce { cartella: tipo == "D", byte: byte.parse().ok()?, relativo, nell_ospite: decodifica(assoluto)? })
        })
        .collect()
}

/// L'aiutante degli ospiti Windows. L'agente è un servizio e non vede lo schermo:
/// lo script gira nella sessione dell'utente e si parlano con dei file.
mod windows {
    use super::*;

    fn cartella() -> String {
        // il nome cambia col contenuto: mai una versione vecchia
        format!("C:\\ProgramData\\Bisarca\\t-{}", &glib::compute_checksum_for_data(glib::ChecksumType::Sha256, AIUTANTE_WINDOWS.as_bytes()).unwrap_or_default().as_str()[..12])
    }

    fn testo(a: &mut Agente, file: &str) -> Option<String> {
        let mut v = Vec::new();
        a.leggi(file, &mut v, &Avanzamento::default()).ok()?;
        String::from_utf8(v).ok()
    }

    /// Dà un ordine e aspetta la risposta; None se l'aiutante non è acceso.
    pub(super) fn ordina(a: &mut Agente, comando: &str, percorso: &str, entro: Duration) -> Option<String> {
        let d = cartella();
        testo(a, &format!("{d}\\vivo"))?;
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
        let ordine = format!("{id}\n{comando}\n{percorso}\n.");
        // l'aiutante può averlo aperto proprio adesso
        (0..5).find_map(|_| {
            a.scrivi(&format!("{d}\\ordine"), &mut ordine.as_bytes(), &Avanzamento::default()).map_err(|_| std::thread::sleep(Duration::from_millis(40))).ok()
        })?;
        let inizio = Instant::now();
        while inizio.elapsed() < entro {
            if let Some(r) = testo(a, &format!("{d}\\risposta-{id}")) {
                return Some(r);
            }
            std::thread::sleep(Duration::from_millis(30));
            a.cedi().ok()?;
        }
        None
    }

    /// Accende l'aiutante nella sessione dell'utente, se non lo è già.
    pub fn prepara(qga: &Path) -> Result<(), String> {
        let d = cartella();
        let battito = || Agente::collega(qga).map(|mut a| testo(&mut a, &format!("{d}\\vivo")));
        if let Some(prima) = battito()? {
            std::thread::sleep(Duration::from_millis(1500)); // l'agente intanto è libero
            if battito()?.is_some_and(|b| b != prima) {
                return Ok(());
            }
        }
        let mut a = Agente::collega(qga)?;
        if !a.windows() {
            return Ok(());
        }
        a.programma("powershell.exe", &["-NoProfile", "-Command", &format!("New-Item -ItemType Directory -Force '{d}' | Out-Null")])?;
        a.scrivi(&format!("{d}\\trascina.ps1"), &mut AIUTANTE_WINDOWS.as_bytes(), &Avanzamento::default())?;
        // «conhost --headless» (da Windows 10 1809) evita il lampo di una finestra nera
        crate::gestore_file::powershell(
            &mut a,
            &format!(
                "$u=(Get-CimInstance Win32_ComputerSystem).UserName; if(-not $u){{throw 'nessun utente collegato'}}; \
                 Get-ChildItem C:\\ProgramData\\Bisarca -Directory | ? {{ ($_.Name -match '^\\d+$' -and $_.LastWriteTime -lt (Get-Date).AddHours(-1)) -or ($_.Name -like 't-*' -and $_.FullName -ne '{d}') }} | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue; \
                 $p='powershell.exe'; $g='-NoProfile -STA -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{d}\\trascina.ps1\"'; \
                 if([Environment]::OSVersion.Version.Build -ge 17763){{ $g='--headless '+$p+' '+$g; $p='conhost.exe' }}; \
                 $z=New-ScheduledTaskAction -Execute $p -Argument $g; \
                 $c=New-ScheduledTaskPrincipal -UserId $u -LogonType Interactive; \
                 $s=New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit 0; \
                 [void](Register-ScheduledTask -TaskName BisarcaTrascina -Action $z -Principal $c -Settings $s -Force); \
                 Start-ScheduledTask -TaskName BisarcaTrascina"
            ),
        )
        .map(|_| ())
    }
}
pub use windows::prepara as prepara_windows;

/// I file che l'utente sta trascinando nella macchina (Windows, o Linux con X11).
pub fn trascinati(qga: &Path) -> Result<Vec<Voce>, String> {
    let mut a = Agente::collega(qga)?;
    if a.windows() {
        return Ok(leggi_elenco(&windows::ordina(&mut a, "lista", "", Duration::from_secs(10)).unwrap_or_default()));
    }
    let aiutante = a.aiutante()?;
    Ok(leggi_elenco(&a.programma(&aiutante, &["lista"])?))
}

/// Copia dalla macchina i file dell'elenco dentro `dove`; restituisce quelli di
/// primo livello.
pub fn preleva(qga: &Path, voci: &[Voce], dove: &Path, av: &Avanzamento) -> Result<Vec<PathBuf>, String> {
    av.totale.store(voci.iter().filter(|v| !v.cartella).map(|v| v.byte).sum(), Ordering::Relaxed);
    let mut a = Agente::collega(qga)?;
    fs::create_dir_all(dove).map_err(|e| e.to_string())?;
    for v in voci {
        let p = dove.join(&v.relativo);
        if v.cartella {
            fs::create_dir_all(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        } else {
            let mut f = fs::File::create(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            if let Err(e) = a.leggi(&v.nell_ospite, &mut f, av) {
                let _ = fs::remove_file(&p); // mai lasciare un file a metà
                return Err(e);
            }
        }
    }
    Ok(voci.iter().filter(|v| v.relativo.components().count() == 1).map(|v| dove.join(&v.relativo)).collect())
}

/// Dove si appoggiano i file usciti dalle macchine; `pulisci` toglie quelli
/// vecchi di oltre un giorno.
pub fn cartella_arrivi() -> PathBuf {
    glib::user_cache_dir().join("bisarca").join("trascinati")
}

pub fn pulisci() {
    for e in fs::read_dir(cartella_arrivi()).into_iter().flatten().flatten() {
        let vecchia = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t > Duration::from_secs(86_400));
        if vecchia {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn elenco_dall_ospite() {
        let v = leggi_elenco("D\t4096\tfile://Foto%20mie\tfile:///home/u/Foto%20mie\nF\t12\tfile://Foto%20mie/a%0Ab.txt\tfile:///home/u/Foto%20mie/a%0Ab.txt");
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].relativo, Path::new("Foto mie/a\nb.txt"));
        assert_eq!(v[1].nell_ospite, "/home/u/Foto mie/a\nb.txt");
        // un ospite ostile non può scrivere fuori dalla cartella
        for r in ["file://../x", "file:///etc/passwd", "file://a/../../x", "file://%2e%2e/x", "file://"] {
            assert!(leggi_elenco(&format!("F\t1\t{r}\tfile:///x")).is_empty(), "{r}");
        }
    }

    /// Con l'agente compilato insieme al motore, avviato qui sul computer:
    /// `cargo test -- --ignored agente_vero`
    #[test]
    #[ignore]
    fn agente_vero() {
        let ga = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/terzi/qemu-11.2.0/build/qga/qemu-ga");
        let d = std::env::temp_dir().join(format!("bisarca-ga-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let sock = d.join("s");
        let mut p = std::process::Command::new(ga).args(["-m", "unix-listen", "-p"]).arg(&sock).arg("-t").arg(&d).spawn().unwrap();
        while !sock.exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let dati: Vec<u8> = (0..5_000_000u32).map(|i| (i * 31 >> 3) as u8).collect();
        let av = Avanzamento::default();
        let r = (|| {
            let mut a = Agente::collega(&sock)?;
            assert!(!a.windows());
            assert_eq!(a.programma("/bin/echo", &["città"])?, "città");
            assert_eq!(a.programma("/bin/sh", &["-c", "echo male >&2; exit 3"]), Err("male".into()));
            a.scrivi(d.join("a").to_str().unwrap(), &mut &dati[..], &av)?;
            drop(a);
            let v = Voce { cartella: false, byte: dati.len() as u64, relativo: "b".into(), nell_ospite: d.join("a").to_string_lossy().into() };
            preleva(&sock, &[v], &d.join("arrivo"), &av)
        })();
        let _ = p.kill();
        let _ = p.wait();
        let letti = fs::read(d.join("arrivo/b")).unwrap_or_default();
        let _ = fs::remove_dir_all(&d);
        assert_eq!(r.unwrap().len(), 1);
        assert!(letti == dati);
        assert_eq!(av.fatti.load(Ordering::Relaxed), 10_000_000);
    }
}
