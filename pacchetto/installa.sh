#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
#
# Bisarca VM, versione portatile per Linux.
# Il programma funziona anche senza installarlo: basta avviare ./bisarca.
# Questo script, facoltativo, controlla i componenti di QEMU e aggiunge
# «Bisarca VM» al menu delle applicazioni (solo per l'utente, senza sudo).
#
# Uso: ./installa.sh            controlla e aggiunge la voce al menu
#      ./installa.sh --rimuovi  toglie la voce dal menu
# Non tocca VirtualBox né le sue macchine.

set -e
cd "$(dirname "$0")"
QUI=$(pwd)
APP="$HOME/.local/share/applications/bisarca-vm.desktop"
ICONA="$HOME/.local/share/icons/hicolor/scalable/apps/bisarca-vm.svg"

if [ "$1" = "--rimuovi" ]; then
    rm -f "$APP" "$ICONA"
    command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
    echo "Voce «Bisarca VM» tolta dal menu. Le macchine e la configurazione restano dove sono."
    exit 0
fi

echo "== Componenti necessari"
manca=0
for p in qemu-system-x86_64 qemu-img swtpm; do
    if command -v "$p" >/dev/null; then
        echo "  ok      $p"
    else
        echo "  MANCA   $p"
        manca=1
    fi
done
if ls /usr/share/OVMF/OVMF_CODE*.fd >/dev/null 2>&1 || ls /usr/share/edk2/ovmf/OVMF_CODE*.fd >/dev/null 2>&1 || ls /usr/share/edk2/x64/OVMF_CODE*.fd >/dev/null 2>&1; then
    echo "  ok      firmware UEFI (OVMF)"
else
    echo "  MANCA   firmware UEFI (OVMF)"
    manca=1
fi
if [ -w /dev/kvm ]; then
    echo "  ok      KVM (accelerazione)"
else
    echo "  ATTENZIONE: nessun accesso a /dev/kvm, le macchine andrebbero molto lente"
    echo "          (sudo usermod -aG kvm \$USER, poi esci e rientra)"
fi
if [ $manca = 1 ]; then
    echo
    echo "Installa i componenti mancanti e rilancia questo script:"
    echo "  Debian, Ubuntu, Mint:  sudo apt install qemu-system-x86 qemu-utils swtpm ovmf"
    echo "  Fedora:                sudo dnf install qemu-kvm qemu-img swtpm edk2-ovmf"
    echo "  Arch:                  sudo pacman -S qemu-desktop swtpm edk2-ovmf"
    exit 1
fi

echo "== Voce nel menu delle applicazioni"
mkdir -p "$(dirname "$APP")" "$(dirname "$ICONA")"
cp "$QUI/bisarca.svg" "$ICONA"
cat > "$APP" <<FINE
[Desktop Entry]
Type=Application
Name=Bisarca VM
GenericName=Macchine virtuali
Comment=Gestore di macchine virtuali con QEMU, interfaccia come VirtualBox
Exec="$QUI/bisarca"
Icon=bisarca-vm
Terminal=false
Categories=System;Emulator;
StartupWMClass=bisarca
FINE
command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

echo
echo "Pronto. Apri «Bisarca VM» dal menu (Sistema), oppure:  $QUI/bisarca"
echo "Se sposti questa cartella, rilancia ./installa.sh per aggiornare la voce del menu."
