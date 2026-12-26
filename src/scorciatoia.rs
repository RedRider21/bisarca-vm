// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Macchina → «Crea scorciatoia sul desktop», come VirtualBox 7.2.
//!
//! Linux: VirtualBox scrive `<Desktop>/<nome>.desktop` (permessi 764) con
//! `Exec=VirtualBoxVM --comment "<nome>" --startvm "{uuid}"`; Bisarca fa lo
//! stesso con il proprio eseguibile (`bisarca --comment … --startvm …`).
//! Windows: un collegamento `.lnk` sul desktop, creato con WScript.Shell.

use std::path::{Path, PathBuf};

/// Cartella del desktop dell'utente (quella XDG, es. «Scrivania»).
pub fn cartella_desktop() -> PathBuf {
    gtk::glib::user_special_dir(gtk::glib::UserDirectory::Desktop).unwrap_or_else(|| gtk::glib::home_dir().join("Desktop"))
}

/// Nome di file valido per il nome della macchina.
fn nome_file(nome: &str) -> String {
    let n: String = nome.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c }).collect();
    let n = n.trim().trim_start_matches('.').to_string();
    if n.is_empty() { "Macchina virtuale".into() } else { n }
}

/// Argomento tra virgolette per la riga Exec dei file .desktop (specifica
/// freedesktop: dentro le virgolette vanno protetti `"`, `` ` ``, `$` e `\`;
/// `%` si scrive `%%`).
fn argomento_exec(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                o.push('\\');
                o.push(c);
            }
            '%' => o.push_str("%%"),
            _ => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Testo del file .desktop della macchina.
pub fn testo_desktop(eseguibile: &Path, nome: &str, uuid: &str, icona: &str) -> String {
    let riga = |s: &str| s.replace(['\n', '\r'], " ");
    format!(
        "[Desktop Entry]\nVersion=1.0\nName={}\nComment=Avvia la macchina virtuale {} con Bisarca VM\nType=Application\nExec={} --comment {} --startvm {}\nIcon={}\nTerminal=false\n",
        riga(nome),
        riga(nome),
        argomento_exec(&eseguibile.to_string_lossy()),
        argomento_exec(&riga(nome)),
        argomento_exec(&format!("{{{uuid}}}")),
        riga(icona)
    )
}

/// Crea la scorciatoia della macchina sul desktop e ne restituisce il percorso.
/// `icona_svg`: l'icona di Bisarca, salvata nella cartella utente di Bisarca
/// (così la scorciatoia ha l'icona anche con la versione portatile).
pub fn crea(nome: &str, uuid: &str, icona_svg: Option<&[u8]>) -> Result<PathBuf, String> {
    let desktop = cartella_desktop();
    std::fs::create_dir_all(&desktop).map_err(|e| format!("{}: {e}", desktop.display()))?;
    let eseguibile = crate::motore::bisarca().map_err(|e| e.to_string())?;
    crea_in(&desktop, &eseguibile, nome, uuid, icona_svg)
}

#[cfg(not(windows))]
fn crea_in(desktop: &Path, eseguibile: &Path, nome: &str, uuid: &str, icona_svg: Option<&[u8]>) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let icona = match icona_svg {
        Some(dati) => {
            let p = crate::config::cartella_utente().join("bisarca-vm.svg");
            match std::fs::write(&p, dati) {
                Ok(_) => p.to_string_lossy().into_owned(),
                Err(_) => "bisarca-vm".into(),
            }
        }
        None => "bisarca-vm".into(),
    };
    let file = desktop.join(format!("{}.desktop", nome_file(nome)));
    std::fs::write(&file, testo_desktop(eseguibile, nome, uuid, &icona)).map_err(|e| format!("{}: {e}", file.display()))?;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o764)).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(file)
}

#[cfg(windows)]
fn crea_in(desktop: &Path, eseguibile: &Path, nome: &str, uuid: &str, _icona_svg: Option<&[u8]>) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    let file = desktop.join(format!("{}.lnk", nome_file(nome)));
    // stringhe PowerShell tra apici singoli: l'apice si raddoppia
    let ps = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let argomenti = format!("--comment \"{}\" --startvm \"{{{uuid}}}\"", nome.replace('"', "'"));
    let comando = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut({});$s.TargetPath={};$s.Arguments={};$s.WorkingDirectory={};$s.IconLocation={};$s.Save()",
        ps(&file.to_string_lossy()),
        ps(&eseguibile.to_string_lossy()),
        ps(&argomenti),
        ps(&eseguibile.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()),
        ps(&format!("{},0", eseguibile.to_string_lossy()))
    );
    const SENZA_FINESTRA: u32 = 0x0800_0000;
    let esito = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &comando])
        .creation_flags(SENZA_FINESTRA)
        .output()
        .map_err(|e| format!("powershell: {e}"))?;
    if !esito.status.success() {
        return Err(String::from_utf8_lossy(&esito.stderr).trim().to_string());
    }
    Ok(file)
}

/// `--startvm` accetta l'uuid con o senza graffe, oppure il nome della macchina.
pub fn chiave_startvm(s: &str) -> String {
    s.trim().trim_start_matches('{').trim_end_matches('}').to_string()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn file_desktop_come_virtualbox() {
        let t = testo_desktop(Path::new("/opt/bisarca vm/bisarca"), "Prova \"1\" $HOME 50%", "abc-123", "/x/bisarca-vm.svg");
        assert!(t.contains("Name=Prova \"1\" $HOME 50%\n"));
        assert!(t.contains("Exec=\"/opt/bisarca vm/bisarca\" --comment \"Prova \\\"1\\\" \\$HOME 50%%\" --startvm \"{abc-123}\"\n"));
        assert!(t.contains("Type=Application\n"));
        assert_eq!(nome_file("a/b:c"), "a_b_c");
        assert_eq!(nome_file("..."), "Macchina virtuale");
        assert_eq!(chiave_startvm("{abc}"), "abc");
        assert_eq!(chiave_startvm("Debian 12"), "Debian 12");
    }
}
