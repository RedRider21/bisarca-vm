# Bisarca VM: gestore di macchine virtuali con interfaccia identica a VirtualBox 7.2, motore QEMU

> Nome scelto il 15/12/2026: **Bisarca VM** (eseguibile `bisarca`, pacchetto `bisarca-vm`).
> Verificato libero su crates.io, GitHub e web (scartati: OpenBox VM = window manager Openbox,
> Arca VM = ArcaOS/ArcVM/ArcBox, Nido = VM per agenti IA, Hangar = app VM di Baseguard, Capsula ≈ Cappsule).
> Da fare prima del rilascio: verifica sulle banche dati marchi EUIPO/WIPO.

## Obiettivo
Chi è abituato a VirtualBox deve ritrovarsi a casa: stessa finestra principale, stessi menu,
stessa finestra Impostazioni, stessa procedura "Nuova macchina virtuale", stessa finestra della VM
in esecuzione. Sotto, al posto dell'hypervisor Oracle, gira **QEMU**.
Deve funzionare su **Linux e Windows**. Rilascio open source (GPLv3).

## Decisioni prese (15/12/2026)
| Tema | Scelta | Motivo |
|---|---|---|
| Linguaggio | **Rust** | backend veloce e sicuro, un eseguibile per Linux e Windows |
| Interfaccia | **GTK4 (gtk4-rs), SENZA libadwaita** + CSS nostro che imita VirtualBox | gtk3-rs è abbandonato; libadwaita darebbe l'aspetto GNOME |
| Versione GTK minima | **4.6** (quella di Ubuntu 22.04 / Mint 21) | è quella installata; su Windows si include il runtime |
| Interfaccia da clonare | **VirtualBox 7.2** (7.2.24 installato) | è quella attuale |
| Motore | **QEMU diretto** + controllo via **QMP** | quickemu è bash: non gira su Windows |
| quickemu / quickget | solo Linux, opzionale: scaricare le ISO nella procedura guidata | |
| Accelerazione | KVM (Linux), WHPX (Windows), TCG di riserva | |
| Schermo VM | widget nostro dentro la finestra GTK (VNC/SPICE da QEMU) | così menu e barra di stato restano uguali a VirtualBox |
| Icone | **nostre**, nello stesso stile | logo e marchi Oracle non utilizzabili |

## Mappa funzioni VirtualBox → QEMU
Tabella completa, con disponibilità su Linux e Windows: [CONFRONTO-QEMU-VIRTUALBOX.md](CONFRONTO-QEMU-VIRTUALBOX.md).

## Struttura dell'interfaccia 7.2 (dai riferimenti)
Materiale in `riferimenti/vbox72/` (escluso da git: schermate di un prodotto Oracle, solo uso interno).
I file `*.ax.txt` sono l'albero di accessibilità Qt: **testi esatti** di tutti i menu e controlli,
comprese le schede nascoste.

- **Finestra principale** "Oracle VirtualBox Gestore": barra menu (File, Macchina, Aiuto; cambia con lo strumento),
  barra verticale strumenti a sinistra (Home, Macchine, Estensioni, Supporti, Rete, Cloud, Risorse, "Mostra testo"),
  barra pulsanti grandi con testo, centro notifiche a scomparsa a destra.
- **Home**: "Inizia a usare VirtualBox" con link + illustrazione mongolfiera (da rifare nostra).
- **Macchine**: elenco VM (icona SO, nome, istantanea corrente, stato) | schede Dettagli, Istantanee, Registri,
  Utilizzo delle risorse, Gestore file. Dettagli: Generale, Sistema, Anteprima, Schermo, Archiviazione, Audio,
  Rete, USB, Cartelle condivise, Descrizione.
- **Impostazioni**: modalità Base/Esperto, ricerca impostazioni, elenco sezioni a sinistra e **pagina unica
  a scorrimento** a destra con schede (Generale: Identità/Funzionalità/Descrizione/Cifratura del disco;
  Sistema: Scheda madre/Processore/Accelerazione; Schermo: Schermo/Schermo remoto/Registrazione;
  Archiviazione; Audio; Rete: Scheda 1-4; Porte seriali: Porta 1-4; USB; Cartelle condivise; Interfaccia utente).
- **Nuova macchina virtuale**: pagina unica a sezioni richiudibili (Nome e SO, Installazione non presidiata,
  Hardware, Disco fisso), illustrazione a sinistra, Aiuto / Fine / Annulla.
- **Preferenze**: Generale, Input, Aggiornamento, Lingua, Schermo, Proxy (stessa struttura delle Impostazioni;
  in Base solo Generale/cartella, Aggiornamento senza frequenza, Lingua, Schermo con fattore di scala e caratteri).
- **Finestra VM**: menu File, Macchina, Visualizza, Inserimento, Dispositivi, Aiuto; barra di stato con icone
  dispositivi e "Ctrl destro" (tasto host); dialogo "nessun supporto di avvio" con scelta DVD.

## Tappe
1. **Finestra principale + Impostazioni + Nuova VM** (dati salvati in configurazione nostra); avvio VM con QEMU su Linux.
2. Finestra della VM (schermo, menu, barra di stato), istantanee, gestore supporti, rete.
3. Import da VirtualBox (.vbox/VDI) e OVA; porting Windows con installer che include QEMU.
4. CLI stile `VBoxManage`, traduzioni, documentazione.

## Architettura del codice (tappa 1)
- `src/vm.rs` modello di una VM (stesse impostazioni di VirtualBox, nomi dei dispositivi QEMU)
- `src/so.rs` tipi di SO ospite: `src/so_catalogo.rs` è **generato** da un VirtualBox installato con
  `strumenti/genera-catalogo-so.py` (interfaccia IGuestOSType: 228 tipi di VirtualBox 7.2.24 con id,
  famiglia, sottotipo, 32/64 bit, ARM, RAM/VRAM/disco/CPU consigliati, EFI, Secure Boot, TPM, orologio UTC,
  USB 3). Ordine delle famiglie e proposta per famiglia verificati sulla procedura «Nuova» di VirtualBox
  (Windows → Windows 11, Linux → Oracle Linux, altrimenti la prima a 64 bit). La scelta mentre si scrive
  il nome usa la stessa tabella di espressioni di VirtualBox (ricavata dal programma `VirtualBox` e
  verificata su dieci nomi): se il nome non contiene «32» o «64» si aggiunge «64». Fedeli anche i suoi
  difetti (la regola `debian.*8*32` fa diventare «Debian 32» un Debian 8). Per le ISO si leggono in più
  versione e architettura dal nome del file (VirtualBox le legge dal contenuto). Prima il catalogo era
  scritto a mano con 22 tipi quasi tutti a 64 bit: per questo mancavano i 32 bit.
- `src/ui/dettagli.rs` scheda Dettagli: titoli = collegamenti alle Impostazioni (azione
  `win.impostazioni-sezione`); editor rapidi verificati su VirtualBox 7.2 (riquadro «campo + OK» o menu),
  salvati da `Finestra::modifica_selezionata` come le Impostazioni (a macchina accesa solo quello che si può, rinomina
  cartella e file). «Scegli/Crea un'immagine disco…» apre il selettore dei supporti. Freccia delle
  sezioni come VirtualBox (visibile al passaggio del mouse, «⌵» aperta / «‹» chiusa), sezioni chiuse in
  `Bisarca.json` (`dettagli_chiusi`). Il riquadro è un popover con barra del titolo disegnata: GTK 4 non
  permette di posizionare una finestra vera sopra il valore.
- Menu col tasto destro: GTK 4.6 misura il PopoverMenu prima dello stile (352 px) e non lo ingrandisce
  dopo (380 px): appena aperto si rimisura e si fa `present()` (`finestra.rs`).
- `src/config.rs` `Bisarca.json` (VM registrate, supporti, cartella macchine) + file `.bvm` JSON per VM;
  `BISARCA_USER_HOME` per una configurazione isolata; scrittura atomica
- `src/ui/` finestra principale (`finestra.rs`), barra menu dinamica per strumento (`menu.rs`),
  scheda Dettagli (`dettagli.rs`), icone incorporate (`icone.rs`, generate da `build.rs`), `data/style.css`
