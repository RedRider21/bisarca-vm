// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Legge la configurazione di una macchina di VirtualBox: l'elemento
//! `Machine` dei file .vbox, che VirtualBox mette anche dentro gli OVF.

use crate::vm::*;
use crate::xml::Nodo;

/// Un disco o un'immagine citati per UUID: la configurazione non dice il file.
pub const PREFISSO_UUID: &str = "uuid:";

/// Dati aggiuntivi nostri: modelli che VirtualBox non ha e che ignora.
pub const EXTRA_SCHERMO: &str = "Bisarca/SchedaGrafica";
pub const EXTRA_RETE: &str = "Bisarca/SchedaRete";

/// UUID senza graffe e in minuscolo, per confrontarli.
pub fn uuid(s: &str) -> String {
    s.trim().trim_matches(['{', '}']).to_lowercase()
}

/// Scheda grafica di QEMU più vicina a quella di VirtualBox. Windows non ha
/// un driver per VMSVGA: come nella procedura «Nuova» riceve la VGA standard.
pub fn scheda_grafica(controller: &str, tipo_so: &str) -> SchedaGrafica {
    let windows = crate::so::cerca(tipo_so).famiglia == "Microsoft Windows";
    match controller {
        "None" => SchedaGrafica::Nessuna,
        "VBoxVGA" | "" => SchedaGrafica::VgaStandard,
        "QemuRamFB" => SchedaGrafica::VirtioGpu,
        _ if windows => SchedaGrafica::VgaStandard,
        _ => SchedaGrafica::VmwareSvga,
    }
}

/// (bus, modello di Bisarca) del `type` di uno StorageController.
pub fn controller(tipo: &str) -> Option<(TipoBus, &'static str)> {
    Some(match tipo {
        "AHCI" | "IntelAhci" => (TipoBus::Sata, "AHCI"),
        "PIIX3" => (TipoBus::Ide, "PIIX3"),
        "PIIX4" => (TipoBus::Ide, "PIIX4"),
        "ICH6" => (TipoBus::Ide, "ICH6"),
        "LsiLogic" => (TipoBus::Scsi, "LsiLogic"),
        "BusLogic" => (TipoBus::Scsi, "BusLogic"),
        "LsiLogicSas" => (TipoBus::Sas, "LsiLogic SAS"),
        "I82078" => (TipoBus::Floppy, "I82078"),
        "USB" => (TipoBus::Usb, "USB"),
        "NVMe" => (TipoBus::Nvme, "NVMe"),
        "VirtioSCSI" => (TipoBus::VirtioScsi, "VirtIO"),
        _ => return None,
    })
}

pub fn scheda_rete(tipo: &str) -> ModelloScheda {
    match tipo {
        "Am79C970A" | "Am79C960" => ModelloScheda::PcnetPci,
        "Am79C973" => ModelloScheda::PcnetFast,
        "82543GC" => ModelloScheda::E1000T,
        "82545EM" => ModelloScheda::E1000Server,
        "82574L" | "82583V" => ModelloScheda::E1000e,
        "virtio" => ModelloScheda::Virtio,
        "usbnet" => ModelloScheda::Usb,
        // VirtualBox non scrive il modello che considera predefinito
        "" => ModelloScheda::PcnetFast,
        _ => ModelloScheda::E1000,
    }
}

fn condivisione(v: Option<&str>) -> String {
    match v {
        Some("HostToGuest") => "Da host a guest",
        Some("GuestToHost") => "Da guest a host",
        Some("Bidirectional") => "Bidirezionale",
        _ => "Disabilitato",
    }
    .into()
}

/// La versione del formato: "1.19-linux" → 19.
fn versione(m: &Nodo) -> u32 {
    m.attr("version").and_then(|v| v.split_once('.')).and_then(|(_, b)| b.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()).unwrap_or(19)
}

