# Bisarca VM

**Bisarca VM** è un gestore di macchine virtuali con un'interfaccia che chi usa
VirtualBox riconosce al primo sguardo: stessa finestra principale, stessi menu,
stesse impostazioni e stesse procedure guidate. Sotto, al posto
dell'hypervisor di Oracle, lavora **QEMU** (con KVM su Linux e WHPX su Windows).

> La bisarca è il camion che trasporta tante macchine insieme. Bisarca VM
> trasporta le tue macchine virtuali.

Bisarca VM è un progetto indipendente: non è affiliato a Oracle né a VirtualBox.
VirtualBox è un marchio registrato di Oracle.

## Stato

Versione **0.1.0**, in sviluppo (tappa 1 di 4).

| Funzione | Stato |
|---|---|
| Finestra principale: strumenti, elenco macchine, scheda Dettagli, menu | ✅ |
| Pagina Home | ✅ |
| Configurazione su disco (`Bisarca.json` + un file `.bvm` per VM) | ✅ |
| Finestra Impostazioni | in corso |
| Procedura "Nuova macchina virtuale" | in corso |
| Avvio delle VM con QEMU | in corso |
| Istantanee, supporti, reti, finestra della VM, importazione da VirtualBox | tappe 2–3 |

## Compilare e avviare

Servono Rust (1.80 o successivo) e le librerie di sviluppo di GTK 4.6 o successivo.

```sh
# Debian / Ubuntu / Mint
sudo apt install libgtk-4-dev qemu-system-x86 qemu-utils
cargo build --release
./target/release/bisarca
```

Per provare il programma senza toccare la propria configurazione si può usare
una cartella separata, come `VBOX_USER_HOME` di VirtualBox:

```sh
BISARCA_USER_HOME=/tmp/prova-bisarca ./target/release/bisarca
```

## Dove salva i dati

| Cosa | Linux | Windows |
|---|---|---|
| Configurazione globale | `~/.config/BisarcaVM/Bisarca.json` | `%LOCALAPPDATA%\BisarcaVM\Bisarca.json` |
| Macchine virtuali | `~/Bisarca VMs/<nome>/<nome>.bvm` | `%USERPROFILE%\Bisarca VMs\<nome>\<nome>.bvm` |

## Licenza

GPL-3.0-or-later. © 2026 RedRider21.
Le icone sono originali (generate da `strumenti/genera-icone.py`).
