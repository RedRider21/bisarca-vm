#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
#
# Crea in dist/ lo zip portatile per Linux x86_64 e il file SHA256SUMS.
# In dist/ resta solo l'ultima versione.
set -e
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
NOME="bisarca-vm-$V-linux-x86_64"
cargo build --release
# per il pacchetto: niente percorsi del computer di chi compila dentro il programma
RUSTFLAGS="--remap-path-prefix=$HOME=/bisarca" cargo build --release --target-dir target/pacchetto
if grep -aqF "$HOME" target/pacchetto/release/bisarca target/pacchetto/release/bisarca-rete; then
    echo "nel programma ci sono percorsi personali ($HOME): pacchetto non creato" >&2
    exit 1
fi
# motore completo: QEMU, swtpm, virtiofsd, firmware UEFI e librerie
[ -x target/terzi/motore/bin/qemu-system-x86_64 ] || strumenti/costruisci-motore.sh
rm -rf dist
mkdir -p "dist/$NOME"
# bisarca-rete: bridge e solo host (Bisarca lo installa quando serve)
cp target/pacchetto/release/bisarca target/pacchetto/release/bisarca-rete "dist/$NOME/"
cp data/icons/bisarca.svg "dist/$NOME/"
cp pacchetto/installa.sh "dist/$NOME/"
sed "s/@VERSIONE@/$V/g" pacchetto/LEGGIMI.txt > "dist/$NOME/LEGGIMI.txt"
cp README.md LICENSE "dist/$NOME/"
cp -a target/terzi/motore "dist/$NOME/motore"
# librerie di sistema usate e pacchetto Debian che le contiene (per installa.sh)
for f in "dist/$NOME/bisarca" "dist/$NOME/bisarca-rete" "dist/$NOME"/motore/bin/* "dist/$NOME"/motore/lib/*; do
    objdump -p "$f" 2>/dev/null | awk '/NEEDED/{print $2}'
done | sort -u | while read -r l; do
    [ -e "dist/$NOME/motore/lib/$l" ] && continue
    d=$(dpkg -S "*/$l" 2>/dev/null | grep -v ':i386:' | head -1 | cut -d: -f1)
    [ -n "$d" ] && echo "$l $d"
done > "dist/$NOME/motore/LIBRERIE.txt"
# licenze delle librerie Rust e indicazione dei sorgenti di tutto il resto
strumenti/licenze-rust.py . "dist/$NOME/LICENZE-LIBRERIE-RUST.txt"
strumenti/licenze-rust.py target/terzi/virtiofsd-1.15.0 "dist/$NOME/motore/licenze/virtiofsd-librerie-rust.txt"
{
    sed "s/@VERSIONE@/$V/g" pacchetto/SORGENTI.txt
    for l in target/terzi/motore/lib/*; do
        [ -L "$l" ] || dpkg -S "*/$(basename "$l")" 2>/dev/null | head -1 | cut -d: -f1
    done | sort -u | xargs dpkg-query -W -f '${source:Package} ${source:Version}\n' | sort -u | grep -v '^swtpm ' |
        while read -r p v; do echo "  $p $v"; echo "    https://launchpad.net/ubuntu/+source/$p/$v"; done
} > "dist/$NOME/motore/licenze/SORGENTI.txt"
# guida consultabile senza Internet (Aiuto → Contenuto, F1); i link al sito restano in linea
sed 's|href="index.html|href="https://redrider21.github.io/bisarca-vm/|g' docs/guida.html > "dist/$NOME/guida.html"
chmod +x "dist/$NOME/bisarca" "dist/$NOME/installa.sh"
(cd dist && zip -qr "$NOME.zip" "$NOME" && rm -rf "$NOME")
# sorgenti dei componenti compilati da noi, da allegare alla release
for f in qemu-11.2.0.tar.xz swtpm-0.10.2.tar.gz libtpms-0.10.3.tar.gz spice-0.16.0.tar.bz2 spice-protocol-0.14.5.tar.xz; do
    cp "target/terzi/scarichi/$f" "dist/sorgenti-$f"
done
cp strumenti/patch/qemu-*.patch dist/
(cd dist && sha256sum * > SHA256SUMS)
ls -l dist
