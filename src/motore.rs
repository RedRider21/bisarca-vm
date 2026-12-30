// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Il «motore» incluso nel pacchetto portatile: QEMU, qemu-img, qemu-io,
//! swtpm, virtiofsd e il firmware UEFI nella cartella `motore/` accanto a
//! Bisarca (costruita da `strumenti/costruisci-motore.sh`). Se c'è, Bisarca
//! usa quello; altrimenti i programmi installati nel sistema.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// Cartella del motore: `$BISARCA_MOTORE` («sistema» = QEMU del sistema), poi, se accanto
/// all'eseguibile non c'è il file `usa-qemu-del-sistema` (scelta di installa.sh), `motore/` accanto
/// all'eseguibile, poi (sviluppo) `target/terzi/motore`.
pub fn cartella() -> Option<PathBuf> {
    static C: OnceLock<Option<PathBuf>> = OnceLock::new();
    C.get_or_init(|| {
        let mut candidati = Vec::new();
        if let Some(m) = std::env::var_os("BISARCA_MOTORE") {
            if m == "sistema" {
                return None;
            }
            candidati.push(PathBuf::from(m));
        }
        if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
            // scelta fatta in installa.sh: QEMU del sistema
            if d.join("usa-qemu-del-sistema").exists() {
                return None;
            }
            candidati.push(d.join("motore"));
            candidati.push(d.join("..").join("terzi").join("motore"));
            // i test stanno in target/debug/deps: devono provare lo stesso
            // motore del pacchetto, non il QEMU del sistema
            if cfg!(test) {
                candidati.push(d.join("../../terzi/motore"));
            }
        }
        candidati.into_iter().find(|c| c.join("bin").join(eseguibile("qemu-system-x86_64")).is_file())
    })
    .clone()
}

fn eseguibile(nome: &str) -> String {
    if cfg!(windows) {
        format!("{nome}.exe")
    } else {
        nome.to_string()
    }
}

/// Il programma da lanciare: quello del motore se c'è, altrimenti il nome
/// semplice (cercato nel PATH).
pub fn programma(nome: &'static str) -> &'static str {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut c = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    c.entry(nome).or_insert_with(|| {
        let exe = eseguibile(nome);
        let percorso = cartella().map(|m| m.join("bin").join(&exe)).filter(|p| p.is_file());
        Box::leak(percorso.map(|p| p.to_string_lossy().into_owned()).unwrap_or(exe).into_boxed_str())
    })
}

/// Cartella del firmware UEFI del motore. Vale anche quando si è scelto il QEMU
/// del sistema: quello di Arch, per esempio, non ha le chiavi di Secure Boot.
pub fn cartella_ovmf() -> Option<PathBuf> {
    let accanto = || std::env::current_exe().ok()?.parent().map(|d| d.join("motore"));
    let escluso = std::env::var_os("BISARCA_MOTORE").is_some_and(|m| m == "sistema");
    cartella().or_else(|| accanto().filter(|_| !escluso)).map(|m| m.join("share").join("OVMF")).filter(|p| p.is_dir())
}

/// Il motore incluso ha le modifiche di Bisarca a QEMU con questo nome
/// (strumenti/patch, copiate in licenze/modifiche-qemu).
fn ha_modifica(nome: &str) -> bool {
    cartella()
        .and_then(|m| std::fs::read_dir(m.join("licenze").join("modifiche-qemu")).ok())
        .map(|d| d.flatten().any(|f| f.file_name().to_string_lossy().ends_with(&format!("-{nome}.patch"))))
        .unwrap_or(false)
}

/// Quali comandi aggiunti da Bisarca mancano al QEMU in uso.
pub fn modifiche_mancanti() -> Vec<&'static str> {
    ["limite-cpu", "audio", "rete", "sata", "xhci", "multitocco"].into_iter().filter(|m| !ha_modifica(m)).collect()
}

/// Versione del firmware UEFI incluso, da `VERSIONI.txt`: «2026.11+ds-1» → 2026.11.
pub fn versione_ovmf() -> Option<String> {
    let t = std::fs::read_to_string(cartella()?.join("VERSIONI.txt")).ok()?;
    let v = t.lines().find_map(|r| r.strip_prefix("edk2/OVMF "))?;
    Some(v.split(['+', ' ']).next()?.to_string())
}

/// Il QEMU in uso sa spegnere uscita e ingresso audio (comando «bisarca-audio»).
pub fn audio_vivo() -> bool {
    ha_modifica("audio")
}

/// Il QEMU in uso collega i dischi SATA a macchina accesa e ha fino a 30 porte.
pub fn sata() -> bool {
    ha_modifica("sata")
}

/// Il QEMU in uso riprende uno stato salvato con l'USB 3.0 e senza APIC.
pub fn xhci_senza_apic() -> bool {
    ha_modifica("xhci")
}

/// Il puntatore multitocco del QEMU in uso funziona anche con Windows.
pub fn multitocco_windows() -> bool {
    ha_modifica("multitocco")
}

/// Installatore di WinFsp, che serve in Windows alle cartelle condivise.
pub fn winfsp() -> Option<PathBuf> {
    cartella().map(|m| m.join("share/ospite/winfsp.msi")).filter(|p| p.is_file())
}

/// Il QEMU in uso sa limitare l'uso della CPU (comando «bisarca-limite-cpu»).
pub fn limite_cpu() -> bool {
    ha_modifica("limite-cpu")
}

/// Versione (principale, secondaria) da «QEMU emulator version 11.2.0…».
fn leggi_versione(testo: &str) -> Option<(u32, u32)> {
    let v = testo.split("version ").nth(1)?;
    let mut n = v.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok());
    Some((n.next()?, n.next()?))
}

