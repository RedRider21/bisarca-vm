// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Spostamento del puntatore del PC: GTK 4 non lo offre, ma serve per dare
//! il mouse a una macchina che lo vuole relativo. Usa libX11, sempre presente
//! dove gira X11 (su Wayland passa da XWayland); se manca non fa nulla.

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
