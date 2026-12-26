// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21

//! Strumento Rete, come il «Gestore di rete» di VirtualBox 7.2: schede «Rete
//! solo-host», «Reti con NAT» e «Reti Cloud», elenco in alto e, con Proprietà,
//! i dettagli della rete selezionata in basso (Ripristina / Applica).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use super::impostazioni::campi::{casella, griglia, riga, schede};
use super::inoltro::{errore, Tabella};
use super::util::{etichetta, proteggi_campo, tr};
use crate::config::Globale;
use crate::rete::Tipo;
use crate::reti::{nome_libero, ReteNat, ReteSoloHost};
use crate::rete_host::interfaccia_solo_host;

/// Chi custodisce la configurazione (il gestore).
pub trait Custode {
    fn leggi(&self) -> Globale;
    /// Cambia la configurazione e la salva.
    fn cambia(&self, f: &mut dyn FnMut(&mut Globale)) -> Result<(), String>;
    fn finestra(&self) -> gtk::Window;
    /// È cambiato ciò che si può fare: (Crea, Rimuovi).
    fn azioni(&self, crea: bool, rimuovi: bool);
}

const COLONNE: [&str; 4] = ["Nome", "Prefisso IPv4", "Prefisso IPv6", "Server DHCP"];

/// Elenco con intestazioni cliccabili (ordinano, come in VirtualBox).
struct Elenco {
    radice: gtk::Box,
    lista: gtk::ListBox,
    /// Nomi nell'ordine mostrato.
    nomi: RefCell<Vec<String>>,
    ordine: Cell<(usize, bool)>,
    frecce: Vec<gtk::Label>,
}

fn cella(testo: &str, colonna: usize) -> gtk::Label {
    let l = etichetta(testo);
    l.set_xalign(0.0);
    l.set_hexpand(colonna == 0);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if colonna > 0 {
        l.set_width_request([0, 130, 190, 110][colonna]);
    }
    l
}

impl Elenco {
    fn nuovo(poi: Rc<dyn Fn()>) -> Rc<Elenco> {
        let radice = gtk::Box::new(gtk::Orientation::Vertical, 0);
        radice.add_css_class("elenco-reti");
        radice.add_css_class("riquadro");
        for f in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
            f(radice.upcast_ref(), 10);
        }
        let testa = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        testa.add_css_class("testa");
        let mut frecce = Vec::new();
        let mut pulsanti = Vec::new();
        for (c, t) in COLONNE.iter().enumerate() {
            let b = gtk::Button::new();
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let l = etichetta(&tr(t));
            l.set_hexpand(true);
            l.set_xalign(0.0);
            let f = etichetta("");
            h.append(&l);
            h.append(&f);
            b.set_child(Some(&h));
            b.set_hexpand(c == 0);
            if c > 0 {
                b.set_width_request([0, 130, 190, 110][c]);
            }
            frecce.push(f);
            testa.append(&b);
            pulsanti.push(b);
        }
        radice.append(&testa);
        let lista = gtk::ListBox::new();
        let scorri = gtk::ScrolledWindow::new();
        scorri.set_vexpand(true);
        scorri.set_child(Some(&lista));
        radice.append(&scorri);
        let e = Rc::new(Elenco { radice, lista, nomi: RefCell::default(), ordine: Cell::new((0, true)), frecce });
        for (c, b) in pulsanti.into_iter().enumerate() {
            let (e, poi) = (Rc::downgrade(&e), poi.clone());
            b.connect_clicked(move |_| {
                if let Some(e) = e.upgrade() {
                    let (prima, crescente) = e.ordine.get();
                    e.ordine.set((c, prima != c || !crescente));
                    poi();
                }
            });
        }
        e
    }

    fn riempi(&self, mut voci: Vec<[String; 4]>, scelto: Option<&str>) {
        let (c, crescente) = self.ordine.get();
        voci.sort_by(|a, b| if crescente { a[c].cmp(&b[c]) } else { b[c].cmp(&a[c]) });
        for (i, f) in self.frecce.iter().enumerate() {
            f.set_text(if i != c { "" } else if crescente { "▾" } else { "▴" });
        }
        while let Some(r) = self.lista.first_child() {
            self.lista.remove(&r);
        }
        *self.nomi.borrow_mut() = voci.iter().map(|v| v[0].clone()).collect();
        for v in &voci {
            let h = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            v.iter().enumerate().for_each(|(c, t)| h.append(&cella(t, c)));
            let r = gtk::ListBoxRow::new();
            r.set_child(Some(&h));
            self.lista.append(&r);
        }
        let i = scelto.and_then(|s| self.nomi.borrow().iter().position(|n| n == s)).unwrap_or(0);
        self.lista.select_row(self.lista.row_at_index(i as i32).as_ref());
    }

    fn scelto(&self) -> Option<String> {
        let i = self.lista.selected_row()?.index() as usize;
        self.nomi.borrow().get(i).cloned()
    }
}

