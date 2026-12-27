#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
"""Disegna le icone dei menu in data/icons: alcune nuove, altre composte da
un'icona che c'è già più un simbolo nell'angolo. Uso: dalla cartella del progetto."""
import re
D = "data/icons/"
TESTA = ('<!-- SPDX-License-Identifier: GPL-3.0-or-later -->\n<!-- Copyright (C) 2026 RedRider21 -->\n'
         '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="64" height="64" viewBox="0 0 32 32">')

def base(nome):
    s = open(D + nome + ".svg").read()
    m = re.search(r"<svg[^>]*>", s)
    vb = re.search(r'viewBox="([^"]+)"', m.group(0)).group(1)
    return f'<svg x="0" y="0" width="28" height="28" viewBox="{vb}">{s[m.end():s.rindex("</svg>")]}</svg>'

SIMBOLI = {
    "piu": '<path d="M20 14h6v6h6v6h-6v6h-6v-6h-6v-6h6z" fill="#73d216" stroke="#fff"/>',
    "via": '<path d="M17 17l14 14M31 17L17 31" stroke="#fff" stroke-width="7"/><path d="M17.5 17.5l13 13M30.5 17.5l-13 13" stroke="#e01b24" stroke-width="4.5"/>',
    "ingranaggio": '<circle cx="24" cy="24" r="7.5" fill="#f5a623" stroke="#fff"/><path d="M24 15v18M15 24h18M17.6 17.6l12.8 12.8M30.4 17.6L17.6 30.4" stroke="#f5a623" stroke-width="3"/><circle cx="24" cy="24" r="3" fill="#fff"/>',
    "freccia": '<path d="M14 21h8v-5l10 8-10 8v-5h-8z" fill="#1a5fb4" stroke="#fff"/>',
    "su": '<path d="M21 32v-8h-5l8-10 8 10h-5v8z" fill="#1a5fb4" stroke="#fff"/>',
    "copia": '<rect x="15" y="15" width="11" height="11" rx="1.5" fill="#5bc8e8" stroke="#fff"/><rect x="20" y="20" width="11" height="11" rx="1.5" fill="#5bc8e8" stroke="#fff"/>',
    "lente": '<path d="M27 27l4 4" stroke="#fff" stroke-width="6"/><path d="M27 27l4 4" stroke="#1a5fb4" stroke-width="4"/><circle cx="23" cy="23" r="6" fill="#dff0ff" stroke="#1a5fb4" stroke-width="2.5"/>',
    "giro": '<circle cx="24" cy="24" r="8" fill="#fff"/><path d="M29.5 21a6.3 6.3 0 1 0 .8 4.5" fill="none" stroke="#3584e4" stroke-width="3"/><path d="M31.5 15.5v7h-7z" fill="#3584e4"/>',
    "disco": '<path d="M15 15h14l3 3v14H15z" fill="#3584e4" stroke="#fff"/><path d="M18 15h9v6h-9z" fill="#fff"/><path d="M18 25h11v7H18z" fill="#dff0ff"/>',
    "tabella": '<rect x="14" y="14" width="17" height="17" fill="#fff" stroke="#14508f" stroke-width="1.500"/><path d="M14 19.500h17M14 25h17M19.500 14v17M25 14v17" stroke="#14508f" stroke-width="1.300"/>',
    "imbuto": '<path d="M13 14h20l-7.500 8.500V31l-5 2V22.500z" fill="#5bc8e8" stroke="#fff"/>',
    "nastro": '<path d="M17 14h13v19l-6.500-5-6.500 5z" fill="#3584e4" stroke="#fff"/>',
    "matita": '<path d="M16 32l1.5-6L27 16.500l5 5L22.500 31z" fill="#f5a623" stroke="#fff"/>',
}
COMPOSTE = {
    "supporto-aggiungi": ("tool-supporti", "piu"), "supporto-crea": ("nuova-supporto", None),
    "supporto-copia": ("tool-supporti", "copia"), "supporto-sposta": ("tool-supporti", "freccia"),
    "supporto-rimuovi": ("tool-supporti", "via"), "supporto-rilascia": ("tool-supporti", "su"),
    "supporto-cerca": ("tool-supporti", "lente"), "supporto-proprieta": ("tool-supporti", "ingranaggio"),
    "supporto-aggiorna": ("tool-supporti", "giro"),
    "estensione-installa": ("tool-estensioni", "piu"), "estensione-togli": ("tool-estensioni", "via"),
    "cloud-aggiungi": ("tool-cloud", "piu"), "cloud-importa": ("tool-cloud", "freccia"),
    "cloud-rimuovi": ("tool-cloud", "via"), "cloud-proprieta": ("tool-cloud", "ingranaggio"),
    "cloud-esporta": ("tool-cloud", "su"),
    "schermo-cattura": ("sez-schermo", "copia"), "schermo-virtuale": ("sez-schermo", "ingranaggio"),
    "risorse-esporta": ("tool-risorse", "disco"), "risorse-preferenze": ("tool-risorse", "ingranaggio"),
    "risorse-vai": ("tool-risorse", "freccia"), "risorse-colonne": ("tool-risorse", "tabella"),
    "registro-salva": ("tab-registri", "disco"), "registro-trova": ("tab-registri", "lente"),
    "registro-filtro": ("tab-registri", "imbuto"), "registro-segnalibri": ("tab-registri", "nastro"),
    "registro-preferenze": ("tab-registri", "ingranaggio"), "registro-aggiorna": ("tab-registri", "giro"),
    "registro-ricarica": ("tab-registri", "giro"),
    "istantanea-crea": ("istantanea", "piu"),
}
for n, b in (("ottico", "cd"), ("floppy", "floppy")):
    for k in ("aggiungi", "copia", "sposta", "rimuovi", "rilascia", "cerca", "proprieta", "aggiorna"):
        COMPOSTE[f"{n}-{k}"] = (b, COMPOSTE[f"supporto-{k}"][1])