fn rete(a: &Nodo) -> SchedaRete {
    let mut s = SchedaRete {
        abilitata: a.si("enabled").unwrap_or(false),
        connessione: Connessione::NonConnessa,
        modello: scheda_rete(a.attr("type").unwrap_or("")),
        cavo_collegato: a.si("cable").unwrap_or(true),
        modalita_promiscua: match a.attr("promiscuousModePolicy") {
            Some("AllowNetwork") => "Permetti MV",
            Some("AllowAll") => "Permetti tutto",
            _ => "Nega",
        }
        .into(),
        ..Default::default()
    };
    if let Some(m) = a.attr("MACAddress").and_then(mac) {
        s.mac = m;
    }
    for f in &a.figli {
        let nome = || f.attr("name").unwrap_or("").to_string();
        let (c, n) = match f.nome.as_str() {
            "NAT" => (Connessione::Nat, String::new()),
            "NATNetwork" => (Connessione::ReteNat, nome()),
            "BridgedInterface" => (Connessione::Bridge, nome()),
            "InternalNetwork" => (Connessione::ReteInterna, nome()),
            "HostOnlyInterface" | "HostOnlyNetwork" => (Connessione::SoloHost, nome()),
            "CloudNetwork" => (Connessione::ReteCloud, nome()),
            "GenericInterface" => (Connessione::Generico, f.attr("driver").unwrap_or("").to_string()),
            _ => continue,
        };
        (s.connessione, s.nome) = (c, n);
        for r in f.tutti("Forwarding") {
            s.inoltro_porte.push(InoltroPorta {
                nome: r.attr("name").unwrap_or("").into(),
                protocollo: if r.attr("proto") == Some("0") { "UDP" } else { "TCP" }.into(),
                ip_host: r.attr("hostip").unwrap_or("").into(),
                porta_host: r.numero("hostport").unwrap_or(0),
                ip_ospite: r.attr("guestip").unwrap_or("").into(),
                porta_ospite: r.numero("guestport").unwrap_or(0),
            });
        }
    }
    s
}

/// Dodici cifre esadecimali maiuscole, o niente.
pub fn mac(s: &str) -> Option<String> {
    let m: String = s.chars().filter(|c| !matches!(c, ':' | '-')).collect::<String>().to_uppercase();
    (m.len() == 12 && m.chars().all(|c| c.is_ascii_hexdigit()) && m != "000000000000").then_some(m)
}

fn archiviazione(m: &Nodo, hw: &Nodo) -> Vec<Controller> {
    let Some(sc) = hw.figlio("StorageControllers").or_else(|| m.figlio("StorageControllers")) else { return Vec::new() };
    let mut v = Vec::new();
    for c in sc.tutti("StorageController") {
        let Some((bus, modello)) = controller(c.attr("type").unwrap_or("")) else { continue };
        let mut k = Controller {
            nome: c.attr("name").unwrap_or(bus.etichetta()).into(),
            bus,
            modello: modello.into(),
            porte: c.numero("PortCount").unwrap_or(1),
            cache_host: c.si("useHostIOCache").unwrap_or(false),
            dispositivi: Vec::new(),
        };
        for d in c.tutti("AttachedDevice") {
            let tipo = match d.attr("type") {
                Some("DVD") => TipoDispositivo::LettoreOttico,
                Some("Floppy") => TipoDispositivo::LettoreFloppy,
                _ => TipoDispositivo::DiscoFisso,
            };
            let supporto = match (d.figlio("Image"), d.figlio("HostDrive")) {
                (Some(i), _) => i.attr("uuid").map(|u| format!("{PREFISSO_UUID}{}", uuid(u))),
                (_, Some(h)) => h.attr("src").map(|s| format!("{PREFISSO_UNITA_HOST}{s}")),
                _ => None,
            };
            k.dispositivi.push(Collegamento {
                porta: d.numero("port").unwrap_or(0),
                dispositivo: d.numero("device").unwrap_or(0),
                tipo,
                supporto,
                ssd: d.si("nonrotational").unwrap_or(false),
                collegabile_a_caldo: d.si("hotpluggable").unwrap_or(false),
                live_cd: d.si("tempeject").unwrap_or(false),
                passthrough: d.si("passthrough").unwrap_or(false),
            });
        }
        let massima = k.dispositivi.iter().map(|d| d.porta + 1).max().unwrap_or(0);
        k.porte = k.porte.max(massima).max(1);
        v.push(k);
    }
    v
}