/// Versione del QEMU in uso; (0, 0) se non si riesce a leggerla.
pub fn versione_qemu() -> (u32, u32) {
    static V: OnceLock<(u32, u32)> = OnceLock::new();
    *V.get_or_init(|| {
        std::process::Command::new(programma("qemu-system-x86_64"))
            .arg("--version")
            .output()
            .ok()
            .and_then(|o| leggi_versione(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or((0, 0))
    })
}

/// Il QEMU in uso ha questa periferica (`-device`) o canale (`-chardev`)?
/// Dipende da come è stato compilato, non dalla versione.
fn elenca(opzione: &str, voce: &str) -> bool {
    std::process::Command::new(programma("qemu-system-x86_64"))
        .args([opzione, "help"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim() == voce || l.starts_with(&format!("name \"{voce}\""))))
}

/// Il QEMU in uso riesce ad aprire questo audio del computer? Lo si chiede a
/// QEMU stesso (una ventina di millisecondi, senza macchina): dalla 9 in poi,
/// se l'audio manca, si rifiuta di partire.
fn audio_funziona(backend: &str) -> bool {
    use std::io::Write;
    use std::process::Stdio;
    let figlio = std::process::Command::new(programma("qemu-system-x86_64"))
        .args(["-machine", "none", "-nodefaults", "-display", "none", "-monitor", "stdio", "-audiodev", &format!("{backend},id=prova")])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let Ok(mut figlio) = figlio else { return false };
    if let Some(mut i) = figlio.stdin.take() {
        let _ = i.write_all(b"quit\n");
    }
    // le versioni vecchie escono senza errore, ma lo scrivono
    figlio.wait_with_output().is_ok_and(|o| o.status.success() && !String::from_utf8_lossy(&o.stderr).contains("Could not init"))
}

/// Audio da usare per il driver scelto nelle Impostazioni, nella forma di
/// `-audiodev`; «none» se nessuno funziona (la macchina parte senza suono,
/// come in VirtualBox).
pub fn audio(driver: &str) -> String {
    let mut candidati: Vec<String> = Vec::new();
    match driver {
        "ALSA" => candidati.push("alsa".into()),
        "OSS" => candidati.push("oss".into()),
        "Audio Null" => {}
        _ => {
            candidati.push("pa".into());
            // server avviato solo alla prima richiesta: c'è il canale, non ancora il processo
            if let Some(canale) = std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("pulse").join("native")).filter(|c| c.exists()) {
                candidati.push(format!("pa,server=unix:{}", canale.to_string_lossy().replace(',', ",,")));
            }
            let scheda = std::fs::read_dir("/dev/snd").is_ok_and(|d| d.flatten().any(|f| f.file_name().to_string_lossy().starts_with("pcm")));
            if driver == "Predefinito" && scheda {
                candidati.push("alsa".into());
            }
        }
    }
    candidati.into_iter().find(|c| audio_funziona(c)).unwrap_or_else(|| "none".into())
}

/// Scheda grafica QXL.
pub fn qxl() -> bool {
    static R: OnceLock<bool> = OnceLock::new();
    *R.get_or_init(|| elenca("-device", "qxl-vga"))
}

/// Schermo su D-Bus, con la memoria condivisa (QEMU 9 o successivo).
pub fn schermo_dbus() -> bool {
    static R: OnceLock<bool> = OnceLock::new();
    *R.get_or_init(|| versione_qemu() >= (9, 0) && elenca("-display", "dbus"))
}

/// Il file di Bisarca. Se è stato sostituito da un aggiornamento mentre il
/// programma è aperto, Linux lo indica come «(deleted)»: vale quello nuovo.
pub fn bisarca() -> std::io::Result<PathBuf> {
    let p = std::env::current_exe()?;
    match p.to_string_lossy().strip_suffix(" (deleted)") {
        Some(nuovo) if !p.exists() => Ok(nuovo.into()),
        _ => Ok(p),
    }
}

/// Appunti condivisi (canale con spice-vdagent).
pub fn vdagent() -> bool {
    static R: OnceLock<bool> = OnceLock::new();
    *R.get_or_init(|| elenca("-chardev", "qemu-vdagent"))
}

#[cfg(test)]
mod test {
    #[test]
    fn versione() {
        assert_eq!(super::leggi_versione("QEMU emulator version 11.2.0\nCopyright"), Some((11, 2)));
        assert_eq!(super::leggi_versione("QEMU emulator version 6.2.0 (Debian 1:6.2+dfsg-2)"), Some((6, 2)));
        assert_eq!(super::leggi_versione("boh"), None);
    }
}

/// io_uring funziona davvero con questo QEMU su questo sistema (alcune
/// distribuzioni lo spengono nel kernel: kernel.io_uring_disabled). Si prova
/// una volta con qemu-img su un file di 1 MiB.
pub fn io_uring() -> bool {
    static R: OnceLock<bool> = OnceLock::new();
    *R.get_or_init(|| {
        if cfg!(windows) {
            return false;
        }
        let f = std::env::temp_dir().join(format!("bisarca-io_uring-{}.raw", std::process::id()));
        let ok = std::fs::File::create(&f).and_then(|h| h.set_len(1 << 20)).is_ok()
            && std::process::Command::new(programma("qemu-img"))
                .args(["bench", "-q", "-c", "16", "-f", "raw", "-i", "io_uring"])
                .arg(&f)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        let _ = std::fs::remove_file(&f);
        ok
    })
}
