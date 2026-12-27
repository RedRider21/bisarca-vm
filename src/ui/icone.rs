// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Icone SVG incorporate nell'eseguibile (generate da strumenti/genera-icone.py),
//! rasterizzate alla dimensione richiesta e tenute in cache.

use std::cell::RefCell;
use std::collections::HashMap;

use gtk::prelude::*;
use gtk::{gdk, gdk_pixbuf, gio, glib};

include!(concat!(env!("OUT_DIR"), "/icone.rs"));

thread_local! {
    static CACHE: RefCell<HashMap<(String, i32), gdk::Texture>> = RefCell::new(HashMap::new());
}

/// File SVG dell'icona `nome`, così come è incorporato.
pub fn dati(nome: &str) -> Option<&'static [u8]> {
    dati_icona(nome)
}

/// Texture dell'icona `nome` a `px` pixel (moltiplicati per il fattore di scala dello schermo).
pub fn texture(nome: &str, px: i32) -> Option<gdk::Texture> {
    let scala = gdk::Display::default()
        .and_then(|d| d.monitors().item(0))
        .and_then(|m| m.downcast::<gdk::Monitor>().ok())
        .map(|m| m.scale_factor())
        .unwrap_or(1)
        .max(1);
    let lato = px * scala;
    let chiave = (nome.to_string(), lato);
    if let Some(t) = CACHE.with(|c| c.borrow().get(&chiave).cloned()) {
        return Some(t);
    }
    let dati = dati_icona(nome)?;
    let flusso = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(dati));
    let pixbuf = gdk_pixbuf::Pixbuf::from_stream_at_scale(&flusso, lato, lato, true, gio::Cancellable::NONE).ok()?;
    let t = gdk::Texture::for_pixbuf(&pixbuf);
    CACHE.with(|c| c.borrow_mut().insert(chiave, t.clone()));
    Some(t)
}

/// `gtk::Image` di `px` pixel con l'icona `nome` (vuota se l'icona non esiste).
#[cfg(test)]
pub fn esiste(nome: &str) -> bool {
    dati_icona(nome).is_some()
}

pub fn immagine(nome: &str, px: i32) -> gtk::Image {
    let img = match texture(nome, px) {
        Some(t) => gtk::Image::from_paintable(Some(&t)),
        None => gtk::Image::new(),
    };
    img.set_pixel_size(px);
    img
}

#[cfg(test)]
mod test {
    #[test]
    fn icone_principali_presenti() {
        for n in ["nuova", "apri", "impostazioni", "scarta", "avvia", "stato-spenta", "os-ubuntu", "sez-generale"] {
            assert!(super::dati_icona(n).is_some(), "manca {n}");
        }
    }
}
