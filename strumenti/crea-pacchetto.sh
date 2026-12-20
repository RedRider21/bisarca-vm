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
strumenti/prendi-virtiofsd.sh
rm -rf dist
mkdir -p "dist/$NOME"
cp target/release/bisarca "dist/$NOME/"
cp data/icons/bisarca.svg "dist/$NOME/"
cp pacchetto/installa.sh "dist/$NOME/"
sed "s/@VERSIONE@/$V/g" pacchetto/LEGGIMI.txt > "dist/$NOME/LEGGIMI.txt"
cp README.md LICENSE "dist/$NOME/"
# virtiofsd: cartelle condivise degli ospiti Windows (con le sue licenze)
VFS=target/terzi/virtiofsd-1.15.0
cp "$VFS/target/release/virtiofsd" "dist/$NOME/"
mkdir -p "dist/$NOME/licenze/virtiofsd"
cp "$VFS/LICENSE-APACHE" "$VFS/LICENSE-BSD-3-Clause" "dist/$NOME/licenze/virtiofsd/"
# guida consultabile senza Internet (Aiuto → Contenuto, F1); i link al sito restano in linea
sed 's|href="index.html|href="https://redrider21.github.io/bisarca-vm/|g' docs/guida.html > "dist/$NOME/guida.html"
chmod +x "dist/$NOME/bisarca" "dist/$NOME/installa.sh" "dist/$NOME/virtiofsd"
(cd dist && zip -qr "$NOME.zip" "$NOME" && sha256sum "$NOME.zip" > SHA256SUMS && rm -rf "$NOME")
ls -l dist
