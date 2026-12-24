#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
"""Scrive in un file le licenze delle librerie Rust incluse in un eseguibile.
uso: licenze-rust.py <cartella con Cargo.toml> <file di uscita>"""
import json, pathlib, subprocess, sys

cartella, uscita = sys.argv[1], sys.argv[2]
PIATTAFORMA = "x86_64-unknown-linux-gnu"
meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--offline", "--locked", "--format-version", "1", "--filter-platform", PIATTAFORMA], cwd=cartella))
pacchetti = {p["id"]: p for p in meta["packages"]}
nodi = {n["id"]: n for n in meta["resolve"]["nodes"]}
radice = meta["resolve"]["root"]
visti, coda = set(), [radice]
while coda:
    i = coda.pop()
    if i in visti:
        continue
    visti.add(i)
    # solo ciò che entra nel programma, non gli strumenti di compilazione e i test
    coda += [d["pkg"] for d in nodi[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
visti.discard(radice)
righe, senza = ["Librerie Rust incluse nel programma, con le loro licenze.", ""], []
for p in sorted((pacchetti[i] for i in visti), key=lambda p: (p["name"], p["version"])):
    righe += ["=" * 76, f"{p['name']} {p['version']} — {p['license'] or 'vedi sotto'}", p["repository"] or "", ""]
    base = pathlib.Path(p["manifest_path"]).parent
    testi = [f for f in sorted(base.iterdir())
             if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "PATENTS"))]
    if not testi:
        senza.append(f"{p['name']} ({p['license']})")
        righe += ["Autori: " + (", ".join(p["authors"]) or "vedi il repository"), ""]
    for f in testi:
        righe += [f"--- {f.name}", f.read_text(errors="replace").strip(), ""]
pathlib.Path(uscita).write_text("\n".join(righe) + "\n")
print(f"{uscita}: {len(visti)} librerie; senza testo nel pacchetto: {', '.join(senza) or 'nessuna'}")
