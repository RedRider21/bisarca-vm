// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Dispositivi USB del computer e filtri USB delle macchine, come VirtualBox.
//!
//! - L'elenco viene da /sys/bus/usb/devices (gli hub sono esclusi).
//! - Un filtro corrisponde a un dispositivo quando tutti i suoi campi non vuoti
//!   corrispondono. Nei campi numerici (ID, revisione, porta) si possono usare
//!   elenchi `a,b` o `a|b`, intervalli `a-b` e `*`; nei campi di testo `*` e `?`.
//! - QEMU prende un dispositivo con `usb-host,hostbus=…,hostaddr=…`: serve il
//!   permesso di scrittura su /dev/bus/usb/BBB/AAA. VirtualBox lo ottiene con
//!   una regola udev e il gruppo vboxusers; Bisarca con una regola udev che dà
//!   l'accesso all'utente collegato al computer (`uaccess`), installata una
//!   volta sola con pkexec.


use crate::vm::FiltroUsb;

/// Dispositivo USB collegato al computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dispositivo {
    pub produttore: String,
    pub prodotto: String,
    pub id_produttore: String,
    pub id_prodotto: String,
    pub revisione: String,
    pub numero_serie: String,
    pub bus: u32,
    pub indirizzo: u32,
    /// Percorso sulle porte, es. "2" o "1.3" (devpath di Linux).
    pub porta: String,
    /// Bisarca può aprirlo (permesso su /dev/bus/usb).
    pub accessibile: bool,
}

impl Dispositivo {
    /// Come nel menu di VirtualBox: «Produttore Prodotto [revisione]».
    pub fn descrizione(&self) -> String {
        let nome = format!("{} {}", self.produttore, self.prodotto).trim().to_string();
        let nome = if nome.is_empty() { format!("{}:{}", self.id_produttore, self.id_prodotto) } else { nome };
        if self.revisione.is_empty() {
            nome
        } else {
            format!("{nome} [{}]", self.revisione)
        }
    }

    /// Nome del dispositivo dentro QEMU (stesso dispositivo → stesso nome).
    pub fn id_qemu(&self) -> String {
        format!("usbh-{}-{}", self.bus, self.indirizzo)
    }

    /// Filtro con i dati del dispositivo («Aggiungi da dispositivo»).
    pub fn filtro(&self) -> FiltroUsb {
        FiltroUsb {
            nome: self.descrizione(),
            attivo: true,
            id_produttore: self.id_produttore.clone(),
            id_prodotto: self.id_prodotto.clone(),
            revisione: self.revisione.clone(),
            produttore: self.produttore.clone(),
            prodotto: self.prodotto.clone(),
            numero_serie: self.numero_serie.clone(),
            porta: String::new(),
            remoto: "No".into(),
        }
    }
}