/// Campo di testo in cui Ctrl+A, Ctrl+C… restano dell'utente e non del menu.
fn campo(testo: &str) -> gtk::Entry {
    let e = super::impostazioni::campi::campo_testo(testo);
    proteggi_campo(&e);
    e
}

/// Ripristina e Applica, in basso a destra.
struct Pulsanti {
    radice: gtk::Box,
    ripristina: gtk::Button,
    applica: gtk::Button,
}

impl Pulsanti {
    fn nuovi() -> Pulsanti {
        let radice = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        radice.set_halign(gtk::Align::End);
        radice.set_margin_end(10);
        radice.set_margin_bottom(8);
        let ripristina = gtk::Button::with_label(&tr("Ripristina"));
        ripristina.set_tooltip_text(Some(&tr("Ripristina le modifiche ai dettagli della rete attuale")));
        let applica = gtk::Button::with_label(&tr("Applica"));
        applica.set_tooltip_text(Some(&tr("Applica le modifiche ai dettagli della rete attuale")));
        radice.append(&ripristina);
        radice.append(&applica);
        Pulsanti { radice, ripristina, applica }
    }

    fn attivi(&self, si: bool) {
        self.ripristina.set_sensitive(si);
        self.applica.set_sensitive(si);
    }
}

struct Nat {
    corpo: gtk::Box,
    nome: gtk::Entry,
    ipv4: gtk::Entry,
    dhcp: gtk::CheckButton,
    ipv6: gtk::CheckButton,
    prefisso6: gtk::Entry,
    rotta6: gtk::CheckButton,
    tab4: Tabella,
    tab6: Tabella,
    pulsanti: Pulsanti,
}

struct SoloHost {
    corpo: gtk::Box,
    automatica: gtk::CheckButton,
    manuale: gtk::CheckButton,
    /// IPv4, maschera, IPv6, lunghezza.
    scheda: [gtk::Entry; 4],
    dhcp: gtk::CheckButton,
    /// Server, maschera, da, a.
    server: [gtk::Entry; 4],
    pulsanti: Pulsanti,
}

pub struct Strumento {
    pub radice: gtk::Paned,
    custode: Rc<dyn Custode>,
    quaderno: gtk::Notebook,
    solo_host: Rc<Elenco>,
    reti_nat: Rc<Elenco>,
    nat: Nat,
    host: SoloHost,
    /// I campi si stanno riempiendo: non sono modifiche dell'utente.
    riempiendo: Cell<bool>,
}

fn pannello(figlio: &impl IsA<gtk::Widget>, pulsanti: &Pulsanti) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    figlio.set_vexpand(true);
    b.append(figlio);
    b.append(&pulsanti.radice);
    b
}