/// Traduce l'elemento `Machine`. I dischi restano «uuid:…», da risolvere
/// nell'elenco dei supporti del file che lo contiene.
pub fn macchina(m: &Nodo) -> Vm {
    let vuoto = Nodo::default();
    let hw = m.figlio("Hardware").unwrap_or(&vuoto);
    let di = |nome: &str| hw.figlio(nome).unwrap_or(&vuoto);
    let attivo = |n: &Nodo, nome: &str| n.figlio(nome).and_then(|x| x.si("enabled"));
    let tipo = crate::so::cerca(m.attr("OSType").unwrap_or("Other_64"));
    let mut vm = Vm { nome: m.attr("name").unwrap_or("").into(), tipo_so: tipo.id.into(), ..Default::default() };
    if let Some(u) = hw.attr("uuid").map(uuid).filter(|u| u.len() == 36) {
        vm.uuid_hardware = u;
    }
    if let Some(d) = m.figlio("Description") {
        vm.descrizione = d.testo.trim().into();
    }
    if let Some(g) = m.figlio("Groups").and_then(|g| g.figlio("Group")).and_then(|g| g.attr("name")) {
        vm.gruppo = crate::gruppi::normalizza(g);
    }

    // ---- sistema ----
    let s = &mut vm.sistema;
    s.memoria_mb = di("Memory").numero("RAMSize").unwrap_or(tipo.ram_mb);
    let cpu = di("CPU");
    s.cpu = cpu.numero("count").unwrap_or(1).max(1);
    s.cap_esecuzione = cpu.numero("executionCap").unwrap_or(100).clamp(1, 100);
    s.pae_nx = attivo(cpu, "PAE").unwrap_or(true);
    s.vt_nidificata = attivo(cpu, "NestedHWVirt").unwrap_or(false);
    s.paginazione_nidificata = attivo(cpu, "HardwareVirtExNestedPaging").unwrap_or(true);
    let bios = di("BIOS");
    // nei formati vecchi il firmware e il chipset stanno in altri posti
    let ovunque = |nome: &str| hw.figlio(nome).or_else(|| bios.figlio(nome)).unwrap_or(&vuoto);
    if ovunque("Firmware").attr("type").is_some_and(|t| t.to_ascii_uppercase().starts_with("EFI")) {
        s.firmware = Firmware::Efi;
    }
    if ovunque("Chipset").attr("type") == Some("ICH9") {
        s.chipset = "ICH9".into();
    }
    s.io_apic = attivo(bios, "IOAPIC").unwrap_or(false);
    s.tpm = match ovunque("TrustedPlatformModule").attr("type") {
        Some("v1_2") => "1.2",
        Some("v2_0") => "2.0",
        _ => "Nessuno",
    }
    .into();
    s.puntamento = match di("HID").attr("Pointing") {
        Some("USBTablet") => "Tavoletta USB",
        Some("USBMultiTouch") => "Tavoletta USB multitocco",
        Some("USBMTScreenPlusPad") => "TouchScreen e TouchPad Multi-Touch USB",
        _ => "Mouse PS/2",
    }
    .into();
    s.orologio_utc = hw.figlio("RTC").or_else(|| bios.figlio("RTC")).and_then(|r| r.attr("localOrUTC")).is_some_and(|v| v == "UTC");
    s.paravirtualizzazione = match di("Paravirt").attr("provider") {
        Some("KVM") => "KVM",
        Some("HyperV") => "Hyper-V",
        Some("Minimal") => "Minimale",
        Some("Legacy") => "Vecchia generazione",
        Some("None") => "Nessuna",
        _ => "Predefinita",
    }
    .into();
    if let Some(b) = hw.figlio("Boot") {
        let mut ordine: Vec<(u32, DispositivoAvvio)> = b
            .tutti("Order")
            .filter_map(|o| {
                let d = match o.attr("device")? {
                    "Floppy" => DispositivoAvvio::Floppy,
                    "DVD" => DispositivoAvvio::Ottico,
                    "HardDisk" => DispositivoAvvio::DiscoFisso,
                    "Network" => DispositivoAvvio::Rete,
                    _ => return None,
                };
                Some((o.numero("position").unwrap_or(9), d))
            })
            .collect();
        ordine.sort_by_key(|o| o.0);
        let mut v: Vec<(DispositivoAvvio, bool)> = Vec::new();
        for (_, d) in ordine {
            if !v.iter().any(|x| x.0 == d) {
                v.push((d, true));
            }
        }
        for d in [DispositivoAvvio::Floppy, DispositivoAvvio::Ottico, DispositivoAvvio::DiscoFisso, DispositivoAvvio::Rete] {
            if !v.iter().any(|x| x.0 == d) {
                v.push((d, false));
            }
        }
        s.ordine_avvio = v;
    }

    // ---- schermo ----
    let d = di("Display");
    vm.schermo.scheda = scheda_grafica(d.attr("controller").unwrap_or(""), tipo.id);
    vm.schermo.memoria_video_mb = d.numero("VRAMSize").unwrap_or(8).max(1);
    vm.schermo.monitor = d.numero("monitorCount").unwrap_or(1).clamp(1, 8);
    vm.schermo.accelerazione_3d = d.si("accelerate3D").unwrap_or(false);
    let r = di("RemoteDisplay");
    vm.schermo.desktop_remoto = r.si("enabled").unwrap_or(false);

    vm.archiviazione = archiviazione(m, hw);

    // ---- audio ----
    let a = di("AudioAdapter");
    let vecchio = versione(m) < 17;
    vm.audio = Audio {
        abilitato: a.si("enabled").unwrap_or(false),
        driver: if a.attr("driver") == Some("Null") { "Audio Null" } else { "Predefinito" }.into(),
        controller: match a.attr("controller") {
            Some("HDA") => ControllerAudio::IntelHda,
            Some("SB16") => ControllerAudio::Sb16,
            _ => ControllerAudio::Ac97,
        },
        uscita: a.si("enabledOut").unwrap_or(vecchio),
        ingresso: a.si("enabledIn").unwrap_or(vecchio),
    };

    // ---- rete: VirtualBox ha otto posti, Bisarca ne mostra quattro ----
    let mut schede: Vec<(u32, SchedaRete)> = di("Network").tutti("Adapter").map(|a| (a.numero("slot").unwrap_or(0), rete(a))).collect();
    schede.sort_by_key(|s| s.0);
    vm.rete.iter_mut().for_each(|s| s.abilitata = false);
    let (attive, spente): (Vec<_>, Vec<_>) = schede.into_iter().partition(|(_, s)| s.abilitata);
    let mut fuori = Vec::new();
    for (i, s) in spente.into_iter().chain(attive) {
        match vm.rete.get_mut(i as usize) {
            Some(posto) => *posto = s,
            None if s.abilitata => fuori.push(s),
            None => {}
        }
    }
    for s in fuori {
        match vm.rete.iter_mut().find(|p| !p.abilitata) {
            Some(posto) => *posto = s,
            None => vm.rete.push(s),
        }
    }

    // ---- USB ----
    let usb = di("USB");
    let c: Vec<&str> = usb.figlio("Controllers").iter().flat_map(|c| c.tutti("Controller")).filter_map(|c| c.attr("type")).collect();
    let vecchio = di("USBController"); // fino alla 4.2
    vm.usb.abilitato = !c.is_empty() || vecchio.si("enabled").unwrap_or(false);
    vm.usb.controller = if c.contains(&"XHCI") {
        ControllerUsb::Xhci
    } else if c.contains(&"EHCI") || vecchio.si("enabledEhci").unwrap_or(false) {
        ControllerUsb::Ehci
    } else {
        ControllerUsb::Ohci
    };
    let filtri = usb.figlio("DeviceFilters").unwrap_or(vecchio);
    vm.usb.filtri = filtri
        .tutti("DeviceFilter")
        .map(|f| {
            let t = |n: &str| f.attr(n).unwrap_or("").to_string();
            FiltroUsb {
                nome: t("name"),
                attivo: f.si("active").unwrap_or(true),
                id_produttore: t("vendorId").to_lowercase(),
                id_prodotto: t("productId").to_lowercase(),
                revisione: t("revision").to_lowercase(),
                produttore: t("manufacturer"),
                prodotto: t("product"),
                numero_serie: t("serialNumber"),
                porta: t("port"),
                remoto: f.si("remote").map(|r| if r { "Sì" } else { "No" }).unwrap_or("").into(),
            }
        })
        .collect();

    // ---- porte seriali ----
    for p in di("UART").tutti("Port") {
        let Some(posto) = p.numero::<usize>("slot").and_then(|i| vm.porte_seriali.get_mut(i)) else { continue };
        posto.abilitata = p.si("enabled").unwrap_or(false);
        let io = p.attr("IOBase").and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok());
        if let (Some(io), Some(irq)) = (io, p.attr("IRQ")) {
            (posto.porta_io, posto.irq) = (format!("0x{io:X}"), irq.into());
            let com = (1..=4).map(PortaSeriale::com).find(|c| c.porta_io == posto.porta_io && c.irq == posto.irq);
            posto.numero = com.map(|c| c.numero).unwrap_or_else(|| "Definita dall'utente".into());
        }
        posto.modalita = match p.attr("hostMode") {
            Some("HostPipe") => "Pipe host",
            Some("HostDevice") => "Dispositivo host",
            Some("RawFile") => "File raw",
            Some("TCP") => "TCP",
            _ => "Non connessa",
        }
        .into();
        posto.percorso = p.attr("path").unwrap_or("").into();
        posto.connetti_esistente = !p.si("server").unwrap_or(false);
    }

    // ---- cartelle, appunti ----
    vm.cartelle_condivise = di("SharedFolders")
        .tutti("SharedFolder")
        .map(|c| CartellaCondivisa {
            nome: c.attr("name").unwrap_or("").into(),
            percorso: c.attr("hostPath").unwrap_or("").into(),
            sola_lettura: !c.si("writable").unwrap_or(false),
            montaggio_automatico: c.si("autoMount").unwrap_or(false),
            punto_di_montaggio: c.attr("autoMountPoint").unwrap_or("").into(),
            ..Default::default()
        })
        .collect();
    vm.appunti_condivisi = condivisione(di("Clipboard").attr("mode"));
    vm.trascinamento = condivisione(di("DragAndDrop").attr("mode"));
    for d in m.figlio("ExtraData").iter().flat_map(|e| e.tutti("ExtraDataItem")) {
        let (Some(k), Some(v)) = (d.attr("name"), d.attr("value")) else { continue };
        let v = serde_json::Value::from(v);
        if k == EXTRA_SCHERMO {
            vm.schermo.scheda = serde_json::from_value(v).unwrap_or(vm.schermo.scheda);
        } else if let Some(s) = k.strip_prefix(EXTRA_RETE).and_then(|n| n.parse::<usize>().ok()).and_then(|n| vm.rete.get_mut(n)) {
            s.modello = serde_json::from_value(v).unwrap_or(s.modello);
        }
    }
    vm.separa_mac();
    vm
}