/// Dispositivi USB collegati, hub esclusi, in ordine di bus e indirizzo.
pub fn collegati() -> Vec<Dispositivo> {
    let mut v: Vec<Dispositivo> = Vec::new();
    #[cfg(target_os = "linux")]
    if let Ok(dir) = std::fs::read_dir("/sys/bus/usb/devices") {
        for e in dir.flatten() {
            let p = e.path();
            let leggi = |f: &str| std::fs::read_to_string(p.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
            let id_produttore = leggi("idVendor");
            if id_produttore.is_empty() || leggi("bDeviceClass") == "09" {
                continue;
            }
            let bus: u32 = leggi("busnum").parse().unwrap_or(0);
            let indirizzo: u32 = leggi("devnum").parse().unwrap_or(0);
            let nodo = std::path::PathBuf::from(format!("/dev/bus/usb/{bus:03}/{indirizzo:03}"));
            let accessibile = std::fs::OpenOptions::new().read(true).write(true).open(&nodo).is_ok();
            v.push(Dispositivo {
                produttore: leggi("manufacturer"),
                prodotto: leggi("product"),
                id_produttore: id_produttore.to_lowercase(),
                id_prodotto: leggi("idProduct").to_lowercase(),
                revisione: leggi("bcdDevice").to_lowercase(),
                numero_serie: leggi("serial"),
                bus,
                indirizzo,
                porta: leggi("devpath"),
                accessibile,
            });
        }
    }
    v.sort_by_key(|d| (d.bus, d.indirizzo));
    v
}

/// `*` qualsiasi sequenza, `?` un carattere.
fn jolly(modello: &str, testo: &str) -> bool {
    let m: Vec<char> = modello.chars().collect();
    let t: Vec<char> = testo.chars().collect();
    let (mut i, mut j, mut stella, mut segno) = (0usize, 0usize, None::<usize>, 0usize);
    while j < t.len() {
        if i < m.len() && (m[i] == '?' || m[i] == t[j]) {
            i += 1;
            j += 1;
        } else if i < m.len() && m[i] == '*' {
            stella = Some(i);
            segno = j;
            i += 1;
        } else if let Some(s) = stella {
            i = s + 1;
            segno += 1;
            j = segno;
        } else {
            return false;
        }
    }
    while i < m.len() && m[i] == '*' {
        i += 1;
    }
    i == m.len()
}

/// Campo numerico: elenchi `a,b`/`a|b`, intervalli `a-b`, `*`, jolly.
fn numero(espressione: &str, valore: &str, base: u32) -> bool {
    let v = u32::from_str_radix(valore.trim(), base).ok();
    espressione.split([',', '|']).map(str::trim).filter(|x| !x.is_empty()).any(|parte| {
        let pulisci = |x: &str| x.trim().trim_start_matches("0x").trim_start_matches("0X").to_lowercase();
        if let Some((a, b)) = parte.split_once('-') {
            match (u32::from_str_radix(&pulisci(a), base), u32::from_str_radix(&pulisci(b), base), v) {
                (Ok(a), Ok(b), Some(v)) => a <= v && v <= b,
                _ => false,
            }
        } else if parte.contains(['*', '?']) {
            jolly(&pulisci(parte), &valore.to_lowercase())
        } else {
            match (u32::from_str_radix(&pulisci(parte), base), v) {
                (Ok(a), Some(v)) => a == v,
                _ => false,
            }
        }
    })
}

/// Il filtro vale per il dispositivo? (campi vuoti = qualsiasi valore)
pub fn corrisponde(f: &FiltroUsb, d: &Dispositivo) -> bool {
    let vuoto = |s: &str| s.trim().is_empty();
    let testo = |m: &str, v: &str| vuoto(m) || jolly(m.trim(), v);
    // la porta si confronta con l'ultima cifra del percorso (numero della
    // porta sull'hub) oppure con il percorso intero
    let ultima = d.porta.rsplit('.').next().unwrap_or("");
    (vuoto(&f.id_produttore) || numero(&f.id_produttore, &d.id_produttore, 16))
        && (vuoto(&f.id_prodotto) || numero(&f.id_prodotto, &d.id_prodotto, 16))
        && (vuoto(&f.revisione) || numero(&f.revisione, &d.revisione, 16))
        && testo(&f.produttore, &d.produttore)
        && testo(&f.prodotto, &d.prodotto)
        && testo(&f.numero_serie, &d.numero_serie)
        && (vuoto(&f.porta) || f.porta.trim() == d.porta || numero(&f.porta, ultima, 10))
        // i dispositivi del computer non sono mai «remoti»
        && f.remoto != "Sì"
}

/// Dispositivi che vanno alla macchina: quelli presi da almeno un filtro attivo.
pub fn scelti<'a>(filtri: &[FiltroUsb], disp: &'a [Dispositivo]) -> Vec<&'a Dispositivo> {
    disp.iter().filter(|d| filtri.iter().any(|f| f.attivo && corrisponde(f, d))).collect()
}

