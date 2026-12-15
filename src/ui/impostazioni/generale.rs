// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Sezioni "Generale" e "Sistema".

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;

use super::campi::*;
use crate::host;
use crate::so::{self, FAMIGLIE};
use crate::ui::icone;
use crate::ui::util::tr;
use crate::vm::{DispositivoAvvio, Firmware};

const APPUNTI: [&str; 4] = ["Disabilitato", "Da host a guest", "Da guest a host", "Bidirezionale"];
const CIFRARI: [&str; 3] = ["Lascia inalterato", "AES-XTS256-PLAIN64", "AES-XTS128-PLAIN64"];

fn distribuzioni(famiglia: &str) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for t in so::CATALOGO.iter().filter(|t| t.famiglia == famiglia && !t.distribuzione.is_empty()) {
        if !v.contains(&t.distribuzione) {
            v.push(t.distribuzione);
        }
    }
    v
}

fn versioni(famiglia: &str, distribuzione: &str) -> Vec<&'static so::TipoSo> {
    so::CATALOGO
        .iter()
        .filter(|t| t.famiglia == famiglia && (distribuzione.is_empty() || t.distribuzione == distribuzione))
        .collect()
}

fn imposta_voci(d: &gtk::DropDown, voci: &[&str]) {
    d.set_model(Some(&gtk::StringList::new(voci)));
}