impl Strumento {
    pub fn nuovo(custode: Rc<dyn Custode>) -> Rc<Strumento> {
        Rc::new_cyclic(|debole: &std::rc::Weak<Strumento>| {
            let con = |f: fn(&Strumento)| -> Rc<dyn Fn()> {
                let d = debole.clone();
                Rc::new(move || {
                    if let Some(s) = d.upgrade() {
                        f(&s);
                    }
                })
            };
            let ricarica = con(|s| s.ricarica(None));
            let cambiato = con(|s| s.cambiato());
            let (solo_host, reti_nat) = (Elenco::nuovo(ricarica.clone()), Elenco::nuovo(ricarica));
            for e in [&solo_host, &reti_nat] {
                let f = con(|s| s.mostra());
                e.lista.connect_row_selected(move |_, _| f());
                // doppio clic: apre i dettagli
                let d = debole.clone();
                e.lista.set_activate_on_single_click(false);
                e.lista.connect_row_activated(move |_, _| {
                    if let Some(s) = d.upgrade() {
                        let _ = s.custode.finestra().activate_action("win.rete-proprieta", None);
                    }
                });
            }

            // ---- rete con NAT
            let g = griglia();
            let nome = campo("");
            riga(&g, 0, "_Nome", &nome);
            let ipv4 = campo("");
            riga(&g, 1, "Prefisso IPv_4", &ipv4);
            let dhcp = casella("Abilita _DHCP", true);
            g.attach(&dhcp, 1, 2, 1, 1);
            let ipv6 = casella("A_bilita IPv6", false);
            g.attach(&ipv6, 0, 3, 2, 1);
            let prefisso6 = campo("");
            riga(&g, 4, "Prefisso IPv_6", &prefisso6);
            let rotta6 = casella("Pubblica la _rotta predefinita IPv6", false);
            g.attach(&rotta6, 1, 5, 1, 1);
            let tabella = || {
                let t = Tabella::nuova(Default::default(), cambiato.clone());
                t.radice.set_margin_top(6);
                t.radice.set_margin_start(6);
                t
            };
            let (tab4, tab6) = (tabella(), tabella());
            let porte = schede(&[("IPv_4", tab4.radice.clone().upcast()), ("IPv_6", tab6.radice.clone().upcast())]);
            let pulsanti = Pulsanti::nuovi();
            let q = schede(&[("Opzioni _generali", g.upcast()), ("Inoltro delle _porte", porte.upcast())]);
            let nat = Nat { corpo: pannello(&q, &pulsanti), nome, ipv4, dhcp, ipv6, prefisso6, rotta6, tab4, tab6, pulsanti };

            // ---- rete solo host
            let g = griglia();
            let automatica = casella("Configura sched_a automaticamente", true);
            let manuale = casella("Configura scheda _manualmente", false);
            manuale.set_group(Some(&automatica));
            g.attach(&automatica, 0, 0, 2, 1);
            g.attach(&manuale, 0, 1, 2, 1);
            let scheda = [(), (), (), ()].map(|_| campo(""));
            for (i, t) in ["Indirizzo _IPv4", "_Maschera di rete IPv4", "Indirizzo I_Pv6", "_Lunghezza prefisso IPv6"].iter().enumerate() {
                riga(&g, i as i32 + 2, t, &scheda[i]);
            }
            let g2 = griglia();
            let attivo = casella("Abilita s_erver", true);
            g2.attach(&attivo, 0, 0, 2, 1);
            let server = [(), (), (), ()].map(|_| campo(""));
            for (i, t) in ["Indi_rizzo del server", "_Maschera del server", "Indirizzo _limite inferiore", "Indirizzo limite s_uperiore"].iter().enumerate() {
                riga(&g2, i as i32 + 1, t, &server[i]);
            }
            let pulsanti = Pulsanti::nuovi();
            let q = schede(&[("Sched_a", g.upcast()), ("Server _DHCP", g2.upcast())]);
            let host = SoloHost { corpo: pannello(&q, &pulsanti), automatica, manuale, scheda, dhcp: attivo, server, pulsanti };

            for e in [&nat.nome, &nat.ipv4, &nat.prefisso6].into_iter().chain(&host.scheda).chain(&host.server) {
                let f = cambiato.clone();
                e.connect_changed(move |_| f());
            }
            for c in [&nat.dhcp, &nat.ipv6, &nat.rotta6, &host.automatica, &host.dhcp] {
                let f = cambiato.clone();
                c.connect_toggled(move |_| f());
            }
            for p in [&nat.pulsanti, &host.pulsanti] {
                let f = con(|s| s.mostra());
                p.ripristina.connect_clicked(move |_| f());
                let f = con(|s| s.applica());
                p.applica.connect_clicked(move |_| f());
            }

            // ---- schede e pannello
            let quaderno = gtk::Notebook::new();
            quaderno.add_css_class("schede-impostazioni");
            let cloud = Elenco::nuovo(Rc::new(|| {}));
            for (t, e) in [("Rete solo-host", &solo_host), ("Reti con NAT", &reti_nat), ("Reti Cloud", &cloud)] {
                quaderno.append_page(&e.radice, Some(&etichetta(&tr(t))));
            }
            let f = con(|s| s.mostra());
            quaderno.connect_switch_page(move |_, _, _| {
                // la pagina attuale cambia solo dopo questo segnale
                let f = f.clone();
                glib::idle_add_local_once(move || f());
            });
            let sotto = gtk::Box::new(gtk::Orientation::Vertical, 0);
            sotto.append(&nat.corpo);
            sotto.append(&host.corpo);
            sotto.set_visible(false);
            let radice = gtk::Paned::new(gtk::Orientation::Vertical);
            radice.set_vexpand(true);
            radice.add_css_class("strumento-rete");
            // quella stretta copre, senza vedersi, i primi pixel delle schede sotto
            radice.set_wide_handle(true);
            radice.set_start_child(Some(&quaderno));
            radice.set_end_child(Some(&sotto));
            radice.set_resize_end_child(false);
            radice.set_shrink_end_child(false);
            Strumento { radice, custode, quaderno, solo_host, reti_nat, nat, host, riempiendo: Cell::new(false) }
        })
    }