- Le azioni (gio::SimpleAction) comandano sia pulsanti sia menu: abilitare/disabilitare l'azione, non il widget.
- Attenzione GTK4: `vexpand` su un figlio si propaga ai contenitori (bug dell'anteprima risolto così).

## Finestra Impostazioni (0.2.0)
- `src/ui/impostazioni/`: `mod.rs` (finestra, Base/Esperto comune a tutto il programma, ricerca sui testi
  di ogni sezione, navigazione ↔ scorrimento, avvisi aggiornati ogni 0,5 s, OK con rinomina+salvataggio),
  `campi.rs` (gruppi, righe, tendine, cursore con barra verde/arancio/rossa), `generale.rs` (Generale,
  Sistema), `periferiche.rs` (Schermo, Audio, Rete + inoltro porte, Porte seriali), `archiviazione.rs`,
  `altre.rs` (USB con filtri dai dispositivi reali, Cartelle condivise, Interfaccia utente).
- Si modifica una copia della VM (`Rc<RefCell<Vm>>`); solo OK scrive su disco.
- `config::rinomina_vm`: come VirtualBox rinomina cartella e file .bvm e aggiorna i percorsi dei dischi.
- `host.rs` (RAM/CPU/interfacce/USB dell'host, anche Windows per la RAM), `supporti.rs` (`qemu-img info`).
- Modalità Base nasconde: Cifratura, Chipset, Puntamento, I/O APIC, Cap CPU, Accelerazione, Monitor,
  Schermo remoto, Registrazione, e le sezioni Porte seriali e Interfaccia utente.

## Procedura Nuova macchina virtuale (0.2.1)
- `src/ui/nuova_vm.rs`: quattro `Expander` a fisarmonica (uno aperto alla volta), illustrazione
  originale a sinistra (`procedura-illustrazione`, bisarca su strada), Aiuto | Fine | Annulla.
- Scelta del SO condivisa con le Impostazioni (`campi::scelta_so`), tipo indovinato dal nome mentre si
  scrive e dalla ISO (nome file + etichetta di volume ISO 9660, `so::indovina`).
- Installazione non presidiata: i dati vanno in `Vm.non_presidiata` (usati al primo avvio, poi da
  cancellare); file .bvm con permessi 600. Driver VirtIO solo per ospiti Windows.
- `Vm::nuova`: valori consigliati per sistema (Windows: SATA unico, VGA standard, orologio locale;
  UEFI → q35/ICH9; TPM 2.0 + Secure Boot per Windows 11).
- Disco creato con `qemu-img create` in un thread (`gio::spawn_blocking`): QCOW2 predefinito, VDI,
  VHD, VMDK (anche a pezzi da 2 GB), RAW; pre-allocazione.

## Esecuzione delle VM (0.3.0)
- `src/qemu.rs`: traduzione pura impostazioni → riga di comando QEMU (`comando()`), con gli avvisi per
  ciò che QEMU non permette. Nessun effetto collaterale: si prova con i test unitari.
- `src/esecuzione.rs`: avvio (OVMF/NVRAM per macchina, swtpm, registro `Logs/Bisarca.log` con il
  precedente in `.log.1`), sessioni con PID, client QMP (socket unix in `$XDG_RUNTIME_DIR/bisarca/<uuid>`),
  salvataggio dello stato (`migrate` su file `<vm>.stato`, ripresa con `-incoming` + `cont`),
  ricollegamento alle VM accese alla riapertura, chiusura forzata se QEMU non risponde (TPM 1.2).
- Socket di swtpm in `/tmp/bisarca-<utente>/<uuid>` (0700): il profilo AppArmor di swtpm non permette
  `/run/user`.
- Ordine dei dispositivi: il controller USB va prima dei dischi USB; il floppy prende l'ordine di avvio
  dal controller (`isa-fdc.bootindexA/B`).
- Finestra principale: un controllo ogni secondo aggiorna lo stato (anche dalla finestra della macchina);
  le Impostazioni a macchina accesa: vedi «Impostazioni a macchina accesa». «Avvio sganciabile» = finestra
  che si può chiudere lasciando accesa la macchina (da rivedere).
- Rimuovi / Apri (`config::rimuovi_dall_elenco`, `elimina_vm`, `aggiungi_vm`): «Elimina tutti i file»
  cancella file .bvm, stato, NVRAM, tpm/, Logs/ e i dischi fissi non usati da altre VM registrate (non
  le ISO); la cartella solo se resta vuota. Apri rifiuta UUID o nome già presenti. Rimuovi solo a
  macchina ferma, come VirtualBox.
- Configurazione di prova: `riferimenti/strumenti/demo-config.py <cartella>` (3 VM con dischi qcow2).
- Reti condivise (`src/rete.rs`): processo a parte `bisarca --rete <nat|interna> <nome>`, uno per rete, con
  socket in `$XDG_RUNTIME_DIR/bisarca/reti/`; switch con apprendimento dei MAC, coda per macchina (chi è in
  pausa perde fotogrammi senza fermare gli altri), termina dopo 30 s senza macchine. Serve QEMU ≥ 9.2 (`reconnect-ms`).
- NAT delle reti con NAT (`src/nat.rs`): libslirp caricata con `dlopen` (quella in `motore/lib`, altrimenti quella
  del sistema), un thread con `poll` + eventfd. Router .1, DNS .3, macchine dal .4; IPv6 `prefisso::1` e `::3`. Il
  DHCP è nostro (`rete_host::Dhcp`), su una porta a parte dello switch, perché quello di libslirp serve al massimo 16
  macchine: indirizzi in ordine, ricordati in `<configurazione>/dhcp/*.txt`. «Pubblica la rotta predefinita IPv6»
  spenta = durata del router azzerata negli annunci.
- Strumento Rete (`src/ui/strumento_rete.rs`, dati in `src/reti.rs`, tabella delle porte in `src/ui/inoltro.rs`,
  la stessa della scheda NAT): reti in `Bisarca.json` (`reti_nat`, `reti_solo_host`). Applica manda allo switch il
  messaggio di un byte `[1]`, lui rilegge la configurazione e risponde con i problemi (per esempio porta occupata).
  Gli indirizzi nuovi di una solo host valgono dalla prossima accensione della rete. Una macchina che usa una rete
  non in elenco parte con gli indirizzi predefiniti e un avviso (VirtualBox invece non parte).
- Bridge e solo host (`src/rete_host.rs`): `bisarca-rete` (`src/aiutante_rete.rs`, secondo eseguibile, solo
  libc) ha CAP_NET_ADMIN e CAP_NET_RAW, controlla l'utente in `/etc/bisarca/rete-utenti`, apre i descrittori,
  li passa con SCM_RIGHTS e termina. Bridge: socket AF_PACKET sulla scheda + TAP `bisarcabN` la cui entrata è
  deviata (tc mirred) sulla scheda, così anche il computer e le macchine si parlano; i pacchetti riuniti dal
  kernel (GRO/GSO) si ridividono. Wi-Fi: traduzione del MAC con tabella IP → macchina (IPv4, ARP, IPv6/ND) e
  DHCP in broadcast. Solo host: TAP `bisarcaN` 192.168.56.1/24 e DHCP (.100, macchine .101-.254),
  oppure gli indirizzi scelti a mano: per questi serve la versione 2 di `bisarca-rete` (la password si ridà solo in quel
  caso), che accetta soltanto reti private non già usate dal computer. Prove senza
  permessi: `BISARCA_RETE=<bisarca-rete>` in uno spazio `unshare -Urn`, `BISARCA_COME_WIFI=1` forza la traduzione.
- Test e motore: `cargo test` usa `target/terzi/motore`, lo stesso del pacchetto; `BISARCA_MOTORE=sistema` prova
  invece il QEMU del sistema. `tutte_le_impostazioni` va passato con entrambi, in sequenza (stesse porte VNC).
- Cifratura (`src/cifratura.rs`, finestre `ui/password.rs` e `ui/impostazioni/cifratura.rs`): conta
  l'intestazione del file (`crypt_method` = 2), non l'impostazione. Cifrare, decifrare e cambiare cifrario =
  `qemu-img convert` su `<disco>.cifratura-tmp`, fsync, poi sostituzione di tutti i dischi; cambio password =
  `qemu-img amend` (aggiunge la nuova, toglie la vecchia). Password verificata con `qemu-img map` (`info` non la
  controlla; `bench` di QEMU 7.0 non accetta `--object`). Password solo in file 0600 in `$XDG_RUNTIME_DIR`,
  cancellati appena QEMU risponde a QMP. Fuori dalla cartella della macchina l'originale in chiaro convertito resta
  (può essere di VirtualBox) e Bisarca lo dice. Cloni collegati: `prepara` estende il lavoro a tutta la
  famiglia (basi e differenziali delle macchine registrate). Ogni strato ha il suo LUKS e si converte da solo con
  `create -u` + `convert -n -B`, che conserva i blocchi azzerati; QEMU e qemu-img ricevono un segreto per strato
  (`backing.encrypt.key-secret`). Cambio password in due fasi: nuova ovunque, poi via la vecchia. Sposta riscrive il
  percorso della base nell'intestazione (`supporti::cambia_percorso_base`): `rebase -u` vorrebbe la password. Velocità misurata: circa 1,1 GiB/s in scrittura contro 1,8 in chiaro.
- Registrazione (`src/registrazione.rs`): processo a parte `bisarca --registra <run>/registra.json`, così
  sopravvive alla chiusura del gestore; legge schermo e audio da un secondo `-vnc unix:` locale, codifica
  con rav1e (AV1, serve `nasm` per compilarlo) e opus-rs, scrive il WebM. Le dimensioni del file si
  completano alla chiusura, ma il filmato resta leggibile anche se il computer si spegne prima. Solo i
  fotogrammi cambiati vengono codificati; 12 in più quando lo schermo si ferma, per la nitidezza.
  Errori in `Logs/Registrazione.log`. Prova: test `registrazione_reale` (serve una ISO).
  Provarla sempre con `--release`: senza ottimizzazioni rav1e impiega 3 secondi per fotogramma.
- Registrazione, più schermi e puntatore (punto 20, 27/12/2026):
  - un filmato per schermo (`…-screen0.webm`, `-screen1`…), scelti in `schermi_registrati` (solo il primo se non si tocca nulla, come
    VirtualBox). Ogni schermo oltre il primo ha il suo `-vnc …,display=video0,head=N` (QXL: `display=videoN,head=0`); per questo la
    scheda ha un `id`, ma solo con più schermi. Gli stati salvati senza `id` si riprendono.
  - il puntatore il VNC lo dà senza posizione: il registratore si registra come secondo ascoltatore dello schermo D-Bus e lo disegna
    da sé. QEMU accetta un solo collegamento D-Bus per volta, ma gli ascoltatori restano: il registratore si collega, si registra e
    lascia il canale; la finestra si ricollega. Il turno è il lock `schermo.turno`. Solo con QEMU 11.2 o successivo (provato con quello
    incluso): con versioni più vecchie il secondo ascoltatore non è stato verificato, quindi il filmato resta senza puntatore.
  - posizione: la VirtIO GPU dà l'angolo dell'immagine, la QXL la punta. VGA e Cirrus: il puntatore è già nell'immagine.
- Prove con QEMU vero: `cargo test -- --ignored` (`avvio_reale`, `tutte_le_impostazioni` = 38 varianti).
  Esito voce per voce in `VERIFICA-IMPOSTAZIONI.md`.

## Installazione non presidiata (0.3.1)
- `src/non_presidiata.rs`: file di risposta (Ubuntu user-data autoinstall + meta-data, Debian
  preseed.cfg, kickstart ks.cfg, Windows Autounattend.xml con lingua da `sources/lang.ini`), lingua,
  tastiera e fuso orario presi dal computer.
- Come arrivano all'ospite: Ubuntu = CD «CIDATA» + kernel/initrd della ISO avviati con
  `autoinstall ds=nocloud`; Debian = preseed.cfg in un cpio aggiunto in fondo all'initrd; Fedora/RHEL =
  CD «OEMDRV» + `inst.stage2/inst.ks`; Windows = CD con Autounattend.xml (un CD e non un disco USB:
  Windows non lo conta fra i dischi, quindi non può cancellarlo). I CD stanno su un controller AHCI
  aggiunto (`bisarcainst`).
- `src/iso9660.rs`: lettura dei file da ISO (Rock Ridge / Joliet) e scrittura di piccoli CD (ISO 9660 +
  Joliet) senza programmi esterni (serve anche su Windows). `src/cripta.rs`: SHA-512 crypt (`$6$`)
  verificato con OpenSSL.
- Fine dell'installazione: secondo socket QMP solo per gli eventi. Linux con `-no-reboot`: l'evento
  `SHUTDOWN:guest-reset` = installatore finito → `concludi` (cancella dati e password, toglie la ISO dal
  lettore, cancella `Unattended/`) e riavvio dal disco. Windows: al primo `RESET:guest-reset` (il file di
  risposta è già copiato sul disco). Windows con UEFI: barra spaziatrice via `send-key` nei primi 20 s
  per il «premi un tasto» del CD.
- Installazione interrotta (file `Unattended/avviata`): al nuovo avvio si chiede «Avvia senza ripetere» /
  «Ripeti l'installazione» (che cancella il disco).
- Secure Boot (Linux): il kernel avviato da QEMU non è firmato, quindi con Secure Boot si avvia la ISO
  col suo shim/grub firmati e si sostituisce il grub.cfg, come la ISO ausiliaria di VirtualBox (che
  ritocca `/isolinux/isolinux.cfg`, `/EFI/BOOT/grub.cfg`, `/boot/grub/grub.cfg`). `src/ritocco.rs`: la
  ISO non si copia, si crea un qcow2 che ha la ISO come base e contiene solo i file nuovi (in fondo
  all'immagine) e i record delle cartelle corretti (albero principale e Joliet); scritto con qemu-io.
  Debian: anche l'initrd col preseed va al posto dell'originale (l'initrd non è coperto dalla firma).
- Windows: `src/udf.rs` legge i file UDF (le ISO di Windows 10/11 li hanno solo lì): `sources/lang.ini`
  e l'XML di `sources/install.wim/esd` → la tendina «Edizione SO» con le edizioni della ISO, come
  VirtualBox. Edizione scelta = `/IMAGE/INDEX`; la chiave solo se data. Autounattend come il modello di
  VirtualBox (`win_nt6_unattended.xml`): 5 controlli di Windows 11 saltati (CPU, RAM, Secure Boot,
  spazio, TPM) anche nel sistema installato, primo accesso automatico, niente richiesta sulla rete.
- Allineato ai modelli di VirtualBox (`/usr/share/virtualbox/UnattendedTemplates`): Debian con
  `passwd/user-default-groups sudo`, Ubuntu con `apt: fallback: offline-install`.
- Ubuntu 26.04.1 (subiquity), trovato nel collaudo del 28/12/2026: l'installatore riapplica la rete, aspetta l'indirizzo ma non la
  rotta predefinita, e si crede senza rete («Skipping mirror check since network is not available»): archivi solo dal CD e
  `packages: qemu-guest-agent` che fallisce e ferma tutto. Rimedi: `early-commands` con una rotta su un'interfaccia `dummy`
  (metrica 19999: subiquity ignora quelle da 20000 in su) e componenti per l'ospite in `late-commands` con `|| true`.
  Prova: `riferimenti/strumenti/reale.sh NOME ISO Ubuntu_64 [BISARCA_EFI=1 BISARCA_SB=1 | BISARCA_SENZA_RETE=1]`.
- Lingua: dal computer (LC_ALL/LC_MESSAGES/LANG, poi le lingue di glib), es. it_IT → tastiera «it».
  Debian 13: servono anche layoutcode/modelcode/variantcode, altrimenti col desktop si ferma a chiedere
  la variante della tastiera (trovato nel collaudo).
- QEMU Guest Agent: canale `org.qemu.guest_agent.0` sempre presente (socket `qga.sock` nella cartella
  di esecuzione), `esecuzione::agente()`; l'installazione mette `qemu-guest-agent` nell'ospite.
- Fedora/RHEL: serve l'albero di installazione Anaconda (`.treeinfo`: ISO Server, Everything, DVD,
  Rocky, Alma, RHEL); anche VirtualBox riconosce queste ISO dal `.treeinfo`. Le Live non hanno
  l'installatore Anaconda con kickstart.
- Prove: test unitari dei file, `installazione_kernel_e_eventi` (kernel vero da una ISO Linux, evento
  di riavvio), prova a schermo con una finta ISO di Ubuntu, `ritocco` (ISO ritoccata riletta anche da
  isoinfo), `legge_un_disco_udf` (genisoimage -udf).
- Collaudo con ISO vere: `installazione_reale` (ignorato; `BISARCA_ISO_REALE`, `BISARCA_TIPO`,
  `BISARCA_EFI`, `BISARCA_SB`, `BISARCA_SCHERMATE`): installa, conclude, riavvia dal disco e interroga
  il sistema installato col Guest Agent (sistema, nome host, tastiera, lingua, fuso, gruppi).
  Debian 13.8 netinst: installato da solo con BIOS (9 min) e con UEFI + Secure Boot attivo (7 min,
  variabile SecureBoot = 1 nell'ospite); tastiera it, it_IT.UTF-8, Europe/Rome, utente nel gruppo sudo,
  GNOME avviato. Fedora 45 Server netinst: installato dalla procedura «Nuova» del gestore (BIOS),
  accesso con utente e password, it_IT.UTF-8, tastiera it, Europe/Rome, gruppo wheel; ISO tolta dal
  lettore a fine installazione.
- Trovato nel collaudo: con VMSVGA = `vmware-svga` lo schermo di Fedora 45 (kernel 7.3) restava fermo
  (vmwgfx caricato, nessun framebuffer); ora VMSVGA usa `virtio-vga`.

## Finestra Preferenze (dopo 0.3.1)

- `ui/preferenze.rs`: la finestra usa lo stesso telaio delle Impostazioni (`impostazioni::telaio` + `vai_a`:
  Base/Esperto, ricerca, elenco sezioni, pagina unica, Aiuto/Annulla/OK, Esc). Le scelte stanno in
  `Globale.preferenze` (`config::Preferenze`, `#[serde(default)]`) e la cartella in `Globale.cartella_macchine`;
  all'OK si rilegge `Bisarca.json` dal disco e si scrivono solo questi campi.
- `ui/scorciatoie.rs`: le due tabelle di Input generate dalla lettura AT-SPI del VirtualBox vero
  (`riferimenti/vbox72/70-preferenze-scorciatoie.txt`), stesso ordine e stessi valori predefiniti; tolte solo le
  voci Oracle. Ogni voce del gestore ha l'azione GTK di Bisarca corrispondente (vuota = funzione non ancora
  presente: la scelta resta salvata). `applica_scorciatoie` chiama `set_accels_for_action` all'avvio e dopo l'OK,
  così le scorciatoie di VirtualBox che prima mancavano (Ctrl+P Cloud, Ctrl+T Estensioni, Ctrl+D Supporti,
  Ctrl+H Rete, Ctrl+L Log) ora funzionano; F1 resta sempre sulla guida.
- Modifica: doppio clic (o Invio) sulla riga, poi la combinazione; Esc annulla, Backspace/Canc cancella. Nella
  tabella della macchina i tasti senza modificatori si intendono "Host+tasto"; il tasto Host si salva col nome GDK
  (`Control_R` = «Ctrl destro»). I conflitti si controllano solo fra le voci che agiscono nello stesso posto
  (le voci del gestore con un'azione, e la tabella della macchina): bloccano l'OK con «Rilevate impostazioni non
  valide», come VirtualBox.
- Ridimensionamento caratteri: `gtk-xft-dpi` delle impostazioni GTK rispetto al valore iniziale del sistema.
- «Libreria di autenticazione VRDP»: con QEMU il desktop remoto è VNC e l'autenticazione è la password VNC della
  sezione Schermo della VM; la libreria scelta viene salvata (da collegare a VNC+SASL quando servirà).

## Clona (dopo 0.3.1)

- `clonazione.rs` (senza GTK, con test): `prepara` costruisce il piano (nuova VM con UUID nuovo, stato Spenta, niente
  dati non presidiati, MAC secondo il criterio, `uuid_hardware` se si mantiene l'UUID), `esegui` lo esegue in un thread
  e `registra` aggiorna `Bisarca.json`. Nomi dei dischi come VirtualBox: «<clone>.<ext>», poi «<clone>-disk1.<ext>»…
- Clone completo «Stato corrente»: `qemu-img convert -p -O <formato d'origine>` (unisce le eventuali basi); «Tutto»
  e «Ramo corrente» (solo se la macchina ha istantanee, gruppo nascosto altrimenti): `prepara_albero` copia ogni strato
  dei dischi, le basi prima, e lo riappoggia alla copia della sua base; le istantanee del clone hanno UUID nuovi.
- Clone collegato: sull'origine nasce l'istantanea «Base collegata per X e Y», come in VirtualBox; da un'istantanea
  invece il clone si appoggia direttamente al suo disco e l'origine non cambia.
- Clone collegato = l'equivalente QEMU di quello di VirtualBox: per ogni disco si crea un differenziale QCOW2 per il
  clone (`<clone>/Snapshots/{uuid}.qcow2`) e uno per l'origine (`<origine>/Snapshots/{uuid}.qcow2`), entrambi con
  la stessa base; la base diventa sola lettura e nel registro «Immutabile». `config::elimina_vm` considera usate
  anche le basi (via `qemu-img info --backing-chain`) e cancella una base «Immutabile» solo quando non serve più.
- `Vm.uuid_hardware` (vuoto = uguale a `uuid`): è quello passato a QEMU con `-uuid`.

## Sposta (dopo 0.4.0)

- `spostamento.rs` (con test anche su dischi veri): `verifica` (macchina spenta/interrotta/salvata, destinazione esistente,
  non la stessa cartella né una sua sottocartella, `<dest>/<nome cartella>` libera), `sposta`:
  1. prima, finché le basi esistono, `qemu-img rebase -u` dei differenziali di TUTTE le macchine registrate la cui base
     sta nella cartella che si sposta (anche gli intermedi della catena); in caso di errore si torna indietro;
  2. `rename` della cartella, oppure (altro file system) copia con avanzamento + cancellazione a copia riuscita;
  3. percorsi aggiornati in ogni `.bvm` che puntava dentro la cartella, in `Globale.macchine` e `Globale.supporti`.
  I dischi fuori dalla cartella della macchina restano dove sono.
- Interfaccia: `Gestore::sposta` apre il selettore «Seleziona una cartella di destinazione per spostare la macchina
  virtuale selezionata» (testo di VirtualBox) e poi una finestrella con la barra di avanzamento.
- Verificato sul VirtualBox vero: in modalità **Base** (che in VirtualBox vale per tutto il programma) il gestore
  nasconde Clona, Sposta e la scheda Gestore file. Anche in Bisarca, vedi «Modalità Base/Esperto».
- Correzione: «Rimuovi...» nella tabella delle scorciatoie era collegata alla prima voce omonima (quella dei Supporti,
  Ctrl+Maiusc+R); ora è la terza, senza scorciatoia come in VirtualBox. Un test controlla che nessuna azione del
  gestore abbia scorciatoie con Maiusc.

## Modalità Base/Esperto (dopo 0.7.0)

- Una sola scelta per tutto il programma: `Globale.modalita` (`config::Modalita`: `NonScelta`, `Base`, `Esperto`; `Mancante`
  solo per i file delle versioni vecchie). `NonScelta` vale Base; chi aggiorna e ha già delle macchine parte in Esperto.
- `ui/modalita.rs`: `esperto()` e `imposta()`, che scrive subito su disco (anche se poi si preme Annulla) e avvisa il
  gestore. Il gestore sorveglia anche `Bisarca.json`, perché le finestre delle macchine sono altri processi.
- `menu::Vista` decide che cosa si vede. Rilevato sul VirtualBox 7.2 vero: in Base mancano gli strumenti Supporti e Rete,
  Clona e Sposta (menu Macchina e tasto destro) e la scheda Gestore file. Lo strumento Macchine c'è solo se c'è almeno una
  macchina. Le scorciatoie di ciò che è nascosto non fanno niente; se era aperto si torna alla Home o ai Dettagli.
- Home: finché non si sceglie, in basso il riquadro «Scegli la modalità!» con i due pulsanti.
- `ui/nuova_vm.rs`: in Base la procedura è a pagine (nome e SO, installazione non presidiata solo se richiesta, hardware con
  la dimensione del disco, riepilogo); i campi e la creazione sono gli stessi della versione Esperto. Disco sempre nuovo.
- Correzione: `util::apri_al_volo` per i menu creati al volo. Staccandoli alla chiusura, GTK 4.6 li credeva ancora sotto il
  puntatore e il programma cadeva (tasto destro su una macchina, Esc, cambio di strumento da tastiera). C'era già prima.
- Correzione: dalla seconda apertura le Preferenze non si chiudevano più con Esc, Annulla o la X, perché veniva ripresentata
  la finestra già distrutta. Ora `preferenze::APERTA` si svuota con «unrealize» (GTK 4.6 non manda «hide» né «destroy»).

## Icone dei menu e macchine inaccessibili (dopo 0.7.0)

- `ui/icone_menu.rs`: una tabella azione → icona. Chi crea un menu usa `voce`, `voce_con_valore` e `aggiungi_sottomenu`;
  dopo ogni `set_menu_model` va chiamata `vesti`, perché GTK 4 nasconde l'icona se la voce ha un testo. Per i menu al volo
  `vesti` va dopo `set_parent`: le voci nascono solo quando le loro azioni sono raggiungibili. Un sottomenu con tutte le voci
  spente è spento anche lui. Un test controlla che nel gestore ogni voce abbia la sua icona.
- I disegni sono nostri: `strumenti/genera-icone-menu.py` li scrive in `data/icons`.
- Stato `Inaccessibile` (solo in memoria): `Globale::macchine_da_mostrare` tiene in elenco anche le macchine il cui file manca
  o non si legge. Rilevato sul VirtualBox 7.2 vero: «Aggiorna» è attivo solo per loro, nella barra resta solo Aggiorna al posto
  di Impostazioni, Scarta e Avvia, le schede sono spente, Rimuovi toglie solo dall'elenco e non tocca i file.
- `util::sottolinea_link` disegna la sottolineatura: GTK 4.6 la toglie sempre ai link.
- Correzione: Host+Canc non faceva niente (chiave della scorciatoia sbagliata).

## Gruppi (dopo 0.4.1)

Comportamento rilevato sul VirtualBox 7.2 vero (VBoxManage modifyvm --groups + prove nel gestore):
- a ogni livello prima i gruppi, poi le macchine; un gruppo mai visto parte chiuso; contatori (sottogruppi,
  macchine) solo sul gruppo selezionato e su quelli che contengono la riga selezionata;
- gruppo selezionato: menu «Gruppo» (Nuova macchina, Apri macchina | Rinomina gruppo, Separa gruppo, Sposta nel
  gruppo | Avvia, Pausa, Reset, Ferma | Strumenti | Scarta, Aggiorna | Mostra nel gestore file, Crea scorciatoia |
  Ordina, Cerca), col tasto destro lo stesso senza «Strumenti»; il pulsante Impostazioni sparisce; i Dettagli
  mostrano Generale, Sistema e Anteprima di ogni macchina (con una sola macchina i Dettagli completi);
- «Sposta nel gruppo» di una macchina: Nuovo gruppo, Nessun gruppo (solo se è in un gruppo), poi gli altri gruppi
  col percorso; per un gruppo il sottomenu è vuoto (anche in VirtualBox);
- «Nuovo gruppo» crea SEMPRE «/Nuovo gruppo N» al primo livello (primo N libero), aperto, macchina selezionata;
- «Rinomina gruppo» si fa nell'intestazione; «Separa gruppo» porta tutto un livello più su.

Implementazione: `gruppi.rs` (logica pura, con test), `Globale.gruppi` (ordine + aperto/chiuso), `Vm.gruppo`
nel `.bvm`. Durante la rinomina le azioni della finestra sono sospese, altrimenti Ctrl+A apre «Apri macchina».

### Selezione multipla e trascinamento (dopo 0.7.0)

Rilevato trascinando nel VirtualBox 7.2.24 vero: rilascio in mezzo a un gruppo = dentro, in fondo, gruppo aperto; in mezzo
a una macchina = «Nuovo gruppo N» allo stesso livello con tutte e due (un gruppo lì non si può rilasciare); entro 10 pixel
dal bordo = prima o dopo, allo stesso livello; nello spazio vuoto = niente. La regola è `gruppi::trascina`, pura e con test.
- Con più righe: Impostazioni, Clona e Sposta spente; Rimuovi, Scarta, Avvia, Pausa... attive se almeno una macchina lo
  permette e agiscono solo su quelle (`bersagli()`). Con un gruppo fra le righe «Sposta nel gruppo» è vuoto.
- Differenze volute: VirtualBox trascina solo la riga afferrata, Bisarca tutte quelle selezionate; con gruppo + macchina
  VirtualBox fa sparire il menu «Macchina», Bisarca lo tiene.
- `voce_selezionata`, `selezionata` e `gruppo_selezionato` rispondono solo se la riga è una. La selezione da ripristinare è
  una lista (`da_selezionare`). Le macchine inaccessibili non si trascinano: il loro file non si può scrivere.
- Difetto noto di GTK 4.6 (c'era già): dopo aver chiuso un menu del tasto destro con Esc, il primo clic va perso.

## Ordina

Verificato su VirtualBox 7.2: con una macchina selezionata ordina il suo livello (gruppi e macchine, alfabetico),
con un gruppo il contenuto del gruppo; un solo livello, i sottogruppi restano come sono. In Bisarca l'ordine delle
macchine è quello di `Globale.macchine`, quello dei gruppi `Globale.gruppi` (`gruppi::ordina_al_posto`).
Correzione collegata: `ricarica()` ricorda la riga selezionata PRIMA di ricaricare le macchine.

## Cerca

Verificato su VirtualBox 7.2: barra sotto l'elenco (X, campo con contatore «n/m» a destra, precedente, successivo);
solo nomi di macchine (i gruppi no), maiuscole indifferenti, ordine di elenco; si seleziona la trovata aprendo il
suo gruppo; non trovate in grigio; nessun risultato = campo rosso «0/0»; Esc chiude e toglie il grigio.
`util::proteggi_campo`: finché un campo ha il fuoco toglie le scorciatoie Ctrl+A/C/V/X/Z/Y dell'applicazione e
poi le rimette (usato da Cerca, Rinomina gruppo e Nome nei Dettagli).

## Crea scorciatoia sul desktop

Verificato su VirtualBox 7.2 (Linux): scrive `<cartella Desktop XDG>/<nome>.desktop`, permessi 764, con
`Exec=/usr/lib/virtualbox/VirtualBoxVM --comment "<nome>" --startvm "{uuid}"`, nessun messaggio se va bene.
Bisarca (`src/scorciatoia.rs`): stesso file con il proprio eseguibile; icona salvata nella cartella utente
(funziona anche con la versione portatile); su Windows un `.lnk` creato con WScript.Shell da PowerShell.
`bisarca --startvm <uuid|{uuid}|nome>` (accetta e ignora `--comment`): l'applicazione è unica
(HANDLES_COMMAND_LINE), quindi con il gestore aperto la riga arriva a lui; altrimenti il gestore è costruito
ma non mostrato e `controlla_sessioni` chiude il programma quando non ci sono più macchine né finestre aperte.
Aprire Bisarca dal menu nel frattempo mostra quel gestore (non ne crea un secondo).

## Aiuto e guida

`docs/guida.html` (IT/EN, stesso stile del sito) è la guida: in linea su Pages e copiata nello zip da
`crea-pacchetto.sh` (i link interni al sito diventano assoluti). Aiuto → Contenuto/F1 apre `guida.html` accanto
all'eseguibile, poi `docs/guida.html` del progetto (eseguibile in target/), altrimenti la guida in linea.
Documentazione in linea, Sito web, Tracciamento bug (issues), Discussioni (GitHub Discussions) aprono il browser
con `gio::AppInfo::launch_default_for_uri`. Prova senza toccare il browser vero: mimeapps.list in una casa finta
con un «browser» che scrive l'indirizzo su file.

## USB (src/usb.rs)

Verificato su VirtualBox 7.2: «Dettagli filtro USB» ha Nome, ID venditore, ID prodotto, Revisione, Produttore,
Prodotto, Num. di serie, Porta, Remoto (Qualsiasi/Sì/No); sei pulsanti (aggiungi vuoto, da dispositivo, modifica,
rimuovi, su, giù). In Bisarca i dispositivi vengono da /sys/bus/usb/devices (hub esclusi); QEMU li prende con
`usb-host,hostbus=,hostaddr=,id=usbh-B-A`; `sincronizza_usb` (ogni secondo) allinea con QMP device_add/device_del
i dispositivi della macchina accesa ai filtri, e una volta per ogni macchina vista dal gestore. Permesso: QEMU
deve poter scrivere /dev/bus/usb/BBB/AAA; la regola `/etc/udev/rules.d/70-bisarca-vm-usb.rules`
(`TAG+="uaccess"`) installata con pkexec dal pulsante «Consenti l'accesso...» della pagina USB. Provato
(20/12/2026) con Alpine 3.25 e la webcam: presa all'avvio, presa a caldo dopo il permesso, restituita quando il
filtro si spegne e quando la macchina si spegne (driver uvcvideo di nuovo attivo).

## Controller di archiviazione

Verificato su VirtualBox 7.2 (20/12/2026): «Aggiungi controller» = AHCI (SATA), PIIX4 (IDE predefinito), PIIX3 (IDE),
ICH6 (IDE), LsiLogic (SCSI predefinito), BusLogic (SCSI), I82078 (Floppy), LsiLogic SAS (SAS), USB, NVMe (PCIe),
virtio-scsi; il controller nuovo prende il nome del modello (tranne Floppy e VirtIO); «Tipo» elenca prima i modelli
dello stesso bus poi tutti gli altri (floppy escluso; il floppy ha solo I82078); SAS ha «Numero porte» (8).
QEMU: SAS → `mptsas1068` (stesso chip) con `wwn=` su ogni disco (bug QEMU 1603693: senza WWN Linux non vede i
dischi; provato con Alpine: `/dev/sda` compare solo col WWN); LsiLogic e BusLogic → `lsi53c895a` (BusLogic non
esiste in QEMU: avviso all'avvio); IDE PIIX3/PIIX4/ICH6 → il controller IDE della macchina.

## Lettore ottico del computer

Supporto salvato come `host:/dev/sr0` (`vm::unita_host`); unità lette da /sys/block/sr* (vendor + model). Nome
come VirtualBox, che non lo traduce: «Host Drive MODELLO (sr0)» o «Host Drive '/dev/sr0'». QEMU:
`-drive file=/dev/sr0,driver=host_cdrom,media=cdrom,readonly=on`; con «Passthrough» su SCSI/SAS/virtio-scsi/USB
`scsi-block` senza readonly (comandi SCSI diretti, masterizzazione); su IDE/SATA QEMU non ha il passthrough
ATAPI: il lettore funziona e un avviso lo spiega. Unità assente all'avvio → lettore vuoto + avviso. Il PC di
sviluppo non ha un lettore: verificati solo argomenti e interfaccia.

## Lettori ottici USB e porte USB fisse (punto 24, 28/12/2026)

- `usb-storage` con `media=cdrom` nel `-drive` è già un lettore ottico, anche vuoto, e si collega a caldo come i dischi.
  Non passa i comandi al lettore vero: per il Passthrough `usb-bot` + `scsi-block`.
- Se le porte le sceglie QEMU dipendono dall'ordine di collegamento, e finite le 4 di `qemu-xhci` compare un hub: lo stato
  salvato dopo aver tolto un dispositivo non si riapriva («Unknown section .../usb-hub»). Valeva anche per i dischi USB.
  Ora la porta dipende solo dalle Impostazioni (`qemu::porta_disco_usb`): xHCI e OHCI con 15 porte, 1 tavoletta, 2-9 dischi,
  10-15 rete e dispositivi del computer. EHCI ne ha 6 fisse: i dischi vanno su un secondo EHCI, `usb2`, a 1d.3 (funzione libera
  dello stesso posto: le altre schede PCI non si spostano).
- `Accesa::porte_usb` accompagna lo stato: quelli salvati da versioni precedenti si riaprono con la disposizione vecchia.
- Il menu «Aggiungi collegamento» offre solo ciò che il controller accetta (VirtualBox rifiuta floppy su USB e ottici su NVMe).
- Prove dal vivo: `a_caldo_q35`, `a_caldo_piix`, `a_caldo_virtiofs` (USB 3.0, 2.0, 1.1).

## Interruttori della pagina Sistema (punto 26, 28/12/2026)

- I/O APIC spento = `-cpu …,-apic,-x2apic` (`qemu::senza_apic`): Linux dice «No local APIC present» e usa il PIC, anche con OVMF.
  Con ICH9 o più processori serve (`apic_necessaria`): stesso avviso di VirtualBox, e OK la riaccende.
  `Accesa::senza_apic`: gli stati salvati prima, fatti con l'APIC, si riaprono come sono nati.
- Senza APIC non ci sono MSI/MSI-X. `xhci_pci_vmstate_post_load` (QEMU 11.2, `hw/usb/hcd-xhci-pci.c`) chiama `msix_vector_unuse`
  anche allora e QEMU cadeva alla ripresa: corretto con `strumenti/patch/qemu-11.2.0-xhci.patch`. Con un QEMU senza la
  correzione e l'USB 3.0 l'APIC resta acceso (`motore::xhci_senza_apic`).
- Paginazione nidificata: `kvm_intel.ept` / `kvm_amd.npt` sono di sola lettura e valgono per tutte le macchine; nessun comando di KVM
  la cambia per una sola. Se il computer l'ha spenta, niente avviso.
- Uscita e ingresso audio sono indipendenti col comando `bisarca-audio`. Prova: `riferimenti/strumenti/suono.py`.
- `togli_dispositivo` aspetta anche la chiusura del file: spostando un disco di porta QEMU poteva averlo ancora aperto.

## Dischi SATA a caldo (punto 25, 28/12/2026)

- `strumenti/patch/qemu-11.2.0-sata.patch`: `ich9-ahci` diventa il gestore del collegamento a caldo delle sue porte e
  `ide-hd`/`ide-cd` si possono togliere (`ide_release_drive`: niente del disco vecchio resta per il successivo).
- L'ospite riceve PxSERR.DIAG.N e X, PxIS.PRCS e PCS, anche alla rimozione: per 10 s dopo il riconoscimento di un disco
  Linux ignora PRCS da solo. PxCMD.HPCP sulle porte vuote e sui dischi «Collegabile a caldo» (`bisarca-hotplug=on`).
- Rimozione improvvisa, come VirtualBox: le richieste in corso si annullano. Provata sotto carico, in pausa e con la macchina
  ferma per un errore di scrittura. Linux impiega circa 12 s a dichiarare perso un disco che stava usando.
- `bisarca-ports` (1-30, 6 se manca): prima un disco oltre la sesta porta non faceva partire la macchina. Il numero sta in
  `Accesa::porte_sata`, perché lo stato si riapre solo con lo stesso; 0 = stato vecchio o QEMU senza modifica, niente a caldo.
- Nelle Impostazioni il numero di porte cresce da solo quando si aggiunge un disco.
- PxIS.PCS e PxIS.PRCS rispecchiano PxSERR.DIAG.X e DIAG.N: Windows li spegne scrivendo solo PxSERR (Linux anche PxIS).
  Senza questo l'interrupt non finiva mai e Windows si bloccava al primo disco collegato (corretto il 28/12/2026).
- Dischi USB con numero di serie nostro: quello di QEMU contiene «:» e PowerShell non trova il disco.
- Windows vero: `esecuzione::test::installazione_di_windows` e poi `caldo::test::windows_vero`.
- Prove: `riferimenti/strumenti/sata.py` e `sata2.py` (solo QEMU), `caldo::test::a_caldo_*` (Bisarca).

## Salva lo stato e cartelle condivise

Provato il 20/12/2026: senza cartelle lo stato si salva e riprende (file in RAM conservato). Con virtio-9p
montato nell'ospite QEMU rifiuta («Migration is disabled when VirtFS export path ... is mounted»): Bisarca
riprende la macchina, smonta le cartelle 9p con l'agente ospite (guest-exec + guest-exec-status) e ritenta;
senza agente spiega cosa fare. Provato con l'agente: stato salvato con 2 cartelle montate, alla ripresa memoria intatta e cartelle rimontate (il «montatore» aspetta il socket dell'agente invece di arrendersi se QEMU non l'ha ancora creato). Con virtiofs (ospiti Windows) QEMU 7.0 rifiuta sempre (vhost-user-fs non
migrabile): messaggio chiaro, la macchina continua. Con il motore incluso (QEMU 11.2 + virtiofsd 1.15, che
trasferiscono lo stato di virtiofsd con VHOST_USER_PROTOCOL_F_DEVICE_STATE) funziona: provato il 20/12/2026 con
Alpine dichiarata Windows 10, stato da 154 MB, alla ripresa memoria intatta, cartella virtiofs ancora montata,
file creato sull'host durante il salvataggio visibile, scrittura dall'ospite.

## Motore incluso nel pacchetto (dalla 0.5.0)

Lo script finisce con un controllo: ogni `-device`/`-chardev` scritto in `src/qemu.rs` deve esserci nel QEMU
compilato (la 0.6.0 era uscita senza appunti e QXL).

`strumenti/costruisci-motore.sh` → `target/terzi/motore/` (bin, lib, share/qemu, share/OVMF, licenze,
VERSIONI.txt), copiato nello zip come `motore/`. Componenti: QEMU 11.2.0 (solo x86_64-softmmu, KVM, GTK, SDL,
slirp, libusb, usbredir, Linux AIO, io_uring, PulseAudio, ALSA, virtfs, vhost-user, seccomp, cap-ng, zstd, NUMA,
OpenGL, TPM; niente debug né documentazione), swtpm 0.10.2 + libtpms 0.10.3, virtiofsd 1.15.0,
spice-server 0.16.0 (scheda QXL) e spice-protocol 0.14.5 (appunti, `qemu-vdagent`), OVMF edk2
2026.11 dai pacchetti Debian (CODE/VARS 4M, secboot, VARS.ms). Download controllati con SHA-256 (e firma GPG di
QEMU, chiave CEACC9E1…F108B584 di Michael Roth). QEMU 11 vuole Python ≥ 3.12 per compilare: si usa
python-build-standalone 3.12.16 solo durante la compilazione. PipeWire nativo escluso (serve ≥ 0.3.60, Ubuntu
22.04 ha 0.3.48): audio via PulseAudio. Librerie: si copiano solo le dipendenze dirette (NEEDED) non presenti
su ogni desktop (dal 30/12 anche libXss, che Fedora non ha di partenza); restano del sistema glibc, GLib/GTK3, X11/Wayland, GL/gbm/drm, ALSA/PulseAudio, udev, PAM,
ncurses. rpath `$ORIGIN/../lib` con patchelf. Provato su Debian 12 e 13 pulite (container): mancano solo
librerie del desktop. `src/motore.rs`: cartella del motore ($BISARCA_MOTORE, `motore/` accanto
all'eseguibile, `../terzi/motore` in sviluppo); `programma()` per qemu-system-x86_64, qemu-img, qemu-io, swtpm;
OVMF e virtiofsd cercati prima lì.

Prestazioni dei dischi (misurate il 20/12/2026 con `qemu-img bench`, qcow2 da 1 GiB su NVMe, 2 giri):
io_uring batte threads del 25-30% in scrittura 4K casuale e del 25-35% in scrittura sequenziale 1M, e del 25%
in lettura con cache writeback; native (Linux AIO) più lento di threads. Bisarca aggiunge `aio=io_uring` ai
dischi quando `motore::io_uring()` (una prova con qemu-img all'avvio: alcune distribuzioni lo spengono con
kernel.io_uring_disabled) lo conferma; i lettori ottici restano come prima.

iothread (24/12/2026, mini Linux con un programma O_DIRECT, 4 giri): con cache writeback e un accesso alla volta
letture 4K da ~46.000 a ~81.000/s e scritture da ~34.000 a ~53.000/s; con 16 accessi insieme o senza cache nessuna
differenza netta. Ogni controller virtio-scsi ha quindi il suo iothread (salvataggio e ripresa dello stato provati).
Hugepages: quelle trasparenti sono già usate da QEMU (madvise), nulla da configurare.

## Limite CPU, multitocco, password VNC (24/12/2026)

- **Limite di esecuzione**: i cgroup non bastano (systemd 249 di Ubuntu 22.04 delega all'utente solo memory e
  pids). QEMU ha un limitatore interno per le migrazioni: `strumenti/patch/qemu-11.2.0-limite-cpu.patch` (in C,
  concordato con l'utente) lo rende comandabile con il comando QMP `bisarca-limite-cpu {percent}`.
  `esecuzione::applica_limite_cpu` lo invia all'avvio; `motore::limite_cpu()` riconosce il motore modificato dalla
  copia della patch in `licenze/modifiche-qemu/`. Misurato: 75→79%, 50→54%, 20→26%, 5→12% (il resto è il lavoro di
  QEMU), ancora attivo dopo pausa e Salva lo stato.
- **Multitocco**: `virtio-multitouch-pci` (QEMU ≥ 8.0) accanto alla tavoletta USB; Linux lo riconosce, Windows
  con vioinput e la sesta modifica in C (`qemu-11.2.0-multitocco.patch`). vioinput vuole ABS_X e ABS_Y e nessun tasto
  del mouse, altrimenti si presenta come mouse e poi rinuncia (errore 10). Trappola: `virtio_input_extend_config` di
  QEMU scarta il codice 0, che è proprio ABS_X: gli assi stanno nella configurazione statica. La finestra inoltra i
  tocchi (`ui/schermo.rs::dito`, D-Bus `MultiTouch.SendEvent`); l'annullamento va mandato come fine, altrimenti QEMU
  lascia il dito appoggiato. Non provato con uno schermo a tocco vero.
- **Password VNC**: `-object secret,file=` + `password-secret`; il file (0600) sta nella cartella di runtime, mai
  nella riga di comando o nel registro. VNC usa al massimo 8 caratteri. Metodo «Password» senza password: la
  macchina non parte e il messaggio dice dove scriverla.
- Difetto di QEMU: «quit» mentre il firmware parla con il TPM a volte non chiude (7 prove su 64 con QEMU di Mint);
  il gestore termina il processo dopo 10 s, controllando il PID (prima poteva chiudere la macchina appena riavviata).

## Cartelle condivise

virtio-9p (`-fsdev local,security_model=none[,readonly=on]` + `virtio-9p-pci,mount_tag=NOME`). Montaggio
automatico: `sincronizza_cartelle` avvia per ogni macchina accesa un «montatore» che ogni 15 s, se il QEMU Guest
Agent risponde, esegue con guest-exec uno script idempotente (`esecuzione::script_montaggio`: `mountpoint -q` ||
`mkdir -p` + `mount -t 9p -o trans=virtio,version=9p2000.L,msize=262144[,ro]`), nel punto scelto o in
`/media/sf_NOME` come VirtualBox. Provato (20/12/2026) con Alpine 3.25 + qemu-guest-agent: montaggio, scrittura
verso il computer, sola lettura rifiutata, rimontaggio dopo umount. Windows non ha 9p: virtiofs. Il virtiofsd in C
di QEMU 7.0 richiede root (provato: «setgroups() failed»); si usa quello in Rust (1.15.0, compilato da
`strumenti/prendi-virtiofsd.sh`, nel pacchetto in `motore/bin/`, licenze in `motore/licenze/`). Bisarca
lo cerca nel motore, accanto all'eseguibile, nel PATH, in /usr/libexec e /usr/lib/qemu, e lo riconosce dall'opzione
`--shared-dir`; uno per cartella (`--sandbox=none --cache=auto [--readonly]`), avviato prima di QEMU e chiuso
con la sessione. QEMU: `-object memory-backend-memfd,share=on` + `-machine memory-backend=mem`,
`-chardev socket` + `vhost-user-fs-pci,tag=NOME`. Solo per ospiti Windows (i Linux restano su 9p con il
montaggio automatico). Provato con Alpine dichiarata Windows 10: montaggio virtiofs, scrittura (file
dell'utente), sola lettura; con QEMU 7.0 la migrazione è bloccata da vhost-user-fs, quindi «Salva lo stato»
riprende la macchina e spiega il limite.

**Windows vero (29/12/2026)**: il servizio VirtioFsSvc monta una sola cartella, perciò `script_montaggio_windows`
registra «BisarcaVM» nel lanciatore di WinFsp e avvia un `virtiofs.exe -t NOME -m LETTERA` per cartella. Il lanciatore
mette da sé le virgolette agli argomenti. Dopo il primo montaggio il controllo ogni 15 s è solo `launchctl-x64 list`
(circa 80 ms). WinFsp (GPLv3, installatore ufficiale) sta in `motore/share/ospite/winfsp.msi`, va nel CD di risposta
e si installa al primo accesso. Prova: `caldo::test::windows_vero` (`BISARCA_SOLO_CARTELLE=1` per la sola parte cartelle).

## Finestra della macchina e trascinamento (26/12/2026)
- Processo separato `bisarca --finestra <file.bvm>` (uno per macchina): se si chiude il gestore resta viva
  e scrive lei lo stato finale. `BISARCA_FINESTRA=qemu` torna alla finestra di QEMU.
- QEMU parte con `-display dbus,p2p=yes`; canale passato via QMP (`getfd` + `add_client`), `src/schermo_dbus.rs`.
- `UpdateMap` arriva anche se il rettangolo è identico (VMSVGA in modo testo: 35 al secondo): `Immagine::uguale` lo confronta con i pixel
  già mostrati e si ferma alla prima differenza. Solo formati a 32 bit; gli altri e le immagini 3D si ridisegnano sempre.
  `BISARCA_FOTOGRAMMI=1` scrive i fotogrammi al secondo in `Finestra.log`.
  Con gio, sulle connessioni p2p usare `DBusProxy`: `subscribe_to_signal` va in panico (mittente nullo).
- `src/ui/schermo.rs` (disegno, tastiera, mouse), `src/ui/macchina.rs` (finestra), `src/puntatore_x11.rs`
  (mouse relativo), `src/egl.rs` (3D: dmabuf riletto con EGL; `y0_top` = immagine da capovolgere).
- Lo schermo sta in un `Viewport` con `scroll_to_focus(false)`, altrimenti la vista salta a ogni menu chiuso.
- Trascinamento: `src/trascina.rs` (agente, copie), `src/ui/uscita_file.rs` (file copiati solo quando chi
  li riceve li chiede), `ospite/bisarca-ospite.rs` (aiutante XDND statico, compilato e incorporato da
  `build.rs`, copiato in `/var/lib/bisarca` dell'ospite). I nomi che arrivano dall'ospite sono controllati:
  niente percorsi fuori dalla cartella di arrivo (`~/.cache/bisarca/trascinati`, pulita dopo un giorno).
- Windows: l'agente è un servizio e non vede lo schermo. `ospite/trascina.ps1` gira nella sessione dell'utente (attività
  pianificata `BisarcaTrascina`, `conhost --headless`), tenuto acceso dalla finestra se il trascinamento è abilitato; si parlano
  con file in `C:\ProgramData\Bisarca\t-<versione>`. `lista`: una finestra quasi trasparente va sotto il puntatore e riceve il
  `DragEnter`. `posa`: OLE vuole un tasto davvero premuto, quindi lo script clicca sulla propria finestra e un altro filo muove e
  rilascia; risponde prima di rilasciare, perché chi riceve può fermarsi a chiedere se sostituire. In PowerShell `$s` e `$S` sono la stessa variabile.
- Il driver seriale di Windows (vioser) perde le risposte da 1 MB in su: pezzi da 256 KB, uscite lunghe di PowerShell lette da un file
  (`gestore_file::powershell`), e copie che riprendono dal punto esatto se una risposta si perde (`Agente::nel_file`).
- Prova completa con Windows vero: `caldo::test::windows_funzioni` (`BISARCA_BVM`, con l'accesso automatico attivo).
- Prova del canale senza macchina: `cargo test -- --ignored agente_vero`.

## Appunti condivisi (26/12/2026)
- `src/appunti.rs`: protocollo di spice-vdagent in Rust e processo `bisarca --appunti <cartella>` (uno per macchina)
  che tiene sempre aperto il socket del canale: senza nessuno collegato l'agente nell'ospite girerebbe a vuoto.
  Il canale di QEMU (`qemu-vdagent`) porta solo testo: resta per la finestra di QEMU.
- `src/ui/appunti.rs`: collega gli appunti di GTK; i contenuti si copiano solo quando si incolla.
  Windows manda «lascio» e «prendo» a ogni copia: il rilascio si ritarda di 300 ms, perché con X11 due passaggi nello stesso
  millesimo lasciano GTK 4.6 convinto di non avere più gli appunti, e chi incolla non riceve risposta.
- Il canale c'è sempre, anche con gli appunti disabilitati, così la direzione si cambia a macchina accesa.
- L'agente vero manda ogni messaggio in un blocco unico, anche di MB (il limite di 2048 byte vale solo verso l'ospite).
- «Mostra» su una finestra già aperta: `puntatore_x11::porta_davanti` (`present()` non basta da un altro processo).
- Avvisi nascondibili (`src/avvisi.rs`, finestre in `src/ui/avvisi.rs`): i nomi (`confirmResetMachine`,
  `confirmGoingFullscreen`, `remindAboutMouseIntegration`…) sono quelli di VirtualBox e stanno in
  `avvisi-nascosti.txt`, fuori da `Bisarca.json` perché gestore e finestre sono processi diversi. `conferma()` =
  domanda (nascosta: risponde sì; Invio vale Annulla dove si perdono dati), `promemoria()` = riquadro nell'angolo della
  finestra della macchina, `all_avvio()` = avvisi all'accensione, uno per uno, `conferma_chiusura()` = modifiche non salvate.
- Il pulsante Aiuto usa `finestra::apri_guida(finestra, argomento)`: l'argomento è l'`id` di un `<h2>` di
  `docs/guida.html` (il test `argomenti_della_guida` controlla che esista). Una finestra nuova con Aiuto va aggiunta lì.
- Controlla aggiornamenti (`src/aggiornamenti.rs`, finestre in `src/ui/aggiornamenti.rs`): legge le release da
  `api.github.com` con GIO (`SocketClient` + TLS del sistema, modulo `glib-networking`; proxy del sistema, diretto o
  manuale). Canali come VirtualBox: stesso primo numero, tutte le finali, anche le preliminari. Propone solo indirizzi
  del progetto e non scarica né installa. Periodico: spento finché l'utente non lo attiva, 3 s dopo l'avvio e poi ogni
  ora se è scaduta la frequenza (`ultimo_controllo` in `Bisarca.json`). Prove: `BISARCA_AGGIORNAMENTI=<URL>`.
- Per avviare sé stesso Bisarca usa `motore::bisarca()`, che regge un aggiornamento a programma aperto.
- Stati salvati: in coda al file c'è una marca (QEMU non la legge). Senza marca lo stato è della 0.7.0 o
  precedente e si riapre con i dispositivi che aveva allora.

## Modalità promiscua (26/12/2026)
- `src/rete.rs`: ogni scheda ha un socket suo, `<rete>-<mac>-<0|1|2>.sock` (0 Nega, 1 Permetti MV, 2 Permetti tutto).
  `assicura` lo chiede allo switch con un messaggio di 7 byte sul socket della rete, che risponde con lo stesso. Uno
  switch nuovo riapre i socket trovati, così le macchine accese si ricollegano. Il MAC di una scheda è quello delle
  Impostazioni e non si impara: chi finge di essere un'altra macchina non ne riceve i pacchetti.
- «Permetti MV» esclude ciò che entra dalle porte esterne (computer, rete vera); il NAT conta come una macchina.
  In bridge il traffico del computer entra nello switch solo se c'è una scheda «Permetti tutto». `bisarca-rete` non cambia.
- MAC: fino alla 0.7.0 le quattro schede nuove avevano lo stesso (`vec![x; 4]`); `Vm::separa_mac` corregge al caricamento.

## Installatore e scelta di QEMU (26/12/2026)
- `pacchetto/installa.sh`: QEMU incluso, del sistema o da scaricare; componenti a scelta. La scelta «sistema» è il file
  `usa-qemu-del-sistema` accanto a `bisarca`, letto da `motore::cartella()`.
- Librerie mancanti: `ldd`; in apt il pacchetto viene da `motore/LIBRERIE.txt` (creato da `crea-pacchetto.sh`) e, se
  non c'è, si prova il nome con «t64»; dnf e zypper cercano da soli `libX.so.N()(64bit)`.
- Provato: Mint vero (scelte 1 e 2) e installazione vera in un contenitore Debian 13 nudo: incluso 196 pacchetti,
  122.742.260 byte; sistema 405 in tutto, 285.776.256 byte; macchina avviata nella finestra di Bisarca con QEMU 11.2 e
  con il 10.0.13 di Debian (senza KVM). Da provare Fedora, Arch, openSUSE (punto 34) e i loro percorsi OVMF.
- Prove grafiche da un contenitore: Xephyr con `-extension MIT-SHM` e `GSK_RENDERER=cairo`, altrimenti nero o chiusura.
- Audio (`motore::audio`): da QEMU 9 circa una macchina con `-audiodev pa` non parte se manca il server audio. Prima
  dell'avvio si prova il backend con `-machine none`: PulseAudio, poi il suo canale, poi ALSA, infine «none» con avviso.

## Gestore file (26/12/2026)
- `ospite/file.rs`: le operazioni (elenco, copia, sposta, elimina...), solo libreria standard. Lo stesso file è un
  modulo di Bisarca (riquadro del computer) e dell'aiutante (`bisarca-ospite file UTENTE COMANDO URI...`).
- `src/gestore_file.rs`: `Lato::{Computer, Ospite}`; negli ospiti Windows PowerShell (scritto, mai provato: punto 28).
- `src/ui/gestore_file.rs`: i due riquadri, usati nella scheda del gestore e nella finestra della macchina.
- L'agente gira come root, l'aiutante passa all'utente scelto (uid, gid, gruppi) prima di toccare i file. Senza nome
  si usa chi ha la sessione grafica. La password di VirtualBox non c'è: chi comanda la macchina dal computer ne ha già
  il pieno controllo. In Windows si lavora come SYSTEM e il nome scritto non viene usato.
- I file verso la macchina passano da `/var/lib/bisarca/<numero>` e poi si spostano al loro posto; i resti di copie
  interrotte si puliscono dopo un giorno.
- L'agente accetta un collegamento alla volta: turno con `flock` su `qga.turno`, ceduto ogni 300 ms nei lavori lunghi
  (`Agente::cedi`), così si naviga durante una copia. Prima di `guest-sync` va mandato 0xFF, o un comando lasciato a
  metà da un altro programma blocca il collegamento dopo.
- GTK: `MessageDialog::close()` dentro `response` emette una seconda risposta: prendere l'azione prima di chiudere.
- Fra i due lati i collegamenti a cartelle non si copiano (potrebbero girare in tondo); quelli a file diventano file.

## Impostazioni a macchina accesa (27/12/2026)
- `src/caldo.rs`: `Accesso` (Pieno, Accesa, Salvata), `fondi` (copia nel file solo le modifiche permesse),
  `applica` (le porta a QEMU, bloccante). Le finestre usano `impostazioni::applica_subito`.
- Rete: ogni scheda (`sch{i}`) sta su un hub con `net{i}` (porta `hub{i}`). Cambiando il netdev diretto la scheda
  resterebbe staccata. «stream» e «dgram» si aggiungono col comando JSON: il monitor non capisce `addr.path`.
- Monitor (HMP): le virgolette valgono solo intorno a tutto l'argomento; ogni risposta che non sia vuota,
  «OK» o «… removed» è un errore.
- Cartelle a caldo: QEMU non sa aggiungere un fsdev, quindi all'avvio ce ne sono 8 (`caldo{k}`, più `ro`) che
  puntano ai collegamenti `<run>/posti/{k}`; sul q35 anche 8 porte PCIe. In Windows virtiofs, che vuole la
  memoria condivisa fin dall'avvio.
- `accesa.json` (cartella run): quello che QEMU ha adesso. Con lo stato salvato diventa `<macchina>.stato.json`;
  se manca, lo stato è di una versione precedente e si riapre senza posti.
- Schermo remoto (`src/remoto.rs`, `bisarca --remoto`): QEMU apre sempre due VNC su socket locali, senza e con
  password, e il processo ne porta uno sulla rete. Finisce quando `remoto.json` cambia o la macchina si spegne.
- Audio: `strumenti/patch/qemu-11.2.0-audio.patch`, comando `bisarca-audio {audiodev, output, input}`. La scheda è
  sempre completa (`hda-duplex`) e si spegne quel che non serve; `Accesa::audio_vivo` = false per gli stati vecchi.
  Le regole di QEMU (`AGENTS.md`) vietano di mandare al progetto codice o testi scritti da un'IA senza revisione umana:
  le nostre modifiche restano in Bisarca.
- Linux di prova: `riferimenti/strumenti/mini-linux.sh <alpine.iso> <cartella>`.
- Gestore e finestra della macchina seguono la data del file `.bvm` (`caldo::file_cambiato`).
- Prova: `BISARCA_LINUX_PROVA=<iso> cargo test -- --ignored a_caldo` (i requisiti della ISO sono scritti nel test).

## Istantanee (dopo la 0.7.0)

- `src/istantanee.rs` (senza interfaccia) e `src/ui/istantanee.rs` (scheda, domande, barra di avanzamento).
- Le istantanee interne di QCOW2 (`savevm`) sono in fila, vogliono tutti i dischi QCOW2 e fermano la macchina: non si
  usano. Come VirtualBox, i dischi dell'istantanea restano fermi e la macchina scrive su differenziali
  `Snapshots/{uuid}.qcow2`; ogni nodo dell'albero contiene la `Vm` di allora. Accanto: `{uuid}.stato` (memoria),
  `.stato.json`, `.nvram`, `.tpm`, `.png`.
- A macchina accesa: si preparano i differenziali (`blockdev-create`, `blockdev-add`), si salva la memoria con `migrate`
  e `pause-before-switchover`; al «pre-switchover» la macchina è ferma, si copiano NVRAM e TPM e una `transaction`
  sposta tutti i dischi insieme, poi si riparte. Se la memoria non converge in 20 secondi la macchina si ferma.
  Se qualcosa non riesce si torna indietro con un `block-commit`.
- Eliminare: il differenziale che dipende dal disco dell'istantanea si fonde nel disco (`qemu-img commit` o
  `block-commit`). Il segno `interrotta` impedisce di ripristinare un'istantanea fusa a metà; l'eliminazione si può rifare.
- Il file `.bvm` si scrive solo a lavoro finito; un `flock` sulla cartella evita due operazioni insieme.
- `proteggi_dischi` prima dell'avvio: un disco fermo ricollegato a mano riceve un differenziale.
- Prove: `cargo test istantanee`; con una macchina vera `BISARCA_LINUX_PROVA=<iso> cargo test -- --ignored istantanea_viva`.

## Domande dell'utente annotate (15/12/2026)
- **Nome in inglese:** resta "Bisarca VM" come nome proprio; spiegazione "Italian for car carrier".
- **Multilingua:** già predisposto (`tr()` ovunque, campo `lingua`); cataloghi .po in tappa 4, con
  possibilità di anticipare l'inglese prima della prima versione pubblica.
- **Installabile e portatile:** entrambi. Windows: installatore con QEMU + ZIP portatile; Linux: .deb
  + AppImage. Modalità portatile: file `portable` accanto all'eseguibile → dati nella sua cartella con
  percorsi relativi (da fare in tappa 3). Limiti: Hyper-V/WHPX, driver TAP, /dev/kvm, USB e bridge
  richiedono permessi una tantum.
- **QEMU nei pacchetti:** sì. Installatore e ZIP Windows contengono QEMU (stima 100–150 MB compressi,
  da verificare); l'AppImage lo incorpora; il .deb lo richiede come dipendenza (qemu-system-x86,
  qemu-utils, ovmf, swtpm). Con QEMU vanno distribuite le licenze GPL-2 e l'indicazione dei sorgenti
  (tappa 3).
- **Guida:** sì. Pulsanti «Aiuto» di ogni finestra e tasto F1 aprono la pagina del manuale relativa
  (HTML offline, italiano e inglese, nel browser). Le pagine si scrivono man mano che le finestre sono
  complete, a partire da quando l'avvio delle VM funziona (cioè da ora).

## Strumento Supporti (punto 16, 27/12/2026)
- `src/media.rs`: elenco, copia, sposta, rilascia, rimuovi, tipi, ingrandimento, floppy FAT12. `src/iso_crea.rs`: ISO 9660 + Joliet.
  `src/ui/strumento_supporti.rs` (strumento, procedure, selettore) e `src/ui/generatore_iso.rs`.
- Il tipo sta nel registro (`Supporto.tipo`) e vale al momento dell'accensione: `istantanee::proteggi_dischi` crea il differenziale di
  Invariabile e Collegamento multiplo; quello di un Invariabile si rifà vuoto ogni volta (dall'ultima istantanea, se c'è).
- Writethrough e Condivisibile restano fuori dalle istantanee; con uno di loro non si crea un'istantanea a macchina accesa o salvata.
- `qemu-img` non ingrandisce VDI, VHD e VMDK: si copia in un file nuovo più grande e si sostituisce solo a copia riuscita.
- Un VHD a dimensione fissa ha la firma solo in fondo: QEMU lo scambiava per RAW (`supporti::vhd_fisso`).

## Scheda Registri (punto 17, 27/12/2026)
- `src/registri.rs` (rotazione, lettura, filtro, ricerca, eventi in chiaro) e `src/ui/registri.rs` (scheda e finestra sganciata).
- In `Logs/`: `Bisarca.log` (computer, macchina, riga di comando, messaggi di QEMU con l'ora), `Eventi.log`, `Finestra.log`; a ogni avvio
  diventano `.1`, `.2`, `.3`. `Eventi.log` lo scrive QEMU stesso (`-chardev file` con `input-path` + oggetto `monitor-qmp`), quindi
  continua a gestore chiuso: solo col motore 11.2 o successivo e non su Windows.
- Oltre 8 MB si mostra la parte finale; «Salva» copia il file intero (gli eventi in chiaro).
- GTK 4.6: `FontChooser::set_filter_func` fa cadere il programma quando la finestra si chiude: non usarlo. La fascia che trascina un
  `Paned` copre 14 pixel del contenuto: ristretta in `style.css`.

## Utilizzo delle risorse (punto 18, 27/12/2026)
- `src/risorse.rs` (letture) e `src/ui/risorse.rs` (grafici, scheda, strumento, «Informazioni di sessione»). Una lettura al secondo, fuori dal
  thread grafico e solo se la scheda o lo strumento sono visibili; dopo 4 secondi senza nessuno che guarda i grafici ricominciano.
- Processore: `/proc/<pid>/stat` del processo QEMU (`guest_time`, il resto è VMM), su tutti i processori virtuali. Senza KVM tutto è «guest».
- RAM: `virtio-balloon-pci,id=memoria`, sempre presente e **ultimo dispositivo** della riga di comando: gli altri non cambiano posto e gli
  stati salvati prima si riprendono (provato su pc e q35). Disco: `query-blockstats`. Uscite VM: `query-stats` (kvm).
- Rete: QEMU non conta i byte: `strumenti/patch/qemu-11.2.0-rete.patch` (in C, concordato con l'utente) li somma in
  `qemu_deliver_packet_iov`, da cui passa ogni pacchetto, e li dà col comando `bisarca-rete`. vhost lo salterebbe: Bisarca non lo usa.
  Con un altro QEMU li dà `guest-network-get-interfaces` dell'agente, chiesto a parte e ogni 10 secondi se non risponde.
- VirtualBox chiama «Chiusure MV» le VM exit: qui «Uscite VM».
- La linguetta accesa delle schede dipende dallo stato dell'azione `win.scheda`: `mostra_scheda` lo aggiorna.

## Strumenti Estensioni e Cloud (punto 19, 27/12/2026)
- `src/componenti.rs` rileva i componenti (fuori dal thread grafico, perché avvia dei programmi); `src/ui/strumento_estensioni.rs` li mostra con
  le colonne di VirtualBox (Attivo, Nome, Versione) e, sotto, a che cosa servono, da dove vengono e come avere quelli che mancano.
- «Installa» agisce solo sui due permessi che Bisarca sa concedere (USB e rete); per i programmi c'è il comando del sistema da copiare.
- Cloud: solo una spiegazione, senza pulsanti né menu. In QEMU non c'è un equivalente di Oracle Cloud.

## Importazione / esportazione (tappa 3, confermata con l'utente il 15/12/2026)
- Importa .ova/.ovf (VirtualBox, VMware...) con la stessa procedura guidata di VirtualBox: **fatta** (punto 21, 28/12/2026).
  - `src/xml.rs` (lettore XML, senza DTD), `src/vbox.rs` (elemento `Machine` di VirtualBox → `Vm`, da riusare per i .vbox),
    `src/ovf.rs` (tar, OVF 0.9/1.0/2.0, manifesto SHA1/256/384/512, piani e importazione), `src/ui/importa.rs` (procedura Base ed Esperto).
  - Con un OVF di VirtualBox le impostazioni vengono da `vbox:Machine`; negli altri dagli elementi CIM e dal tipo di sistema
    (tabella dei codici CIM ricavata da VirtualBox stesso).
  - I dischi nell'OVA si convertono sul posto: `qemu-img convert` con `json:` e `offset`/`size` nel file. Nessuna copia temporanea.
  - Sicurezza: nomi che escono dalla cartella, dischi con basi o file esterni e DTD sono rifiutati; cartelle condivise, porte seriali,
    desktop remoto e filtri USB attivi non si importano (avviso). In caso di errore o annullamento la cartella creata si cancella.
  - Diverso da VirtualBox: la casella dice QCOW2 al posto di VDI; il sistema si sceglie con tre tendine; una scheda in bridge
    su un'interfaccia che qui non c'è passa alla prima disponibile. Non fatto: verifica della firma (.cert), dischi differenziali (parentRef).
  - VirtualBox non esporta le variabili UEFI né il TPM: non c'è nulla da importare.
  - Prova: `BISARCA_OVA=<file> [BISARCA_OVA_GREZZO=<raw>] cargo test -- --ignored --nocapture ova_vera`.
- Importazione diretta delle VM VirtualBox esistenti: **fatta** (punto 22, 28/12/2026). Stessa procedura, seconda origine o file .vbox.
  - `src/vbox_file.rs`: registro di VirtualBox (`VBOX_USER_HOME`, `~/.config/VirtualBox`), dischi con le basi, istantanee, NVRAM, TPM.
    Produce la stessa `Applicazione` di un OVF, con `Disco::percorso` e `Disco::padre`. Non scrive mai nella cartella di VirtualBox.
  - `src/strati.rs`: differenziali VDI, VMDK e VHD → QCOW2 con base. QEMU rifiuta i primi e gli ultimi; i VMDK li apre ma come dischi a sé
    (VirtualBox scrive `parentCID=ffffffff` e indica la base solo in `ddb.uuid.parent`), quindi darebbe zeri al posto dei dati.
  - L'impronta di modifica della base (`uuidParentModify`) non si controlla: con le istantanee dal vivo VirtualBox stesso la lascia diversa.
  - `.nvram` è un tar: `efi/nvram` (volume edk2 uguale a OVMF_VARS_4M) e `TpmEmuTpms/permall` (stato di libtpms: a swtpm serve un'intestazione di 16 byte).
  - UUID hardware: VirtualBox dichiara SMBIOS 2.5, QEMU una versione più nuova. Windows legge i byte grezzi, Linux li interpreta: la regola è
    opposta per i due (`uuid_hardware`). Misurato con Linux; per Windows è ricavato dal formato, da provare.
  - Macchine registrate nel VirtualBox di questo computer: tengono cartelle condivise e collegamenti. Le altre come gli OVA, con i dischi obbligati
    a stare nella loro cartella.
  - Rifiutati con un messaggio: macchina accesa (`/proc`), cifrata, dischi mancanti. Avvisi: stato salvato, istantanee con memoria, immagini assenti.
  - Prova: `BISARCA_VBOX=<file.vbox> [BISARCA_VBOX_RIF=<cartella con i .raw>] cargo test -- --ignored --nocapture vbox_vera`.
- Esporta .ova/.ovf: **fatta** (punto 23, 28/12/2026). `src/esporta.rs` (motore) e `src/ui/esporta.rs` (procedura).
  - La descrizione ricalca quella di VirtualBox 7.2 nelle tre versioni, con l'elemento `vbox:Machine` completo. I modelli che VirtualBox
    non ha (VirtIO GPU, QXL, Cirrus, e1000e, RTL8139) diventano il più vicino e restano annotati in `ExtraData` («Bisarca/...») per il ritorno.
  - Dischi: si crea un VMDK streamOptimized vuoto, si copia nell'archivio e `qemu-img convert -n --target-is-zero` lo riempie lì
    (`driver=raw,offset=N`); poi si scrive la misura nell'intestazione tar. Nessuna copia provvisoria. Tutto nasce in una cartella
    nascosta accanto alla destinazione e si rinomina alla fine.
  - In una cartella non si sovrascrive mai un disco che c'è già: potrebbe essere quello di una macchina.
  - VirtualBox 7.2.24 non reimporta SCSI e SAS insieme (nemmeno esportati da lui) e non esporta i dischi USB: passano al SATA, dopo
    l'ultimo disco, perché il suo BIOS avvia solo il primo.
  - Fuori dal pacchetto: istantanee, UEFI, TPM (come VirtualBox), cartelle condivise e percorsi delle seriali (dati di questo computer).
  - Un file .vbox senza `type` nella scheda di rete vuol dire Am79C973: corretto anche nell'importazione.
  - VirtualBox si blocca spegnendo una macchina con una scheda virtio «Non connesso»: succede anche con quelle create da lui.
  - Prova: `BISARCA_BVM=<file.bvm> BISARCA_FUORI=<file.ova> [BISARCA_OVF=0.9|2.0] cargo test -- --ignored --nocapture esporta_vera`.

## Ambiente di sviluppo
- Rust 1.98.1, GTK 4.6.9 (`libgtk-4-dev`), QEMU 7.0 di sistema (usato solo se manca il motore), quickemu/quickget in /usr/local/bin.
- VirtualBox 7.2.24 installato come riferimento (copia di sicurezza della 6.1: `~/VirtualBox-backup-6.1-2026-12-15`).
- Per nuove schermate: Xephyr `:5` + VirtualBox con `VBOX_USER_HOME` isolato (MAI la configurazione reale)
  e `QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1`; pilotaggio XTest + AT-SPI.

## PAE/NX (30/12/2026)
VirtualBox scrive `PAE enabled="false"` anche per i sistemi a 64 bit, dove però NX resta sempre attivo. Senza NX il firmware UEFI si blocca
prima di mostrare qualcosa: `-nx` si passa solo a 32 bit con BIOS. Prova: `vbox_file::test::windows_da_virtualbox`.

## Prova su Fedora Workstation 45 e Anteprima (30/12/2026)
- Zip provato nel sistema live (GNOME su Wayland, SELinux attivo): mancava solo `libXss` (la chiede SDL), ora inclusa; QEMU compilato senza curses,
  che dava avvisi di versione. Provati: installatore, gestore, procedura Nuova, finestra, tastiera, schermo intero, stato salvato, rete solo host
  (programma di rete installato con pkexec), QEMU 11.1.2 di Fedora. Fedora, Arch e openSUSE danno lo schermo D-Bus in `qemu-ui-dbus`: l'installatore lo propone.
- Anteprima dal vivo (`src/ui/anteprima.rs`): `screendump` rimpicciolito; con il 3D QEMU risponde «no surface» e la dà la finestra della macchina.
  Con lo stato salvato resta `<nome>.stato.png`, mai per le macchine cifrate.
- La casella dell'installazione non presidiata si attiva solo se la ISO è riconosciuta.

## Installatore su Fedora, Arch e openSUSE (30/12/2026)
- Il QEMU di queste distribuzioni è diviso in pacchetti: `installa.sh` propone `qemu-ui-dbus` (finestra di Bisarca) e, dove manca, l'audio
  (`qemu-audio-pa`, `qemu-audio-alsa`; openSUSE non li installa da sé).
- Il firmware UEFI è sempre quello di `motore/share/OVMF`, anche col QEMU del sistema: Arch non ha le variabili con le chiavi di Secure Boot
  e Bisarca lo spegneva con un avviso. Provato: una ISO non firmata viene rifiutata.
- pacman: se manca l'elenco si scarica (`-Sy`); se i pacchetti non si trovano più si propone `-Syu`.
- La voce del menu si chiama `io.github.redrider21.BisarcaVM.desktop`, come l'identificativo del programma: senza, su Wayland le finestre hanno
  l'icona generica. L'installatore toglie la vecchia `bisarca-vm.desktop`.
- Con GTK 4.24 su Xephyr collegato via rete qualche finestra resta nera all'apertura: succede anche a un programma GTK minimo, non è di Bisarca.

## Bisarca per Windows: verifica (30/12/2026, letta nei sorgenti di QEMU 11.2, niente ancora compilato)
- **C'è**: accelerazione WHPX, schermo D-Bus (con `get-win32-socket` + `add_client`: quindi la nostra finestra), USB con libusb, audio dsound.
  Le sei modifiche di Bisarca non toccano codice di KVM; quella dell'audio riguarda in parte PulseAudio.
- **QEMU lo esclude su Windows** (`meson.build`, `whpx-all.c`), da scrivere noi: TPM (l'emulatore passa un socketpair a swtpm); cartelle condivise
  (né virtio-9p né vhost-user/virtiofs); salvataggio dello stato e istantanee a macchina accesa (WHPX mette sempre un blocco alla migrazione).
- **In Bisarca**: QMP, agente, appunti, trascinamento, reti fra macchine, desktop remoto e registrazione usano socket Unix (17 file da portare);
  bridge e solo host vogliono una scheda TAP; niente 3D con dmabuf.
- **Strumenti**: contenitore Fedora 45 con mingw64 (GTK 4.22 già pronto, NSIS per l'installatore), come fa QEMU
  (`tests/docker/dockerfiles/fedora-win64-cross.docker`); libslirp per Windows va compilata.
- L'icona delle finestre è incorporata (`ui::icona_finestre`): MATE non la trovava con l'indice delle icone non aggiornato.

### Compilazione per Windows (`strumenti/costruisci-windows.sh`)
- Contenitore podman `bisarca-win` (Fedora 45, mingw64); la libreria standard di Rust per Windows è in `target/win/rust`, il Rust del PC è in sola lettura.
- `mingw64-pkg-config` impone il prefisso di mingw: libslirp va installata lì, altrove non trova le intestazioni.
- **`src/presa.rs`**: socket Unix per Windows con la stessa forma di `std::os::unix::net`. Il resto del programma usa `crate::presa` e non ha rami diversi.
  I percorsi hanno al massimo 107 byte: per questo la cartella di lavoro è `%LOCALAPPDATA%\Bisarca\run` e non quella di GLib.
- Schermo: QEMU riceve il socket con `get-win32-socket` (WSADuplicateSocketW col suo PID) e l'ascolto con gli stessi dati in `RegisterListener`;
  memoria condivisa con `Listener.Win32.Map`.
- Blocchi fra processi: `File::lock` della libreria standard al posto di `flock`, uguale sui due sistemi.
- `src/sistema_windows.rs` (processi, spazio, memoria condivisa), `src/puntatore_windows.rs`, `src/egl_windows.rs` (solo le forme: niente dmabuf).
- **Da adattare prima della prova vera (31b)**: audio e VNC ancora spenti con `cfg!(windows)` in `esecuzione.rs`; elenco USB e lettori ottici;
  finestre nere di console dei programmi avviati (CREATE_NO_WINDOW); percorsi degli ospiti Linux nel Gestore file; reti NAT condivisa, bridge e solo host.
