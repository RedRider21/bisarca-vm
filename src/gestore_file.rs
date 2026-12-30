// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Motore del Gestore file: le stesse operazioni sul computer e nella macchina.
//! Sul computer le fa `file.rs`; negli ospiti Linux lo stesso codice dentro
//! l'aiutante, coi permessi dell'utente scelto; negli ospiti Windows PowerShell.
//! Tutto bloccante: va chiamato fuori dal thread grafico.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::file;
use crate::trascina::{self, Agente, Avanzamento};

/// Sessione aperta nel sistema ospite.
#[derive(Debug)]
pub struct Ospite {
    pub qga: PathBuf,
    pub utente: String,
    pub casa: PathBuf,
    pub windows: bool,
}

#[derive(Clone, Debug)]
pub enum Lato {
    Computer,
    Ospite(Arc<Ospite>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Voce {
    pub nome: PathBuf,
    pub cartella: bool,
    pub collegamento: Option<PathBuf>,
    pub byte: u64,
    /// Secondi dal 1970.
    pub data: i64,
    pub proprietario: String,
    pub permessi: u32,
}

impl Voce {
    pub fn nascosta(&self) -> bool {
        // in Windows il bit è l'attributo «nascosto»
        self.nome.to_string_lossy().starts_with('.') || self.permessi & NASCOSTO != 0
    }
}

const NASCOSTO: u32 = 1 << 20;

fn leggi_voci(righe: impl Iterator<Item = impl AsRef<str>>) -> Vec<Voce> {
    let uri = |u: &str| u.strip_prefix("file://").map(file::decodifica);
    righe
        .filter_map(|r| {
            let c: Vec<&str> = r.as_ref().split('\t').collect();
            // il campo vuoto in fondo all'ultima riga si perde per strada
            let ([tipo, byte, data, chi, permessi, nome] | [tipo, byte, data, chi, permessi, nome, _]) = c[..] else { return None };
            let dove = c.get(6).copied().unwrap_or("");
            let nome = uri(nome)?;
            // un nome è un nome solo: l'ospite non deve poter indicare altri posti
            if nome.components().count() != 1 || nome.file_name().is_none() {
                return None;
            }
            Some(Voce {
                nome,
                cartella: tipo.ends_with('D'),
                collegamento: tipo.starts_with('L').then(|| uri(dove).unwrap_or_default()),
                byte: byte.parse().ok()?,
                data: data.parse().unwrap_or(0),
                proprietario: chi.into(),
                permessi: u32::from_str_radix(permessi, 8).unwrap_or(0),
            })
        })
        .collect()
}

/// Testo per PowerShell fra apici.
fn ps(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', "''"))
}

impl Ospite {
    /// Apre la sessione; senza nome si usa chi ha la sessione grafica.
    pub fn apri(qga: &Path, utente: &str) -> Result<Ospite, String> {
        let mut a = Agente::collega(qga)?;
        let windows = a.windows();
        let r = if windows {
            powershell(&mut a, "$u=(Get-CimInstance Win32_ComputerSystem).UserName; if(-not $u){throw 'nessun utente collegato'}; $sid=(New-Object Security.Principal.NTAccount $u).Translate([Security.Principal.SecurityIdentifier]).Value; $c=(Get-ItemProperty \"HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\ProfileList\\$sid\").ProfileImagePath; \"$u`tfile://\"+[uri]::EscapeDataString($c)")?
        } else {
            let p = a.aiutante()?;
            a.programma(&p, &["file", utente, "sessione"])?
        };
        let (nome, casa) = r.trim().split_once('\t').ok_or("risposta non valida dal sistema ospite")?;
        Ok(Ospite { qga: qga.into(), utente: nome.into(), casa: file::decodifica(casa.trim_start_matches("file://")), windows })
    }

    fn linux(&self, comando: &str, p: &[&Path]) -> Result<String, String> {
        let mut a = Agente::collega(&self.qga)?;
        self.linux_con(&mut a, comando, p)
    }

    fn linux_con(&self, a: &mut Agente, comando: &str, p: &[&Path]) -> Result<String, String> {
        let programma = a.aiutante()?;
        let uri: Vec<String> = p.iter().map(|p| file::in_uri(p)).collect();
        let mut v = vec!["file", self.utente.as_str(), comando];
        v.extend(uri.iter().map(String::as_str));
        a.programma_entro(&programma, &v, 3600)
    }

    fn windows(&self, script: &str) -> Result<String, String> {
        powershell(&mut Agente::collega(&self.qga)?, script)
    }
}

const IN_FILE: &str = "bisarca-in-file:";

pub(crate) fn powershell(a: &mut Agente, script: &str) -> Result<String, String> {
    // le risposte lunghe non passano dal canale di Windows: si leggono da un file
    let s = format!(
        "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=New-Object Text.UTF8Encoding $false; $uscita=(& {{ {script} }}) -join \"`n\"; \
         if($uscita.Length -gt 100000){{ $f=[IO.Path]::GetTempFileName(); [IO.File]::WriteAllText($f,$uscita); \"{IN_FILE}$f\" }} else {{ $uscita }}"
    );
    let r = a.programma_entro("powershell.exe", &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &s], 3600)?;
    let Some(f) = r.strip_prefix(IN_FILE) else { return Ok(r) };
    let mut v = Vec::new();
    let letto = a.leggi(f, &mut v, &Avanzamento::default());
    let _ = a.programma("cmd.exe", &["/c", "del", "/q", f]);
    letto.map(|_| String::from_utf8_lossy(&v).into_owned())
}

impl Lato {
    fn e_windows(&self) -> bool {
        matches!(self, Lato::Ospite(o) if o.windows)
    }