pub fn generale(m: &Modello) -> Sezione {
    let mut esperto: Vec<gtk::Widget> = Vec::new();

    // --- Identità ---
    let g = griglia();
    let nome = campo_testo(&m.borrow().nome);
    riga(&g, 0, "_Nome MV", &nome);
    {
        let m = m.clone();
        nome.connect_changed(move |e| m.borrow_mut().nome = e.text().trim().to_string());
    }

    let tipo = m.borrow().tipo();
    let fam = tendina_valore(&FAMIGLIE, tipo.famiglia);
    riga(&g, 1, "S_O", &fam);
    let distr = gtk::DropDown::from_strings(&[]);
    distr.set_hexpand(true);
    riga(&g, 2, "_Distribuzione SO", &distr);
    let vers = gtk::DropDown::from_strings(&[]);
    riga(&g, 3, "_Versione SO", &vers);
    for d in [&fam, &distr, &vers] {
        d.set_halign(gtk::Align::Fill);
    }
    let icona = gtk::Image::new();
    icona.set_valign(gtk::Align::Start);
    g.attach(&icona, 2, 1, 1, 2);

    // Riempie distribuzioni e versioni senza far scattare gli aggiornamenti a catena.
    let blocco = Rc::new(Cell::new(false));
    let aggiorna_versioni = {
        let (m, distr, vers, icona, blocco) = (m.clone(), distr.clone(), vers.clone(), icona.clone(), blocco.clone());
        let fam = fam.clone();
        Rc::new(move |scegli: Option<&str>| {
            let famiglia = FAMIGLIE[fam.selected() as usize];
            let ds = distribuzioni(famiglia);
            let d = ds.get(distr.selected() as usize).copied().unwrap_or("");
            let vs = versioni(famiglia, d);
            blocco.set(true);
            imposta_voci(&vers, &vs.iter().map(|t| t.descrizione).collect::<Vec<_>>());
            let i = scegli.and_then(|id| vs.iter().position(|t| t.id == id)).unwrap_or(0);
            vers.set_selected(i as u32);
            blocco.set(false);
            if let Some(t) = vs.get(i) {
                m.borrow_mut().tipo_so = t.id.to_string();
                if let Some(tx) = icone::texture(t.icona, 32) {
                    icona.set_paintable(Some(&tx));
                    icona.set_pixel_size(32);
                }
            }
        })
    };
    let aggiorna_distribuzioni = {
        let (distr, fam, blocco, av) = (distr.clone(), fam.clone(), blocco.clone(), aggiorna_versioni.clone());
        Rc::new(move |scegli_distr: Option<&str>, scegli_id: Option<&str>| {
            let famiglia = FAMIGLIE[fam.selected() as usize];
            let ds = distribuzioni(famiglia);
            blocco.set(true);
            imposta_voci(&distr, &ds);
            let i = scegli_distr.and_then(|n| ds.iter().position(|d| *d == n)).unwrap_or(0);
            distr.set_selected(i as u32);
            distr.set_sensitive(!ds.is_empty());
            blocco.set(false);
            av(scegli_id);
        })
    };
    aggiorna_distribuzioni(Some(tipo.distribuzione), Some(tipo.id));
    {
        let (ad, blocco) = (aggiorna_distribuzioni.clone(), blocco.clone());
        fam.connect_selected_notify(move |_| {
            if !blocco.get() {
                ad(None, None)
            }
        });
    }
    {
        let (av, blocco) = (aggiorna_versioni.clone(), blocco.clone());
        distr.connect_selected_notify(move |_| {
            if !blocco.get() {
                av(None)
            }
        });
    }
    {
        let (m, fam, distr, blocco, icona) = (m.clone(), fam.clone(), distr.clone(), blocco.clone(), icona.clone());
        vers.connect_selected_notify(move |v| {
            if blocco.get() {
                return;
            }
            let famiglia = FAMIGLIE[fam.selected() as usize];
            let ds = distribuzioni(famiglia);
            let d = ds.get(distr.selected() as usize).copied().unwrap_or("");
            if let Some(t) = versioni(famiglia, d).get(v.selected() as usize) {
                m.borrow_mut().tipo_so = t.id.to_string();
                if let Some(tx) = icone::texture(t.icona, 32) {
                    icona.set_paintable(Some(&tx));
                }
            }
        });
    }
    let identita = pagina(&g);

    // --- Funzionalità ---
    let g = griglia();
    let cartella = campo_testo(&m.borrow().cartella_istantanee);
    riga(&g, 0, "_Cartella istantanee", &cartella);
    {
        let m = m.clone();
        cartella.connect_changed(move |e| m.borrow_mut().cartella_istantanee = e.text().to_string());
    }
    let appunti = tendina_valore(&APPUNTI, &m.borrow().appunti_condivisi);
    riga(&g, 1, "_Appunti condivisi", &appunti);
    {
        let m = m.clone();
        appunti.connect_selected_notify(move |d| m.borrow_mut().appunti_condivisi = valore_tendina(&APPUNTI, d));
    }
    let trasc = tendina_valore(&APPUNTI, &m.borrow().trascinamento);
    riga(&g, 2, "_Trascinamento e rilascio", &trasc);
    {
        let m = m.clone();
        trasc.connect_selected_notify(move |d| m.borrow_mut().trascinamento = valore_tendina(&APPUNTI, d));
    }
    let funzionalita = pagina(&g);

    // --- Descrizione ---
    let testo = gtk::TextView::new();
    testo.set_wrap_mode(gtk::WrapMode::WordChar);
    testo.buffer().set_text(&m.borrow().descrizione);
    {
        let m = m.clone();
        testo.buffer().connect_changed(move |b| {
            m.borrow_mut().descrizione = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
        });
    }
    let scorri = gtk::ScrolledWindow::new();
    scorri.set_child(Some(&testo));
    scorri.set_min_content_height(140);
    scorri.set_margin_top(8);
    scorri.set_margin_bottom(8);
    scorri.set_margin_start(10);
    scorri.set_margin_end(10);
    scorri.add_css_class("riquadro");
    let descrizione = pagina(&scorri);

    // --- Cifratura del disco ---
    let g = griglia();
    let cifra = casella("C_ifra dischi", m.borrow().cifra_dischi);
    g.attach(&cifra, 0, 0, 2, 1);
    let cifrario = tendina_valore(&CIFRARI, &m.borrow().cifrario);
    let l1 = riga(&g, 1, "Cifrario per la crittografia del disco", &cifrario);
    let pw1 = gtk::PasswordEntry::new();
    pw1.set_show_peek_icon(true);
    let l2 = riga(&g, 2, "Digita la nuova password di cifratura", &pw1);
    let pw2 = gtk::PasswordEntry::new();
    pw2.set_show_peek_icon(true);
    let l3 = riga(&g, 3, "Conferma nuova password di cifratura", &pw2);
    g.attach(
        &nota("La cifratura si applica ai dischi in formato QCOW2 (LUKS) quando la VM viene salvata."),
        1,
        4,
        1,
        1,
    );
    let dipendenti: Vec<gtk::Widget> =
        vec![cifrario.clone().upcast(), pw1.upcast(), pw2.upcast(), l1.upcast(), l2.upcast(), l3.upcast()];
    let aggiorna = {
        let d = dipendenti.clone();
        move |on: bool| d.iter().for_each(|w| w.set_sensitive(on))
    };
    aggiorna(m.borrow().cifra_dischi);
    {
        let m = m.clone();
        cifra.connect_toggled(move |c| {
            m.borrow_mut().cifra_dischi = c.is_active();
            aggiorna(c.is_active());
        });
    }
    {
        let m = m.clone();
        cifrario.connect_selected_notify(move |d| m.borrow_mut().cifrario = valore_tendina(&CIFRARI, d));
    }
    let cifratura = pagina(&g);
    esperto.push(cifratura.clone());

    let n = schede(&[
        ("_Identità", identita),
        ("_Funzionalità", funzionalita),
        ("D_escrizione", descrizione),
        ("Cifr_atura del disco", cifratura),
    ]);
    Sezione { id: "generale", titolo: "Generale", icona: "sez-generale", corpo: gruppo("Generale", &n).upcast(), esperto, solo_esperto: false }
}

