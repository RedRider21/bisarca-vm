# Verifica delle impostazioni della macchina virtuale

Bisarca VM 0.3.0 — controllo voce per voce della finestra **Impostazioni**
di VirtualBox 7.2 contro quella di Bisarca VM e contro ciò che succede davvero
in QEMU all'avvio.

## Come è stata fatta la verifica

1. **Presenza delle voci.** L'albero completo delle Impostazioni di
   VirtualBox 7.2.24 (`riferimenti/vbox72/20-impostazioni-albero-completo.ax.txt`,
   373 testi: etichette, caselle, voci delle tendine) è stato confrontato in
   automatico con i sorgenti di Bisarca. Le differenze sono elencate in fondo.
2. **Funzionamento con QEMU vero.** La prova `tutte_le_impostazioni`
   (`cargo test -- --ignored`) avvia **38 macchine** con QEMU 7.0 e KVM, ognuna
   con una combinazione diversa di impostazioni, e controlla via QMP che la
   macchina sia davvero in esecuzione («running»). Poi la spegne. La prova
   `avvio_reale` verifica avvio, pausa, ripresa, reset, salvataggio dello
   stato e ripristino.
3. **Prova a schermo.** Dalla finestra principale, in uno schermo separato
   (Xephyr) con configurazione isolata: avvio di una ISO live, finestra di QEMU,
   Pausa/Riprendi, «Salva lo stato» (file di 1,7 GB), riavvio con ripresa
   esattamente dal punto salvato, spegnimento ACPI, chiusura e riapertura del
   gestore con la macchina accesa (ricollegamento automatico).

Legenda: ✅ provata con QEMU vero · ⚙️ applicata a QEMU (senza una prova
dedicata) · ⚠️ presente nell'interfaccia, all'avvio Bisarca mostra un avviso
perché QEMU non lo permette o non è ancora fatto · 🔜 tappa successiva.

## Generale