    pub fn casa(&self) -> PathBuf {
        match self {
            Lato::Computer => gtk::glib::home_dir(),
            Lato::Ospite(o) => o.casa.clone(),
        }
    }

    pub fn unisci(&self, cartella: &Path, nome: &Path) -> PathBuf {
        if self.e_windows() {
            let c = cartella.to_string_lossy();
            let sep = if c.is_empty() || c.ends_with('\\') { "" } else { "\\" };
            return format!("{c}{sep}{}", nome.to_string_lossy()).into();
        }
        cartella.join(nome)
    }

    /// Cartella superiore; in Windows sopra `C:\` c'è l'elenco dei dischi (vuoto).
    pub fn sopra(&self, p: &Path) -> Option<PathBuf> {
        if !self.e_windows() {
            return p.parent().map(Path::to_path_buf);
        }
        let t = p.to_string_lossy().trim_end_matches('\\').to_string();
        if t.is_empty() {
            return None;
        }
        Some(match t.rsplit_once('\\') {
            Some((su, _)) if su.ends_with(':') => format!("{su}\\").into(),
            Some((su, _)) => su.into(),
            None => PathBuf::new(),
        })
    }

    pub fn elenca(&self, cartella: &Path) -> Result<Vec<Voce>, String> {
        match self {
            Lato::Computer => Ok(leggi_voci(file::elenco(cartella)?.iter())),
            Lato::Ospite(o) if o.windows => {
                let script = if cartella.as_os_str().is_empty() {
                    "Get-PSDrive -PSProvider FileSystem | % { \"D`t$([int64]$_.Used)`t0`t`t0`tfile://\"+[uri]::EscapeDataString($_.Root)+\"`t\" }".to_string()
                } else {
                    format!(
                        "$z=[datetime]'1970-01-01'; Get-ChildItem -Force -LiteralPath {} | % {{ $t=if($_.PSIsContainer){{'D'}}else{{'F'}}; $n=if($_.PSIsContainer){{0}}else{{$_.Length}}; \
                         $a=if($_.Attributes -band 2){{'4000000'}}else{{'0'}}; \"$t`t$n`t$([int64]($_.LastWriteTimeUtc-$z).TotalSeconds)`t`t$a`tfile://\"+[uri]::EscapeDataString($_.Name)+\"`t\" }}",
                        ps(cartella)
                    )
                };
                Ok(leggi_voci(o.windows(&script)?.lines()))
            }
            Lato::Ospite(o) => Ok(leggi_voci(o.linux("elenco", &[cartella])?.lines())),
        }
    }

    pub fn crea(&self, p: &Path) -> Result<(), String> {
        match self {
            Lato::Computer => file::crea(p),
            Lato::Ospite(o) if o.windows => o.windows(&format!("[void](New-Item -ItemType Directory -Path {})", ps(p))).map(|_| ()),
            Lato::Ospite(o) => o.linux("crea", &[p]).map(|_| ()),
        }
    }

    pub fn rinomina(&self, da: &Path, a: &Path) -> Result<(), String> {
        match self {
            Lato::Computer => file::rinomina(da, a),
            Lato::Ospite(o) if o.windows => o.windows(&format!("[IO.Directory]::Move({},{})", ps(da), ps(a))).map(|_| ()),
            Lato::Ospite(o) => o.linux("rinomina", &[da, a]).map(|_| ()),
        }
    }

    pub fn elimina(&self, v: &[PathBuf]) -> Result<(), String> {
        match self {
            Lato::Computer => v.iter().try_for_each(|p| file::elimina(p)),
            Lato::Ospite(o) if o.windows => o.windows(&v.iter().map(|p| format!("Remove-Item -Recurse -Force -LiteralPath {}; ", ps(p))).collect::<String>()).map(|_| ()),
            Lato::Ospite(o) => o.linux("elimina", &v.iter().map(PathBuf::as_path).collect::<Vec<_>>()).map(|_| ()),
        }
    }