    pub fn proprieta(&self, si: bool) {
        if let Some(w) = self.radice.end_child() {
            w.set_visible(si);
        }
    }

    fn pagina(&self) -> u32 {
        self.quaderno.current_page().unwrap_or(0)
    }

    fn elenco(&self) -> Option<&Elenco> {
        match self.pagina() {
            0 => Some(&self.solo_host),
            1 => Some(&self.reti_nat),
            _ => None,
        }
    }

    /// Rilegge gli elenchi; `scelta` è la rete da selezionare.
    pub fn ricarica(&self, scelta: Option<&str>) {
        let g = self.custode.leggi();
        let dhcp = |si: bool| tr(if si { "Abilitato" } else { "Disabilitato" });
        let prima = [self.solo_host.scelto(), self.reti_nat.scelto()];
        self.riempiendo.set(true);
        let voci = g.reti_solo_host.iter().map(|r| [r.nome.clone(), r.prefisso4(), if r.automatica { String::new() } else { r.prefisso6() }, dhcp(r.dhcp)]).collect();
        self.solo_host.riempi(voci, scelta.or(prima[0].as_deref()));
        let voci = g.reti_nat.iter().map(|r| [r.nome.clone(), r.ipv4.clone(), r.prefisso6.clone(), dhcp(r.dhcp)]).collect();
        self.reti_nat.riempi(voci, scelta.or(prima[1].as_deref()));
        self.riempiendo.set(false);
        self.mostra();
    }

    /// Riempie i dettagli con la rete selezionata.
    fn mostra(&self) {
        if self.riempiendo.get() {
            return;
        }
        let g = self.custode.leggi();
        let scelta = self.elenco().and_then(|e| e.scelto());
        self.custode.azioni(self.elenco().is_some(), scelta.is_some());
        self.riempiendo.set(true);
        let pagina = self.pagina();
        self.host.corpo.set_visible(pagina == 0);
        self.nat.corpo.set_visible(pagina == 1);
        if pagina == 0 {
            let r = scelta.as_deref().and_then(|n| g.reti_solo_host.iter().find(|r| r.nome == n));
            self.scrivi_host(r);
        } else if pagina == 1 {
            let r = scelta.as_deref().and_then(|n| g.rete_nat(n));
            self.scrivi_nat(r);
        }
        self.riempiendo.set(false);
        self.nat.pulsanti.attivi(false);
        self.host.pulsanti.attivi(false);
    }

    fn scrivi_nat(&self, rete: Option<&ReteNat>) {
        let n = &self.nat;
        n.corpo.first_child().inspect(|w| w.set_sensitive(rete.is_some()));
        let r = rete.cloned().unwrap_or_else(|| ReteNat { nome: String::new(), ipv4: String::new(), dhcp: false, ..Default::default() });
        n.nome.set_text(&r.nome);
        n.ipv4.set_text(&r.ipv4);
        n.dhcp.set_active(r.dhcp);
        n.ipv6.set_active(r.ipv6);
        n.prefisso6.set_text(&r.prefisso6);
        n.rotta6.set_active(r.rotta6);
        n.tab4.imposta(&r.inoltro4);
        n.tab6.imposta(&r.inoltro6);
        n.prefisso6.set_sensitive(r.ipv6);
        n.rotta6.set_sensitive(r.ipv6);
    }

