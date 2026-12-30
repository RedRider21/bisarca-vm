#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
#
# Costruisce il «motore» del pacchetto portatile per Linux x86_64: QEMU,
# qemu-img, swtpm (TPM), virtiofsd (cartelle condivise di Windows) e il
# firmware UEFI con Secure Boot, con le librerie che possono mancare sulle
# altre distribuzioni. Chi scarica lo zip non deve installare nient'altro.
#
# Risultato: target/terzi/motore/ (bin, lib, share, licenze), fuori da git.
# Va eseguito su Ubuntu 22.04 o derivate (Linux Mint 21): il pacchetto gira
# su quella base e sulle successive. Pacchetti per compilare:
#   sudo apt install ninja-build flex bison libglib2.0-dev libpixman-1-dev \
#     libslirp-dev libusb-1.0-0-dev libusbredirparser-dev libaio-dev liburing-dev \
#     libgtk-3-dev libsdl2-dev libepoxy-dev libgbm-dev libvirglrenderer-dev \
#     libpulse-dev libasound2-dev libzstd-dev libnuma-dev libfdt-dev libssl-dev \
#     libjson-glib-dev libtasn1-6-dev libseccomp-dev libcap-ng-dev \
#     autoconf automake libtool patchelf
# Ogni passo già fatto viene saltato; i download sono controllati con SHA-256
# (e QEMU anche con la firma GPG di chi pubblica i rilasci).
set -e
cd "$(dirname "$0")/.."
RADICE=$(pwd)
T=$RADICE/target/terzi
D=$T/scarichi
ST=$T/stage
M=$T/motore
mkdir -p "$D"
# niente percorsi del computer di chi compila dentro i programmi
export CFLAGS="-O2 -ffile-prefix-map=$RADICE=/bisarca"

QEMU_V=11.2.0
LIBTPMS_V=0.10.3
SWTPM_V=0.10.2
EDK2_V=2026.11+ds-1
PY_V=3.12.16+20261215
SPICE_V=0.16.0
SPICEP_V=0.14.5
WINFSP_V=2.2.26323

prendi() { # file url sha256
    if [ ! -f "$D/$1" ]; then
        echo "== scarico $1"
        curl -sSfL -A "bisarca-vm-build" -o "$D/$1.part" "$2"
        mv "$D/$1.part" "$D/$1"
    fi
    echo "$3  $D/$1" | sha256sum -c --quiet
}
prendi qemu-$QEMU_V.tar.xz https://download.qemu.org/qemu-$QEMU_V.tar.xz baae6eac4a6dbeffaff194e23f0fe7f72514480071bb2d0f0e9b70c3b4aaded5
prendi winfsp-$WINFSP_V.msi https://github.com/winfsp/winfsp/releases/download/v2.2/winfsp-$WINFSP_V.msi 36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19
prendi libtpms-$LIBTPMS_V.tar.gz https://github.com/stefanberger/libtpms/archive/refs/tags/v$LIBTPMS_V.tar.gz 624b1bb12f0c491c1bcad7ea5255997a3b2620a05daae3d6ad0f803891cb4723
prendi swtpm-$SWTPM_V.tar.gz https://github.com/stefanberger/swtpm/archive/refs/tags/v$SWTPM_V.tar.gz f61cf6f1e9bbcb4cefb30b70cafaf1c4df54c6961e65cfa63830e8ad0e220134
prendi ovmf-generic.deb "http://deb.debian.org/debian/pool/main/e/edk2/ovmf-generic_$(echo $EDK2_V | sed 's/+/%2B/')_all.deb" 8b00822d65102b902e0473dbe6e2902c774233f49fb860c19336a9639ee606b9
prendi ovmf.deb "http://deb.debian.org/debian/pool/main/e/edk2/ovmf_$(echo $EDK2_V | sed 's/+/%2B/')_all.deb" 3af39228362a76d4e60a423476691e2e873f007c4757e5630fc2568f0ff798c5
prendi spice-$SPICE_V.tar.bz2 https://www.spice-space.org/download/releases/spice-server/spice-$SPICE_V.tar.bz2 0a6ec9528f05371261bbb2d46ff35e7b5c45ff89bb975a99af95a5f20ff4717d
prendi spice-protocol-$SPICEP_V.tar.xz https://www.spice-space.org/download/releases/spice-protocol-$SPICEP_V.tar.xz baf58449f6e89d19f475899ad5fb9196fdc46c03cc53233f4e39cf2978f9cff7
# QEMU 11 vuole Python 3.12 per compilare (Ubuntu 22.04 ha il 3.10): uno
# autonomo, solo per la compilazione, non entra nel pacchetto
prendi python312.tar.gz "https://github.com/astral-sh/python-build-standalone/releases/download/${PY_V#*+}/cpython-$(echo $PY_V | sed 's/+/%2B/')-x86_64-unknown-linux-gnu-install_only.tar.gz" bcf13b51a5db1de95ae4e72498c0d46f14dd79a7fee55b58cb7f4166687b9093