    /// Copia o sposta dentro lo stesso lato.
    pub fn trasferisci(&self, v: &[PathBuf], dest: &Path, sposta: bool) -> Result<(), String> {
        match self {
            Lato::Computer => v.iter().try_for_each(|p| file::trasferisci(p, &dest.join(p.file_name().unwrap_or_default()), sposta)),
            Lato::Ospite(o) if o.windows => {
                let c = if sposta { "Move-Item -Force" } else { "Copy-Item -Recurse -Force" };
                o.windows(&v.iter().map(|p| format!("{c} -LiteralPath {} -Destination {}; ", ps(p), ps(dest))).collect::<String>()).map(|_| ())
            }
            Lato::Ospite(o) => {
                let mut p = vec![dest];
                p.extend(v.iter().map(PathBuf::as_path));
                o.linux(if sposta { "sposta" } else { "copia" }, &p).map(|_| ())
            }
        }
    }
}

/// Dal computer alla macchina.
pub fn verso_ospite(o: &Ospite, file: &[PathBuf], dest: &Path, av: &Avanzamento) -> Result<(), String> {
    let mut a = Agente::collega(&o.qga)?;
    let lavoro = trascina::deposita(&mut a, o.windows, file, av)?;
    let r = if o.windows {
        powershell(&mut a, &format!("Get-ChildItem -Force -LiteralPath {} | % {{ Copy-Item -Recurse -Force -LiteralPath $_.FullName -Destination {} }}", ps(Path::new(&lavoro)), ps(dest)))
    } else {
        o.linux_con(&mut a, "arriva", &[Path::new(&lavoro), dest])
    };
    trascina::sgombera(&mut a, o.windows, &lavoro);
    r.map(|_| ())
}

/// Script che elenca file e cartelle, nel formato di `trascina::leggi_elenco`.
pub(crate) fn albero_windows(file: &[PathBuf]) -> String {
    let v: Vec<String> = file.iter().map(|p| ps(p)).collect();
    format!(
            "function e($s){{ ($s -split '\\\\' | % {{ [uri]::EscapeDataString($_) }}) -join '/' }} \
             function g($f,$r){{ $u='file://'+(e $r); $x='file://'+[uri]::EscapeDataString($f.FullName); \
             if($f.PSIsContainer){{ \"D`t0`t$u`t$x\"; Get-ChildItem -Force -LiteralPath $f.FullName | ? {{ -not($_.PSIsContainer -and ($_.Attributes -band 1024)) }} | % {{ g $_ ($r+'\\'+$_.Name) }} }} \
             else {{ \"F`t$($f.Length)`t$u`t$x\" }} }} \
             foreach($p in @({})){{ $f=Get-Item -Force -LiteralPath $p; g $f $f.Name }}",
            v.join(",")
    )
}

/// Dalla macchina al computer.
pub fn verso_computer(o: &Ospite, file: &[PathBuf], dest: &Path, av: &Avanzamento) -> Result<(), String> {
    let testo = if o.windows {
        o.windows(&albero_windows(file))?
    } else {
        o.linux("albero", &file.iter().map(PathBuf::as_path).collect::<Vec<_>>())?
    };
    trascina::preleva(&o.qga, &trascina::leggi_elenco(&testo), dest, av).map(|_| ())
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn voci_e_percorsi() {
        let v = leggi_voci(["D\t0\t5\troot\t755\tfile://Foto%20mie\t", "LF\t9\t5\tu\t644\tfile://.c\tfile:///x", "F\t1\t1\tu\t644\tfile://../x\t", "F\t1\t1\tu\t644\tfile://..\t"].iter());
        assert_eq!(v.len(), 2);
        assert_eq!(leggi_voci(["F\t1\t1\tu\t644\tfile://ultimo"].iter()).len(), 1);
        assert!(v[0].cartella && !v[0].nascosta() && v[0].nome == Path::new("Foto mie"));
        assert!(v[1].nascosta() && v[1].collegamento.as_deref() == Some(Path::new("/x")));
        let w = Lato::Ospite(Arc::new(Ospite { qga: "".into(), utente: "".into(), casa: "C:\\Users\\u".into(), windows: true }));
        let su = |p: &str| w.sopra(Path::new(p)).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(su("C:\\Users\\u").as_deref(), Some("C:\\Users"));
        assert_eq!(su("C:\\Users").as_deref(), Some("C:\\"));
        assert_eq!(su("C:\\").as_deref(), Some(""));
        assert_eq!(su(""), None);
        assert_eq!(w.unisci(Path::new("C:\\"), Path::new("a")), Path::new("C:\\a"));
        assert_eq!(w.unisci(Path::new(""), Path::new("C:\\")), Path::new("C:\\"));
        assert_eq!(ps(Path::new("l'ora")), "'l''ora'");
        assert_eq!(Lato::Computer.sopra(Path::new("/")), None);
    }
}
