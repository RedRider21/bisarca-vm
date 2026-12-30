#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
#
# Bisarca VM, versione portatile per Linux.
# Controlla che ci sia tutto e lascia scegliere fra QEMU incluso e quello del
# sistema; ciò che manca lo scarica e lo installa dai depositi della
# distribuzione (chiede prima, e la password di amministratore). Poi aggiunge «Bisarca VM» al menu delle applicazioni.
#
# Uso: ./installa.sh                  controlla, chiede quale QEMU usare, voce nel menu
#      ./installa.sh --qemu=incluso   usa QEMU della cartella motore/ (niente da installare)
#      ./installa.sh --qemu=sistema   usa QEMU del sistema; se non c'è lo scarica e lo installa
#      ./installa.sh --componenti=finestra,audio,swtpm,ovmf,virtiofsd,glib-networking   con QEMU del sistema: quali
#                                     aggiunte installare («nessuno» per non averne)
#      ./installa.sh --si             accetta tutte le proposte senza chiedere
#      ./installa.sh --prova          mostra che cosa farebbe, senza cambiare niente
#      ./installa.sh --rimuovi        toglie la voce dal menu
# Non tocca VirtualBox né le sue macchine.

set -e
cd "$(dirname "$0")"
QUI=$(pwd)
APP="$HOME/.local/share/applications/io.github.redrider21.BisarcaVM.desktop"
# nome usato fino alla 0.7.0
VECCHIA="$HOME/.local/share/applications/bisarca-vm.desktop"
ICONA="$HOME/.local/share/icons/hicolor/scalable/apps/bisarca-vm.svg"
SEGNO="$QUI/usa-qemu-del-sistema"
SCELTA=; COMPONENTI=; SI=0; PROVA=0

for a in "$@"; do
    case "$a" in
        --rimuovi)
            rm -f "$APP" "$VECCHIA" "$ICONA"
            command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
            echo "Voce «Bisarca VM» tolta dal menu. Le macchine e la configurazione restano dove sono."
            if [ -e /usr/local/lib/bisarca/bisarca-rete ]; then
                echo "Per togliere anche il programma di rete (bridge e solo host):"
                echo "  sudo rm -r /usr/local/lib/bisarca /etc/bisarca"
            fi
            exit 0 ;;
        --qemu=incluso|--qemu=sistema) SCELTA=${a#--qemu=} ;;
        --componenti=*) COMPONENTI=$(echo "${a#--componenti=}" | tr ',' ' ') ;;
        --si) SI=1 ;;
        --prova) PROVA=1 ;;
        *) sed -n '/^# Uso:/,/--rimuovi /s/^# \{0,1\}//p' "$0"; exit 2 ;;
    esac
done

# --- funzioni -------------------------------------------------------------

chiedi() {
    [ $SI = 1 ] && return 0
    [ $PROVA = 1 ] && return 0
    [ -t 0 ] || { echo "  (nessun terminale per rispondere: rilancia con --si per accettare)"; return 1; }
    printf '%s [S/n] ' "$1"
    read -r r || return 1
    case "$r" in ""|s|S|si|Si|SI|sì|Sì|y|Y) return 0 ;; *) return 1 ;; esac
}

# esegue un comando come amministratore
admin() {
    if [ $PROVA = 1 ]; then echo "  farei: $*"; return 0; fi
    if [ "$(id -u)" = 0 ]; then "$@"
    elif command -v sudo >/dev/null; then sudo "$@"
    elif command -v pkexec >/dev/null; then pkexec "$@"
    else echo "Servono i permessi di amministratore: esegui come root  $*"; return 1; fi
}

gestore() {
    for g in apt-get dnf pacman zypper; do command -v $g >/dev/null && { echo $g; return; }; done
}