# --------------------------------------------------------------- SPICE
# protocollo: appunti condivisi (qemu-vdagent); server: scheda QXL
SP=$ST/spice/bisarca-qemu
if [ ! -f "$SP/lib/libspice-server.so.1" ]; then
    rm -rf "$T/spice-$SPICE_V" "$T/spice-protocol-$SPICEP_V" "$ST/spice"
    tar xJf "$D/spice-protocol-$SPICEP_V.tar.xz" -C "$T"
    tar xjf "$D/spice-$SPICE_V.tar.bz2" -C "$T"
    # i file .pc devono indicare dove stanno davvero, non la destinazione
    pc_veri() { find "$ST/spice" -name '*.pc' -exec sed -i "s|^prefix=.*|prefix=$SP|" {} +; }
    (cd "$T/spice-protocol-$SPICEP_V" && meson setup build --prefix=/bisarca-qemu && DESTDIR="$ST/spice" ninja -C build install)
    pc_veri
    # niente video in GStreamer, SASL e Opus: servono solo ai client SPICE remoti
    (cd "$T/spice-$SPICE_V" && PKG_CONFIG_PATH="$SP/share/pkgconfig" meson setup build --prefix=/bisarca-qemu --libdir=lib \
        --buildtype=release -Dgstreamer=no -Dlz4=false -Dsasl=false -Dopus=disabled -Dsmartcard=disabled -Dmanual=false -Dtests=false \
        && DESTDIR="$ST/spice" ninja -C build install)
    pc_veri
fi

# ---------------------------------------------------------------- QEMU
if [ ! -x "$ST/bisarca-qemu/bin/qemu-system-x86_64" ]; then
    [ -x "$T/py312/python/bin/python3" ] || { mkdir -p "$T/py312"; tar xzf "$D/python312.tar.gz" -C "$T/py312"; }
    rm -rf "$T/qemu-$QEMU_V"
    tar xJf "$D/qemu-$QEMU_V.tar.xz" -C "$T"
    # modifiche di Bisarca a QEMU (strumenti/patch, anche nel pacchetto)
    for p in "$RADICE/strumenti/patch/qemu-$QEMU_V-"*.patch; do
        patch -d "$T/qemu-$QEMU_V" -p1 < "$p"
    done
    mkdir -p "$T/qemu-$QEMU_V/build"
    cd "$T/qemu-$QEMU_V/build"
    # solo x86_64, senza debug; tutto ciò che Bisarca usa
    PKG_CONFIG_PATH="$SP/lib/pkgconfig:$SP/share/pkgconfig" ../configure --python="$T/py312/python/bin/python3" --target-list=x86_64-softmmu --prefix=/bisarca-qemu \
        --enable-kvm --enable-gtk --enable-sdl --enable-slirp --enable-libusb --enable-usb-redir \
        --disable-curses --enable-linux-aio --enable-linux-io-uring --enable-pa --enable-alsa --enable-virtfs \
        --enable-vhost-user --enable-seccomp --enable-cap-ng --enable-zstd --enable-numa \
        --extra-cflags="-ffile-prefix-map=$RADICE=/bisarca" \
        --enable-spice --enable-spice-protocol --enable-opengl --enable-tpm --enable-tools --disable-docs --disable-debug-info --disable-werror
    make -j"$(nproc)"
    make install DESTDIR="$ST"
    cd "$RADICE"
fi

# ------------------------------------------------------- libtpms + swtpm
if [ ! -x "$ST/bisarca-qemu/bin/swtpm" ]; then
    rm -rf "$T/libtpms-$LIBTPMS_V" "$T/swtpm-$SWTPM_V"
    tar xzf "$D/libtpms-$LIBTPMS_V.tar.gz" -C "$T"
    tar xzf "$D/swtpm-$SWTPM_V.tar.gz" -C "$T"
    (cd "$T/libtpms-$LIBTPMS_V" && ./autogen.sh --prefix=/bisarca-qemu --libdir=/bisarca-qemu/lib \
        --with-openssl --with-tpm2 --disable-static && make -j4 && make install DESTDIR="$ST")
    (cd "$T/swtpm-$SWTPM_V" && PKG_CONFIG_PATH="$ST/bisarca-qemu/lib/pkgconfig" PKG_CONFIG="pkg-config --define-prefix" \
        ./autogen.sh --prefix=/bisarca-qemu --libdir=/bisarca-qemu/lib --with-openssl --with-seccomp \
        --without-gnutls --disable-tests && make -j4 && make install DESTDIR="$ST")