| Voce di VirtualBox | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Nome, cartella, tipo, sottotipo, versione | sì | `-name` (titolo della finestra) | ✅ rinomina di cartella, file e dischi provata |
| Avanzate: appunti condivisi | sì | canale `com.redhat.spice.0` gestito da Bisarca (serve spice-vdagent nell'ospite) | ✅ testo e immagini, due sensi, direzione unica, finestra riaperta, stato salvato e ripreso, con spice-vdagent 0.22.1 in un ospite Linux e con Windows 11 (testo e immagini, due sensi). Con la finestra di QEMU: solo testo, sempre nei due sensi |
| Avanzate: trascinamento | sì | agente QEMU + aiutante `ospite/bisarca-ospite.rs` (Linux) o `ospite/trascina.ps1` (Windows) | ✅ ospite Linux (X11) nei due sensi, contenuto identico; ✅ Windows 11 nei due sensi, col mouse nella finestra vera, file e cartelle |
| Avanzate: cartella delle istantanee | sì | cartella dei dischi differenziali e degli stati delle istantanee | ✅ bloccata finché la macchina ha istantanee |
| Descrizione | sì | solo nel file della VM | ✅ |
| Cifratura dischi (cifrario, password) | sì | LUKS nei QCOW2 (`src/cifratura.rs`), password chiesta all'avvio | ✅ provata: cifrare, cambiare password e cifrario, togliere la cifratura con contenuto identico; password sbagliata rifiutata; avvio dal disco cifrato, stato salvato e clone completo. VDI, VHD, VMDK e RAW diventano QCOW2. Cloni collegati: base e differenziali cambiano insieme, contenuto identico, avvio, Sposta e nuovi cloni provati |

## Sistema

| Voce | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Memoria di base | sì | `-m` | ✅ |
| Ordine di avvio (floppy, ottico, disco, rete) | sì | `bootindex` sui dispositivi; per il floppy sul controller | ✅ (floppy corretto in questa versione) |
| Chipset PIIX3 / ICH9 | sì | macchina `pc` / `q35` | ✅ entrambi |
| TPM nessuno / 1.2 / 2.0 | sì | swtpm + `tpm-tis` / `tpm-crb` | ✅ (con 1.2 QEMU a volte non si chiude da solo: Bisarca lo termina dopo 10 s) |
| Dispositivo di puntamento | sì | `usb-tablet` o mouse PS/2; multitocco: anche `virtio-multitouch-pci`; i tocchi della finestra passano alla macchina, senza multitocco il primo dito fa da tasto sinistro | ✅ Linux e Windows 11 (driver vioinput; serve il QEMU incluso, sesta modifica in C). Schermo a tocco vero mai provato |
| I/O APIC | sì | `-cpu …,-apic,-x2apic` se disattivato: l'ospite usa il PIC | ✅ provato con Linux, BIOS e UEFI, anche con stato salvato; come in VirtualBox si riaccende da solo con ICH9 o più CPU. Con USB 3.0 serve il QEMU incluso (correzione nostra). ⚠️ resta attivo su Windows |
| Orologio in UTC | sì | `-rtc base=utc/localtime` | ✅ |
| UEFI | sì | OVMF + NVRAM per macchina | ✅ |
| Secure Boot | sì | OVMF secboot + chiavi Microsoft | ✅ |
| Ripristina chiavi Secure Boot | sì (nuovo in 0.3.0) | ricrea la NVRAM con le chiavi predefinite | ⚙️ |
| Processori | sì | `-smp` | ✅ |
| Limite di esecuzione | sì | comando `bisarca-limite-cpu` del QEMU incluso (misurato: 50% → 54%, 20% → 26%) | ✅ (⚠️ avviso con un QEMU di sistema) |
| PAE/NX | sì | `-cpu …,-nx` se disattivato, solo a 32 bit con BIOS (a 64 bit e con UEFI sempre attivo, come VirtualBox) | ✅ Windows 11 importato da VirtualBox con PAE spento |
| VT-x/AMD-V nidificata | sì | `-cpu host` con/senza `vmx`/`svm` | ✅ |
| Paravirtualizzazione (Nessuna, Predefinita, Legacy, Minimale, Hyper-V, KVM) | sì | `kvm=off` / estensioni `hv_*` | ✅ tutte |
| Paginazione nidificata | sì | la decide il modulo KVM del kernel (`ept`/`npt`), per tutto il computer | ⚠️ non disattivabile per una sola macchina; la scelta si conserva e passa a VirtualBox con l'esportazione |
| Accelerazione (KVM, WHPX, emulazione) | sì (voce in più) | `-accel` | ✅ KVM ed emulazione; WHPX da provare su Windows |

## Schermo

| Voce | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Memoria video | sì | `vgamem_mb` | ✅ |
| Numero di monitor | sì | VirtIO GPU `max_outputs` / QXL aggiuntive | ✅ ⚠️ con le altre schede uno solo |
| Fattore di scala | sì | finestra di Bisarca | ✅ provato al 150% |
| Scheda grafica: VBoxVGA, VMSVGA, VBoxSVGA | VGA standard, VMSVGA, VirtIO GPU, QXL, Cirrus, Nessuna | `VGA`, `virtio-vga` (anche per VMSVGA), `qxl-vga`, `cirrus-vga` | ✅ tutte (VBoxVGA/VBoxSVGA sono schede proprietarie di Oracle: si usano le equivalenti). VMSVGA non usa più `vmware-svga`: col driver vmwgfx dei kernel recenti lo schermo resta fermo (verificato con Fedora 45, kernel 7.3: nessun framebuffer); `virtio-vga` ha 3D e più monitor come la VMSVGA di VirtualBox |
| Accelerazione 3D | sì | `virtio-vga-gl` + `gl=on` | ✅ su Linux con VirtIO GPU; ⚠️ con le altre schede |
| Schermo remoto: abilita, porta | sì | `-vnc` (VNC al posto di RDP) | ✅ |
| Metodo di autenticazione, password | sì | `password-secret` di VNC, da un file leggibile solo dall'utente | ✅ (il tempo limite non esiste in VNC) |
| Connessioni multiple | sì | `share=force-shared` | ✅ |
| Metodo di sicurezza (RDP, TLS, NEGOTIATE), modalità diretta | no | — | non pertinenti: sono opzioni del protocollo RDP |
| Registrazione (modalità, file, dimensioni, frequenza, qualità video e audio, schermi) | sì | un server VNC locale per schermo (socket privato), letto da `src/registrazione.rs`: WebM con AV1 e Opus | ✅ provata con una macchina vera e controllata con ffmpeg (audio a 440 Hz esatti, 23 fotogrammi/s con tutto lo schermo che scorre a 1024x768). Due schermi e puntatore provati con un desktop Linux (VMSVGA e QXL), anche avviandola a macchina accesa, dopo uno stato salvato e riaprendo la finestra. Limiti: il puntatore richiede il QEMU incluso, il testo che scorre veloce risulta sgranato finché lo schermo non si ferma |

## Archiviazione

| Voce | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Controller IDE (PIIX3, PIIX4, ICH6) | sì | IDE della macchina | ✅ |
| Controller SATA (AHCI) | sì | `ich9-ahci`, fino a 30 porte (6 con un QEMU di sistema) | ✅ |
| Controller SCSI LsiLogic | sì | `lsi53c895a` | ✅ |
| Controller SCSI BusLogic | no | QEMU non lo emula | — |
| LsiLogic SAS | sì (nuovo in 0.3.0) | `mptsas1068` | ✅ |
| MegaRAID SAS | sì (in più) | `megasas` | ✅ |
| NVMe | sì | `nvme` | ✅ |
| virtio-scsi | sì | `virtio-scsi-pci` | ✅ |
| Floppy (I82078) | sì | `isa-fdc` / `floppy` | ✅ |
| USB | sì | `usb-storage`; `usb-bot` + `scsi-block` per il Passthrough | ✅ dischi e lettori ottici, provati con USB 1.1, 2.0 e 3.0, BIOS e UEFI; ⚠️ Passthrough da provare con un lettore vero |
| Numero di porte, usa cache I/O dell'host | sì | `cache=writeback` / `none` | ✅ |
| Disco a stato solido | sì | `rotation_rate=1` | ✅ |
| Collegabile a caldo | sì | `drive_add` + `device_add` / `device_del` | ✅ SATA (modifica nostra a QEMU, come VirtualBox), USB e virtio-scsi, provati con un Linux acceso; IDE, SCSI, SAS e NVMe no |
| Live CD/DVD | sì | — | salvata; in QEMU il disco nel lettore resta comunque inserito al riavvio dell'ospite |
| Lettore ottico dell'host | sì | — | 🔜 |
| Formati disco | VDI, VMDK, VHD, QCOW2, RAW | `qemu-img` | ✅ creazione, copia e ingrandimento provati in ogni formato |
| Tipo del disco (strumento Supporti) | sì | differenziali di Bisarca, `share-rw=on` | ✅ Invariabile provato con due accensioni vere; Condivisibile con due QEMU insieme; Writethrough e Collegamento multiplo con i test |

## Audio

| Voce | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Abilita audio | sì | `-audiodev` | ✅ |
| Driver dell'host (Predefinito, PulseAudio, ALSA, OSS, Nullo) | sì | `pa`, `alsa`, `oss`, `none`; `dsound` su Windows | ✅ se l'audio del computer manca la macchina parte lo stesso, muta e con un avviso (provato in Debian 13 senza server audio) |
| Controller (Intel HD Audio, ICH AC97, SoundBlaster 16) | sì | `intel-hda`, `AC97`, `sb16` | ✅ tutti |
| Uscita / ingresso audio | sì | `hda-duplex` / `hda-output` | ✅ anche uscita esclusa con ingresso attivo (misurato con Intel HD e AC97: il tono dell'ospite arriva come silenzio; SB16 usa lo stesso codice, non provata); ⚠️ con un QEMU di sistema l'uscita resta attiva se c'è l'ingresso |

## Rete (4 schede)

| Voce | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Non connesso | sì | scheda senza rete | ✅ |
| NAT + inoltro delle porte | sì | `user` + `hostfwd` | ✅ |
| Rete con NAT | sì | switch di Bisarca (`src/rete.rs`) + NAT su libslirp (`src/nat.rs`), collegati con `stream` | ✅ provata con 3 macchine vere (DHCP, DNS, Internet, macchine che si vedono fra loro) e 40 simulate con 40 indirizzi diversi; indirizzi, IPv6 e inoltro delle porte dallo strumento Rete, cambiati anche a macchina accesa |
| Scheda con bridge | sì | switch di Bisarca collegato alla scheda (`src/rete_host.rs`), anche Wi-Fi | ✅ provata su un Wi-Fi vero (indirizzo dal router, router, Internet e computer raggiungibili) e in una rete simulata via cavo e Wi-Fi, con IPv4 e IPv6. La prima volta chiede la password per installare `bisarca-rete` |
| Rete interna | sì | switch di Bisarca, uno per nome | ✅ 465 MiB/s fra due macchine (circa 100 con il multicast di prima); con un QEMU prima della 9.2 resta il multicast, solo sull'interfaccia locale |
| Scheda solo host | sì | switch di Bisarca + interfaccia `bisarcaN` + DHCP nostro | ✅ rete 192.168.56.0/24 come VirtualBox (o la prima libera), circa 350 MiB/s; stesso permesso del bridge. Indirizzi scelti nello strumento Rete: provati in uno spazio di rete isolato con un client DHCP di prova, non ancora con una macchina vera |
| Driver generico | sì | specifica QEMU scritta a mano | ✅ |
| Rete cloud [SPERIMENTALE] | sì, solo la voce | — | come VirtualBox senza un profilo cloud: la macchina non parte e il messaggio lo spiega |
| PCnet-PCI II, PCnet-FAST III | sì (FAST III nuovo in 0.3.0) | `pcnet` | ✅ |
| Intel PRO/1000 MT Desktop | sì | `e1000` | ✅ |
| Intel PRO/1000 T Server | sì (nuovo) | `e1000-82544gc` (la 82543GC non c'è: stesso driver) | ✅ |
| Intel PRO/1000 MT Server | sì (nuovo) | `e1000-82545em` | ✅ |
| Intel 82583V | no | — | QEMU non la emula (in VirtualBox è sperimentale) |
| Rete paravirtualizzata (virtio-net) | sì | `virtio-net-pci` | ✅ |
| Ethernet tramite USB (usbnet) | sì (nuovo) | `usb-net` | ✅ |
| Intel 82574L, Realtek RTL8139 | sì (in più) | `e1000e`, `rtl8139` | ✅ |
| Indirizzo MAC, cavo collegato | sì | `mac=`, `set_link` via QMP | ✅ |
| Modalità promiscua (Nega, Permetti MV, Permetti tutto) | sì | switch di Bisarca (`src/rete.rs`), un socket per scheda | ✅ provata con una macchina a tre schede: 100 pacchetti fra due altre macchine → 0 / 100 / 100; traffico del computer in bridge visto solo da «Permetti tutto». Richiede QEMU 9.2 (prima, la rete interna mostra tutto a tutti) |

## Porte seriali (4)

| Voce | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Numero porta (COM1–COM4), IRQ, porta I/O | sì | `isa-serial iobase,irq` | ✅ (porte uguali → errore chiaro) |
| Non connessa, Pipe host, Dispositivo host, File raw, TCP | sì | `null`, `socket path`, `serial`, `file`, `socket tcp` | ✅ tutte e quattro |
| Connetti alla pipe/socket esistente | sì | `server=on/off` | ✅ |

## USB

| Voce | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Controller 1.1 (OHCI), 2.0 (OHCI+EHCI), 3.0 (xHCI) | sì | `pci-ohci`, `ich9-usb-ehci1` + UHCI, `qemu-xhci` | ✅ tutti |
| Filtri dispositivi (aggiungi, modifica, rimuovi, sposta) | sì | `usb-host` per produttore/prodotto | ✅ (il collegamento dei dispositivi veri richiede i permessi sull'host) |

## Cartelle condivise

| Voce | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Percorso, nome, sola lettura | sì | `virtio-9p` (`mount_tag` = nome) | ✅ |
| Montaggio automatico, punto di montaggio | sì | — | ⚙️ l'ospite Linux monta con `mount -t 9p` o il punto scelto; ✅ Windows 11: unità da `Z:` a scendere o la lettera scelta, anche a caldo, dopo un riavvio e con lo stato salvato (virtiofs + WinFsp) |

## Interfaccia utente

| Voce | Bisarca | In QEMU | Stato |
|---|---|---|---|
| Barra dei menu e barra di stato (mostra, voci attive) | sì | — | ⚠️ barre presenti nella finestra di Bisarca, si mostrano e nascondono dal menu Visualizza; scelta delle singole voci da verificare |
| Barra degli strumenti a schermo intero | sì | finestra di Bisarca | ✅ |

## Differenze di testo che restano (non funzioni)

- **Versioni dei sistemi operativi.** VirtualBox elenca 228 tipi (fino a
  Ubuntu 10.04, OS/2, Solaris, Mac OS X…). Bisarca ne ha 20, i più usati,
  con le impostazioni consigliate. Gli altri si scelgono come «Altro Linux»,
  «Altro» ecc. Le macchine funzionano lo stesso: il tipo serve solo per i
  valori proposti. L'elenco completo arriva insieme all'import dei `.vbox`
  (tappa 3).
- **Suggerimenti dei pulsanti** («Aggiungi filtro vuoto», «Sposta filtro in
  alto», «Commuta il menu …») sono scritti in modo leggermente diverso: da
  allineare con le traduzioni (tappa 4).

## A macchina accesa o con lo stato salvato
Campi attivi rilevati su VirtualBox 7.2.24 e riprodotti. Provati con un Linux acceso, su PC classico, q35 e
virtiofs (`caldo::test::a_caldo_*`): dischi USB e virtio-scsi, disco nel lettore, cartelle condivise
(anche in sola lettura), rete NAT → rete con NAT → NAT, inoltro delle porte, schermo remoto, registrazione,
limite della CPU, salvataggio e ripresa dello stato dopo le modifiche. Gli stati salvati dalla versione
precedente si riprendono. Con **Windows 11 vero** (28/12/2026) provati a caldo dischi SATA, virtio-scsi e USB, un lettore SATA, il disco SATA
spostato di porta con i suoi dati, stato salvato e ripreso. Non provati a caldo: bridge e solo host.

Uscita e ingresso audio: comando `bisarca-audio` del QEMU incluso, provato con un tono riprodotto e uno registrato
(acceso: suono intatto; spento: silenzio e microfono del computer chiuso). Con un QEMU di sistema valgono dal prossimo avvio.

⚠️ Schermo remoto e registrazione escludono il 3D
(QEMU non li accetta insieme): vince lo schermo remoto o la registrazione, con un avviso.

## Cosa resta da fare

Le voci ⚠️ hanno un avviso esplicito all'avvio: nessuna impostazione viene
ignorata in silenzio. In ordine di utilità:

1. ~~cifratura con i cloni collegati~~ (fatta);
2. ~~modalità promiscua~~ (fatta);
3. ~~registrazione: puntatore del mouse e schermi oltre il primo~~ (fatta).

Su **Windows** vanno ancora provati: WHPX, audio `dsound`, pipe con nome per
le porte seriali, assenza di `virtio-9p` (si userà SMB integrato o virtiofs).
