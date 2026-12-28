// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! I componenti che Bisarca usa per far funzionare le macchine: quali ci sono,
//! in che versione, a che cosa servono e come avere quelli che mancano.
//! VirtualBox qui ha i pacchetti di estensione, che a Bisarca non servono.

use std::path::Path;
use std::process::Command;

use crate::{esecuzione, motore, qemu, rete_host, usb};

/// Permessi che Bisarca sa chiedere da sola (con la password di amministratore).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Permesso {
    Usb,
    Rete,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Componente {
    pub nome: &'static str,
    /// Che cosa non funziona senza.
    pub serve: &'static str,
    pub attivo: bool,
    /// Vuota se non si conosce o non ha senso.
    pub versione: String,
    /// «Incluso in Bisarca» o il percorso.
    pub origine: String,
    /// Se non è attivo: che cosa fare.
    pub rimedio: String,
    pub permesso: Option<Permesso>,
    /// Funziona, ma ce n'è una versione più nuova da installare.
    pub da_aggiornare: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gestore {
    Apt,
    Dnf,
    Pacman,
    Zypper,
}

fn gestore() -> Option<Gestore> {
    [("apt-get", Gestore::Apt), ("dnf", Gestore::Dnf), ("pacman", Gestore::Pacman), ("zypper", Gestore::Zypper)].into_iter().find(|(p, _)| nel_path(p).is_some()).map(|x| x.1)
}

fn nel_path(nome: &str) -> Option<String> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(nome)).find(|p| p.is_file()).map(|p| p.display().to_string())
}

/// Comando per installare un componente; stessi pacchetti di installa.sh.
fn comando(g: Option<Gestore>, che: &str) -> String {
    let Some(g) = g else { return format!("installa «{che}» con il gestore di pacchetti del tuo sistema") };
    let i = match g {
        Gestore::Apt => 0,
        Gestore::Dnf => 1,
        Gestore::Pacman => 2,
        Gestore::Zypper => 3,
    };
    let pacchetto = match che {
        "qemu" => ["qemu-system-x86", "qemu-system-x86", "qemu-desktop", "qemu-x86"][i],
        "qemu-img" => ["qemu-utils", "qemu-img", "qemu-img", "qemu-tools"][i],
        "ovmf" => ["ovmf", "edk2-ovmf", "edk2-ovmf", "qemu-ovmf-x86_64"][i],
        altro => altro,
    };
    format!("sudo {} {pacchetto}", ["apt install", "dnf install", "pacman -S", "zypper install"][i])
}

/// Il primo numero di versione in un testo: «TPM emulator version 0.10.2, …» → 0.10.2.
fn numero(testo: &str) -> Option<String> {
    testo
        .split(|c: char| c.is_whitespace() || c == ',' || c == '(')
        .map(|p| p.trim_end_matches(['.', ')']))
        .find(|p| p.contains('.') && p.starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_string)
}

fn versione(programma: &str) -> Option<String> {
    let o = Command::new(programma).arg("--version").output().ok()?;
    // virtiofsd e altri la scrivono fra gli errori
    let t = format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    Some(numero(&t).unwrap_or_default())
}

fn origine(programma: &str) -> String {
    if motore::cartella().is_some_and(|m| Path::new(programma).starts_with(m)) {
        "Incluso in Bisarca".into()
    } else {
        nel_path(programma).unwrap_or_else(|| programma.to_string())
    }
}