fi

# ------------------------------------------------------------ virtiofsd
strumenti/prendi-virtiofsd.sh

# ------------------------------------------------------------ montaggio
echo "== preparo $M"
rm -rf "$M"
mkdir -p "$M/bin" "$M/lib" "$M/share/qemu" "$M/share/OVMF" "$M/licenze"
Q=$ST/bisarca-qemu
cp "$Q/bin/qemu-system-x86_64" "$Q/bin/qemu-img" "$Q/bin/qemu-io" "$Q/bin/swtpm" "$M/bin/"
cp "$T/virtiofsd-1.15.0/target/release/virtiofsd" "$M/bin/"
cp -a "$Q/lib/libtpms.so"* "$M/lib/"
cp -a "$SP/lib/libspice-server.so".1* "$M/lib/"
cp -a "$Q/lib/swtpm/libswtpm_libtpms.so"* "$M/lib/"
# dati di QEMU per i PC x86 (BIOS, ROM delle schede, tastiere)
for f in bios-256k.bin bios.bin kvmvapic.bin linuxboot.bin linuxboot_dma.bin multiboot.bin multiboot_dma.bin \
         pvh.bin vgabios*.bin efi-*.rom pxe-*.rom qboot.rom; do
    for x in "$Q/share/qemu/"$f; do [ -f "$x" ] && cp "$x" "$M/share/qemu/"; done
done
cp -r "$Q/share/qemu/keymaps" "$M/share/qemu/"
# firmware UEFI con Secure Boot (edk2 di Debian)
F=$T/ovmf-estratto
rm -rf "$F"
dpkg-deb -x "$D/ovmf-generic.deb" "$F"
dpkg-deb -x "$D/ovmf.deb" "$F"
cp "$F/usr/share/OVMF/OVMF_CODE_4M.fd" "$F/usr/share/OVMF/OVMF_VARS_4M.fd" \
   "$F/usr/share/OVMF/OVMF_CODE_4M.secboot.fd" "$F/usr/share/OVMF/OVMF_VARS_4M.ms.fd" "$M/share/OVMF/"