    fn scrivi_host(&self, rete: Option<&ReteSoloHost>) {
        let h = &self.host;
        h.corpo.first_child().inspect(|w| w.set_sensitive(rete.is_some()));
        let r = rete.cloned().unwrap_or_default();
        let vuoto = rete.is_none();
        if r.automatica { h.automatica.set_active(true) } else { h.manuale.set_active(true) }
        let lunghezza = if r.ip6.is_empty() { String::new() } else { r.lunghezza6.to_string() };
        for (e, t) in h.scheda.iter().zip([&r.ip, &r.maschera, &r.ip6, &lunghezza]) {
            e.set_text(if vuoto { "" } else { t });
            e.set_sensitive(!r.automatica);
        }
        h.dhcp.set_active(r.dhcp && !vuoto);
        for (e, t) in h.server.iter().zip([&r.dhcp_ip, &r.dhcp_maschera, &r.dhcp_da, &r.dhcp_a]) {
            e.set_text(if vuoto { "" } else { t });
            e.set_sensitive(r.dhcp && !r.automatica);
        }
    }

    fn leggi_nat(&self) -> ReteNat {
        let n = &self.nat;
        let t = |e: &gtk::Entry| e.text().trim().to_string();
        ReteNat {
            nome: t(&n.nome),
            ipv4: t(&n.ipv4),
            dhcp: n.dhcp.is_active(),
            ipv6: n.ipv6.is_active(),
            prefisso6: t(&n.prefisso6),
            rotta6: n.rotta6.is_active(),
            inoltro4: n.tab4.regole.borrow().clone(),
            inoltro6: n.tab6.regole.borrow().clone(),
        }
    }

    fn leggi_host(&self, nome: &str) -> ReteSoloHost {
        let h = &self.host;
        let t = |e: &gtk::Entry| e.text().trim().to_string();
        ReteSoloHost {
            nome: nome.into(),
            automatica: h.automatica.is_active(),
            ip: t(&h.scheda[0]),
            maschera: t(&h.scheda[1]),
            ip6: t(&h.scheda[2]),
            lunghezza6: match t(&h.scheda[3]) {
                x if x.is_empty() => 64,
                x => x.parse().unwrap_or(0),
            },
            dhcp: h.dhcp.is_active(),
            dhcp_ip: t(&h.server[0]),
            dhcp_maschera: t(&h.server[1]),
            dhcp_da: t(&h.server[2]),
            dhcp_a: t(&h.server[3]),
        }
    }

    /// L'utente ha toccato un campo.
    fn cambiato(&self) {
        if self.riempiendo.replace(true) {
            return;
        }
        let g = self.custode.leggi();
        let scelta = self.elenco().and_then(|e| e.scelto());
        if self.pagina() == 1 {
            let n = &self.nat;
            let sei = n.ipv6.is_active();
            n.prefisso6.set_sensitive(sei);
            n.rotta6.set_sensitive(sei);
            if sei && n.prefisso6.text().is_empty() && !n.prefisso6.has_focus() {
                n.prefisso6.set_text(&self.leggi_nat().prefisso6_predefinito());
            }
            let diversa = scelta.is_some_and(|s| g.rete_nat(&s) != Some(&self.leggi_nat()));
            n.pulsanti.attivi(diversa);
        } else if let Some(s) = scelta {
            let h = &self.host;
            let (automatica, dhcp) = (h.automatica.is_active(), h.dhcp.is_active());
            h.scheda.iter().for_each(|e| e.set_sensitive(!automatica));
            h.server.iter().for_each(|e| e.set_sensitive(dhcp && !automatica));
            let r = self.leggi_host(&s);
            let salvata = g.reti_solo_host.iter().find(|x| x.nome == s).cloned();
            h.pulsanti.attivi(salvata != Some(r));
        }
        self.riempiendo.set(false);
    }

    fn salva(&self, f: &mut dyn FnMut(&mut Globale)) -> bool {
        match self.custode.cambia(f) {
            Ok(()) => true,
            Err(e) => {
                errore(Some(&self.custode.finestra()), &e);
                false
            }
        }
    }