/// «Importa dati aggiuntivi»: le chiavi `GUI/…` che in Bisarca sono
/// impostazioni della finestra della macchina.
pub fn dati_aggiuntivi(m: &Nodo, vm: &mut Vm) {
    for d in m.figlio("ExtraData").iter().flat_map(|e| e.tutti("ExtraDataItem")) {
        let (Some(k), Some(v)) = (d.attr("name"), d.attr("value")) else { continue };
        let si = !matches!(v.to_ascii_lowercase().as_str(), "false" | "off" | "no" | "0");
        let i = &mut vm.interfaccia;
        match k {
            "GUI/Fullscreen" if si => i.aspetto = "Schermo intero".into(),
            "GUI/Scale" if si => i.aspetto = "Scalata".into(),
            "GUI/ShowMiniToolBar" => i.mini_barra_schermo_intero = si,
            "GUI/MiniToolBarAlignment" => i.mini_barra_in_alto = v.eq_ignore_ascii_case("top"),
            "GUI/MenuBar/Enabled" => i.barra_menu = si,
            "GUI/StatusBar/Enabled" => i.barra_stato = si,
            "GUI/ScaleFactor" => {
                if let Some(f) = v.split(',').next().and_then(|x| x.trim().parse::<f64>().ok()) {
                    vm.schermo.fattore_scala = (f * 100.0).round().clamp(100.0, 200.0) as u32;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn macchina_completa() {
        let x = r#"<Machine uuid="{A}" name="M" OSType="Windows10_64" version="1.19-linux">
          <Description>due
righe</Description><Groups><Group name="/a/b"/></Groups>
          <ExtraData><ExtraDataItem name="GUI/Fullscreen" value="on"/><ExtraDataItem name="GUI/ScaleFactor" value="1.5"/></ExtraData>
          <Hardware uuid="{1245315A-f870-4092-a9e6-856e02c4037e}"><CPU count="3" executionCap="50"><PAE enabled="false"/><NestedHWVirt enabled="true"/></CPU>
          <Memory RAMSize="1234"/><Firmware type="EFI"/><HID Pointing="USBTablet"/><Chipset type="ICH9"/><TrustedPlatformModule type="v2_0"/>
          <Paravirt provider="HyperV"/><Boot><Order position="1" device="Network"/><Order position="2" device="None"/><Order position="3" device="DVD"/></Boot>
          <Display controller="VBoxSVGA" VRAMSize="128" monitorCount="2" accelerate3D="true"/>
          <BIOS><IOAPIC enabled="true"/></BIOS>
          <USB><Controllers><Controller name="OHCI" type="OHCI"/><Controller name="EHCI" type="EHCI"/></Controllers>
            <DeviceFilters><DeviceFilter name="F" active="false" vendorId="046D" remote="0"/></DeviceFilters></USB>
          <Network><Adapter slot="0" enabled="true" MACAddress="0800270A0B0C" cable="false" type="82545EM" promiscuousModePolicy="AllowAll">
              <DisabledModes><InternalNetwork name="no"/></DisabledModes>
              <NAT><Forwarding name="ssh" proto="1" hostport="2222" guestport="22"/><Forwarding name="d" proto="0" hostip="127.0.0.1" hostport="53" guestport="53"/></NAT></Adapter>
            <Adapter slot="6" enabled="true" MACAddress="0800270A0B0D" type="virtio"><HostOnlyInterface name="vboxnet0"/></Adapter></Network>
          <UART><Port slot="1" enabled="true" IOBase="0x2f8" IRQ="3" hostMode="TCP" path="4000" server="true"/></UART>
          <AudioAdapter controller="HDA" driver="Null" enabled="true" enabledOut="true"/>
          <SharedFolders><SharedFolder name="c" hostPath="/x" writable="true" autoMount="false"/></SharedFolders>
          <Clipboard mode="Bidirectional"/><DragAndDrop mode="HostToGuest"/>
          <StorageControllers><StorageController name="S" type="AHCI" PortCount="1" useHostIOCache="false">
             <AttachedDevice nonrotational="true" type="HardDisk" port="4" device="0"><Image uuid="{592FFE91-fb8a-4514-8db0-e6828874870b}"/></AttachedDevice>
             <AttachedDevice type="DVD" port="1" device="0" tempeject="true"><HostDrive src="/dev/sr0"/></AttachedDevice></StorageController>
             <StorageController name="?" type="Marziano"/></StorageControllers></Hardware></Machine>"#;
        let n = crate::xml::leggi(x.as_bytes()).unwrap();
        let mut vm = macchina(&n);
        assert_eq!((vm.nome.as_str(), vm.tipo_so.as_str(), vm.gruppo.as_str(), vm.descrizione.as_str()), ("M", "Windows10_64", "/a/b", "due\nrighe"));
        assert_eq!(vm.uuid_hardware, "1245315a-f870-4092-a9e6-856e02c4037e");
        let s = &vm.sistema;
        assert_eq!((s.memoria_mb, s.cpu, s.cap_esecuzione, s.pae_nx, s.vt_nidificata, s.orologio_utc, s.io_apic), (1234, 3, 50, false, true, false, true));
        assert_eq!((s.firmware, s.chipset.as_str(), s.tpm.as_str(), s.paravirtualizzazione.as_str(), s.puntamento.as_str()), (Firmware::Efi, "ICH9", "2.0", "Hyper-V", "Tavoletta USB"));
        assert_eq!(s.ordine_avvio[..2], [(DispositivoAvvio::Rete, true), (DispositivoAvvio::Ottico, true)]);
        assert!(s.ordine_avvio.len() == 4 && !s.ordine_avvio[2].1);
        assert_eq!((vm.schermo.scheda, vm.schermo.memoria_video_mb, vm.schermo.monitor, vm.schermo.accelerazione_3d), (SchedaGrafica::VgaStandard, 128, 2, true));
        assert_eq!((vm.usb.abilitato, vm.usb.controller, vm.usb.filtri[0].id_produttore.as_str(), vm.usb.filtri[0].remoto.as_str()), (true, ControllerUsb::Ehci, "046d", "No"));
        let r = &vm.rete;
        assert_eq!((r.len(), r[0].connessione, r[0].modello, r[0].cavo_collegato, r[0].modalita_promiscua.as_str()), (4, Connessione::Nat, ModelloScheda::E1000Server, false, "Permetti tutto"));
        assert_eq!((r[0].inoltro_porte[0].porta_host, r[0].inoltro_porte[1].protocollo.as_str()), (2222, "UDP"));
        // la settima scheda va nel primo posto libero
        assert_eq!((r[1].connessione, r[1].nome.as_str(), r[1].mac.as_str(), r[2].abilitata), (Connessione::SoloHost, "vboxnet0", "0800270A0B0D", false));
        let p = &vm.porte_seriali[1];
        assert_eq!((p.abilitata, p.numero.as_str(), p.modalita.as_str(), p.percorso.as_str(), p.connetti_esistente), (true, "COM2", "TCP", "4000", false));
        assert_eq!((vm.audio.controller, vm.audio.driver.as_str(), vm.audio.uscita, vm.audio.ingresso), (ControllerAudio::IntelHda, "Audio Null", true, false));
        assert_eq!((vm.appunti_condivisi.as_str(), vm.trascinamento.as_str(), vm.cartelle_condivise[0].sola_lettura), ("Bidirezionale", "Da host a guest", false));
        let a = &vm.archiviazione;
        assert_eq!((a.len(), a[0].porte, a[0].dispositivi[0].ssd, a[0].dispositivi[1].live_cd), (1, 5, true, true));
        assert_eq!(a[0].dispositivi[0].supporto.as_deref(), Some("uuid:592ffe91-fb8a-4514-8db0-e6828874870b"));
        assert_eq!(a[0].dispositivi[1].supporto.as_deref(), Some("host:/dev/sr0"));
        dati_aggiuntivi(&n, &mut vm);
        assert_eq!((vm.interfaccia.aspetto.as_str(), vm.schermo.fattore_scala), ("Schermo intero", 150));
    }

    #[test]
    fn macchina_minima() {
        let vm = macchina(&crate::xml::leggi(b"<Machine name='x' OSType='Boh'/>").unwrap());
        assert_eq!((vm.rete.len(), vm.sistema.cpu, vm.archiviazione.len()), (4, 1, 0));
        assert_eq!(mac("08:00:27:aa:bb:cc").as_deref(), Some("080027AABBCC"));
        assert_eq!(mac("ciao"), None);
    }
}