# Librerie: si includono quelle che su altre distribuzioni possono mancare o
# avere un altro nome; restano del sistema glibc, glib/GTK, X11/Wayland,
# driver grafici (GL, gbm, drm), audio di base (ALSA, PulseAudio), udev, PAM.
# libXss (la chiede SDL) invece si include: Fedora e altre non l'hanno di partenza.
ESCLUSE='^(linux-vdso|ld-linux|libc\.|libm\.|libdl\.|libpthread|librt\.|libresolv|libgcc_s|libstdc\+\+|libglib-|libgobject-|libgio-|libgmodule-|libgthread-|libgtk-|libgdk-|libgdk_pixbuf|libcairo|libpango|libatk|libatspi|libharfbuzz|libfontconfig|libfreetype|libX[^s]|libxcb|libxkb|libwayland|libGL|libEGL|libgbm|libdrm|libasound|libpulse|libsystemd|libudev|libpam|libaudit|libselinux|libapparmor|libdbus|libz\.|libexpat|libffi|libpcre|libmount|libblkid|libuuid|libcap\.|libgcrypt|libgpg-error|liblzma|liblz4|libzstd|libtinfo|libncurses)'
aggiungi() {
    # solo le librerie chieste direttamente (NEEDED), non quelle che servono
    # alle librerie del sistema
    local diretti
    diretti=$(readelf -d "$1" | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p')
    ldd "$1" | awk '/=> \//{print $1" "$3}' | while read -r nome via; do
        echo "$diretti" | grep -qxF "$nome" || continue
        echo "$nome" | grep -Eq "$ESCLUSE" && continue
        [ -e "$M/lib/$nome" ] && continue
        cp -L "$via" "$M/lib/$nome"
        aggiungi "$M/lib/$nome"
    done
}
LD_LIBRARY_PATH="$M/lib" aggiungi "$M/bin/qemu-system-x86_64"
LD_LIBRARY_PATH="$M/lib" aggiungi "$M/bin/qemu-img"
LD_LIBRARY_PATH="$M/lib" aggiungi "$M/bin/qemu-io"
LD_LIBRARY_PATH="$M/lib" aggiungi "$M/bin/swtpm"
LD_LIBRARY_PATH="$M/lib" aggiungi "$M/bin/virtiofsd"
for l in "$M/lib/"libtpms.so.* "$M/lib/"libswtpm_libtpms.so.* "$M/lib/"libspice-server.so.*; do [ -L "$l" ] || LD_LIBRARY_PATH="$M/lib" aggiungi "$l"; done

# i programmi cercano le librerie nella cartella accanto, ovunque sia lo zip
for f in "$M/bin/"*; do patchelf --set-rpath '$ORIGIN/../lib' "$f"; done
for f in "$M/lib/"*; do [ -L "$f" ] || patchelf --set-rpath '$ORIGIN' "$f"; done
strip --strip-unneeded "$M/bin/"* "$M/lib/"* 2>/dev/null || true

# per gli ospiti Windows: finisce nel CD dell'installazione non presidiata
mkdir -p "$M/share/ospite"
cp "$D/winfsp-$WINFSP_V.msi" "$M/share/ospite/winfsp.msi"

# licenze di tutto ciò che è incluso
mkdir -p "$M/licenze/modifiche-qemu"
cp "$RADICE/strumenti/patch/"*.patch "$M/licenze/modifiche-qemu/"
cp "$T/qemu-$QEMU_V/COPYING" "$M/licenze/QEMU-COPYING"
cp "$T/qemu-$QEMU_V/LICENSE" "$M/licenze/QEMU-LICENSE"
cp "$T/libtpms-$LIBTPMS_V/LICENSE" "$M/licenze/libtpms-LICENSE"
cp "$T/swtpm-$SWTPM_V/LICENSE" "$M/licenze/swtpm-LICENSE"
cp "$T/spice-$SPICE_V/COPYING" "$M/licenze/spice-COPYING"
cp "$T/spice-protocol-$SPICEP_V/COPYING" "$M/licenze/spice-protocol-COPYING"
cp "$T/virtiofsd-1.15.0/LICENSE-APACHE" "$T/virtiofsd-1.15.0/LICENSE-BSD-3-Clause" "$M/licenze/"
cp "$RADICE/pacchetto/WinFsp-NOTA.txt" "$M/licenze/"
cp "$RADICE/LICENSE" "$M/licenze/WinFsp-GPL-3.0"
cp "$F/usr/share/doc/ovmf-generic/copyright" "$M/licenze/edk2-OVMF-copyright"
for l in "$M/lib/"*; do
    [ -L "$l" ] && continue
    n=$(basename "$l")
    p=$(dpkg -S "*/$n" 2>/dev/null | head -1 | cut -d: -f1)
    [ -n "$p" ] && [ -f "/usr/share/doc/$p/copyright" ] && cp "/usr/share/doc/$p/copyright" "$M/licenze/$p-copyright"
done
cat > "$M/VERSIONI.txt" <<EOF
QEMU $QEMU_V (qemu.org, firma GPG verificata al momento della costruzione) con le modifiche di Bisarca in licenze/modifiche-qemu/
libtpms $LIBTPMS_V, swtpm $SWTPM_V (github.com/stefanberger)
virtiofsd 1.15.0 (gitlab.com/virtio-fs/virtiofsd)
spice-server $SPICE_V, spice-protocol $SPICEP_V (spice-space.org)
edk2/OVMF $EDK2_V (Debian)
WinFsp $WINFSP_V (winfsp.dev), per gli ospiti Windows
Librerie incluse: $(cd "$M/lib" && ls | tr '\n' ' ')
EOF
du -sh "$M"

# controllo: tutto ciò che Bisarca usa deve esserci davvero (la 0.6.0 era
# uscita senza appunti e QXL)
"$M/bin/qemu-system-x86_64" -device help > "$T/periferiche.txt"
"$M/bin/qemu-system-x86_64" -chardev help >> "$T/periferiche.txt"
manca=0
for d in $(sed -n '/^#\[cfg(test)\]/q;p' "$RADICE/src/qemu.rs" | grep -oE '"(-device|-chardev)", &?(format!\()?"[a-zA-Z0-9-]+' | grep -oE '[a-zA-Z0-9-]+$' | sort -u) qxl-vga virtio-vga-gl; do
    grep -qE "(^name \"$d\"|^ *$d$)" "$T/periferiche.txt" || { echo "MANCA nel motore: $d"; manca=1; }
done
[ $manca = 0 ] && echo "periferiche usate da Bisarca: tutte presenti"
exit $manca
