#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
"""Genera le icone SVG di Bisarca VM in data/icons/.

Stile: icone "lucide" a colori pieni con sfumatura e contorno scuro, nello spirito
dei gestori di VM desktop classici, ma disegnate da zero (nessun file Oracle).
Uso: python3 strumenti/genera-icone.py
"""
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "data" / "icons"

PALETTE = {
    "blu": ("#8fd0ff", "#2b8ae0", "#14508f"),
    "verde": ("#b6f27a", "#4fbf1f", "#2a6e0c"),
    "arancio": ("#ffd27a", "#f39a1e", "#9a5208"),
    "grigio": ("#f2f2f2", "#c4c4c4", "#8a8a8a"),
    "rosso": ("#ff9a8a", "#e0402b", "#8f1a0e"),
    "viola": ("#d6b8ff", "#8a55e0", "#4a2390"),
    "ciano": ("#a8f0ff", "#2bbbe0", "#106c85"),
    "giallo": ("#fff3a0", "#f2cc2b", "#8f7208"),
}


def grad(gid, col):
    chiaro, medio, _ = PALETTE[col]
    return (f'<linearGradient id="{gid}" x1="0" y1="0" x2="0" y2="1">'
            f'<stop offset="0" stop-color="{chiaro}"/><stop offset="1" stop-color="{medio}"/>'
            f'</linearGradient>')


def svg(corpo, defs="", size=64):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 32 32">'
            f'<defs>{defs}</defs>{corpo}</svg>\n')


def forma(d, col, gid="g"):
    scuro = PALETTE[col][2]
    return svg(f'<path d="{d}" fill="url(#{gid})" stroke="{scuro}" stroke-width="1" stroke-linejoin="round"/>',
               grad(gid, col))


def stella(col, punte=16, r1=14.5, r2=11):
    import math
    pts = []
    for i in range(punte * 2):
        r = r1 if i % 2 == 0 else r2
        a = math.pi * i / punte
        pts.append(f"{16 + r * math.sin(a):.2f},{16 - r * math.cos(a):.2f}")
    return forma("M" + " L".join(pts) + " Z", col)


def ingranaggio(col):
    import math
    pts = []
    denti = 8
    for i in range(denti * 4):
        a = 2 * math.pi * i / (denti * 4)
        r = 14 if (i % 4) in (0, 1) else 10.5
        pts.append(f"{16 + r * math.sin(a):.2f},{16 - r * math.cos(a):.2f}")
    d = "M" + " L".join(pts) + " Z M16,11 A5,5 0 1,0 16.01,11 Z"
    scuro = PALETTE[col][2]
    return svg(f'<path d="{d}" fill="url(#g)" fill-rule="evenodd" stroke="{scuro}" stroke-width="1"/>',
               grad("g", col))


def monitor(col, extra=""):
    scuro = PALETTE[col][2]
    corpo = (f'<rect x="3" y="5" width="26" height="18" rx="2" fill="#f4f4f4" stroke="#6b6b6b"/>'
             f'<rect x="5" y="7" width="22" height="14" fill="url(#g)" stroke="{scuro}" stroke-width=".6"/>'
             f'<path d="M11 27h10M16 23v4" stroke="#6b6b6b" stroke-width="2"/>{extra}')
    return svg(corpo, grad("g", col))


def scatola(col, extra=""):
    """Scatola in prospettiva: il simbolo di una macchina virtuale."""
    scuro = PALETTE[col][2]
    corpo = (f'<path d="M4 10 L16 4 L28 10 L28 23 L16 29 L4 23 Z" fill="url(#g)" stroke="{scuro}" stroke-linejoin="round"/>'
             f'<path d="M4 10 L16 16 L28 10 M16 16 V29" fill="none" stroke="{scuro}" stroke-width=".8"/>'
             f'<path d="M4 10 L16 4 L28 10 L16 16 Z" fill="#ffffff" opacity=".35"/>{extra}')
    return svg(corpo, grad("g", col))


def disco(col):
    scuro = PALETTE[col][2]
    corpo = (f'<rect x="4" y="6" width="24" height="20" rx="3" fill="url(#g)" stroke="{scuro}"/>'
             f'<circle cx="16" cy="15" r="6" fill="#ffffff" opacity=".85" stroke="{scuro}" stroke-width=".7"/>'
             f'<circle cx="16" cy="15" r="1.6" fill="{scuro}"/>'
             f'<rect x="7" y="22" width="8" height="2" rx="1" fill="#ffffff" opacity=".8"/>')
    return svg(corpo, grad("g", col))


def cd():
    corpo = ('<circle cx="16" cy="16" r="13" fill="url(#g)" stroke="#5a6b80"/>'
             '<circle cx="16" cy="16" r="4" fill="#ffffff" stroke="#5a6b80"/>'
             '<path d="M8 9 A10 10 0 0 1 14 6.3" stroke="#fff" stroke-width="1.5" fill="none" opacity=".8"/>')
    return svg(corpo, grad("g", "ciano"))


def freccia(col, direzione):
    # freccia spessa, puntata verso destra; ruotata per le altre direzioni
    d = "M4 12 H17 V5 L29 16 L17 27 V20 H4 Z"
    rot = {"destra": 0, "giu": 90, "sinistra": 180, "su": 270}[direzione]
    scuro = PALETTE[col][2]
    return svg(f'<g transform="rotate({rot} 16 16)"><path d="{d}" fill="url(#g)" stroke="{scuro}" stroke-linejoin="round"/></g>',
               grad("g", col))


def piu(col):
    return forma("M12 3 H20 V12 H29 V20 H20 V29 H12 V20 H3 V12 H12 Z", col)