# librerie che il sistema non ha, fra quelle usate da Bisarca e dal motore
mancanti() {
    command -v ldd >/dev/null || return 0
    for f in "$QUI/bisarca" "$QUI/bisarca-rete" "$QUI"/motore/bin/* "$QUI"/motore/lib/*; do
        [ -f "$f" ] && LC_ALL=C ldd "$f" 2>/dev/null
    done | sed -n 's/^[[:space:]]*\([^ ]*\) => not found.*/\1/p' | sort -u | while read -r l; do
        [ -e "$QUI/motore/lib/$l" ] || echo "$l"
    done
}

# Debian e Ubuntu recenti hanno rinominato alcuni pacchetti aggiungendo «t64»
apt_nome() {
    for n in "$1" "$1t64"; do
        c=$(LC_ALL=C apt-cache policy "$n" 2>/dev/null | sed -n 's/^ *Candidate: //p')
        [ -n "$c" ] && [ "$c" != "(none)" ] && { echo "$n"; return; }
    done
}

# nomi dei pacchetti che contengono le librerie elencate in $1
pacchetti_librerie() {
    case $G in
        apt-get) for l in $1; do
                n=$(sed -n "s/^$(echo "$l" | sed 's/[.+]/\\&/g') //p" "$QUI/motore/LIBRERIE.txt" 2>/dev/null)
                [ -n "$n" ] && apt_nome "$n"
            done | sort -u ;;
        # Fedora e openSUSE trovano da soli il pacchetto dal nome della libreria
        dnf|zypper) for l in $1; do echo "$l()(64bit)"; done ;;
        pacman) echo gtk4 gtk3 alsa-lib libpulse pam mesa ;;
    esac
}

# pacchetti di: qemu (con qemu-img), swtpm, ovmf, virtiofsd
pacchetti_di() {
    case $G:$1 in
        apt-get:qemu) for n in qemu-system-x86 qemu-utils qemu-system-gui qemu-system-modules-spice; do apt_nome $n; done ;;
        apt-get:swtpm) apt_nome swtpm; apt_nome swtpm-tools ;;
        apt-get:*) apt_nome "$1" ;;
        dnf:qemu) echo qemu-system-x86 qemu-img qemu-ui-dbus ;;
        dnf:finestra|pacman:finestra|zypper:finestra) echo qemu-ui-dbus ;;
        *:finestra) ;;
        dnf:swtpm) echo swtpm swtpm-tools ;;
        pacman:qemu) echo qemu-desktop qemu-ui-dbus ;;
        zypper:qemu) echo qemu-x86 qemu-tools qemu-ui-dbus qemu-audio-pa qemu-audio-alsa ;;
        dnf:audio|pacman:audio|zypper:audio) echo qemu-audio-pa qemu-audio-alsa ;;
        *:audio) ;;
        zypper:ovmf) echo qemu-ovmf-x86_64 ;;
        dnf:ovmf|pacman:ovmf) echo edk2-ovmf ;;
        *) echo "$1" ;;
    esac
}

descrizione() {
    case $1 in
        swtpm) echo "TPM 2.0: serve a Windows 11" ;;
        ovmf) echo "firmware UEFI e Secure Boot: serve a Windows 11 e alle macchine con UEFI" ;;
        virtiofsd) echo "cartelle condivise con gli ospiti Windows" ;;
        audio) echo "suono delle macchine" ;;
        finestra) echo "finestra delle macchine come VirtualBox, con menu, trascinamento e appunti" ;;
        glib-networking) echo "collegamenti sicuri: serve a controllare gli aggiornamenti di Bisarca" ;;
    esac
}

