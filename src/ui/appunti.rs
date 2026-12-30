// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Appunti condivisi, dal lato del computer: collega gli appunti di GTK
//! all'agente della macchina (protocollo in `crate::appunti`). I contenuti si
//! copiano solo quando qualcuno li incolla.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};

use crate::appunti::*;

thread_local! {
    /// Una finestra per processo: i messaggi letti in un altro thread arrivano qui.
    static ATTIVI: RefCell<Option<Rc<Appunti>>> = const { RefCell::new(None) };
}

/// Tipi MIME offerti ai programmi del computer per ogni tipo dell'agente.
fn mime(tipo: u32) -> &'static [&'static str] {
    match tipo {
        TESTO => &["text/plain;charset=utf-8", "text/plain"],
        PNG => &["image/png"],
        3 => &["image/bmp"],
        4 => &["image/tiff"],
        5 => &["image/jpeg"],
        _ => &[],
    }
}

pub struct Appunti {
    clip: gdk::Clipboard,
    scrivi: std::sync::mpsc::Sender<Messaggio>,
    direzione: RefCell<String>,
    /// Capacità dell'agente; None finché non si presenta.
    capacita: Cell<Option<u32>>,
    /// L'ospite sa che abbiamo qualcosa da dare.
    offerti: Cell<bool>,
    /// Contenuto della macchina ora negli appunti del computer.
    nostro: RefCell<Option<Contenuto>>,
    in_attesa: RefCell<Vec<(u32, Rc<RefCell<Option<Vec<u8>>>>)>>,
    /// Cambia a ogni «prendo» e «lascio» della macchina.
    giro: Cell<u32>,
}

impl Appunti {
    /// Si collega al processo che tiene il canale, appena è pronto.
    pub fn avvia(sock: PathBuf, clip: &gdk::Clipboard, direzione: &str) {
        let (scrivi, da_scrivere) = std::sync::mpsc::channel::<Messaggio>();
        let a = Rc::new(Appunti {
            clip: clip.clone(),
            scrivi,
            direzione: RefCell::new(direzione.into()),
            capacita: Cell::new(None),
            offerti: Cell::new(false),
            nostro: RefCell::new(None),
            in_attesa: Default::default(),
            giro: Cell::new(0),
        });
        let d = Rc::downgrade(&a);
        clip.connect_changed(move |_| {
            if let Some(a) = d.upgrade() {
                a.offri();
            }
        });
        a.manda(Messaggio::capacita(true, &[CAP_A_RICHIESTA, CAP_SELEZIONE]));
        ATTIVI.set(Some(a));
        std::thread::spawn(move || {
            let Some(mut s) = (0..600).find_map(|_| {
                UnixStream::connect(&sock).ok().or_else(|| {
                    std::thread::sleep(Duration::from_millis(100));
                    None
                })
            }) else {
                return;
            };
            let Ok(mut s2) = s.try_clone() else { return };
            std::thread::spawn(move || {
                use std::io::Write;
                while da_scrivere.recv().is_ok_and(|m| s2.write_all(&m.in_byte()).is_ok()) {}
            });
            let mut l = Lettore::default();
            while let Ok(m) = l.leggi(&mut s) {
                glib::MainContext::default().invoke(move || {
                    if let Some(a) = ATTIVI.with_borrow(|a| a.clone()) {
                        a.ricevi(m);
                    }
                });
            }
        });
    }

    /// Nuova direzione, scelta a macchina accesa.
    pub fn cambia_direzione(direzione: &str) {
        let Some(a) = ATTIVI.with_borrow(|a| a.clone()) else { return };
        *a.direzione.borrow_mut() = direzione.into();
        if !a.ammessa("Da guest a host") {
            a.togli();
        }
        a.offri();
    }

    fn ammessa(&self, verso: &str) -> bool {
        let d = self.direzione.borrow();
        *d == verso || *d == "Bidirezionale"
    }

    fn manda(&self, m: Messaggio) {
        let _ = self.scrivi.send(m);
    }

    fn selezione(&self) -> bool {
        self.capacita.get().is_some_and(|c| c & 1 << CAP_SELEZIONE != 0)
    }

    // -------------------------------------------------- dal computer alla macchina

