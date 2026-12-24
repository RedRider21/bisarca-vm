#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
#
# Compila virtiofsd (Rust, gitlab.com/virtio-fs/virtiofsd, licenze Apache-2.0
# e BSD-3-Clause) per il pacchetto portatile: serve alle cartelle condivise
# degli ospiti Windows e, a differenza di quello in C di QEMU 7.x, funziona
# senza root. Risultato in target/terzi/virtiofsd-$V/ (fuori da git).
# Servono: cargo, libseccomp-dev, libcap-ng-dev.
set -e
cd "$(dirname "$0")/.."
V=1.15.0
D="target/terzi/virtiofsd-$V"
if [ -x "$D/target/release/virtiofsd" ]; then
    exit 0
fi
mkdir -p target/terzi
if [ ! -f "target/terzi/virtiofsd-$V.crate" ]; then
    curl -sSfL -A "bisarca-vm-build" -o "target/terzi/virtiofsd-$V.crate" \
        "https://static.crates.io/crates/virtiofsd/virtiofsd-$V.crate"
fi
tar xzf "target/terzi/virtiofsd-$V.crate" -C target/terzi
# niente percorsi del computer di chi compila dentro il programma
(cd "$D" && RUSTFLAGS="--remap-path-prefix=$HOME=/bisarca" cargo build --release --locked)