COMPOSTE["ottico-modifica"] = ("cd", "matita")
GRUPPI = '<rect x="{0}" y="{1}" width="15" height="15" rx="2" fill="{2}" stroke="{3}" stroke-width="1.5"/>'
def gruppi():
    return (GRUPPI.format(11, 3, "#5b9bf0", "#1a4f9c") + GRUPPI.format(7, 8, "#f5a623", "#a86400") + GRUPPI.format(3, 13, "#73d216", "#3f7d00"))
MONITOR = '<rect x="2" y="4" width="28" height="19" rx="2" fill="#dbe9f8" stroke="#3a4a5c" stroke-width="2"/><path d="M11 28h10M16 23v5" stroke="#3a4a5c" stroke-width="2.500"/>'
IMBUTO = '<path d="M3 4h24L18 15v11l-6 3V15z" fill="#5bc8e8" stroke="#1a5fb4" stroke-width="1.500"/>'
NASTRO = '<path d="M6 3h16v25l-8-6-8 6z" fill="#5b9bf0" stroke="#1a4f9c" stroke-width="1.500"/>'
TONDO = '<circle cx="16" cy="16" r="15" fill="#5bc8e8"/><path d="M8 {0}l8 {1} 8 {2}" fill="none" stroke="#fff" stroke-width="4"/>'
NUOVE = {
    "filtro-aggiungi": IMBUTO + SIMBOLI["piu"], "filtro-togli": IMBUTO + SIMBOLI["via"],
    "segnalibro-vai": NASTRO + SIMBOLI["freccia"], "segnalibro-via": NASTRO + SIMBOLI["via"],
    "segnalibri-via": '<g transform="translate(7 -2)">' + NASTRO + "</g>" + NASTRO + SIMBOLI["via"],
    "vai-fine": TONDO.format(13, 7, -7), "vai-inizio": TONDO.format(20, -7, 7),
    "finestra-sgancia": '<path d="M12 6H4v22h22v-8" fill="#dbe9f8" stroke="#3a4a5c" stroke-width="2"/><path d="M12 20L24 8M16 5h11v11" fill="none" stroke="#1a5fb4" stroke-width="3.500"/>',
    "finestra-incorpora": '<path d="M12 6H4v22h22v-8" fill="#dbe9f8" stroke="#3a4a5c" stroke-width="2"/><path d="M28 4L15 17M13 8v11h11" fill="none" stroke="#1a5fb4" stroke-width="3.500"/>',
    "carattere": '<path d="M3 28L13 4h4l10 24h-5l-2.500-6h-9L8 28zM12 18h6l-3-8z" fill="#3584e4" stroke="#1a4f9c"/>',
    "pausa": '<path d="M7 4h7v24H7zM18 4h7v24h-7z" fill="#5b9bf0" stroke="#1a4f9c" stroke-width="1.500"/>',
    "spegni": '<path d="M19 2L6 18h8l-3 12 15-17h-9z" fill="#5b9bf0" stroke="#1a4f9c" stroke-width="1.500" stroke-linejoin="round"/>',
    "sposta": '<rect x="3" y="16" width="13" height="13" rx="2" fill="#bcd7f5" stroke="#1a4f9c" stroke-width="1.500"/><rect x="18" y="3" width="11" height="11" rx="2" fill="#5b9bf0" stroke="#1a4f9c" stroke-width="1.500"/><path d="M9 22L21 10M13.500 9.500h8v8" fill="none" stroke="#0b3b78" stroke-width="3"/>',
    "gruppi": gruppi(), "gruppo-rinomina": gruppi() + SIMBOLI["matita"], "gruppo-separa": gruppi() + SIMBOLI["via"],
    "gruppo-nuovo": gruppi() + SIMBOLI["piu"],
    "ordina": '<rect x="3" y="3" width="10" height="10" rx="2" fill="#f5a623" stroke="#a86400"/><rect x="3" y="19" width="10" height="10" rx="2" fill="#73d216" stroke="#3f7d00"/><path d="M23 3l6 7h-4v12h4l-6 7-6-7h4V10h-4z" fill="#5b9bf0" stroke="#1a4f9c" stroke-width="1.500"/>',
    "scorciatoia": '<path d="M5 2h15l7 7v21H5z" fill="#fff" stroke="#6b7785" stroke-width="1.500"/><path d="M8 27c0-8 4-11 9-11v-5l8 8-8 8v-5c-4 0-7 1-9 5z" fill="#3584e4" stroke="#1a4f9c"/>',
    "documentazione": '<path d="M4 4h10l2 2 2-2h10v22H18l-2 2-2-2H4z" fill="#fff" stroke="#1a4f9c" stroke-width="2"/><path d="M16 6v22M7 10h6M7 14h6M7 18h6M19 10h6M19 14h6M19 18h6" stroke="#5b9bf0" stroke-width="1.700"/>',
    "bug": '<path d="M4 9l6 4M28 9l-6 4M2 18h7M30 18h-7M4 28l6-5M28 28l-6-5" stroke="#3a4a5c" stroke-width="2"/><ellipse cx="16" cy="19" rx="8" ry="10" fill="#e5533d" stroke="#8c1c10" stroke-width="1.500"/><circle cx="16" cy="7.500" r="4.500" fill="#3a4a5c"/><path d="M16 11v18" stroke="#8c1c10" stroke-width="1.500"/>',
    "discussioni": '<path d="M3 4h18v13H11l-5 5v-5H3z" fill="#73d216" stroke="#3f7d00" stroke-width="1.500"/><path d="M12 12h17v12h-3v5l-5-5h-9z" fill="#5b9bf0" stroke="#1a4f9c" stroke-width="1.500"/>',
    "schermo-intero": MONITOR + '<path d="M6 12V8h5M26 12V8h-5M6 15v4h5M26 15v4h-5" fill="none" stroke="#1a5fb4" stroke-width="2.500"/>',
    "schermo-trasparente": MONITOR + '<rect x="7" y="8" width="9" height="7" fill="#f5a623" opacity=".8"/><rect x="14" y="12" width="11" height="7" fill="#5b9bf0" opacity=".8"/>',
    "schermo-scalato": MONITOR + '<path d="M8 19l16-11M18 8h6v5M14 19H8v-5" fill="none" stroke="#4e9a06" stroke-width="2.500"/>',
    "schermo-adatta": MONITOR + '<path d="M5 13.500h22M9.500 9l-4.500 4.500 4.500 4.500M22.500 9l4.500 4.500-4.500 4.500" fill="none" stroke="#4e9a06" stroke-width="2.500"/>',
    "schermo-barra": MONITOR + '<rect x="3" y="5" width="26" height="5" fill="#4e9a06"/>',
    "schermo-stato": MONITOR + '<rect x="3" y="17" width="26" height="5" fill="#4e9a06"/>',
    "appunti": '<rect x="5" y="4" width="22" height="26" rx="2" fill="#5b9bf0" stroke="#1a4f9c" stroke-width="1.500"/><rect x="8" y="8" width="16" height="19" fill="#fff"/><rect x="11" y="2" width="10" height="6" rx="1.500" fill="#d5dbe1" stroke="#3a4a5c"/>',
    "trascina": '<rect x="3" y="3" width="17" height="20" fill="#fff" stroke="#6b7785" stroke-width="1.500" stroke-dasharray="3 2"/><path d="M13 11l16 8-7 2 4 7-4 2-4-7-5 5z" fill="#5b9bf0" stroke="#1a4f9c" stroke-width="1.500"/>',
    "stato-inaccessibile": '<circle cx="16" cy="16" r="13" fill="#e5533d" stroke="#8c1c10" stroke-width="1.500"/><rect x="7" y="13" width="18" height="6" rx="1" fill="#fff"/>',
}
NUOVE["supporto-crea"] = base("tool-supporti") + '<path d="M24 14l2.300 5.600 6-.9-3.700 4.800 3.700 4.800-6-.9L24 33l-2.300-5.600-6 .9 3.700-4.800-3.700-4.800 6 .9z" fill="#3584e4" stroke="#fff"/>'
STELLA = NUOVE["supporto-crea"][len(base("tool-supporti")):]
GOMMA = '<path d="M15 25l9-9 7 6-9 9h-4z" fill="#f29bb0" stroke="#fff"/><path d="M15 25l4-4 7 6-4 4h-4z" fill="#e8e8e8" stroke="#8c1c40"/>'
for n, b in (("ottico", "cd"), ("floppy", "floppy")):
    NUOVE[n + "-crea"] = base(b) + STELLA
    NUOVE[n + "-cancella"] = base(b) + GOMMA
for n, (b, s) in COMPOSTE.items():
    if s:
        NUOVE[n] = base(b) + SIMBOLI[s]
for n, c in NUOVE.items():
    open(D + n + ".svg", "w").write(TESTA + c + "</svg>\n")
print(len(NUOVE), "icone")