    /// Dice all'ospite che cosa c'è negli appunti del computer.
    fn offri(&self) {
        if self.capacita.get().is_none() {
            return;
        }
        let mut tipi = Vec::new();
        // ciò che viene dalla macchina non le torna indietro
        if self.ammessa("Da host a guest") && !self.clip.is_local() {
            let f = self.clip.formats().union_deserialize_types();
            if f.contains_type(String::static_type()) {
                tipi.push(TESTO);
            }
            if f.contains_type(gdk::Texture::static_type()) {
                tipi.push(PNG);
            }
        }
        if !tipi.is_empty() {
            self.manda(Messaggio::appunti(PRENDI, self.selezione(), &tipi, &[]));
            self.offerti.set(true);
        } else if self.offerti.replace(false) {
            self.manda(Messaggio::appunti(LASCIA, self.selezione(), &[], &[]));
        }
    }

    async fn rispondi(self: Rc<Self>, tipo: u32) {
        let mut dati = None;
        if self.offerti.get() && self.ammessa("Da host a guest") {
            match tipo {
                TESTO => {
                    if let Ok(Ok(Some(t))) = glib::future_with_timeout(Duration::from_secs(10), self.clip.read_text_future()).await {
                        let t = if self.capacita.get().is_some_and(|c| c & 1 << CAP_CRLF != 0) { t.replace("\r\n", "\n").replace('\n', "\r\n") } else { t.to_string() };
                        dati = Some(t.into_bytes());
                    }
                }
                PNG => {
                    if let Ok(Ok(Some(t))) = glib::future_with_timeout(Duration::from_secs(20), self.clip.read_texture_future()).await {
                        // comprimere un'immagine grande richiede qualche istante
                        dati = gio::spawn_blocking(move || t.save_to_png_bytes().to_vec()).await.ok();
                    }
                }
                _ => {}
            }
        }
        // senza risposta il programma dell'ospite resterebbe in attesa
        let (tipo, dati) = dati.map_or((NIENTE, Vec::new()), |d| (tipo, d));
        self.manda(Messaggio::appunti(APPUNTI, self.selezione(), &[tipo], &dati));
    }

    // -------------------------------------------------- dalla macchina al computer

    fn ricevi(self: &Rc<Self>, mut m: Messaggio) {
        if m.tipo == CAPACITA {
            self.capacita.set(Some(m.numero(1).unwrap_or(0)));
            if m.numero(0) == Some(1) {
                self.manda(Messaggio::capacita(false, &[CAP_A_RICHIESTA, CAP_SELEZIONE]));
            }
            // l'agente è appena partito: non sa ancora che cosa c'è negli appunti
            return self.offri();
        }
        if !matches!(m.tipo, APPUNTI | PRENDI | CHIEDI | LASCIA) {
            return;
        }
        if self.selezione() {
            // solo gli appunti veri, non la selezione del mouse
            if m.dati.len() < 4 || m.dati[0] != 0 {
                return;
            }
            m.dati.drain(..4);
        }
        match m.tipo {
            CHIEDI => {
                glib::spawn_future_local(self.clone().rispondi(m.numero(0).unwrap_or(NIENTE)));
            }
            PRENDI => {
                self.giro.set(self.giro.get() + 1);
                self.offerti.set(false);
                let tipi: Vec<u32> = (0..m.dati.len() / 4).filter_map(|i| m.numero(i)).filter(|t| !mime(*t).is_empty()).collect();
                if self.ammessa("Da guest a host") && !tipi.is_empty() {
                    let c = Contenuto::nuovo(tipi);
                    *self.nostro.borrow_mut() = Some(c.clone());
                    let _ = self.clip.set_content(Some(&c));
                }
            }
            LASCIA => {
                // Windows lascia e riprende gli appunti a ogni copia. Con X11, se le due
                // cose cadono nello stesso millesimo, GTK si crede ancora senza appunti e
                // non risponde più a chi incolla: si lascia solo se non li riprende
                let giro = self.giro.get() + 1;
                self.giro.set(giro);
                let a = self.clone();
                glib::timeout_add_local_once(Duration::from_millis(300), move || {
                    if a.giro.get() == giro {
                        a.togli();
                    }
                });
            }
            APPUNTI => {
                let Some(tipo) = m.numero(0) else { return };
                let mut attesa = self.in_attesa.borrow_mut();
                for (t, posto) in attesa.iter() {
                    // NIENTE = l'ospite non può dare quello che gli si è chiesto
                    if *t == tipo || tipo == NIENTE {
                        *posto.borrow_mut() = Some(if tipo == NIENTE { Vec::new() } else { m.dati[4..].to_vec() });
                    }
                }
                attesa.retain(|(_, p)| p.borrow().is_none());
            }
            _ => {}
        }
    }

