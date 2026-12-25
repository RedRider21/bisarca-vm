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

## ▶ RIPARTIRE DA QUI (25/12/2026)
Fatti dopo la 0.6.0, solo in locale (commit, niente su GitHub): bridge anche Wi-Fi e solo host (`bisarca-rete`),
cifratura dei dischi con password all'avvio.
0. **Difetto della 0.6.0 pubblicata:** il QEMU incluso è compilato senza spice-protocol e spice-server, quindi con
   gli appunti condivisi attivi o la scheda QXL la macchina non parte. Dal 26/12 Bisarca avvisa e parte lo stesso;
   resta da ricostruire il motore con SPICE (spice-0.16.0.tar.bz2 e spice-protocol-0.14.5.tar.xz, 1.705.981 byte,
   da chiedere) e pubblicare la correzione.
1. Rifare lo zip di prova con `strumenti/crea-pacchetto.sh` (interrotto il 25/12: prima mettere da parte `dist/`,
   che contiene la 0.6.0 pubblicata, e rimetterla dopo) e provare la cifratura dal pacchetto scompattato.
2. Poi, nell'ordine: trascinamento dei file fra computer e macchina, cifratura con i cloni collegati, modalità
   promiscua, resto dell'area 5, aree 6 e 7.
3. Proporre all'utente la pubblicazione della 0.7.0 (non pubblicare senza il suo sì).