    fn applica(&self) {
        let finestra = self.custode.finestra();
        let Some(scelta) = self.elenco().and_then(|e| e.scelto()) else { return };
        let (tipo, nome) = if self.pagina() == 1 {
            let r = self.leggi_nat();
            let doppio = r.nome != scelta && self.custode.leggi().rete_nat(&r.nome).is_some();
            if let Err(e) = if doppio { Err(format!("Esiste già una rete con NAT di nome {}.", r.nome)) } else { r.controlla() } {
                return errore(Some(&finestra), &e);
            }
            if !self.salva(&mut |g| g.reti_nat.iter_mut().filter(|x| x.nome == scelta).for_each(|x| *x = r.clone())) {
                return;
            }
            (Tipo::Nat, r.nome)
        } else {
            let mut r = self.leggi_host(&scelta);
            if r.automatica {
                // gli indirizzi li sceglie Bisarca
                let nuova = ReteSoloHost::nuova(interfaccia_solo_host(&scelta)["bisarca".len()..].parse().unwrap_or(0));
                r = ReteSoloHost { nome: r.nome, dhcp: r.dhcp, ..nuova };
            }
            if let Err(e) = r.controlla() {
                return errore(Some(&finestra), &e);
            }
            if !self.salva(&mut |g| g.reti_solo_host.iter_mut().filter(|x| x.nome == scelta).for_each(|x| *x = r.clone())) {
                return;
            }
            (Tipo::SoloHost, r.nome)
        };
        self.ricarica(Some(&nome));
        // se delle macchine la stanno usando, la modifica vale subito
        glib::spawn_future_local(async move {
            let n = nome.clone();
            // lo switch di una solo host si chiama col nome scritto nella macchina
            let problemi = gtk::gio::spawn_blocking(move || crate::rete::ricarica(tipo, &n)).await.unwrap_or_default();
            if !problemi.is_empty() {
                errore(Some(&finestra), &format!("Rete «{nome}»:\n{}", problemi.join("\n")));
            }
        });
    }

    pub fn crea(&self) {
        let g = self.custode.leggi();
        let nome = match self.pagina() {
            0 => {
                let usate: Vec<String> = g.reti_solo_host.iter().map(|r| interfaccia_solo_host(&r.nome)).collect();
                let Some(n) = (0..100u8).find(|n| !usate.contains(&format!("bisarca{n}"))) else { return };
                let r = ReteSoloHost::nuova(n);
                if !self.salva(&mut |g| g.reti_solo_host.push(r.clone())) {
                    return;
                }
                r.nome
            }
            1 => {
                let usati: Vec<String> = g.reti_nat.iter().map(|r| r.nome.clone()).collect();
                let r = ReteNat { nome: nome_libero("NatNetwork", &usati), ..Default::default() };
                if !self.salva(&mut |g| g.reti_nat.push(r.clone())) {
                    return;
                }
                r.nome
            }
            _ => return,
        };
        self.ricarica(Some(&nome));
    }

    pub fn rimuovi(self: &Rc<Self>) {
        let Some(nome) = self.elenco().and_then(|e| e.scelto()) else { return };
        let nat = self.pagina() == 1;
        let n = glib::markup_escape_text(&nome);
        let testo = if nat {
            format!("Vuoi rimuovere la rete con NAT <b>{n}</b>?\n\nSe la rete è utilizzata da una o più schede di rete delle macchine virtuali, tali schede useranno gli indirizzi predefiniti fino a quando non correggi le loro impostazioni, scegliendo un nome di rete diverso o un tipo di scheda diverso.")
        } else {
            format!("Vuoi rimuovere la rete solo host <b>{n}</b>?\n\nSe questa rete è utilizzata da una o più schede di rete di macchine virtuali, queste schede useranno gli indirizzi predefiniti fino a quando non correggi le loro impostazioni scegliendo un nome di rete diverso o un tipo di collegamento della scheda diverso.")
        };
        let d = gtk::MessageDialog::new(Some(&self.custode.finestra()), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, "");
        d.set_title(Some("Bisarca VM"));
        d.set_markup(&testo);
        d.add_button(&tr("Annulla"), gtk::ResponseType::Cancel);
        d.add_button(&tr("Rimuovi"), gtk::ResponseType::Accept);
        let s = self.clone();
        d.connect_response(move |d, r| {
            if r == gtk::ResponseType::Accept {
                s.salva(&mut |g| {
                    if nat {
                        g.reti_nat.retain(|x| x.nome != nome);
                    } else {
                        g.reti_solo_host.retain(|x| x.nome != nome);
                    }
                });
                s.ricarica(None);
            }
            d.close();
        });
        d.present();
    }
}