    /// Toglie dagli appunti del computer il contenuto della macchina.
    fn togli(&self) {
        if let Some(c) = self.nostro.take() {
            if self.clip.content().as_ref() == Some(c.upcast_ref()) {
                let _ = self.clip.set_content(None::<&gdk::ContentProvider>);
            }
        }
    }

    async fn chiedi(&self, tipo: u32) -> Option<Vec<u8>> {
        let posto: Rc<RefCell<Option<Vec<u8>>>> = Default::default();
        let gia = self.in_attesa.borrow().iter().any(|(t, _)| *t == tipo);
        self.in_attesa.borrow_mut().push((tipo, posto.clone()));
        if !gia {
            self.manda(Messaggio::appunti(CHIEDI, self.selezione(), &[tipo], &[]));
        }
        for _ in 0..3000 {
            if let Some(d) = posto.take() {
                return Some(d).filter(|d| !d.is_empty());
            }
            glib::timeout_future(Duration::from_millis(10)).await;
        }
        self.in_attesa.borrow_mut().retain(|(_, p)| !Rc::ptr_eq(p, &posto));
        None
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Contenuto {
        pub(super) tipi: RefCell<Vec<u32>>,
        /// Già arrivati: chi incolla due volte non li richiede.
        pub(super) pronti: RefCell<Vec<(u32, glib::Bytes)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Contenuto {
        const NAME: &'static str = "BisarcaAppunti";
        type Type = super::Contenuto;
        type ParentType = gdk::ContentProvider;
    }

    impl ObjectImpl for Contenuto {}

    impl ContentProviderImpl for Contenuto {
        fn formats(&self) -> gdk::ContentFormats {
            let m: Vec<&str> = self.tipi.borrow().iter().flat_map(|t| mime(*t)).copied().collect();
            gdk::ContentFormats::new(&m)
        }

        fn write_mime_type_future(&self, tipo: &str, uscita: &gio::OutputStream, pri: glib::Priority) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let (o, uscita) = (self.obj().clone(), uscita.clone());
            let tipo = self.tipi.borrow().iter().copied().find(|t| mime(*t).contains(&tipo));
            Box::pin(async move {
                let errore = |e: &str| glib::Error::new(gio::IOErrorEnum::Failed, e);
                let tipo = tipo.ok_or_else(|| errore("formato non offerto"))?;
                let gia = o.imp().pronti.borrow().iter().find(|(t, _)| *t == tipo).map(|(_, b)| b.clone());
                let dati = match gia {
                    Some(b) => b,
                    None => {
                        let a = ATTIVI.with_borrow(|a| a.clone()).ok_or_else(|| errore("canale chiuso"))?;
                        let mut d = a.chiedi(tipo).await.ok_or_else(|| errore("il sistema ospite non ha risposto"))?;
                        if tipo == TESTO {
                            let t = String::from_utf8_lossy(&d);
                            let t = t.trim_end_matches('\0');
                            d = if a.capacita.get().is_some_and(|c| c & 1 << CAP_CRLF != 0) { t.replace("\r\n", "\n") } else { t.to_string() }.into_bytes();
                        }
                        let b = glib::Bytes::from_owned(d);
                        o.imp().pronti.borrow_mut().push((tipo, b.clone()));
                        b
                    }
                };
                uscita.write_all_future(dati, pri).await.map(|_| ()).map_err(|(_, e)| e)
            })
        }
    }
}

glib::wrapper! {
    pub struct Contenuto(ObjectSubclass<imp::Contenuto>) @extends gdk::ContentProvider;
}

impl Contenuto {
    fn nuovo(tipi: Vec<u32>) -> Contenuto {
        let c: Contenuto = glib::Object::new();
        *c.imp().tipi.borrow_mut() = tipi;
        c
    }
}