/// Legge tutto da capo; avvia dei programmi, quindi fuori dal thread grafico.
pub fn rileva() -> Vec<Componente> {
    let g = gestore();
    let riapri = |c: String| format!("Per averlo:\n{c}\nPoi chiudi e riapri Bisarca.");
    let programma = |nome, serve, prog: &'static str, che| {
        let p = motore::programma(prog);
        let v = versione(p);
        Componente {
            nome,
            serve,
            attivo: v.is_some(),
            origine: if v.is_some() { origine(p) } else { String::new() },
            versione: v.unwrap_or_default(),
            rimedio: riapri(comando(g, che)),
            permesso: None,
            da_aggiornare: false,
        }
    };
    let amb = qemu::Ambiente::rileva();
    let mut v = vec![programma("QEMU", "Fa funzionare le macchine virtuali.", "qemu-system-x86_64", "qemu")];
    if cfg!(target_os = "linux") {
        let c_e = Path::new("/dev/kvm").exists();
        v.push(Componente {
            nome: "Accelerazione KVM",
            serve: "Fa andare le macchine quasi alla velocità del computer. Senza, sono molto lente.",
            attivo: amb.kvm,
            versione: String::new(),
            origine: if amb.kvm { "/dev/kvm".into() } else { String::new() },
            rimedio: if c_e {
                "Il tuo utente non può usare KVM. Per avere il permesso:\nsudo usermod -aG kvm $USER\nPoi esci dalla sessione e rientra.".into()
            } else {
                "Accendi la virtualizzazione nel BIOS del computer (Intel VT-x o AMD-V, a volte «SVM»).".into()
            },
            permesso: None,
            da_aggiornare: false,
        });
    }
    let mancano = motore::modifiche_mancanti();
    v.push(Componente {
        nome: "Comandi di Bisarca in QEMU",
        serve: "Limite di esecuzione della CPU, uscita e ingresso audio a macchina accesa, traffico di rete senza agente, dischi SATA a macchina accesa, I/O APIC spento con l'USB 3.0, multitocco in Windows.",
        attivo: mancano.is_empty(),
        versione: String::new(),
        origine: if mancano.is_empty() { "Incluso in Bisarca".into() } else { String::new() },
        rimedio: "Ci sono solo nel QEMU incluso in Bisarca. Per usarlo, riesegui installa.sh e scegli il QEMU incluso.".into(),
        permesso: None,
            da_aggiornare: false,
    });
    v.push(programma("Strumenti per i dischi (qemu-img)", "Crea, copia, converte e ridimensiona i dischi.", "qemu-img", "qemu-img"));
    v.push(programma("TPM 2.0 (swtpm)", "Chip di sicurezza virtuale, richiesto da Windows 11.", "swtpm", "swtpm"));
    let ovmf = amb.ovmf.as_ref().map(|o| o.codice.display().to_string());
    let incluso = ovmf.as_ref().is_some_and(|o| motore::cartella().is_some_and(|m| Path::new(o).starts_with(m)));
    v.push(Componente {
        nome: "Firmware UEFI (OVMF)",
        serve: "Avvio UEFI e Secure Boot, richiesti da Windows 11.",
        attivo: ovmf.is_some(),
        versione: if incluso { motore::versione_ovmf().unwrap_or_default() } else { String::new() },
        origine: if incluso { "Incluso in Bisarca".into() } else { ovmf.unwrap_or_default() },
        rimedio: riapri(comando(g, "ovmf")),
        permesso: None,
            da_aggiornare: false,
    });
    let vfs = esecuzione::virtiofsd().map(|p| p.display().to_string());
    v.push(Componente {
        nome: "Cartelle condivise per Windows (virtiofsd)",
        serve: "Cartelle condivise nelle macchine Windows. Quelle delle macchine Linux funzionano anche senza.",
        attivo: vfs.is_some(),
        versione: vfs.as_deref().and_then(versione).unwrap_or_default(),
        origine: vfs.as_deref().map(origine).unwrap_or_default(),
        rimedio: format!("{}\nSe il tuo sistema non ha questo pacchetto (Ubuntu 22.04, Mint 21), riesegui installa.sh e scegli il QEMU incluso.", riapri(comando(g, "virtiofsd"))),
        permesso: None,
            da_aggiornare: false,
    });
    let ha_qemu = v[0].attivo;
    for (nome, serve, si) in [
        ("Appunti condivisi", "Copia e incolla fra computer e macchina.", ha_qemu && motore::vdagent()),
        ("Scheda grafica QXL", "Schermo più fluido con i driver SPICE.", ha_qemu && motore::qxl()),
    ] {
        v.push(Componente {
            nome,
            serve,
            attivo: si,
            versione: String::new(),
            origine: if si { "Parte di QEMU".into() } else { String::new() },
            rimedio: "Il QEMU del sistema è stato compilato senza. Quello incluso in Bisarca ce l'ha: riesegui installa.sh e scegli il QEMU incluso.".into(),
            permesso: None,
            da_aggiornare: false,
        });
    }
    if cfg!(target_os = "linux") {
        let permesso = "Seleziona «Installa»: Bisarca chiede la password di amministratore una volta sola.";
        let usb = !usb::permesso_mancante();
        v.push(Componente {
            nome: "Permesso per i dispositivi USB",
            serve: "Passa alle macchine i dispositivi USB del computer.",
            attivo: usb,
            versione: String::new(),
            origine: if usb && Path::new(usb::FILE_REGOLA).exists() { usb::FILE_REGOLA.into() } else { String::new() },
            rimedio: permesso.into(),
            permesso: Some(Permesso::Usb),
            da_aggiornare: false,
        });
        let rete = !rete_host::permesso_mancante(rete_host::VERSIONE_BASE);
        // la versione 1 non accetta gli indirizzi scelti a mano
        let intero = rete && !rete_host::permesso_mancante(rete_host::VERSIONE_INDIRIZZI);
        v.push(Componente {
            nome: "Permesso per bridge e solo host",
            serve: "Collega le macchine alla rete del computer con Bridge e Solo host. NAT e rete interna funzionano anche senza.",
            attivo: rete,
            versione: String::new(),
            origine: if rete { rete_host::INSTALLATO.into() } else { String::new() },
            rimedio: if rete { format!("La versione installata funziona, ma non accetta gli indirizzi scelti a mano per Solo host. {permesso}") } else { permesso.into() },
            permesso: Some(Permesso::Rete),
            da_aggiornare: rete && !intero,
        });
    }
    v
}

