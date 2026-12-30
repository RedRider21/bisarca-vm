// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Spostamento del puntatore del PC in Windows: vedi `puntatore_x11.rs`.

#[repr(C)]
struct Punto {
    x: i32,
    y: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetCursorPos(p: *mut Punto) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
}

pub fn disponibile() -> bool {
    true
}

/// Sposta il puntatore di (dx, dy) pixel dello schermo.
pub fn sposta_di(dx: i32, dy: i32) {
    let mut p = Punto { x: 0, y: 0 };
    unsafe {
        if GetCursorPos(&mut p) != 0 {
            SetCursorPos(p.x + dx, p.y + dy);
        }
    }
}

pub fn porta_davanti(w: &gtk::Window) {
    gtk::prelude::GtkWindowExt::present(w);
}