/// Regola udev di Bisarca: dà all'utente seduto al computer l'accesso ai
/// dispositivi USB (lo stesso meccanismo che i sistemi usano per webcam e
/// lettori), così QEMU può passarli alle macchine.
pub const FILE_REGOLA: &str = "/etc/udev/rules.d/70-bisarca-vm-usb.rules";
pub const REGOLA: &str = "# Bisarca VM: accesso ai dispositivi USB per passarli alle macchine virtuali (come vboxusers di VirtualBox)\nSUBSYSTEM==\"usb\", ENV{DEVTYPE}==\"usb_device\", TAG+=\"uaccess\"\n";

/// Ci sono dispositivi che Bisarca non può aprire?
pub fn permesso_mancante() -> bool {
    collegati().iter().any(|d| !d.accessibile)
}

/// Installa la regola udev (chiede la password di amministratore con pkexec).
#[cfg(target_os = "linux")]
pub fn concedi_permesso() -> Result<(), String> {
    let script = format!(
        "printf '%s' '{}' > {FILE_REGOLA} && udevadm control --reload-rules && udevadm trigger --subsystem-match=usb --action=change && udevadm settle",
        REGOLA.replace('\'', "'\\''")
    );
    let esito = std::process::Command::new("pkexec").args(["/bin/sh", "-c", &script]).output().map_err(|e| format!("pkexec: {e}"))?;
    match esito.status.code() {
        Some(0) => Ok(()),
        Some(126) | Some(127) => Err("Autorizzazione annullata.".into()),
        _ => Err(String::from_utf8_lossy(&esito.stderr).trim().to_string()),
    }
}

#[cfg(not(target_os = "linux"))]
pub fn concedi_permesso() -> Result<(), String> {
    Err("Su questo sistema il permesso USB non si concede da Bisarca.".into())
}

#[cfg(test)]
mod test {
    use super::*;

    fn disp() -> Dispositivo {
        Dispositivo {
            produttore: "Logitech".into(),
            prodotto: "USB Receiver".into(),
            id_produttore: "046d".into(),
            id_prodotto: "c52b".into(),
            revisione: "1211".into(),
            numero_serie: "ABC123".into(),
            bus: 1,
            indirizzo: 7,
            porta: "1.3".into(),
            accessibile: true,
        }
    }

    #[test]
    fn filtri_come_virtualbox() {
        let d = disp();
        let mut f = FiltroUsb { attivo: true, ..Default::default() };
        assert!(corrisponde(&f, &d), "filtro vuoto = qualsiasi dispositivo");
        f.id_produttore = "046D".into();
        assert!(corrisponde(&f, &d));
        f.id_prodotto = "c500-c5ff".into();
        assert!(corrisponde(&f, &d));
        f.id_prodotto = "1234|c52b".into();
        assert!(corrisponde(&f, &d));
        f.id_prodotto = "c52c".into();
        assert!(!corrisponde(&f, &d));
        f.id_prodotto = String::new();
        f.prodotto = "USB*".into();
        f.produttore = "Logi?ech".into();
        assert!(corrisponde(&f, &d));
        f.numero_serie = "XYZ".into();
        assert!(!corrisponde(&f, &d));
        f.numero_serie = String::new();
        f.porta = "3".into();
        assert!(corrisponde(&f, &d));
        f.porta = "1.3".into();
        assert!(corrisponde(&f, &d));
        f.porta = "2".into();
        assert!(!corrisponde(&f, &d));
        f.porta = String::new();
        f.remoto = "Sì".into();
        assert!(!corrisponde(&f, &d), "nessun dispositivo del computer è remoto");
        f.remoto = "No".into();
        assert!(corrisponde(&f, &d));
        f.attivo = false;
        assert!(scelti(&[f], &[d.clone()]).is_empty(), "un filtro spento non prende niente");
        assert_eq!(d.id_qemu(), "usbh-1-7");
        assert_eq!(d.descrizione(), "Logitech USB Receiver [1211]");
        assert!(corrisponde(&d.filtro(), &d));
    }
}