# il componente è già nel sistema?
presente() {
    case $1 in
        qemu) command -v qemu-system-x86_64 >/dev/null && command -v qemu-img >/dev/null ;;
        swtpm) command -v swtpm >/dev/null ;;
        audio) case $G in dnf|pacman|zypper) ;; *) return 0 ;; esac
            ! presente qemu || qemu-system-x86_64 -audiodev help 2>/dev/null | grep -qx pa ;;
        # Fedora, Arch e openSUSE mettono questa parte di QEMU in un pacchetto a sé; altrove
        # (Debian, Ubuntu) se manca non si può aggiungere: lo dice la nota alla fine
        finestra) case $G in dnf|pacman|zypper) ;; *) return 0 ;; esac
            ! presente qemu || [ "$(versione_qemu)" -lt 9 ] || finestra_ok ;;
        glib-networking) ls /usr/lib/*/gio/modules/libgio*tls.so /usr/lib/*/gio/modules/libgioopenssl.so /usr/lib64/gio/modules/libgio*tls.so /usr/lib64/gio/modules/libgioopenssl.so /usr/lib/gio/modules/libgio*tls.so /usr/lib/gio/modules/libgioopenssl.so 2>/dev/null | grep -q . ;;
        # il firmware incluso va bene con qualsiasi QEMU e ha le chiavi di Secure Boot
        ovmf) [ -d "$QUI/motore/share/OVMF" ] || ls /usr/share/OVMF/OVMF_CODE*.fd /usr/share/edk2/ovmf/OVMF_CODE*.fd /usr/share/edk2/x64/OVMF_CODE*.fd /usr/share/qemu/ovmf-x86_64*code.bin 2>/dev/null | grep -q . ;;
        virtiofsd) for f in /usr/libexec/virtiofsd /usr/lib/qemu/virtiofsd /usr/lib/virtiofsd; do [ -x $f ] && return 0; done; command -v virtiofsd >/dev/null ;;
    esac
}

installa() {
    case $G in
        # se l'elenco dei pacchetti è vecchio alcuni non si scaricano: si aggiorna e si riprova
        apt-get) admin apt-get install -y "$@" || { admin apt-get update && admin apt-get install -y "$@"; } ;;
        dnf) admin dnf install -y "$@" ;;
        pacman)
            # elenco mai scaricato: si prende; se invece è vecchio Arch vuole tutto il sistema aggiornato
            if ! ls /var/lib/pacman/sync/*.db >/dev/null 2>&1; then admin pacman -Sy; fi
            admin pacman -S --needed --noconfirm "$@" || {
                echo "  I pacchetti in elenco non si scaricano: forse il sistema è da aggiornare."
                chiedi "Aggiorno tutto il sistema con pacman -Syu e riprovo?" && admin pacman -Syu --needed --noconfirm "$@"
            } ;;
        zypper) admin zypper --non-interactive install "$@" ;;
    esac
}

versione_inclusa() { head -1 "$QUI/motore/VERSIONI.txt" | cut -d" " -f1,2; }
versione_qemu() { V=$(qemu-system-x86_64 --version 2>/dev/null | sed -n '1s/.*version \([0-9]*\).*/\1/p'); echo "${V:-0}"; }
finestra_ok() { qemu-system-x86_64 -display help 2>/dev/null | grep -qx dbus; }
motore_c_e() { [ -x "$QUI/motore/bin/qemu-system-x86_64" ]; }
motore_ok() { motore_c_e && "$QUI/motore/bin/qemu-system-x86_64" --version >/dev/null 2>&1; }

scegli_qemu() {
    [ -n "$SCELTA" ] && return 0
    if motore_c_e; then predefinito=1; else predefinito=2; fi
    # una scelta già fatta resta quella proposta
    [ -e "$SEGNO" ] && predefinito=2
    if [ $SI = 0 ] && [ $PROVA = 0 ] && [ -t 0 ]; then
        echo
        echo "== Quale QEMU vuoi usare con Bisarca?"
        if motore_c_e; then
            echo "  1) Quello incluso: $(versione_inclusa), con TPM, UEFI e cartelle condivise."
            echo "     Resta in questa cartella, non installa niente nel sistema (consigliato)."
        fi
        if presente qemu; then
            echo "  2) Quello già installato nel sistema: $(qemu-system-x86_64 --version 2>/dev/null | head -1)"
        else
            echo "  2) Quello della distribuzione: lo scarico e lo installo."
        fi
        printf 'Scelta [%s] ' $predefinito
        read -r r || r=
        case "$r" in 1) motore_c_e && predefinito=1 ;; 2) predefinito=2 ;; esac
    fi
    [ $predefinito = 1 ] && SCELTA=incluso || SCELTA=sistema
}