def icone():
    I = {}
    # --- barra degli strumenti ---
    I["nuova"] = stella("blu")
    I["apri"] = piu("verde")
    I["impostazioni"] = ingranaggio("arancio")
    I["scarta"] = freccia("grigio", "giu")
    I["avvia"] = freccia("verde", "destra")
    I["preferenze"] = svg(
        '<path d="M6 8h20M6 16h20M6 24h20" stroke="#7a5a1e" stroke-width="2.5" stroke-linecap="round"/>'
        '<circle cx="11" cy="8" r="3.5" fill="url(#g)" stroke="#9a5208"/>'
        '<circle cx="21" cy="16" r="3.5" fill="url(#g)" stroke="#9a5208"/>'
        '<circle cx="14" cy="24" r="3.5" fill="url(#g)" stroke="#9a5208"/>', grad("g", "arancio"))
    I["importa"] = svg(
        '<path d="M4 20 V27 H28 V20" fill="none" stroke="#9a5208" stroke-width="2.5" stroke-linejoin="round"/>'
        '<path d="M12 3 H20 V12 H25 L16 22 L7 12 H12 Z" fill="url(#g)" stroke="#9a5208" stroke-linejoin="round"/>',
        grad("g", "arancio"))
    I["esporta"] = svg(
        '<path d="M4 20 V27 H28 V20" fill="none" stroke="#14508f" stroke-width="2.5" stroke-linejoin="round"/>'
        '<path d="M12 22 H20 V13 H25 L16 3 L7 13 H12 Z" fill="url(#g)" stroke="#14508f" stroke-linejoin="round"/>',
        grad("g", "blu"))
    I["mostra"] = scatola("blu", '<circle cx="24" cy="24" r="6" fill="#fff" stroke="#14508f"/><circle cx="24" cy="24" r="2.5" fill="#14508f"/>')
    I["istantanea"] = svg(
        '<rect x="3" y="9" width="26" height="18" rx="3" fill="url(#g)" stroke="#14508f"/>'
        '<rect x="11" y="5" width="10" height="5" rx="1.5" fill="url(#g)" stroke="#14508f"/>'
        '<circle cx="16" cy="18" r="6" fill="#fff" stroke="#14508f"/><circle cx="16" cy="18" r="3" fill="#2b8ae0"/>',
        grad("g", "blu"))
    I["clona"] = svg(
        '<rect x="3" y="3" width="17" height="17" rx="2" fill="url(#g)" stroke="#106c85"/>'
        '<rect x="12" y="12" width="17" height="17" rx="2" fill="url(#g)" stroke="#106c85"/>', grad("g", "ciano"))
    I["elimina"] = forma("M6 9 L9 6 L16 13 L23 6 L26 9 L19 16 L26 23 L23 26 L16 19 L9 26 L6 23 L13 16 Z", "rosso")
    I["ripristina"] = svg(
        '<path d="M8 12 A10 10 0 1 1 8 22" fill="none" stroke="#2a6e0c" stroke-width="5" stroke-linecap="round"/>'
        '<path d="M8 12 A10 10 0 1 1 8 22" fill="none" stroke="url(#g)" stroke-width="3" stroke-linecap="round"/>'
        '<path d="M2 9 L10 6 L10 15 Z" fill="#4fbf1f" stroke="#2a6e0c"/>', grad("g", "verde"))
    I["proprieta"] = svg(
        '<rect x="5" y="3" width="22" height="26" rx="2" fill="#fff" stroke="#6b6b6b"/>'
        '<path d="M9 10h14M9 15h14M9 20h10" stroke="#2b8ae0" stroke-width="2"/>')
    # --- striscia strumenti a sinistra ---
    I["tool-home"] = svg(
        '<path d="M4 15 L16 5 L28 15 V28 H4 Z" fill="url(#g)" stroke="#14508f" stroke-linejoin="round"/>'
        '<rect x="13" y="19" width="6" height="9" fill="#fff" stroke="#14508f"/>', grad("g", "blu"))
    I["tool-macchine"] = scatola("blu")
    I["tool-estensioni"] = svg(
        '<path d="M5 11 H12 A3 3 0 1 1 18 11 H25 V18 A3 3 0 1 1 25 24 V28 H5 Z" fill="url(#g)" stroke="#14508f" stroke-linejoin="round"/>',
        grad("g", "blu"))
    I["tool-supporti"] = disco("blu")
    I["tool-rete"] = svg(
        '<rect x="12" y="3" width="8" height="7" rx="1" fill="url(#g)" stroke="#14508f"/>'
        '<rect x="3" y="21" width="8" height="7" rx="1" fill="url(#g)" stroke="#14508f"/>'
        '<rect x="21" y="21" width="8" height="7" rx="1" fill="url(#g)" stroke="#14508f"/>'
        '<path d="M16 10 V16 M7 21 V16 H25 V21" fill="none" stroke="#14508f" stroke-width="1.6"/>', grad("g", "blu"))
    # barra di stato della finestra della macchina
    I["stato-tastiera"] = svg(
        '<rect x="3" y="3" width="26" height="26" rx="4" fill="url(#g)" stroke="#106c85"/>'
        '<path d="M16 8 V22 M10 17 L16 23 L22 17" fill="none" stroke="#0b2f4a" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round"/>', grad("g", "ciano"))
    I["stato-mouse"] = svg(
        '<rect x="8" y="3" width="16" height="26" rx="8" fill="url(#g)" stroke="#14508f"/>'
        '<path d="M8 14 H24 M16 3 V14" fill="none" stroke="#14508f" stroke-width="1.4"/>', grad("g", "blu"))
    I["stato-registrazione"] = svg(
        '<rect x="3" y="8" width="18" height="16" rx="2" fill="url(#g)" stroke="#14508f"/>'
        '<path d="M21 14 L29 9 V23 L21 18 Z" fill="url(#g)" stroke="#14508f" stroke-linejoin="round"/>'
        '<circle cx="12" cy="16" r="4" fill="#e0402b"/>', grad("g", "blu"))
    I["tool-cloud"] = svg(
        '<path d="M9 25 A6 6 0 0 1 8 13 A8 8 0 0 1 23 11 A6 6 0 0 1 24 25 Z" fill="url(#g)" stroke="#14508f"/>',
        grad("g", "blu"))
    I["tool-risorse"] = svg(
        '<rect x="3" y="4" width="26" height="24" rx="2" fill="#fff" stroke="#14508f"/>'
        '<path d="M5 22 L11 15 L16 19 L22 9 L27 14" fill="none" stroke="#2b8ae0" stroke-width="2.2" stroke-linejoin="round"/>'
        '<path d="M5 22 L11 15 L16 19 L22 9 L27 14 V26 H5 Z" fill="url(#g)" opacity=".6"/>', grad("g", "blu"))
    I["tool-testo"] = svg(
        '<path d="M10 8h18M10 16h18M10 24h18" stroke="#14508f" stroke-width="2.5" stroke-linecap="round"/>'
        '<rect x="3" y="6" width="4" height="4" fill="#2b8ae0"/><rect x="3" y="14" width="4" height="4" fill="#2b8ae0"/>'
        '<rect x="3" y="22" width="4" height="4" fill="#2b8ae0"/>')
    # --- schede della VM ---
    I["tab-dettagli"] = monitor("blu")
    I["tab-istantanee"] = I["istantanea"]
    I["tab-registri"] = svg(
        '<rect x="6" y="3" width="20" height="26" rx="2" fill="#fff" stroke="#14508f"/>'
        '<path d="M10 9h12M10 14h12M10 19h12M10 24h7" stroke="#2b8ae0" stroke-width="1.8"/>')
    I["tab-risorse"] = I["tool-risorse"]
    I["tab-file"] = svg(
        '<path d="M3 8 H12 L14 11 H29 V27 H3 Z" fill="url(#g)" stroke="#8f7208" stroke-linejoin="round"/>'
        '<path d="M3 13 H29" stroke="#8f7208" stroke-width=".8"/>', grad("g", "giallo"))
    # --- sezioni dei dettagli (16px) ---
    I["sez-generale"] = monitor("blu")
    I["sez-sistema"] = svg(
        '<rect x="5" y="5" width="22" height="22" rx="2" fill="url(#g)" stroke="#14508f"/>'
        '<rect x="10" y="10" width="12" height="12" fill="#1e3550"/>'
        '<path d="M8 2v3M13 2v3M19 2v3M24 2v3M8 27v3M13 27v3M19 27v3M24 27v3M2 8h3M2 13h3M2 19h3M2 24h3M27 8h3M27 13h3M27 19h3M27 24h3" stroke="#14508f" stroke-width="1.5"/>',
        grad("g", "blu"))
    I["sez-schermo"] = monitor("blu")
    I["sez-anteprima"] = monitor("blu")
    I["sez-archiviazione"] = disco("blu")
    I["sez-audio"] = svg(
        '<path d="M4 12 H10 L18 5 V27 L10 20 H4 Z" fill="url(#g)" stroke="#14508f" stroke-linejoin="round"/>'
        '<path d="M22 11 A7 7 0 0 1 22 21 M25 7 A12 12 0 0 1 25 25" fill="none" stroke="#14508f" stroke-width="2" stroke-linecap="round"/>',
        grad("g", "blu"))
    I["sez-rete"] = svg(
        '<rect x="10" y="3" width="19" height="14" rx="1.5" fill="url(#g)" stroke="#14508f"/>'
        '<rect x="3" y="13" width="19" height="14" rx="1.5" fill="url(#g)" stroke="#14508f"/>', grad("g", "blu"))
    I["sez-usb"] = svg(
        '<path d="M16 3 V25 M16 10 L9 15 V18 M16 13 L23 17 V20" fill="none" stroke="#14508f" stroke-width="2.2" stroke-linecap="round"/>'
        '<path d="M12 6 L16 1 L20 6 Z" fill="#2b8ae0"/><circle cx="16" cy="27" r="3.5" fill="url(#g)" stroke="#14508f"/>'
        '<rect x="7" y="18" width="4" height="4" fill="#2b8ae0"/><circle cx="23" cy="21" r="2.4" fill="#2b8ae0"/>',
        grad("g", "blu"))
    I["sez-cartelle"] = svg(
        '<path d="M3 8 H12 L14 11 H29 V27 H3 Z" fill="url(#g)" stroke="#14508f" stroke-linejoin="round"/>'
        '<path d="M3 13 H29" stroke="#14508f" stroke-width=".8"/>', grad("g", "blu"))
    I["sez-descrizione"] = svg(
        '<path d="M5 5 H27 V22 H14 L8 28 V22 H5 Z" fill="url(#g)" stroke="#14508f" stroke-linejoin="round"/>'
        '<path d="M9 11h14M9 16h10" stroke="#fff" stroke-width="2"/>', grad("g", "blu"))
    I["sez-seriali"] = svg(
        '<path d="M4 8 H28 L25 24 H7 Z" fill="url(#g)" stroke="#14508f" stroke-linejoin="round"/>'
        '<circle cx="10" cy="13" r="1.6" fill="#14508f"/><circle cx="16" cy="13" r="1.6" fill="#14508f"/>'
        '<circle cx="22" cy="13" r="1.6" fill="#14508f"/><circle cx="13" cy="19" r="1.6" fill="#14508f"/>'
        '<circle cx="19" cy="19" r="1.6" fill="#14508f"/>', grad("g", "blu"))
    I["sez-interfaccia"] = svg(
        '<rect x="3" y="4" width="26" height="24" rx="2" fill="#fff" stroke="#14508f"/>'
        '<rect x="3" y="4" width="26" height="6" fill="url(#g)" stroke="#14508f"/>'
        '<rect x="6" y="13" width="9" height="12" fill="#cfe6fb" stroke="#2b8ae0"/>', grad("g", "blu"))
    # --- stati della VM (16px) ---
    I["stato-spenta"] = svg(
        '<circle cx="16" cy="16" r="13" fill="url(#g)" stroke="#14508f"/>'
        '<path d="M11 10 A8 8 0 1 0 21 10" fill="none" stroke="#fff" stroke-width="2.6" stroke-linecap="round"/>'
        '<path d="M16 6 V16" stroke="#fff" stroke-width="2.6" stroke-linecap="round"/>', grad("g", "blu"))
    I["stato-in-esecuzione"] = svg(
        '<circle cx="16" cy="16" r="13" fill="url(#g)" stroke="#2a6e0c"/><path d="M12 9 L23 16 L12 23 Z" fill="#fff"/>',
        grad("g", "verde"))
    I["stato-in-pausa"] = svg(
        '<circle cx="16" cy="16" r="13" fill="url(#g)" stroke="#9a5208"/>'
        '<rect x="10.5" y="9" width="4" height="14" fill="#fff"/><rect x="17.5" y="9" width="4" height="14" fill="#fff"/>',
        grad("g", "arancio"))
    I["stato-salvata"] = svg(
        '<circle cx="16" cy="16" r="13" fill="url(#g)" stroke="#4a2390"/>'
        '<path d="M10 9 H20 L23 12 V23 H10 Z" fill="#fff"/><rect x="13" y="9" width="6" height="4" fill="#8a55e0"/>',
        grad("g", "viola"))
    I["stato-interrotta"] = svg(
        '<circle cx="16" cy="16" r="13" fill="url(#g)" stroke="#8f1a0e"/><path d="M16 8 V18" stroke="#fff" stroke-width="3" stroke-linecap="round"/><circle cx="16" cy="23" r="1.8" fill="#fff"/>',
        grad("g", "rosso"))
    # --- sistemi operativi (generiche, niente loghi registrati) ---
    def so(col, sigla, badge="64"):
        scuro = PALETTE[col][2]
        corpo = (f'<rect x="1" y="1" width="30" height="30" rx="2" fill="url(#g)" stroke="{scuro}"/>'
                 f'<text x="16" y="22" font-family="DejaVu Sans, sans-serif" font-size="{13 if len(sigla) < 3 else 10}" '
                 f'font-weight="bold" fill="#fff" text-anchor="middle">{sigla}</text>')
        if badge:
            corpo += ('<rect x="1" y="1" width="13" height="8" fill="#222" opacity=".85"/>'
                      f'<text x="7.5" y="7.6" font-family="DejaVu Sans, sans-serif" font-size="6.5" font-weight="bold" '
                      f'fill="#fff" text-anchor="middle">{badge}</text>')
        return svg(corpo, grad("g", col))
    I["os-linux"] = so("grigio", "L")
    I["os-ubuntu"] = so("arancio", "U")
    I["os-debian"] = so("rosso", "D")
    I["os-fedora"] = so("blu", "F")
    I["os-arch"] = so("ciano", "A")
    I["os-mint"] = so("verde", "M")
    I["os-opensuse"] = so("verde", "S")
    I["os-alpine"] = so("blu", "Al")
    I["os-kali"] = so("blu", "K")
    I["os-windows"] = so("blu", "W")
    I["os-windows11"] = so("blu", "11")
    I["os-windows10"] = so("blu", "10")
    I["os-bsd"] = so("rosso", "BSD")
    I["os-altro"] = so("grigio", "?")
    I["os-altro32"] = so("grigio", "?", "32")
    # --- illustrazione della pagina Home: una bisarca che trasporta macchine virtuali ---
    I["home-illustrazione"] = svg(
        '<circle cx="16" cy="16" r="15.3" fill="#cfe2f3" stroke="#2c3e66" stroke-width="1.2"/>'
        '<circle cx="16" cy="16" r="13.8" fill="none" stroke="#e8c45a" stroke-width=".6"/>'
        '<circle cx="23" cy="8" r="3.2" fill="#f5a623" opacity=".9"/>'
        '<path d="M2 22 H30" stroke="#6b8e4e" stroke-width="5" opacity=".55"/>'
        # pianale inferiore e superiore
        '<rect x="5" y="19.2" width="16" height="1.2" fill="#3a4a66"/>'
        '<path d="M5 14.2 L21 13.2" stroke="#3a4a66" stroke-width="1.1"/>'
        '<path d="M6 14.2 V19.2 M20 13.3 V19.2" stroke="#3a4a66" stroke-width=".7"/>'
        # cabina
        '<path d="M21 13.5 H25 L27.5 16.5 V20.4 H21 Z" fill="#d9534f" stroke="#7a2320" stroke-width=".5"/>'
        '<path d="M22 14.4 H24.6 L26.4 16.5 H22 Z" fill="#dff1ff"/>'
        # scatole (VM) caricate
        '<g stroke="#14508f" stroke-width=".4">'
        '<path d="M7 17.2 L9.5 16 L12 17.2 V19.2 H7 Z" fill="#5aa9ee"/>'
        '<path d="M13 17.2 L15.5 16 L18 17.2 V19.2 H13 Z" fill="#7cc35a"/>'
        '<path d="M8 12.2 L10.5 11 L13 12.2 V14 H8 Z" fill="#f39a1e"/>'
        '<path d="M14 11.8 L16.5 10.6 L19 11.8 V13.5 H14 Z" fill="#8a55e0"/></g>'
        # ruote
        '<g fill="#2b2b2b"><circle cx="8" cy="21.3" r="1.5"/><circle cx="12" cy="21.3" r="1.5"/>'
        '<circle cx="18" cy="21.3" r="1.5"/><circle cx="25.3" cy="21.3" r="1.5"/></g>'
        '<g fill="#bbb"><circle cx="8" cy="21.3" r=".5"/><circle cx="12" cy="21.3" r=".5"/>'
        '<circle cx="18" cy="21.3" r=".5"/><circle cx="25.3" cy="21.3" r=".5"/></g>', size=256)
    # --- finestra Impostazioni ---
    I["ok"] = forma("M3 17 L8 12 L13 17 L25 5 L30 10 L13 27 Z", "verde")
    I["annulla"] = I["elimina"]
    I["aiuto"] = svg(
        '<circle cx="16" cy="16" r="13" fill="#fff" stroke="#8f1a0e" stroke-width="1"/>'
        '<circle cx="16" cy="16" r="13" fill="none" stroke="#e0402b" stroke-width="6" stroke-dasharray="10.2 10.2"/>'
        '<circle cx="16" cy="16" r="7" fill="#fff" stroke="#8f1a0e" stroke-width="1"/>')
    I["su"] = freccia("blu", "su")
    I["giu"] = freccia("blu", "giu")
    I["rigenera"] = svg(
        '<path d="M26 12 A10 10 0 1 0 26 20" fill="none" stroke="#14508f" stroke-width="5" stroke-linecap="round"/>'
        '<path d="M26 12 A10 10 0 1 0 26 20" fill="none" stroke="url(#g)" stroke-width="3" stroke-linecap="round"/>'
        '<path d="M30 4 L30 14 L20 13 Z" fill="#2b8ae0" stroke="#14508f"/>', grad("g", "blu"))
    I["cartella"] = I["tab-file"]
    I["cd"] = cd()
    I["floppy"] = svg(
        '<path d="M4 4 H24 L28 8 V28 H4 Z" fill="url(#g)" stroke="#14508f" stroke-linejoin="round"/>'
        '<rect x="9" y="4" width="12" height="8" fill="#e8e8e8" stroke="#14508f" stroke-width=".7"/>'
        '<rect x="8" y="17" width="16" height="11" fill="#fff" stroke="#14508f" stroke-width=".7"/>', grad("g", "blu"))
    I["disco"] = disco("blu")
    I["controller"] = svg(
        '<rect x="3" y="8" width="26" height="16" rx="2" fill="url(#g)" stroke="#14508f"/>'
        '<path d="M8 24 v4 M13 24 v4 M18 24 v4 M23 24 v4" stroke="#14508f" stroke-width="2"/>'
        '<rect x="7" y="12" width="9" height="8" fill="#1e3550"/>', grad("g", "blu"))
    I["aggiungi-controller"] = svg(
        '<rect x="3" y="8" width="22" height="14" rx="2" fill="url(#g)" stroke="#14508f"/>'
        '<path d="M8 22 v4 M13 22 v4 M18 22 v4" stroke="#14508f" stroke-width="2"/>'
        '<circle cx="24" cy="23" r="7" fill="#4fbf1f" stroke="#2a6e0c"/><path d="M24 19 V27 M20 23 H28" stroke="#fff" stroke-width="2.4"/>',
        grad("g", "blu"))
    I["rimuovi-controller"] = svg(
        '<rect x="3" y="8" width="22" height="14" rx="2" fill="url(#g)" stroke="#14508f"/>'
        '<path d="M8 22 v4 M13 22 v4 M18 22 v4" stroke="#14508f" stroke-width="2"/>'
        '<circle cx="24" cy="23" r="7" fill="#e0402b" stroke="#8f1a0e"/><path d="M20 23 H28" stroke="#fff" stroke-width="2.4"/>',
        grad("g", "blu"))
    I["aggiungi-collegamento"] = svg(
        '<rect x="3" y="4" width="20" height="18" rx="3" fill="url(#g)" stroke="#14508f"/>'
        '<circle cx="13" cy="13" r="4.5" fill="#fff" stroke="#14508f"/>'
        '<circle cx="24" cy="23" r="7" fill="#4fbf1f" stroke="#2a6e0c"/><path d="M24 19 V27 M20 23 H28" stroke="#fff" stroke-width="2.4"/>',
        grad("g", "blu"))
    I["rimuovi-collegamento"] = svg(
        '<rect x="3" y="4" width="20" height="18" rx="3" fill="url(#g)" stroke="#14508f"/>'
        '<circle cx="13" cy="13" r="4.5" fill="#fff" stroke="#14508f"/>'
        '<circle cx="24" cy="23" r="7" fill="#e0402b" stroke="#8f1a0e"/><path d="M20 23 H28" stroke="#fff" stroke-width="2.4"/>',
        grad("g", "blu"))
    I["modifica"] = svg(
        '<path d="M6 26 L8 19 L22 5 L27 10 L13 24 Z" fill="url(#g)" stroke="#9a5208" stroke-linejoin="round"/>'
        '<path d="M6 26 L8 19 L13 24 Z" fill="#555"/>', grad("g", "arancio"))
    I["avviso"] = svg(
        '<path d="M16 3 L30 28 H2 Z" fill="url(#g)" stroke="#8f7208" stroke-linejoin="round"/>'
        '<path d="M16 11 V20" stroke="#222" stroke-width="3" stroke-linecap="round"/><circle cx="16" cy="24.5" r="1.8" fill="#222"/>',
        grad("g", "giallo"))
    I["cerca"] = svg(
        '<circle cx="13" cy="13" r="8" fill="#e8f4ff" stroke="#14508f" stroke-width="2.5"/>'
        '<path d="M19 19 L28 28" stroke="#14508f" stroke-width="4" stroke-linecap="round"/>')
    # --- procedure guidate: striscia verticale a sinistra (originale) ---
    I["procedura-illustrazione"] = (
        '<svg xmlns="http://www.w3.org/2000/svg" width="145" height="500" viewBox="0 0 145 500">'
        '<defs><linearGradient id="cielo" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#dcebf7"/><stop offset="1" stop-color="#f4f1ea"/></linearGradient>'
        '<linearGradient id="prato" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#f3d37a"/><stop offset="1" stop-color="#efc65e"/></linearGradient></defs>'
        '<rect width="145" height="500" fill="url(#cielo)"/>'
        # sole e nuvole a tratto
        '<circle cx="104" cy="70" r="20" fill="#f7b84a" opacity=".85"/>'
        '<g fill="none" stroke="#ffffff" stroke-width="3" stroke-linecap="round" opacity=".9">'
        '<path d="M14 120 q12 -14 26 -4 q10 -12 24 0 q10 -4 14 4"/>'
        '<path d="M70 165 q10 -10 20 -2 q8 -9 18 0 q8 -3 11 3"/></g>'
        # colline
        '<path d="M0 300 Q40 262 80 286 T145 270 V500 H0 Z" fill="#b9d19a"/>'
        '<path d="M0 320 Q50 296 100 312 T145 306 V500 H0 Z" fill="#a3c383"/>'
        # terreno giallo e strada
        '<rect y="330" width="145" height="170" fill="url(#prato)"/>'
        '<rect y="352" width="145" height="26" fill="#8d8d8d"/>'
        '<path d="M6 365 H26 M42 365 H62 M78 365 H98 M114 365 H134" stroke="#f5f5f5" stroke-width="2.5"/>'
        # bisarca: pianale basso, pianale alto inclinato, cabina
        '<g transform="translate(6 290)">'
        '<rect x="4" y="52" width="88" height="5" fill="#34435f"/>'
        '<path d="M4 30 L92 24" stroke="#34435f" stroke-width="4"/>'
        '<path d="M9 30 V52 M48 27 V52 M88 24 V52" stroke="#34435f" stroke-width="2.4"/>'
        '<path d="M92 26 H112 L126 42 V60 H92 Z" fill="#d9534f" stroke="#7a2320" stroke-width="1.5"/>'
        '<path d="M97 31 H110 L119 42 H97 Z" fill="#dff1ff"/>'
        # macchine virtuali caricate (scatole colorate)
        '<g stroke="#14508f" stroke-width="1.4">'
        '<path d="M12 42 L22 36 L32 42 V52 H12 Z" fill="#5aa9ee"/>'
        '<path d="M40 42 L50 36 L60 42 V52 H40 Z" fill="#7cc35a"/>'
        '<path d="M66 42 L76 36 L86 42 V52 H66 Z" fill="#8a55e0"/>'
        '<path d="M18 22 L28 16 L38 22 V30 H18 Z" fill="#f39a1e"/>'
        '<path d="M52 20 L62 14 L72 20 V27 H52 Z" fill="#e0402b"/></g>'
        '<g fill="#2b2b2b"><circle cx="18" cy="62" r="7"/><circle cx="36" cy="62" r="7"/>'
        '<circle cx="74" cy="62" r="7"/><circle cx="114" cy="62" r="7"/></g>'
        '<g fill="#c4c4c4"><circle cx="18" cy="62" r="2.5"/><circle cx="36" cy="62" r="2.5"/>'
        '<circle cx="74" cy="62" r="2.5"/><circle cx="114" cy="62" r="2.5"/></g></g>'
        '</svg>\n')
    # contatori dell'intestazione di un gruppo (sottogruppi, macchine), scuri e
    # bianchi per la riga selezionata
    for suff, col in (("", "#3c3c3c"), ("-b", "#ffffff")):
        I["conta-gruppi" + suff] = svg(
            f'<rect x="10" y="4" width="17" height="17" rx="2" fill="none" stroke="{col}" stroke-width="2.4"/>'
            f'<rect x="5" y="11" width="17" height="17" rx="2" fill="none" stroke="{col}" stroke-width="2.4"/>')
        I["conta-macchine" + suff] = svg(
            f'<rect x="5" y="5" width="22" height="22" rx="3" fill="none" stroke="{col}" stroke-width="2.4"/>')
    # barra «Cerca» sotto l'elenco: chiudi (X azzurra), precedente e successivo
    # (lente con freccia verde)
    I["cerca-chiudi"] = svg(
        '<path d="M8 8L24 24M24 8L8 24" stroke="#1d6fb8" stroke-width="5" stroke-linecap="round"/>'
        '<path d="M8 8L24 24M24 8L8 24" stroke="#7fc0f0" stroke-width="2.2" stroke-linecap="round"/>')
    for nome, freccia_d in (("cerca-precedente", "M4 22l7-6v4h8v4h-8v4z"), ("cerca-successivo", "M28 22l-7-6v4h-8v4h8v4z")):
        I[nome] = svg(
            '<circle cx="14" cy="12" r="8" fill="#e8f4ff" stroke="#2a6fb0" stroke-width="2.5"/>'
            '<path d="M20 18l5 5" stroke="#2a6fb0" stroke-width="3" stroke-linecap="round"/>'
            f'<path d="{freccia_d}" fill="url(#g)" stroke="#2f7a1a" stroke-width="1"/>', grad("g", "verde"))
    # illustrazione di «Clona macchina virtuale»: prato verde e due macchine
    # virtuali identiche, l'originale e la sua copia tratteggiata
    I["clona-illustrazione"] = (
        '<svg xmlns="http://www.w3.org/2000/svg" width="145" height="500" viewBox="0 0 145 500">'
        '<defs><linearGradient id="prato" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#9cc47a"/><stop offset="1" stop-color="#6f9e52"/></linearGradient></defs>'
        '<rect width="145" height="500" fill="url(#prato)"/>'
        '<g fill="none" stroke="#ffffff" stroke-opacity=".18" stroke-width="2">'
        '<circle cx="20" cy="40" r="30"/><circle cx="20" cy="40" r="18"/><circle cx="120" cy="420" r="36"/><circle cx="120" cy="420" r="22"/></g>'
        # originale
        '<g transform="translate(18 120)" stroke="#14508f" stroke-width="2">'
        '<rect x="0" y="0" width="70" height="52" rx="4" fill="#5aa9ee"/>'
        '<rect x="6" y="6" width="58" height="34" fill="#1e3550"/>'
        '<path d="M24 52 V62 M46 52 V62 M14 62 H56" stroke-linecap="round"/></g>'
        # copia
        '<g transform="translate(58 230)" stroke="#ffffff" stroke-width="2" stroke-dasharray="5 3">'
        '<rect x="0" y="0" width="70" height="52" rx="4" fill="#5aa9ee" fill-opacity=".55"/>'
        '<rect x="6" y="6" width="58" height="34" fill="#1e3550" fill-opacity=".55"/>'
        '<path d="M24 52 V62 M46 52 V62 M14 62 H56" stroke-linecap="round"/></g>'
        # freccia curva dall'originale alla copia
        '<path d="M52 192 C52 222 70 232 86 222" fill="none" stroke="#ffffff" stroke-width="3" stroke-linecap="round"/>'
        '<path d="M82 214 L92 220 L82 228 Z" fill="#ffffff"/>'
        '</svg>\n')
    # --- procedura Importa ---
    I["ram"] = svg(
        '<rect x="2" y="9" width="28" height="13" rx="1.5" fill="url(#g)" stroke="#2a6e0c"/>'
        '<g fill="#1e3550"><rect x="5" y="12" width="5" height="6"/><rect x="13.5" y="12" width="5" height="6"/><rect x="22" y="12" width="5" height="6"/></g>'
        '<path d="M5 22v3M8 22v3M11 22v3M14 22v3M18 22v3M21 22v3M24 22v3M27 22v3" stroke="#8f7208" stroke-width="1.6"/>',
        grad("g", "verde"))
    I["importa-illustrazione"] = (
        '<svg xmlns="http://www.w3.org/2000/svg" width="145" height="500" viewBox="0 0 145 500">'
        '<defs><linearGradient id="mare" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#7fb8d8"/><stop offset="1" stop-color="#2f6c96"/></linearGradient></defs>'
        '<rect width="145" height="500" fill="url(#mare)"/>'
        '<g fill="none" stroke="#ffffff" stroke-opacity=".2" stroke-width="2">'
        '<path d="M-10 60 Q20 45 50 60 T110 60 T170 60 M-10 78 Q20 63 50 78 T110 78 T170 78"/>'
        '<path d="M-10 420 Q20 405 50 420 T110 420 T170 420 M-10 438 Q20 423 50 438 T110 438 T170 438"/></g>'
        # la macchina che scende nella cassa
        '<g transform="translate(37 105)" stroke="#14508f" stroke-width="2">'
        '<rect x="0" y="0" width="70" height="52" rx="4" fill="#5aa9ee"/>'
        '<rect x="6" y="6" width="58" height="34" fill="#1e3550"/>'
        '<path d="M24 52 V62 M46 52 V62 M14 62 H56" stroke-linecap="round"/></g>'
        '<path d="M60 185 H84 V215 H100 L72 246 L44 215 H60 Z" fill="#f7b944" stroke="#9a5208" stroke-width="2" stroke-linejoin="round"/>'
        '<g stroke="#7a4a12" stroke-width="2" stroke-linejoin="round"><path d="M22 262 L38 252 M122 262 L106 252" fill="none"/>'
        '<rect x="22" y="262" width="100" height="62" fill="#d99a4e"/><path d="M22 280 H122 M22 302 H122" fill="none"/>'
        '<path d="M34 262 V324 M110 262 V324" fill="none"/></g>'
        '</svg>\n')
    I["esporta-illustrazione"] = (
        '<svg xmlns="http://www.w3.org/2000/svg" width="145" height="500" viewBox="0 0 145 500">'
        '<defs><linearGradient id="mare" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#7fb8d8"/><stop offset="1" stop-color="#2f6c96"/></linearGradient></defs>'
        '<rect width="145" height="500" fill="url(#mare)"/>'
        '<g fill="none" stroke="#ffffff" stroke-opacity=".2" stroke-width="2">'
        '<path d="M-10 60 Q20 45 50 60 T110 60 T170 60 M-10 78 Q20 63 50 78 T110 78 T170 78"/>'
        '<path d="M-10 420 Q20 405 50 420 T110 420 T170 420 M-10 438 Q20 423 50 438 T110 438 T170 438"/></g>'
        # la macchina che esce dalla cassa
        '<g transform="translate(37 105)" stroke="#14508f" stroke-width="2">'
        '<rect x="0" y="0" width="70" height="52" rx="4" fill="#5aa9ee"/>'
        '<rect x="6" y="6" width="58" height="34" fill="#1e3550"/>'
        '<path d="M24 52 V62 M46 52 V62 M14 62 H56" stroke-linecap="round"/></g>'
        '<path d="M60 246 H84 V216 H100 L72 185 L44 216 H60 Z" fill="#6db5f2" stroke="#14508f" stroke-width="2" stroke-linejoin="round"/>'
        '<g stroke="#7a4a12" stroke-width="2" stroke-linejoin="round"><path d="M22 262 L38 252 M122 262 L106 252" fill="none"/>'
        '<rect x="22" y="262" width="100" height="62" fill="#d99a4e"/><path d="M22 280 H122 M22 302 H122" fill="none"/>'
        '<path d="M34 262 V324 M110 262 V324" fill="none"/></g>'
        '</svg>\n')
    # --- sezioni delle Preferenze ---
    I["pref-input"] = svg(
        '<g transform="rotate(-35 16 16)"><rect x="2" y="10" width="28" height="12" rx="2" fill="url(#g)" stroke="#14508f"/>'
        '<g fill="#fff"><rect x="5" y="12.5" width="3" height="3"/><rect x="9.5" y="12.5" width="3" height="3"/><rect x="14" y="12.5" width="3" height="3"/>'
        '<rect x="18.5" y="12.5" width="3" height="3"/><rect x="23" y="12.5" width="3" height="3"/><rect x="8" y="17" width="16" height="2.5"/></g></g>',
        grad("g", "blu"))
    I["pref-aggiornamento"] = svg(
        '<circle cx="16" cy="16" r="14" fill="url(#g)" stroke="#14508f"/>'
        '<path d="M9 14 A7.5 7.5 0 0 1 22.5 12" fill="none" stroke="#fff" stroke-width="2.4" stroke-linecap="round"/>'
        '<path d="M24.5 7.5 L23.5 13.5 L18 11.5 Z" fill="#fff"/>'
        '<path d="M23 18 A7.5 7.5 0 0 1 9.5 20" fill="none" stroke="#fff" stroke-width="2.4" stroke-linecap="round"/>'
        '<path d="M7.5 24.5 L8.5 18.5 L14 20.5 Z" fill="#fff"/>',
        grad("g", "blu"))
    I["pref-lingua"] = svg(
        '<circle cx="16" cy="16" r="14" fill="url(#g)" stroke="#14508f"/>'
        '<path d="M6 10 C10 8 11 12 14 11 C16 10 15 6 18 5 M5 19 C9 17 11 21 9 25 M20 27 C19 22 23 20 26 21 M28 13 C24 13 22 16 19 15" '
        'fill="none" stroke="#fff" stroke-width="1.6" stroke-linecap="round"/>',
        grad("g", "blu"))
    I["pref-proxy"] = svg(
        '<rect x="7" y="3" width="18" height="26" rx="1.5" fill="url(#g)" stroke="#14508f"/>'
        '<g fill="#1e3550"><rect x="9.5" y="6" width="13" height="4"/><rect x="9.5" y="12" width="13" height="4"/><rect x="9.5" y="18" width="13" height="4"/></g>'
        '<g fill="#7dff7d"><circle cx="20.5" cy="8" r="1"/><circle cx="20.5" cy="14" r="1"/><circle cx="20.5" cy="20" r="1"/></g>'
        '<path d="M11 25.5 H21" stroke="#fff" stroke-width="1.4"/>',
        grad("g", "blu"))
    # --- strumento Rete: una scheda di rete con un simbolo in basso a destra ---
    scheda = (
        '<path d="M1.5 2.5V22" stroke="#6b6b6b" stroke-width="2"/>'
        '<rect x="3" y="4" width="26" height="15" rx="1" fill="url(#s)" stroke="#14508f"/>'
        '<rect x="6" y="7" width="7" height="6" fill="#fff" stroke="#14508f"/>'
        '<path d="M16 8h9M16 11h6" stroke="#14508f"/>'
        '<path d="M7 19v3h12v-3" fill="#f2c94c" stroke="#8a6d10"/>')
    cielo = (
        '<linearGradient id="s" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#b9e2ff"/><stop offset="1" stop-color="#4aa3e8"/></linearGradient>')
    I["rete-crea"] = svg(
        scheda +
        '<path d="M18 13h5v5h5v5h-5v5h-5v-5h-5v-5h5z" fill="url(#g)" stroke="#2a6e0c" stroke-linejoin="round"/>',
        cielo +
        '<linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#b6f27a"/><stop offset="1" stop-color="#4fbf1f"/></linearGradient>')
    I["rete-rimuovi"] = svg(
        scheda +
        '<path d="M12.5 16 15.5 13 20.500 18 25.500 13 28.500 16 23.500 21 28.500 26 25.500 29 20.500 24 15.500 29 12.500 26 17.500 21Z" fill="url(#g)" stroke="#8f1a0e" stroke-linejoin="round"/>',
        cielo +
        '<linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ff9a8a"/><stop offset="1" stop-color="#e0402b"/></linearGradient>')
    I["rete-proprieta"] = svg(
        scheda +
        '<path d="M28.8 19.4L28.8 22.6L26.0 24.3L24.3 26.0L22.6 28.8L19.4 28.8L17.7 26.0L16.0 24.3L13.2 22.6L13.2 19.4L16.0 17.7L17.7 16.0L19.4 13.2L22.6 13.2L24.3 16.0L26.0 17.7Z" fill="url(#g)" stroke="#8a5a00" stroke-linejoin="round"/><circle cx="21" cy="21" r="2.6" fill="#fff" stroke="#8a5a00"/>',
        cielo +
        '<linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffd98a"/><stop offset="1" stop-color="#f0a020"/></linearGradient>')
    # --- applicazione ---
    I["bisarca"] = svg(
        '<rect x="1" y="1" width="30" height="30" rx="6" fill="url(#g)" stroke="#14508f"/>'
        '<rect x="4" y="18" width="17" height="1.4" fill="#fff"/><path d="M4 12.5 L21 11.5" stroke="#fff" stroke-width="1.3"/>'
        '<path d="M21 12 H25 L28 15.5 V20 H21 Z" fill="#fff"/>'
        '<path d="M6 16 L8.5 14.6 L11 16 V18 H6 Z M12.5 16 L15 14.6 L17.5 16 V18 H12.5 Z M8 10.6 L10.5 9.2 L13 10.6 V12.2 H8 Z" fill="#ffd27a"/>'
        '<g fill="#fff"><circle cx="8" cy="22" r="2"/><circle cx="17" cy="22" r="2"/><circle cx="25" cy="22" r="2"/></g>',
        grad("g", "blu"), size=128)
    return I


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for nome, contenuto in icone().items():
        (OUT / f"{nome}.svg").write_text(contenuto, encoding="utf-8")
    print(f"{len(icone())} icone scritte in {OUT}")


if __name__ == "__main__":
    main()
