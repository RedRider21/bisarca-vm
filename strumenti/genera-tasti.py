#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
"""Genera src/tasti.rs dalla tabella keycodemapdb di QEMU (keymaps.csv):
codice Linux del tasto -> codice che QEMU usa nell'interfaccia D-Bus."""
import csv, sys
t = {}
for r in csv.DictReader(open(sys.argv[1])):
    try:
        linux, at = int(r["Linux Keycode"], 0), int(r["AT set1 keycode"], 0)
    except ValueError:
        continue
    q = (at & 0x7F) | 0x80 if at > 0x7F else at
    if q and linux < 256:
        t.setdefault(linux, q)
righe = ",\n    ".join(", ".join(f"0x{t.get(i + j, 0):02x}" for j in range(16)) for i in range(0, 256, 16))
print(f"""// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Generato da strumenti/genera-tasti.py: codice Linux del tasto (evdev) →
//! codice di QEMU («qnum»); 0 = nessuno. Dati di keycodemapdb (GPL-2.0+ / BSD).

#[rustfmt::skip]
const TASTI: [u8; 256] = [
    {righe},
];

/// Codice per QEMU di un tasto GTK (`keycode` = codice Linux + 8 su X11 e Wayland).
pub fn per_qemu(keycode: u32) -> Option<u32> {{
    TASTI.get(keycode.checked_sub(8)? as usize).copied().filter(|q| *q != 0).map(u32::from)
}}""")