/// Elenco "Ordine dispositivi di avvio" con caselle e frecce su/giù.
fn ordine_avvio(m: &Modello) -> gtk::Box {
    let contenitore = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let lista = gtk::ListBox::new();
    lista.add_css_class("lista-avvio");
    lista.set_selection_mode(gtk::SelectionMode::Single);
    let colonna = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let su = gtk::Button::new();
    su.set_child(Some(&icone::immagine("su", 14)));
    su.set_tooltip_text(Some(&tr("Sposta in su")));
    let giu = gtk::Button::new();
    giu.set_child(Some(&icone::immagine("giu", 14)));
    giu.set_tooltip_text(Some(&tr("Sposta in giù")));
    for b in [&su, &giu] {
        b.add_css_class("flat");
        colonna.append(b);
    }
    contenitore.append(&lista);
    contenitore.append(&colonna);

    let riempi: Rc<dyn Fn(Option<usize>)> = {
        let (m, lista) = (m.clone(), lista.clone());
        Rc::new(move |sel: Option<usize>| {
            while let Some(r) = lista.row_at_index(0) {
                lista.remove(&r);
            }
            let ordine = m.borrow().sistema.ordine_avvio.clone();
            for (i, (disp, attivo)) in ordine.iter().enumerate() {
                let h = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                let c = gtk::CheckButton::new();
                c.set_active(*attivo);
                {
                    let m = m.clone();
                    c.connect_toggled(move |c| {
                        if let Some(v) = m.borrow_mut().sistema.ordine_avvio.get_mut(i) {
                            v.1 = c.is_active();
                        }
                    });
                }
                h.append(&c);
                let ic = match disp {
                    DispositivoAvvio::Floppy => "floppy",
                    DispositivoAvvio::Ottico => "cd",
                    DispositivoAvvio::DiscoFisso => "disco",
                    DispositivoAvvio::Rete => "sez-rete",
                };
                h.append(&icone::immagine(ic, 18));
                h.append(&gtk::Label::new(Some(&tr(disp.etichetta()))));
                lista.append(&h);
            }
            if let Some(i) = sel {
                lista.select_row(lista.row_at_index(i as i32).as_ref());
            }
        })
    };
    riempi(None);
    let sposta = |delta: i32| {
        let (m, lista, riempi) = (m.clone(), lista.clone(), riempi.clone());
        move |_: &gtk::Button| {
            let Some(r) = lista.selected_row() else { return };
            let i = r.index();
            let j = i + delta;
            let n = m.borrow().sistema.ordine_avvio.len() as i32;
            if j < 0 || j >= n {
                return;
            }
            m.borrow_mut().sistema.ordine_avvio.swap(i as usize, j as usize);
            riempi(Some(j as usize));
        }
    };
    su.connect_clicked(sposta(-1));
    giu.connect_clicked(sposta(1));
    contenitore
}

