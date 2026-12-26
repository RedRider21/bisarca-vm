// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Spostamento del puntatore del PC: GTK 4 non lo offre, ma serve per dare
//! il mouse a una macchina che lo vuole relativo. Usa libX11, sempre presente
//! dove gira X11 (su Wayland passa da XWayland); se manca non fa nulla.
//! Anche per portare davanti una finestra chiesta da un altro processo.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

type Apri = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type Sposta = unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, c_int, c_int, c_uint, c_uint, c_int, c_int) -> c_int;
type Svuota = unsafe extern "C" fn(*mut c_void) -> c_int;

struct X11 {
    schermo: *mut c_void,
    sposta: Sposta,
    svuota: Svuota,
}

thread_local! {
    static X: Option<X11> = apri();
}

fn apri() -> Option<X11> {
    unsafe {
        let l = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_NOW);
        if l.is_null() {
            return None;
        }
        let cerca = |n: &std::ffi::CStr| Some(libc::dlsym(l, n.as_ptr())).filter(|p| !p.is_null());
        let apri: Apri = std::mem::transmute(cerca(c"XOpenDisplay")?);
        let sposta: Sposta = std::mem::transmute(cerca(c"XWarpPointer")?);
        let svuota: Svuota = std::mem::transmute(cerca(c"XFlush")?);
        let schermo = apri(std::ptr::null());
        (!schermo.is_null()).then_some(X11 { schermo, sposta, svuota })
    }
}

/// Si può catturare il mouse qui?
pub fn disponibile() -> bool {
    X.with(|x| x.is_some())
}

/// Sposta il puntatore di (dx, dy) pixel dello schermo.
pub fn sposta_di(dx: i32, dy: i32) {
    X.with(|x| {
        if let Some(x) = x {
            unsafe {
                (x.sposta)(x.schermo, 0, 0, 0, 0, 0, 0, dx, dy);
                (x.svuota)(x.schermo);
            }
        }
    });
}

/// Porta davanti la finestra: `present()` da solo non basta quando la richiesta
/// viene da un altro processo («Mostra» nel gestore), perché il gestore delle
/// finestre la prende per un'intrusione.
pub fn porta_davanti(w: &gtk::Window) {
    use gtk::prelude::*;
    w.present();
    let Some(s) = w.surface().filter(|s| s.type_().name().starts_with("GdkX11")) else { return };
    type Xid = unsafe extern "C" fn(*mut c_void) -> c_ulong;
    type Radice = unsafe extern "C" fn(*mut c_void) -> c_ulong;
    type Atomo = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
    type Manda = unsafe extern "C" fn(*mut c_void, c_ulong, c_int, libc::c_long, *mut Evento) -> c_int;
    /// XClientMessageEvent, con lo spazio di XEvent (24 long).
    #[repr(C)]
    struct Evento {
        tipo: c_int,
        seriale: c_ulong,
        mandato: c_int,
        schermo: *mut c_void,
        finestra: c_ulong,
        messaggio: c_ulong,
        formato: c_int,
        dati: [libc::c_long; 5],
        resto: [libc::c_long; 12],
    }
    X.with(|x| unsafe {
        let Some(x) = x else { return };
        // libX11 e GTK sono già caricate
        let cerca = |n: &std::ffi::CStr| Some(libc::dlsym(libc::RTLD_DEFAULT, n.as_ptr())).filter(|p| !p.is_null());
        let (Some(xid), Some(radice), Some(atomo), Some(manda)) = (cerca(c"gdk_x11_surface_get_xid"), cerca(c"XDefaultRootWindow"), cerca(c"XInternAtom"), cerca(c"XSendEvent")) else { return };
        let (xid, radice, atomo, manda): (Xid, Radice, Atomo, Manda) = (std::mem::transmute(xid), std::mem::transmute(radice), std::mem::transmute(atomo), std::mem::transmute(manda));
        let mut e = Evento {
            tipo: 33,
            seriale: 0,
            mandato: 1,
            schermo: x.schermo,
            finestra: xid(s.as_ptr() as *mut c_void),
            messaggio: atomo(x.schermo, c"_NET_ACTIVE_WINDOW".as_ptr(), 0),
            formato: 32,
            // 2 = richiesta diretta dell'utente
            dati: [2, 0, 0, 0, 0],
            resto: [0; 12],
        };
        // SubstructureNotify | SubstructureRedirect
        manda(x.schermo, radice(x.schermo), 0, 1 << 19 | 1 << 20, &mut e);
        (x.svuota)(x.schermo);
    });
}
