#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
#
# Bisarca VM: prepara il programma per provarlo sul proprio computer Linux,
# in attesa dei pacchetti veri (tappa 3).
#   - compila la versione ottimizzata (target/release/bisarca)
#   - controlla che ci siano QEMU, qemu-img, qemu-io, swtpm, OVMF e KVM
#   - aggiunge «Bisarca VM» al menu delle applicazioni (solo per l'utente)
#
# Uso: strumenti/installa-locale.sh            installa
#      strumenti/installa-locale.sh --rimuovi  toglie la voce dal menu
# Non tocca VirtualBox né le sue macchine.

set -e
cd "$(dirname "$0")/.."
RADICE=$(pwd)
APP="$HOME/.local/share/applications/io.github.redrider21.BisarcaVM.desktop"
# nome usato fino alla 0.7.0
VECCHIA="$HOME/.local/share/applications/bisarca-vm.desktop"
ICONA="$HOME/.local/share/icons/hicolor/scalable/apps/bisarca-vm.svg"

if [ "$1" = "--rimuovi" ]; then
    rm -f "$APP" "$VECCHIA" "$ICONA"
    command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
    echo "Voce «Bisarca VM» tolta dal menu. Le macchine e la configurazione restano dove sono."
    exit 0
fi

echo "== Componenti necessari"
manca=0
for p in qemu-system-x86_64 qemu-img qemu-io swtpm; do
    if command -v "$p" >/dev/null; then
        echo "  ok      $p"
    else
        echo "  MANCA   $p"
        manca=1
    fi
done
if ls /usr/share/OVMF/OVMF_CODE*.fd >/dev/null 2>&1 || ls /usr/share/edk2/ovmf/OVMF_CODE*.fd >/dev/null 2>&1; then
    echo "  ok      firmware UEFI (OVMF)"
else
    echo "  MANCA   firmware UEFI (OVMF)"
    manca=1
fi
if [ -w /dev/kvm ]; then
    echo "  ok      KVM (accelerazione)"
else
    echo "  MANCA   accesso a /dev/kvm: le macchine andrebbero molto lente"
    echo "          (sudo usermod -aG kvm \$USER, poi esci e rientra)"
fi
if [ $manca = 1 ]; then
    echo
    echo "Su Debian, Ubuntu, Mint:  sudo apt install qemu-system-x86 qemu-utils swtpm ovmf"
    echo "Su Fedora:                sudo dnf install qemu-kvm qemu-img swtpm edk2-ovmf"
    exit 1
fi

echo "== Compilazione (versione ottimizzata)"
cargo build --release
BIN="$RADICE/target/release/bisarca"

echo "== Voce nel menu delle applicazioni"
mkdir -p "$(dirname "$APP")" "$(dirname "$ICONA")"
rm -f "$VECCHIA"
cp "$RADICE/data/icons/bisarca.svg" "$ICONA"
cat > "$APP" <<EOF
[Desktop Entry]
Type=Application
Name=Bisarca VM
GenericName=Macchine virtuali
Comment=Gestore di macchine virtuali con QEMU, interfaccia come VirtualBox
Exec="$BIN" %f
Icon=bisarca-vm
Terminal=false
Categories=System;Emulator;
MimeType=application/x-virtualbox-ova;application/x-virtualbox-ovf;application/ovf;
StartupWMClass=io.github.redrider21.BisarcaVM
EOF
command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

echo
echo "Pronto. Apri «Bisarca VM» dal menu (Sistema), oppure da terminale:"
echo "  $BIN"
echo "Macchine in: ~/Bisarca VMs (per ogni nuova macchina si può scegliere un'altra cartella nella procedura «Nuova»)."