const CHIPSET: [&str; 2] = ["PIIX3", "ICH9"];
const TPM: [&str; 3] = ["Nessuno", "1.2", "2.0"];
const PUNTAMENTO: [&str; 4] = ["Mouse PS/2", "Tavoletta USB", "Tavoletta USB multitocco", "TouchScreen e TouchPad Multi-Touch USB"];
const PARAVIRT: [&str; 6] = ["Nessuna", "Predefinita", "Vecchia generazione", "Minimale", "Hyper-V", "KVM"];

pub fn sistema(m: &Modello) -> Sezione {
    let mut esperto: Vec<gtk::Widget> = Vec::new();
    let ram = host::ram_mb() as f64;
    let ncpu = host::cpu() as f64;

    // --- Scheda madre ---
    let g = griglia();
    let (mem, adj) = cursore(
        4.0,
        ram,
        m.borrow().sistema.memoria_mb as f64,
        "MB",
        "4 MB",
        &format!("{} MB", ram as u32),
        Some(Soglie { verde_fino: ram * 0.5, arancio_fino: ram * 0.8 }),
    );
    riga(&g, 0, "_Memoria di base", &mem);
    {
        let m = m.clone();
        adj.connect_value_changed(move |a| m.borrow_mut().sistema.memoria_mb = a.value() as u32);
    }
    let ordine = ordine_avvio(m);
    ordine.set_halign(gtk::Align::Start);
    let l = riga(&g, 1, "Ordine dispositivi di avvio (solo _BIOS)", &ordine);
    l.set_valign(gtk::Align::Start);

    let s = m.borrow().sistema.clone();
    let chipset = tendina_valore(&CHIPSET, &s.chipset);
    let lc = riga(&g, 2, "_Chipset", &chipset);
    {
        let m = m.clone();
        chipset.connect_selected_notify(move |d| m.borrow_mut().sistema.chipset = valore_tendina(&CHIPSET, d));
    }
    let tpm = tendina_valore(&TPM, &s.tpm);
    riga(&g, 3, "Versione _TPM", &tpm);
    {
        let m = m.clone();
        tpm.connect_selected_notify(move |d| m.borrow_mut().sistema.tpm = valore_tendina(&TPM, d));
    }
    let punt = tendina_valore(&PUNTAMENTO, &s.puntamento);
    let lp = riga(&g, 4, "Dispositivo di _puntamento", &punt);
    {
        let m = m.clone();
        punt.connect_selected_notify(move |d| m.borrow_mut().sistema.puntamento = valore_tendina(&PUNTAMENTO, d));
    }
    esperto.extend([chipset.clone().upcast(), lc.upcast(), punt.clone().upcast(), lp.upcast()]);

    riga_titolo(&g, 5, "Funzionalità");
    let ioapic = casella("_I/O APIC", s.io_apic);
    g.attach(&ioapic, 1, 5, 1, 1);
    esperto.push(ioapic.clone().upcast());
    let utc = casella("Orologio hardware in _UTC", s.orologio_utc);
    g.attach(&utc, 1, 6, 1, 1);
    let uefi = casella("U_EFI", s.firmware == Firmware::Efi);
    g.attach(&uefi, 1, 7, 1, 1);
    let sb = casella("_Secure Boot", s.secure_boot);
    sb.set_sensitive(s.firmware == Firmware::Efi);
    g.attach(&sb, 1, 8, 1, 1);
    let ripristina = gtk::Button::with_mnemonic(&tr("_Ripristina chiavi Secure Boot"));
    ripristina.set_halign(gtk::Align::Start);
    ripristina.set_sensitive(false);
    g.attach(&ripristina, 1, 9, 1, 1);
    {
        let m = m.clone();
        ioapic.connect_toggled(move |c| m.borrow_mut().sistema.io_apic = c.is_active());
    }
    {
        let m = m.clone();
        utc.connect_toggled(move |c| m.borrow_mut().sistema.orologio_utc = c.is_active());
    }
    {
        let (m, sb) = (m.clone(), sb.clone());
        uefi.connect_toggled(move |c| {
            m.borrow_mut().sistema.firmware = if c.is_active() { Firmware::Efi } else { Firmware::Bios };
            sb.set_sensitive(c.is_active());
            if !c.is_active() {
                sb.set_active(false);
            }
        });
    }
    {
        let m = m.clone();
        sb.connect_toggled(move |c| m.borrow_mut().sistema.secure_boot = c.is_active());
    }
    let scheda_madre = pagina(&g);

    // --- Processore ---
    let g = griglia();
    let (cpu, adj) = cursore(
        1.0,
        ncpu,
        s.cpu as f64,
        "",
        "1 CPU",
        &format!("{} CPU", ncpu as u32),
        Some(Soglie { verde_fino: (ncpu / 2.0).max(1.0), arancio_fino: ncpu * 0.85 }),
    );
    riga(&g, 0, "_Numero di CPU", &cpu);
    {
        let m = m.clone();
        adj.connect_value_changed(move |a| m.borrow_mut().sistema.cpu = a.value() as u32);
    }
    let (cap, adj) = cursore(1.0, 100.0, s.cap_esecuzione as f64, "%", "1%", "100%", Some(Soglie { verde_fino: 100.0, arancio_fino: 100.0 }));
    let lcap = riga(&g, 1, "_Cap di elaborazione", &cap);
    esperto.extend([cap.clone().upcast(), lcap.upcast()]);
    {
        let m = m.clone();
        adj.connect_value_changed(move |a| m.borrow_mut().sistema.cap_esecuzione = a.value() as u32);
    }
    riga_titolo(&g, 2, "Funzionalità");
    let pae = casella("Abilita PA_E/NX", s.pae_nx);
    g.attach(&pae, 1, 2, 1, 1);
    let nid = casella("Abilita VT-x/AMD-V _nidificate", s.vt_nidificata);
    g.attach(&nid, 1, 3, 1, 1);
    {
        let m = m.clone();
        pae.connect_toggled(move |c| m.borrow_mut().sistema.pae_nx = c.is_active());
    }
    {
        let m = m.clone();
        nid.connect_toggled(move |c| m.borrow_mut().sistema.vt_nidificata = c.is_active());
    }
    let processore = pagina(&g);

    // --- Accelerazione ---
    let g = griglia();
    let pv = tendina_valore(&PARAVIRT, &s.paravirtualizzazione);
    riga(&g, 0, "_Interfaccia di paravirtualizzazione", &pv);
    {
        let m = m.clone();
        pv.connect_selected_notify(move |d| m.borrow_mut().sistema.paravirtualizzazione = valore_tendina(&PARAVIRT, d));
    }
    riga_titolo(&g, 1, "Virtualizzazione hardware");
    let pag = casella("Abilita _paginazione nidificata", s.paginazione_nidificata);
    g.attach(&pag, 1, 1, 1, 1);
    {
        let m = m.clone();
        pag.connect_toggled(move |c| m.borrow_mut().sistema.paginazione_nidificata = c.is_active());
    }
    use crate::vm::Acceleratore as A;
    let motori: [(&str, A); 4] = [
        ("Automatico (consigliato)", A::Automatico),
        ("KVM (Linux)", A::Kvm),
        ("WHPX (Windows Hypervisor Platform)", A::Whpx),
        ("Emulazione software (TCG, lenta)", A::Tcg),
    ];
    let etichette: Vec<&str> = motori.iter().map(|(t, _)| *t).collect();
    let motore = tendina(&etichette, motori.iter().position(|(_, a)| *a == s.acceleratore));
    riga(&g, 2, "_Motore di virtualizzazione", &motore);
    {
        let m = m.clone();
        motore.connect_selected_notify(move |d| {
            if let Some((_, a)) = motori.get(d.selected() as usize) {
                m.borrow_mut().sistema.acceleratore = *a;
            }
        });
    }
    let accelerazione = pagina(&g);
    esperto.push(accelerazione.clone());

    let n = schede(&[("Scheda _madre", scheda_madre), ("_Processore", processore), ("Acce_lerazione", accelerazione)]);
    Sezione { id: "sistema", titolo: "Sistema", icona: "sez-sistema", corpo: gruppo("Sistema", &n).upcast(), esperto, solo_esperto: false }
}
