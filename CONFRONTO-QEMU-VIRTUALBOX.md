# Confronto funzioni: VirtualBox → Bisarca VM (QEMU)

Come Bisarca VM ottiene con QEMU ogni funzione di VirtualBox, e se è disponibile
quando il programma gira su Linux o su Windows.

**Legenda:** ✅ si fa · ⚠️ si fa con limiti o va verificato · ❌ non si fa

| Funzione di VirtualBox | Come la ottiene Bisarca VM con QEMU | Linux | Windows |
|---|---|---|---|
| **Motore e sistema** | | | |
| Virtualizzazione accelerata | KVM su Linux, WHPX (Hyper-V) su Windows, emulazione TCG come riserva | ✅ | ⚠️ WHPX più lento |
| VT-x/AMD-V nidificata | KVM nested | ✅ | ⚠️ |
| Paravirtualizzazione (KVM / Hyper-V) | kvmclock, estensioni `hv-*` | ✅ | ✅ |
| Chipset PIIX3 / ICH9 | macchine `pc` (i440fx) / `q35` | ✅ | ✅ |
| UEFI e Secure Boot | firmware OVMF | ✅ | ✅ |
| TPM 2.0 (Windows 11) | swtpm | ✅ | ⚠️ swtpm assente su Windows |
| **Dischi e supporti** | | | |
| Dischi VDI / VMDK / VHD | `qemu-img` li legge e li scrive (anche i VDI originali) | ✅ | ✅ |
| Strumento Supporti (crea, copia, converte, sposta, ingrandisce) | `qemu-img`; VDI, VHD e VMDK si ingrandiscono copiandoli in un file nuovo | ✅ | ✅ |
| Tipi di disco (Invariabile, Writethrough, Condivisibile, Collegamento multiplo) | dischi differenziali gestiti da Bisarca, `share-rw` per i condivisi (solo RAW) | ✅ | ✅ |
| Immagini ottiche da file (VISO) | vera immagine ISO 9660 + Joliet scritta da Bisarca | ✅ | ✅ |
| Controller IDE / SATA / SCSI / NVMe / VirtIO / floppy | dispositivi QEMU equivalenti | ✅ | ✅ |
| Cifratura del disco | LUKS dentro i file QCOW2, password all'avvio | ✅ | ⚠️ tappa 3 |
| Istantanee, anche con la VM accesa | dischi differenziali QCOW2 e memoria su file, coordinati da Bisarca (QMP `transaction`, `migrate`, `block-commit`) | ✅ | ✅ |
| Salva lo stato della macchina | `savevm` / migrazione su file tramite QMP | ✅ | ✅ |
| Clone completo / collegato | `qemu-img convert` / file di base (backing file) | ✅ | ✅ |
| **Rete** | | | |
| NAT + inoltro delle porte | `-netdev user,hostfwd=` | ✅ | ✅ |
| Scheda con bridge | switch in Rust + `bisarca-rete` (permessi minimi), anche sul Wi-Fi | ✅ | ⚠️ tappa 3 |
| Scheda solo host | switch in Rust, interfaccia `bisarcaN`, DHCP | ✅ | ⚠️ tappa 3 |
| Reti con NAT e strumento Rete | switch in Rust + libslirp, DHCP nostro, inoltro delle porte IPv4/IPv6 | ✅ | ⚠️ tappa 3 |
| Rete interna | switch in Rust dentro Bisarca (`stream` di QEMU) | ✅ | ⚠️ tappa 3 |
| Modalità promiscua | switch in Rust: Nega, Permetti MV, Permetti tutto | ✅ | ⚠️ tappa 3 |
| Rete NAT (condivisa fra VM) | switch in Rust + NAT di QEMU, senza permessi di amministratore | ✅ | ⚠️ tappa 3 |
| Modelli di scheda (PRO/1000, PCnet, virtio…) | `e1000`, `e1000-82544gc`, `e1000-82545em`, `pcnet`, `virtio-net`, `usb-net`, in più `e1000e`, `rtl8139` (manca solo la 82583V sperimentale) | ✅ | ✅ |
| **Periferiche** | | | |
| Audio | PulseAudio/PipeWire/ALSA su Linux, WASAPI/DirectSound su Windows | ✅ | ✅ |
| Porte seriali (pipe, socket, file, porta reale) | `chardev` di QEMU | ✅ | ✅ |
| USB dal computer alla VM e filtri | `usb-host` (libusb) / usbredir | ✅ permessi | ⚠️ driver WinUSB |
| Cartelle condivise | virtio-9p (ospiti Linux), virtiofs + WinFsp (ospiti Windows), montate da sole in tutti e due | ✅ | ⚠️ solo condivisione di rete Windows |
| **Schermo e integrazione** | | | |
| Schede grafiche (VMSVGA, VGA, VirtIO…) | `virtio-vga` (anche per VMSVGA: la `vmware-svga` di QEMU si blocca coi kernel recenti), `std`, `qxl`, `cirrus` | ✅ | ✅ |
| Accelerazione 3D | virgl (solo con VirtIO GPU) | ✅ | ❌ |
| Appunti, trascinamento, ridimensionamento automatico | appunti: spice-vdagent, protocollo in Rust dentro Bisarca (testo e immagini); trascinamento: agente QEMU + aiutante in Rust (in Windows uno script PowerShell); ridimensionamento: VirtIO GPU | ✅ | ⚠️ da verificare |
| Guest Additions | virtio-win, qemu-guest-agent, spice-guest-tools | ✅ | ✅ |
| Schermo remoto (VRDP) | server VNC di QEMU | ✅ | ✅ |
| Utilizzo delle risorse | scritto in Rust dentro Bisarca, con i contatori di Linux e di QEMU; la rete con un contatore nostro nel QEMU incluso | ✅ | ✅ |
| Visualizzatore dei registri | scritto in Rust dentro Bisarca, con gli eventi di QEMU tradotti | ✅ | ✅ |
| Registrazione video della VM | scritta in Rust dentro Bisarca (WebM, AV1 + Opus), un file per schermo e puntatore del mouse; con il 3D acceso non è possibile | ✅ | ⚠️ |
| Avvio senza interfaccia / sganciabile | `-display none` e ricollegamento via VNC/SPICE | ✅ | ✅ |
| Gestore file del sistema ospite | qemu-guest-agent + aiutante in Rust (ospiti Linux, coi permessi dell'utente scelto) o PowerShell (ospiti Windows, da provare); non chiede la password dell'utente | ✅ | ⚠️ da verificare |
| Installazione non presidiata | CD di risposta generato da Bisarca (cloud-init autoinstall, preseed nell'initrd, kickstart, Autounattend.xml) + kernel della ISO avviato direttamente; con Secure Boot il grub firmato della ISO con grub.cfg ritoccato (come la ISO ausiliaria di VirtualBox) | ✅ collaudata con ISO vere: Debian 13.8 (BIOS e UEFI+Secure Boot), Fedora 45 Server, Ubuntu Server 26.04.1 (BIOS, UEFI+Secure Boot, senza rete), Windows 11 LTSC (UEFI+Secure Boot, TPM 2.0); Ubuntu Desktop da collaudare | ✅ |
| **Import / export e strumenti** | | | |
| Importa OVA-OVF | lettore OVF/OVA in Rust dentro Bisarca + `qemu-img`, che converte i dischi direttamente dall'archivio; impronte SHA controllate, firma digitale no | ✅ | ⚠️ da verificare |
| Esporta OVA-OVF | scrittore OVF/OVA in Rust dentro Bisarca + `qemu-img`, che comprime i dischi direttamente nell'archivio; OVF 0.9, 1.0 e 2.0, reimportati in VirtualBox; VMware da provare | ✅ | ⚠️ da verificare |
| **Importa le VM VirtualBox (.vbox)** | lettore in Rust dentro Bisarca; dischi convertiti con `qemu-img`, istantanee VDI/VMDK/VHD con un convertitore nostro; passano anche variabili UEFI e TPM. Non passano gli stati salvati e i dischi cifrati | ✅ | ⚠️ da verificare |
| VBoxManage (riga di comando) | comando nostro equivalente (tappa 4) | ✅ | ✅ |
| Strumento Estensioni | elenco dei componenti usati da Bisarca, con versione e rimedio per quelli che mancano: non servono pacchetti di estensione | ✅ | ✅ |
| **Non riproducibili** | | | |
| Modalità seamless, teletrasporto, Cloud Oracle (OCI) | nessun equivalente | ❌ | ❌ |

## Punti da verificare su Windows

- **SPICE (appunti, trascinamento):** le build di QEMU per Windows potrebbero non includerlo.
- **Cartelle condivise:** né virtiofs né l'opzione SMB integrata di QEMU funzionano con Windows
  come sistema del computer; resta una normale condivisione di rete di Windows.
- **TPM 2.0:** swtpm non esiste come programma per Windows; per Windows 11 come ospite
  serve una soluzione alternativa.

_Ultimo aggiornamento: 15/12/2026 (Bisarca VM 0.2.0)._

Verifica pratica di ogni impostazione con QEMU vero: [VERIFICA-IMPOSTAZIONI.md](VERIFICA-IMPOSTAZIONI.md).