# --- controlli ------------------------------------------------------------

G=$(gestore)
[ "$(uname -m)" = x86_64 ] || { echo "Questa versione è per computer a 64 bit Intel/AMD (x86_64), non per $(uname -m)."; exit 1; }
if LC_ALL=C ldd "$QUI/bisarca" 2>&1 | grep -q "version .GLIBC_.*not found"; then
    echo "Questa distribuzione è troppo vecchia per Bisarca: serve glibc 2.35 o successiva"
    echo "(Ubuntu 22.04, Linux Mint 21, Debian 12, Fedora 36 o successive)."
    exit 1
fi

echo "== Componenti"
LIB=$(mancanti)
[ -z "$LIB" ] && echo "  ok      librerie di sistema (GTK 4 e le altre)"
[ -n "$LIB" ] && { echo "  MANCANO queste librerie:"; echo "$LIB" | sed 's/^/            /'; }
scegli_qemu
if [ $SCELTA = incluso ] && ! motore_c_e; then
    echo "In questa cartella non c'è motore/: scompatta di nuovo lo zip, o usa --qemu=sistema."; exit 1
fi

VOGLIO=
if [ $SCELTA = incluso ]; then
    echo "  ok      QEMU incluso: $(versione_inclusa)"
else
    if presente qemu; then echo "  ok      QEMU del sistema"; else echo "  MANCA   QEMU"; VOGLIO=qemu; fi
    for c in finestra audio swtpm ovmf virtiofsd; do
        # con QEMU ancora da installare finestra e audio arrivano insieme
        case $c in finestra|audio) presente qemu || continue ;; esac
        if presente $c; then echo "  ok      $c"; continue; fi
        if [ -n "$COMPONENTI" ]; then
            case " $COMPONENTI " in *" $c "*) VOGLIO="$VOGLIO $c" ;; *) echo "  senza   $c ($(descrizione $c))" ;; esac
        elif chiedi "  manca $c ($(descrizione $c)). Lo installo?"; then
            VOGLIO="$VOGLIO $c"
        else
            echo "  senza   $c"
        fi
    done
fi

c=glib-networking
if presente $c; then
    echo "  ok      $c"
elif [ -n "$COMPONENTI" ]; then
    case " $COMPONENTI " in *" $c "*) VOGLIO="$VOGLIO $c" ;; *) echo "  senza   $c ($(descrizione $c))" ;; esac
elif chiedi "  manca $c ($(descrizione $c)). Lo installo?"; then
    VOGLIO="$VOGLIO $c"
else
    echo "  senza   $c"
fi

if [ -n "$LIB$VOGLIO" ]; then
    if [ -z "$G" ]; then
        echo; echo "Non conosco il programma di installazione di questa distribuzione."
        echo "Installa tu: GTK 4 e le librerie elencate sopra, $VOGLIO"
        exit 1
    fi
    if [ "$G" = apt-get ] && [ -z "$(apt_nome libgtk-4-1)" ]; then
        echo "  serve l'elenco aggiornato dei pacchetti"
        admin apt-get update
        if [ $PROVA = 1 ]; then
            echo "  poi scaricherei e installerei i pacchetti di: librerie mancanti $VOGLIO"
            echo; echo "Era una prova: non ho cambiato niente."; exit 0
        fi
    fi
    P=
    [ -n "$LIB" ] && P=$(pacchetti_librerie "$LIB")
    for c in $VOGLIO; do
        n=$(echo $(pacchetti_di "$c"))
        [ -n "$n" ] || echo "  ATTENZIONE: $c non è nei depositi di questa distribuzione"
        P="$P $n"
    done
    P=$(echo $P)
    if [ -n "$P" ]; then
        echo; echo "Da scaricare e installare con $G:"; echo "  $P"
        if chiedi "Procedo? (serve la password di amministratore)"; then
            installa $P || { echo "Installazione dei pacchetti non riuscita: vedi i messaggi qui sopra."; exit 1; }
        else
            echo "Non ho installato niente."; exit 1
        fi
    fi
    if [ $PROVA = 0 ]; then
        LIB=$(mancanti)
        [ -z "$LIB" ] || { echo "Mancano ancora:"; echo "$LIB" | sed 's/^/  /'; exit 1; }
    fi