### Punto precedente (24/12/2026)
Fatti dopo, solo in locale: rete con NAT condivisa, rete interna con lo switch, voce Rete cloud, bridge e solo host (nello zip c'è anche bisarca-rete).
Ultima pubblicata: **0.6.0** (24/12/2026): iothread, limite CPU, multitocco, password VNC, registrazione, correzione del riavvio rapido, sorgenti e licenze.
Prossimo: aree 5, 6, 7; prova dello zip su un'altra distribuzione desktop; Windows con la tappa 3.
Per ricostruire il motore: `strumenti/costruisci-motore.sh` (download in target/terzi/scarichi).

## 3b. Pacchetto completo, ultime versioni (richiesto il 20/12/2026)
Obiettivo: lo zip su GitHub contiene tutto, chi lo scarica non deve installare altro; componenti all'ultima versione stabile, compilati per la massima velocità.
- [x] Elenco dei componenti con versioni e dimensioni esatte dei download → ok dell'utente prima di scaricare (20/12)
- [x] Linux: QEMU 11.2.0 (KVM, virtiofs, usb-host, usbredir, io_uring, audio PulseAudio/ALSA, GTK/SDL), qemu-img, qemu-io, swtpm 0.10.2 + libtpms 0.10.3, OVMF edk2 2026.11 con Secure Boot, virtiofsd 1.15.0, librerie non comuni incluse (rpath relativo); compilati su Ubuntu 22.04 (base minima di Bisarca) — `strumenti/costruisci-motore.sh`; zip 0.5.0 da 21 MB. PipeWire nativo escluso: QEMU 11 vuole PipeWire ≥ 0.3.60, Ubuntu 22.04 ha 0.3.48 (l'audio passa da PulseAudio, che PipeWire offre comunque)
- [x] Bisarca usa i componenti del pacchetto (poi quelli di sistema) — `src/motore.rs`; «Salva lo stato» con virtiofs provato con QEMU 11.2 + virtiofsd 1.15 (memoria intatta, cartella ancora montata e scrivibile); con un QEMU di sistema vecchio resta il messaggio chiaro
- [x] Prestazioni dei dischi misurate con `qemu-img bench` (2 giri): io_uring scritture 4K +25-30% e 1M +25-35%, letture con cache +25% rispetto ad aio=threads; native più lento → `aio=io_uring` se il sistema lo permette (prova al primo avvio)
- [x] Prestazioni: iothread per i dischi virtio (misurato: 4K +50-75% un accesso alla volta); hugepages trasparenti già attive
- [ ] Windows: QEMU 11.2 per Windows (WHPX), swtpm, OVMF, nello stesso zip/installatore (si collega alla tappa 3)
- [x] Prova del pacchetto: su Debian 12 e 13 pulite (container) mancano solo librerie di qualunque desktop (GTK3, X11, audio); dallo zip scompattato Alpine parte col QEMU incluso
- [ ] Prova su una distribuzione desktop pulita diversa da Mint (es. Fedora o Debian in una VM)

## 4. Sistema e schermo
- [x] Limite di esecuzione della CPU (comando aggiunto al QEMU incluso, `strumenti/patch/`) — misurato
- [x] Puntatori multitocco (virtio-multitouch; riconosciuto da Linux, da provare con uno schermo a tocco vero e con Windows)
- [x] Password del desktop remoto (VNC): giusta accettata, sbagliata rifiutata
- [x] Registrazione di schermo e audio in WebM (AV1 + Opus, tutto in Rust, `src/registrazione.rs`): provata dall'interfaccia, anche chiudendo Bisarca mentre registra; 23 fotogrammi/s nel caso peggiore (prima 4)
- [ ] Registrazione: puntatore del mouse nel filmato (con VNC QEMU non ne dà la posizione; si risolve con la finestra della macchina nostra, tappa 2) e schermi oltre il primo

## 5. Rete e generale
- [x] «Rete con NAT» condivisa fra più macchine e «Rete interna» (`src/rete.rs`, switch in Rust): provate con 3 macchine e dall'interfaccia
- [ ] Rete con NAT: inoltro delle porte e indirizzi a scelta (gestore delle reti, tappa 2); più di 16 macchine per rete
- [x] Bridge (anche Wi-Fi) e «Scheda solo host» senza configurazione manuale: `bisarca-rete` installato la prima volta con la password; provati sul Wi-Fi vero
- [ ] Modalità promiscua «Permetti MV» e «Permetti tutto»
- [x] «Rete cloud [SPERIMENTALE]» nell'elenco (solo voce, come VirtualBox senza cloud configurato)
- [x] Cifratura dei dischi (LUKS di QEMU, password all'avvio): cifra, cambia password o cifrario, toglie la cifratura
- [ ] Cifratura con i cloni collegati (disco differenziale e base cifrati)
- [ ] Trascinamento di file fra computer e macchina

## 6. Voci di menu e finestre ancora «non disponibile»
- [ ] File → Importa applicazione virtuale (OVA/OVF, .vbox)
- [ ] File → Esporta applicazione virtuale
- [ ] File → Controlla aggiornamenti (legge l'ultima release su GitHub)
- [ ] File → Ripristina tutti gli avvisi
- [ ] Pulsante «Aiuto» nelle Impostazioni e nella procedura Nuova macchina → guida alla pagina giusta
- [ ] Modalità Base/Esperto globale (Base nasconde Clona, Sposta, scheda Gestore file)
- [ ] Icone nei menu
- [ ] «Aggiorna» grigio per le macchine normali, come VirtualBox
- [ ] Link della Home sottolineati come VirtualBox
- [ ] Selezione di più macchine e trascinamento nei gruppi
- [ ] Impostazioni a macchina accesa in modalità limitata, come VirtualBox (filtri USB, cartelle condivise, cavo di rete, supporti rimovibili)

## 7. Poi
- [ ] Prove non presidiate di Ubuntu e Windows (con Windows provare anche le cartelle condivise virtiofs + virtio-win)
- [ ] Tappa 2: finestra della macchina, istantanee, gestore dei supporti e delle reti
- [ ] Tappa 3: versione Windows (Bisarca per Windows; il QEMU per Windows è nel punto 3b)
- [ ] Tappa 4: traduzioni, riga di comando

## Fatto (dal 20/12/2026)
- [x] Gruppi, Ordina, Cerca, Crea scorciatoia sul desktop (`--startvm`) — 0.4.2
- [x] Ctrl+A e tasti di scrittura nei campi di testo — 0.4.2
- [x] Logo della Home staccato dal bordo — 0.4.2
- [x] Menu Aiuto collegato: guida (anche offline), sito, segnalazioni, discussioni (attivate); `--version`, `--help`
