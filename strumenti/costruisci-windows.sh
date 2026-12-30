#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
#
# Compila per Windows, da Linux, libslirp, QEMU con le modifiche di Bisarca e
# Bisarca stesso. Usa un contenitore Fedora con mingw64: sul computer non si
# installa niente. Tutto finisce in target/win.
#   costruisci-windows.sh prepara   crea il contenitore (circa 400 MB da scaricare)
#   costruisci-windows.sh qemu      libslirp e QEMU
#   costruisci-windows.sh bisarca   solo Bisarca
set -e
cd "$(dirname "$0")/.."
P=$PWD
W=$P/target/win
C=bisarca-win
FEDORA=45
QEMU=11.2.0
SLIRP=4.9.8
SLIRP_SHA=f801d68e0d296fea5df3bb450e5462f187d0a0c0ed9de9e49e4293007c012d2d
TOOLCHAIN=$(rustc --print sysroot)
HOST=x86_64-unknown-linux-gnu
RUST=$(rustc --version | cut -d' ' -f2)
MINGW=/usr/x86_64-w64-mingw32/sys-root/mingw

prepara() {
    mkdir -p "$W"/{scarichi,rust,cargo}
    podman run -d --name $C --security-opt label=disable -v "$P:/p:ro" -v "$W:/w" \
        -v "$TOOLCHAIN:/rust:ro" -v "$HOME/.cargo/registry:/reg:ro" registry.fedoraproject.org/fedora:$FEDORA sleep infinity
    podman exec $C dnf install -y --setopt=install_weak_deps=False mingw64-{gcc,gcc-c++,gtk4,glib2,pixman,libepoxy,libusb1,usbredir} \
        mingw64-{libjpeg-turbo,libpng,zstd,librsvg2,adwaita-icon-theme,pkg-config,libfdt} mingw32-nsis mingw-w64-tools \
        meson ninja-build python3 flex bison patch diffutils findutils make gcc bzip2 xz zip nasm glib2-devel
    # la libreria standard di Rust per Windows, senza toccare il Rust del computer
    local f=rust-std-$RUST-x86_64-pc-windows-gnu.tar.xz
    (cd "$W/scarichi" && curl -sSfLO https://static.rust-lang.org/dist/$f && curl -sSfL https://static.rust-lang.org/dist/$f.sha256 | sha256sum -c)
    tar xJf "$W/scarichi/$f" -C "$W/rust" --strip-components=2
    ln -sfn /rust/bin "$W/rust/bin"
    ln -sfn /rust/lib/rustlib/$HOST "$W/rust/lib/rustlib/$HOST"
    printf '#!/bin/sh\nexec /rust/bin/rustc --sysroot /w/rust "$@"\n' > "$W/rustc.sh"
    chmod +x "$W/rustc.sh"
    ln -sfn /reg "$W/cargo/registry"
}

slirp() {
    local f=$W/scarichi/libslirp-$SLIRP.tar.bz2
    [ -f "$f" ] || curl -sSfL -o "$f" https://deb.debian.org/debian/pool/main/libs/libslirp/libslirp_$SLIRP.orig.tar.bz2
    echo "$SLIRP_SHA  $f" | sha256sum -c
    rm -rf "$W/slirp" && mkdir "$W/slirp"
    tar xjf "$f" -C "$W/slirp" --strip-components=1
    # nella cartella di mingw: il suo pkg-config guarda solo lì
    podman exec $C sh -ec "cd /w/slirp; meson setup build --cross-file=/usr/share/mingw/toolchain-mingw64.meson --prefix=$MINGW --buildtype=release; ninja -C build install"
}

qemu() {
    [ -n "$(podman exec $C ls $MINGW/bin/libslirp-0.dll 2>/dev/null)" ] || slirp
    if [ ! -d "$W/qemu" ]; then
        mkdir "$W/qemu"
        tar xJf target/terzi/scarichi/qemu-$QEMU.tar.xz -C "$W/qemu" --strip-components=1
        for p in strumenti/patch/qemu-$QEMU-*.patch; do patch -s -d "$W/qemu" -p1 < "$p"; done
    fi
    podman exec $C bash -ec 'mkdir -p /w/qemu/build; cd /w/qemu/build
        ../configure --cross-prefix=x86_64-w64-mingw32- --target-list=x86_64-softmmu --prefix=/bisarca-qemu \
            --enable-{whpx,slirp,libusb,usb-redir,dbus-display,opengl,tools,zstd,vnc,vnc-jpeg,png,pixman} \
            --disable-{gtk,sdl,curses,docs,debug-info,werror,guest-agent}
        nice ninja -j8'
}

bisarca() {
    cargo build --release
    # l'aiutante per gli ospiti Linux è un programma Linux: si prende da lì
    local o
    o=$(ls -t target/release/build/bisarca-vm-*/out/bisarca-ospite | head -1)
    podman exec -e BISARCA_OSPITE="/p/$o" -e RUSTC=/w/rustc.sh -e CARGO_HOME=/w/cargo -e CARGO_TARGET_DIR=/w/out -e CARGO_NET_OFFLINE=true \
        -e PKG_CONFIG_ALLOW_CROSS=1 -e PKG_CONFIG_LIBDIR=$MINGW/lib/pkgconfig -e PKG_CONFIG_SYSROOT_DIR=/ \
        -e CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc -w /p $C \
        nice /rust/bin/cargo build --release --locked --bin bisarca --target x86_64-pc-windows-gnu
}

case "$1" in
    prepara | qemu | bisarca) "$1" ;;
    *) sed -n '/^#   /s/^#   //p' "$0"; exit 1 ;;
esac
