// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! In Windows QEMU non passa immagini dmabuf: qui ci sono solo le forme che
//! il resto del programma si aspetta (vedi `egl.rs`).

use std::sync::mpsc;

pub struct Dmabuf;

pub enum Ordine {
    #[allow(dead_code)]
    Nuova(Dmabuf),
    Rileggi,
}

pub type Letta = Result<(usize, usize, Vec<u8>), String>;

pub fn avvia(_f: impl Fn(Letta) + Send + 'static) -> mpsc::Sender<Ordine> {
    mpsc::channel().0
}

pub fn disponibile() -> bool {
    false
}
