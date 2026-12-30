// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Quello che si chiede direttamente a Windows: processi, spazio sui dischi,
//! memoria condivisa con QEMU.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(diritti: u32, eredita: i32, pid: u32) -> *mut c_void;
    fn TerminateProcess(p: *mut c_void, codice: u32) -> i32;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    fn GetDiskFreeSpaceExW(p: *const u16, liberi: *mut u64, tutti: *mut u64, tutti_liberi: *mut u64) -> i32;
    fn MapViewOfFile(h: *mut c_void, modo: u32, alto: u32, basso: u32, byte: usize) -> *mut c_void;
    fn UnmapViewOfFile(p: *const c_void) -> i32;
}

const TERMINA: u32 = 0x0001;
const ASPETTA: u32 = 0x0010_0000;
const FERMO: u32 = 0x102;
const LEGGI: u32 = 0x4;

fn processo(pid: u32, diritti: u32) -> Option<OwnedHandle> {
    let h = unsafe { OpenProcess(diritti, 0, pid) };
    // SAFETY: il riferimento è nuovo e solo nostro
    (!h.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(h) })
}

pub fn processo_vivo(pid: u32) -> bool {
    processo(pid, ASPETTA).is_some_and(|h| unsafe { WaitForSingleObject(h.as_raw_handle(), 0) } == FERMO)
}

pub fn termina(pid: u32) {
    if let Some(h) = processo(pid, TERMINA) {
        unsafe { TerminateProcess(h.as_raw_handle(), 1) };
    }
}

/// Byte in tutto e liberi per l'utente nel disco di `p`, che può non esserci ancora.
pub fn spazio(p: &Path) -> Option<(u64, u64)> {
    let p = p.ancestors().find(|p| p.is_dir())?;
    let v: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    let (mut liberi, mut tutti) = (0, 0);
    (unsafe { GetDiskFreeSpaceExW(v.as_ptr(), &mut liberi, &mut tutti, std::ptr::null_mut()) } != 0).then_some((tutti, liberi))
}

/// Memoria condivisa da un altro programma, in sola lettura.
pub struct Vista {
    base: *mut c_void,
    lunga: usize,
}

impl Vista {
    /// `h` è un riferimento consegnato a questo processo: lo si chiude qui.
    /// Windows rifiuta una vista più lunga della memoria vera.
    pub fn apri(h: u64, lunga: usize) -> Option<Vista> {
        if h == 0 {
            return None;
        }
        let h = unsafe { OwnedHandle::from_raw_handle(h as usize as *mut c_void) };
        let base = unsafe { MapViewOfFile(h.as_raw_handle(), LEGGI, 0, 0, lunga) };
        (!base.is_null()).then_some(Vista { base, lunga })
    }

    pub fn dati(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.base.cast(), self.lunga) }
    }
}

impl Drop for Vista {
    fn drop(&mut self) {
        unsafe { UnmapViewOfFile(self.base) };
    }
}