fi

if [ $PROVA = 0 ]; then
    if [ $SCELTA = incluso ]; then
        if ! motore_ok; then
            echo "  ERRORE  QEMU incluso non si avvia:"
            "$QUI/motore/bin/qemu-system-x86_64" --version 2>&1 | head -3 | sed 's/^/          /' || true
            echo "Puoi usare quello della distribuzione:  ./installa.sh --qemu=sistema"
            exit 1
        fi
        rm -f "$SEGNO"
    else
        presente qemu || { echo "QEMU del sistema non risulta installato (servono qemu-system-x86_64 e qemu-img)."; exit 1; }
        echo "Scelto con installa.sh: Bisarca usa QEMU del sistema e non la cartella motore/." > "$SEGNO"
        V=$(versione_qemu)
        echo "  ok      QEMU $V del sistema"
        if [ "$V" -lt 9 ] || ! finestra_ok; then
            echo "  NOTA    questo QEMU non permette la finestra di Bisarca (menu, trascinamento, appunti):"
            echo "          le macchine si aprono nella finestra di QEMU. Quello incluso la permette."
        fi
    fi
fi

if [ -w /dev/kvm ]; then
    echo "  ok      KVM (accelerazione)"
elif [ -e /dev/kvm ]; then
    echo "  ATTENZIONE: il tuo utente non può usare KVM, le macchine andrebbero molto lente"
    if chiedi "Ti aggiungo al gruppo «kvm»?"; then
        admin usermod -aG kvm "$(id -un)" && echo "          Fatto: vale dal prossimo accesso (esci e rientra)."
    fi
else
    echo "  ATTENZIONE: manca /dev/kvm, le macchine andrebbero molto lente"
    echo "          (attiva la virtualizzazione, VT-x o AMD-V, nel BIOS del computer)"
fi
if [ -x "$QUI/bisarca-rete" ]; then
    echo "  ok      programma di rete (bridge e solo host: Bisarca lo installa la prima volta che serve)"
else
    echo "  ATTENZIONE: manca bisarca-rete, bridge e solo host non funzioneranno"
fi

[ $PROVA = 1 ] && { echo; echo "Era una prova: non ho cambiato niente."; exit 0; }

echo "== Voce nel menu delle applicazioni"
mkdir -p "$(dirname "$APP")" "$(dirname "$ICONA")"
rm -f "$VECCHIA"
cp "$QUI/bisarca.svg" "$ICONA"
cat > "$APP" <<FINE
[Desktop Entry]
Type=Application
Name=Bisarca VM
GenericName=Macchine virtuali
Comment=Gestore di macchine virtuali con QEMU, interfaccia come VirtualBox
Exec="$QUI/bisarca" %f
Icon=bisarca-vm
Terminal=false
Categories=System;Emulator;
MimeType=application/x-virtualbox-ova;application/x-virtualbox-ovf;application/ovf;
StartupWMClass=io.github.redrider21.BisarcaVM
FINE
command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

echo
echo "Pronto. Apri «Bisarca VM» dal menu (Sistema), oppure:  $QUI/bisarca"
echo "Se sposti questa cartella, rilancia ./installa.sh per aggiornare la voce del menu."
