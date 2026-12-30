<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- Copyright (C) 2026 RedRider21 -->
# Bisarca VM — elenco dei punti da coprire

Confronto fatto il 20/12/2026 con VirtualBox 7.2.24 (Impostazioni vere + `VBoxManage modifyvm`).
Si spunta un punto solo quando è fatto **e provato**. Ordine concordato: dall'alto in basso.

## 1. USB — fatto
- [x] Permesso di usare i dispositivi USB del computer (regola udev una tantum con pkexec, come `vboxusers` di VirtualBox); avviso nella pagina USB e all'avvio
- [x] Finestra «Dettagli filtro USB» con i 9 campi: Nome, ID venditore, ID prodotto, Revisione, Produttore, Prodotto, Num. di serie, Porta, Remoto
- [x] Pulsante «Modifica» e doppio clic sul filtro; elenco con casella + nome come VirtualBox
- [x] Filtri con campi vuoti = qualsiasi valore; caratteri jolly e intervalli
- [x] «Aggiungi da dispositivo» compila tutti i campi (anche revisione, produttore, prodotto, numero di serie)
- [x] All'avvio la macchina prende i dispositivi collegati che corrispondono ai filtri
- [x] A macchina accesa: dispositivo inserito → passa alla macchina; tolto → sparisce
- [x] Prova reale con Alpine

