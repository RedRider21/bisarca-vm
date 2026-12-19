#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
"""Rigenera src/so_catalogo.rs dall'elenco dei tipi di sistema operativo di un
VirtualBox installato (interfaccia IGuestOSType), così Bisarca VM ha gli stessi
tipi, nello stesso ordine e con gli stessi valori consigliati.

Uso:  python3 strumenti/genera-catalogo-so.py
Serve VirtualBox con le librerie Python (vboxapi). Si usa una cartella di
configurazione temporanea: le macchine dell'utente non vengono toccate.
"""
import os
import shutil
import subprocess
import sys
import tempfile
import time

QUI = os.path.dirname(os.path.abspath(__file__))
DEST = os.path.join(QUI, "..", "src", "so_catalogo.rs")


def leggi_tipi():
    from vboxapi import VirtualBoxManager
    m = VirtualBoxManager(None, None)
    vb = m.getVirtualBox()
    versione = vb.version
    tipi = []
    for t in m.getArray(vb, "guestOSTypes"):
        tipi.append({
            "id": t.id,
            "famiglia_id": t.familyId,
            "famiglia": t.familyDescription,
            "sottotipo": t.subtype,
            "descrizione": t.description,
            "bit64": bool(t.is64Bit),
            "arm": int(t.platformArchitecture) == 2,
            "ram": int(t.recommendedRAM),
            "vram": int(t.recommendedVRAM),
            "disco_mb": int(t.recommendedHDD) // (1024 * 1024),
            "efi": int(t.recommendedFirmware) != 1,
            "secure_boot": bool(t.recommendedSecureBoot),
            "tpm": int(t.recommendedTpmType) == 2,
            "cpu": int(t.recommendedCPUCount),
            "utc": bool(t.recommendedRTCUseUTC),
            "usb3": bool(t.recommendedUSB3),
        })
    return versione, tipi


def icona(t):
    s, i = t["sottotipo"], t["id"]
    if i.startswith("Windows11"):
        return "os-windows11"
    if i.startswith("Windows10"):
        return "os-windows10"
    if t["famiglia_id"] == "Windows":
        return "os-windows"
    per_sottotipo = {
        "Ubuntu": "os-ubuntu", "Debian": "os-debian", "Fedora": "os-fedora",
        "ArchLinux": "os-arch", "openSUSE": "os-opensuse",
    }
    if s in per_sottotipo:
        return per_sottotipo[s]
    if t["famiglia_id"] == "Linux":
        return "os-linux"
    if t["famiglia_id"] == "BSD":
        return "os-bsd"
    return "os-altro" if t["bit64"] else "os-altro32"


def rust_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def scrivi(versione, tipi):
    famiglie = []
    for t in tipi:
        if t["famiglia"] not in famiglie:
            famiglie.append(t["famiglia"])
    # come la procedura «Nuova» di VirtualBox: «Other» va in fondo
    famiglie = [f for f in famiglie if f != "Other"] + ["Other"]
    righe = [
        "// SPDX-License-Identifier: GPL-3.0-or-later",
        "// Copyright (C) 2026 RedRider21",
        f"//! Tipi di sistema operativo ospite, generati da VirtualBox {versione}",
        "//! con strumenti/genera-catalogo-so.py: non modificare a mano.",
        "",
        "use super::TipoSo;",
        "",
        "/// Famiglie nell'ordine della tendina «SO» di VirtualBox.",
        f"pub const FAMIGLIE: [&str; {len(famiglie)}] = [{', '.join(rust_str(f) for f in famiglie)}];",
        "",
        "pub static CATALOGO: &[TipoSo] = &[",
    ]
    for t in tipi:
        campi = [
            ("id", rust_str(t["id"])),
            ("famiglia", rust_str(t["famiglia"])),
            ("distribuzione", rust_str(t["sottotipo"])),
            ("descrizione", rust_str(t["descrizione"])),
            ("icona", rust_str(icona(t))),
            ("bit64", str(t["bit64"]).lower()),
            ("arm", str(t["arm"]).lower()),
            ("ram_mb", str(t["ram"])),
            ("vram_mb", str(t["vram"])),
            ("disco_mb", str(t["disco_mb"])),
            ("efi", str(t["efi"]).lower()),
            ("secure_boot", str(t["secure_boot"]).lower()),
            ("tpm", str(t["tpm"]).lower()),
            ("cpu", str(t["cpu"])),
            ("orologio_utc", str(t["utc"]).lower()),
            ("usb3", str(t["usb3"]).lower()),
        ]
        righe.append("    TipoSo { " + ", ".join(f"{k}: {v}" for k, v in campi) + " },")
    righe.append("];")
    with open(DEST, "w", encoding="utf-8") as f:
        f.write("\n".join(righe) + "\n")
    print(f"{len(tipi)} tipi di VirtualBox {versione} scritti in {os.path.normpath(DEST)}")


def main():
    if "--interno" in sys.argv:
        scrivi(*leggi_tipi())
        return
    casa = tempfile.mkdtemp(prefix="bisarca-vbox-")
    amb = dict(os.environ, VBOX_USER_HOME=casa)
    try:
        subprocess.run([sys.executable, os.path.abspath(__file__), "--interno"], env=amb, check=True)
    finally:
        time.sleep(1)
        # ferma solo il servizio VirtualBox avviato con questa cartella
        for pid in os.listdir("/proc"):
            if not pid.isdigit():
                continue
            try:
                with open(f"/proc/{pid}/environ", "rb") as f:
                    if f"VBOX_USER_HOME={casa}".encode() in f.read().split(b"\0"):
                        os.kill(int(pid), 15)
            except OSError:
                pass
        shutil.rmtree(casa, ignore_errors=True)


if __name__ == "__main__":
    main()