pub fn concedi(p: Permesso) -> Result<(), String> {
    match p {
        Permesso::Usb => usb::concedi_permesso(),
        Permesso::Rete => rete_host::concedi_permesso(),
    }
}

/// Elenco da incollare in una segnalazione; senza la cartella personale.
pub fn in_testo(v: &[Componente]) -> String {
    let casa = std::env::var("HOME").unwrap_or_default();
    let mut t = format!("Bisarca VM {}\n", env!("CARGO_PKG_VERSION"));
    for c in v {
        let dettagli: Vec<&str> = [c.versione.as_str(), c.origine.as_str()].into_iter().filter(|x| !x.is_empty()).collect();
        t += &format!("[{}] {}{}{}\n", if c.attivo { "x" } else { " " }, c.nome, if dettagli.is_empty() { "" } else { ": " }, dettagli.join(", "));
    }
    if casa.len() > 1 { t.replace(&casa, "~") } else { t }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn versioni_e_comandi() {
        for (t, v) in [
            ("QEMU emulator version 6.2.0 (Debian 1:6.2+dfsg-2)", "6.2.0"),
            ("TPM emulator version 0.10.2, Copyright (c) 2014-2022 IBM Corp.", "0.10.2"),
            ("virtiofsd 1.15.0", "1.15.0"),
        ] {
            assert_eq!(numero(t).as_deref(), Some(v));
        }
        assert_eq!(numero("nessun numero. qui"), None);
        assert_eq!(comando(Some(Gestore::Apt), "swtpm"), "sudo apt install swtpm");
        assert_eq!(comando(Some(Gestore::Pacman), "ovmf"), "sudo pacman -S edk2-ovmf");
        assert!(comando(None, "swtpm").contains("«swtpm»"));
    }

    #[test]
    fn elenco() {
        let v = rileva();
        assert!(v.iter().all(|c| !c.nome.is_empty() && !c.serve.is_empty() && (c.attivo || !c.rimedio.is_empty())));
        let q = v.iter().find(|c| c.nome == "QEMU").unwrap();
        assert!(!q.attivo || q.versione.contains('.'));
        let mut c = v[0].clone();
        (c.attivo, c.versione, c.origine) = (true, "1.2".into(), format!("{}/x", std::env::var("HOME").unwrap_or_default()));
        let t = in_testo(&[c.clone(), Componente { attivo: false, versione: String::new(), origine: String::new(), ..c }]);
        assert!(t.contains("[x] QEMU: 1.2, ~/x\n[ ] QEMU\n"), "{t}");
    }
}