## 2. Cartelle condivise
- [x] «Montaggio automatico» e «Punto di montaggio» davvero applicati (ospite Linux: `/media/sf_NOME` o il punto scelto, tramite l'agente ospite)
- [x] Ospiti Windows: virtiofs (virtiofsd senza root, incluso nel pacchetto) — provato il lato QEMU/virtiofsd; la prova con un Windows vero (driver virtio-win) va con le prove non presidiate di Windows
- [x] Prova reale con Alpine (montaggio, scrittura, sola lettura, rimontaggio)

## 3. Archiviazione
- [x] Controller mancanti: PIIX3 (IDE), ICH6 (IDE), BusLogic (SCSI), LsiLogic SAS (SAS) — menu «Aggiungi controller» con gli 11 di VirtualBox nello stesso ordine; menu «Tipo» che converte il controller (provato: disco SAS visto da Alpine)
- [x] Lettore ottico del computer (lettore host) e casella «Passthrough» — scritto e coperto dai test; da provare con un lettore vero (questo PC non ne ha)
- [x] Salva lo stato con le cartelle 9p montate: provato con qemu-guest-agent (cartelle smontate, stato salvato, ripresa con la memoria intatta, cartelle rimontate da sole) e senza agente (messaggio, macchina accesa)

## ELENCO COMPLETO DI COSA MANCA (26/12/2026)
Si spunta solo ciò che è fatto **e provato**. I numeri non cambiano.

**A. Computer ↔ macchina**
- [x] 1. Trascinamento di file fra computer e macchina (provato nei due sensi con un ospite Linux; con Windows 11 nel punto 37)
- [x] 2. Appunti: copia e incolla di testo e immagini in un ospite vero (spice-vdagent 0.22.1, Linux) e direzione unica; con Windows 11 nel punto 37
- [x] 3. Scheda «Gestore file» dell'ospite e finestra dal menu Macchina (provati con un ospite Linux; con Windows 11 nel punto 37; niente campo Password, vedi PROGETTO.md)

**B. Rete e cifratura**
- [x] 4. Cifratura con i cloni collegati (tutta la famiglia insieme; provata con QEMU incluso e di sistema)
- [x] 5. Modalità promiscua «Permetti MV» e «Permetti tutto» (provata con rete interna e bridge)
- [x] 6. Strumento Rete: creare e modificare reti NAT e solo host, indirizzi a scelta, inoltro delle porte IPv4/IPv6, più di 16 macchine (solo host con indirizzi manuali: provata in uno spazio di rete isolato, da provare con una macchina vera; serve ridare la password)

**C. Menu e finestre**
- [x] 7. Controlla aggiornamenti: dal menu File e periodico (Preferenze → Aggiornamento), con i tre canali e il proxy; provato con GitHub vero e con una versione finta
- [x] 8. Ripristina tutti gli avvisi: conferme e promemoria con «Non mostrare ancora questo messaggio» (stessi nomi di VirtualBox), domanda se si chiudono Impostazioni e Preferenze con modifiche
- [x] 9. Pulsanti «Aiuto» in Impostazioni, Preferenze, Clona e «Nuova macchina virtuale»: aprono la guida sull'argomento della finestra, anche senza Internet
- [x] 10. Modalità Base/Esperto per tutto il gestore, con la procedura «Nuova» a pagine in Base
- [x] 11. Icone nei menu, «Aggiorna» grigio, link della Home sottolineati; macchine «Inaccessibili» (file mancante o rovinato) in elenco con Aggiorna e Rimuovi
- [x] 12. Selezione di più macchine insieme e trascinamento nei gruppi (anche dei gruppi e per cambiare ordine)
- [x] 13. Impostazioni a macchina accesa (in forma ridotta, come VirtualBox)

**D. Schede e strumenti del gestore (oggi segnaposto)**
- [x] 14. Finestra della macchina nostra: menu, barra di stato, tasto Host, schermo intero, ridimensionamento
- [x] 15. Istantanee: crea, ripristina, elimina, anche a macchina accesa; Proprietà; clonazione da un'istantanea, con tutto l'albero o un ramo (provate con un ospite Linux; con Windows 11 nel punto 37)
- [x] 16. Strumento Supporti: aggiungi, crea, copia, sposta, rimuovi, rilascia, proprietà
- [x] 17. Scheda Registri
- [x] 18. Scheda Risorse della macchina e strumento Risorse generale (provati con un ospite Linux; RAM di Windows 11 nel punto 37; la rete con il terzo comando in C dentro QEMU, approvato dall'utente il 27/12/2026)
- [x] 19. Strumenti Estensioni (componenti presenti e mancanti, con versione e rimedio) e Cloud (pagina che spiega perché non c'è nulla da configurare)
- [x] 20. Registrazione: puntatore del mouse e schermi oltre il primo, uno per file (provata con Linux su VMSVGA e QXL; con Windows 11 nel punto 37)

**E. Importare ed esportare**
- [x] 21. Importa OVA/OVF (provata con file OVF 0.9, 1.0 e 2.0 di VirtualBox 7.2.24, due macchine insieme, ISO inclusa, annullamento; macchina importata avviata). VMware solo con un esempio ricostruito; firma digitale non verificata
- [x] 22. Importa direttamente le macchine di VirtualBox (.vbox con dischi VDI, VMDK, VHD, istantanee, cloni collegati, UEFI, TPM); ogni disco confrontato con quello estratto da VirtualBox; Windows 11 nel punto 37
- [x] 23. Esporta OVA/OVF (0.9, 1.0, 2.0); pacchetti reimportati in VirtualBox con i dischi identici. VMware da provare

**F. Periferiche con limiti**
- [x] 24. Lettori ottici su controller USB (avvio BIOS e UEFI, cambio disco, a caldo, stato salvato; porte USB fisse). Passthrough da provare con un lettore vero
- [x] 25. Dischi e lettori SATA collegabili a caldo, fino a 30 porte (quarta modifica in C a QEMU; provata anche togliendo il disco durante le scritture e con Windows 11)
- [x] 26. Interruttori: I/O APIC si spegne davvero (con USB 3.0 grazie alla quinta modifica in C a QEMU, `qemu-11.2.0-xhci.patch`); uscita audio senza ingresso e viceversa, misurata; paginazione nidificata impossibile per una sola macchina (è del kernel), detto nella finestra

**G. Prove da fare**
- [x] 27. Installazione non presidiata di Ubuntu: Server 26.04.1 con BIOS, UEFI + Secure Boot e senza rete (corretto un blocco dell'installatore); Desktop non provata
- [x] 28. Installazione non presidiata di Windows 11 (LTSC, UEFI, Secure Boot, TPM 2.0) con driver e agenti; dischi SATA, virtio-scsi e USB a caldo; stato salvato; cartelle condivise montate da sole (WinFsp incluso nel pacchetto); multitocco (sesta modifica in C a QEMU). L'installazione di WinFsp al primo accesso è provata solo eseguendo lo stesso comando in un Windows già installato
- [x] 37. Resto delle prove dentro Windows 11: WinFsp al primo accesso, Gestore file, trascinamento nei due sensi, appunti (testo e immagini), RAM nelle Risorse, registrazione, istantanee a macchina accesa, importazione di un Windows avviato in VirtualBox (UEFI, Secure Boot, TPM, un'istantanea; aveva già i driver virtio)
- [x] 29. Zip su un'altra distribuzione desktop: Fedora Workstation 45 con Wayland e SELinux, senza installare nulla (inclusa `libXss`). Trovata e aggiunta l'Anteprima dal vivo, che mancava
- [ ] 30. Bridge con un cavo vero, lettore ottico vero, schermo a tocco vero (serve l'hardware)

**H. Versioni e lingue**
- [ ] 31. Bisarca per Windows, con QEMU incluso (verifica fatta il 30/12/2026, vedi PROGETTO.md)
  - [x] 31a. Contenitore di compilazione, QEMU con le nostre modifiche e Bisarca compilati per Windows
  - [ ] 31b. Gestore, Impostazioni, avvio, finestra della macchina, rete NAT, USB, audio, dischi, istantanee a macchina spenta
  - [ ] 31c. Installatore e zip portatile
  - [ ] 31d. Quello che QEMU non ha su Windows: TPM 2.0, cartelle condivise, stato salvato e istantanee a macchina accesa, bridge e solo host
- [ ] 32. Traduzioni dell'interfaccia (inglese per prima)
- [ ] 33. Riga di comando come VBoxManage
- [x] 34. Installatore: scelta fra QEMU incluso, del sistema o da scaricare, componenti a scelta, librerie mancanti installate al volo. Installazione vera provata su Debian 13, Fedora 45, Arch e openSUSE Tumbleweed, con avvio di una macchina con entrambi i QEMU su Fedora, Arch e openSUSE
- [ ] 35. «Scarica un sistema…» nella procedura «Nuova», in Rust e senza quickemu: elenco di sistemi e versioni, ISO dal sito ufficiale, dimensione esatta mostrata prima di confermare, impronta controllata, procedura compilata da sola (secondo passo: immagini cloud già installate)
- [x] 36. Finestra della macchina: con lo schermo di testo fermo ridisegnava 35 volte al secondo, perché QEMU (VMSVGA) manda aggiornamenti anche senza cambiamenti. Ora ridisegna solo se l'immagine è cambiata (provato: da circa 85% a 9% di un processore col cursore che lampeggia, sotto l'1% a schermo fermo)

Non previsti (in QEMU non c'è un equivalente): modalità seamless, teletrasporto, cloud Oracle.

## ▶ RIPARTIRE DA QUI (27/12/2026)
Fatti dopo la 0.7.0, solo in locale: punto 14 (finestra della macchina, ora predefinita) e punto 1 (trascinamento).
Fatto anche il punto 2 (appunti, provati con spice-vdagent vero). Fatto il punto 3 (Gestore file). Fatto il punto 4 (cifratura con i cloni collegati); scritto il 34 (installatore), provato su Mint e Debian 13, mancano Fedora, Arch e openSUSE. Fatto il punto 5 (modalità promiscua). Fatto il punto 6 (strumento Rete). Fatto il punto 7 (controlla aggiornamenti). Fatto il punto 8 (ripristina tutti gli avvisi). Fatto il punto 9 (Aiuto). Fatto il punto 10 (Base/Esperto). Fatto il punto 11 (icone nei menu, macchine inaccessibili). Fatto il punto 12 (selezione multipla e trascinamento). Fatto il punto 13 (impostazioni a macchina accesa). Fatto il punto 15 (istantanee). Prossimo: **punto 16**, strumento Supporti.
Fatto il punto 16 (strumento Supporti, selettore, generatore ISO, tipi di disco). Fatto il punto 17 (scheda Registri, finestra sganciata, «Mostra log»). Fatto il punto 18 (Risorse). Fatto il punto 36 (ridisegno inutile). Fatto il punto 19 (Estensioni e Cloud). Fatto il punto 20 (registrazione con puntatore e più schermi). Fatto il punto 21 (importa OVA/OVF). Fatto il punto 22 (macchine di VirtualBox). Fatto il punto 23 (esporta OVA/OVF). Fatto il punto 24 (lettori ottici USB). Fatto il punto 25 (SATA a caldo). Fatto il punto 26 (interruttori). Fatto il punto 27 (Ubuntu). Fatto il punto 28 (Windows 11 vero). Fatto il punto 37 (resto delle prove con Windows). Fatto il punto 29 (Fedora 45). Fatto il punto 34 (installatore su Fedora, Arch, openSUSE). **Prossimo: punto 31, Bisarca per Windows.** (il 30 chiede l'hardware)
Fatto anche l'audio a macchina accesa (secondo comando in C dentro QEMU, approvato dall'utente il 27/12/2026).
Piccolo difetto visto: nell'elenco delle cartelle condivise le colonne delle righe non sono allineate con le intestazioni.
**Alla prossima pubblicazione (richiesto il 27/12/2026):** README su GitHub e sito (italiano e inglese) devono menzionare ed elencare tutte le parti software scritte ex novo per dare funzioni che in QEMU non esistevano (elenco ricavato dal codice, distinguendo ciò che QEMU faceva già). Testi già scritti in README («Scritto ex novo per Bisarca») e nel sito (sezione `novita`), da pubblicare con la prossima versione: aggiornarli a ogni parte nuova.
Da provare ancora: appunti in una sessione Wayland, finestra sullo schermo vero (Wayland e zip provati su Fedora 45). Poi proporre la 0.8.0.

### Punto precedente (26/12/2026)
Pubblicata la 0.7.0 (corregge appunti condivisi e QXL, che nella 0.6.0 impedivano l'avvio).
Si procede nell'ordine dell'elenco completo qui sopra, a partire dal punto 1.

### Punto precedente (24/12/2026)
Fatti dopo la 0.6.0 e pubblicati con la 0.7.0: rete con NAT condivisa, rete interna con lo switch, voce Rete cloud, bridge e solo host (nello zip c'è anche bisarca-rete).
Ultima pubblicata: **0.7.0** (26/12/2026): reti condivise, bridge, solo host, cifratura dei dischi, correzione di appunti e QXL.
Per ricostruire il motore: `strumenti/costruisci-motore.sh` (download in target/terzi/scarichi).

## 3b. Pacchetto completo, ultime versioni (richiesto il 20/12/2026)
Obiettivo: lo zip su GitHub contiene tutto, chi lo scarica non deve installare altro; componenti all'ultima versione stabile, compilati per la massima velocità.
- [x] Elenco dei componenti con versioni e dimensioni esatte dei download → ok dell'utente prima di scaricare (20/12)
- [x] Linux: QEMU 11.2.0 (KVM, virtiofs, usb-host, usbredir, io_uring, audio PulseAudio/ALSA, GTK/SDL), qemu-img, qemu-io, swtpm 0.10.2 + libtpms 0.10.3, OVMF edk2 2026.11 con Secure Boot, virtiofsd 1.15.0, librerie non comuni incluse (rpath relativo); compilati su Ubuntu 22.04 (base minima di Bisarca) — `strumenti/costruisci-motore.sh`; zip 0.5.0 da 21 MB. PipeWire nativo escluso: QEMU 11 vuole PipeWire ≥ 0.3.60, Ubuntu 22.04 ha 0.3.48 (l'audio passa da PulseAudio, che PipeWire offre comunque)
- [x] Bisarca usa i componenti del pacchetto (poi quelli di sistema) — `src/motore.rs`; «Salva lo stato» con virtiofs provato con QEMU 11.2 + virtiofsd 1.15 (memoria intatta, cartella ancora montata e scrivibile); con un QEMU di sistema vecchio resta il messaggio chiaro
- [x] Prestazioni dei dischi misurate con `qemu-img bench` (2 giri): io_uring scritture 4K +25-30% e 1M +25-35%, letture con cache +25% rispetto ad aio=threads; native più lento → `aio=io_uring` se il sistema lo permette (prova al primo avvio)
- [x] Prestazioni: iothread per i dischi virtio (misurato: 4K +50-75% un accesso alla volta); hugepages trasparenti già attive
- [x] Prova del pacchetto: su Debian 12 e 13 pulite (container) mancano solo librerie di qualunque desktop (GTK3, X11, audio); dallo zip scompattato Alpine parte col QEMU incluso

## 4. Sistema e schermo
- [x] Limite di esecuzione della CPU (comando aggiunto al QEMU incluso, `strumenti/patch/`) — misurato
- [x] Puntatori multitocco (virtio-multitouch; riconosciuto da Linux, da provare con uno schermo a tocco vero e con Windows)
- [x] Password del desktop remoto (VNC): giusta accettata, sbagliata rifiutata
- [x] Registrazione di schermo e audio in WebM (AV1 + Opus, tutto in Rust, `src/registrazione.rs`): provata dall'interfaccia, anche chiudendo Bisarca mentre registra; 23 fotogrammi/s nel caso peggiore (prima 4)

## 5. Rete e generale
- [x] «Rete con NAT» condivisa fra più macchine e «Rete interna» (`src/rete.rs`, switch in Rust): provate con 3 macchine e dall'interfaccia
- [x] Bridge (anche Wi-Fi) e «Scheda solo host» senza configurazione manuale: `bisarca-rete` installato la prima volta con la password; provati sul Wi-Fi vero
- [x] «Rete cloud [SPERIMENTALE]» nell'elenco (solo voce, come VirtualBox senza cloud configurato)
- [x] Cifratura dei dischi (LUKS di QEMU, password all'avvio): cifra, cambia password o cifrario, toglie la cifratura

## A progetto completato
- [ ] Copia del repository su thecloners21 (deciso il 27/12/2026: non prima)
- [ ] Notizia alla comunità di QEMU e proposta delle nostre modifiche (richiesto il 28/12/2026: solo a lavoro finito e pubblicato). Regole di QEMU
  11.2 (`docs/devel/llm-usage.rst`, `AGENTS.md`), da rileggere aggiornate prima di procedere:
  - messaggi, segnalazioni e risposte li scrive e li invia una persona; niente pubblicazione automatica;
  - `xhci` (4 righe): ammessa come piccola correzione, dichiarando `AI-used-for: code`; chi firma deve saperla spiegare;
  - `limite-cpu`, `audio`, `rete`, `sata`: codice scritto in gran parte con un'IA, oggi non ammesso. Si può raccontare la funzione e indicare il
    repository, oppure qualcuno le riscrive. Verificare prima che l'errore ci sia ancora nella versione corrente di QEMU.

## Fatto (dal 20/12/2026)
- [x] Gruppi, Ordina, Cerca, Crea scorciatoia sul desktop (`--startvm`) — 0.4.2
- [x] Ctrl+A e tasti di scrittura nei campi di testo — 0.4.2
- [x] Logo della Home staccato dal bordo — 0.4.2
- [x] Menu Aiuto collegato: guida (anche offline), sito, segnalazioni, discussioni (attivate); `--version`, `--help`
