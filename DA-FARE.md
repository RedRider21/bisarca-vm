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

## 3b. Pacchetto completo, ultime versioni (richiesto il 20/12/2026)
Obiettivo: lo zip su GitHub contiene tutto, chi lo scarica non deve installare altro; componenti all'ultima versione stabile, compilati per la massima velocità.
- [ ] Elenco dei componenti con versioni e dimensioni esatte dei download → ok dell'utente prima di scaricare
- [ ] Linux: QEMU 11.2 (KVM, virtiofs, usb-host, audio PipeWire/PulseAudio, GTK/SDL), qemu-img, swtpm + libtpms, OVMF con Secure Boot, virtiofsd 1.15, librerie incluse; compilati su una base vecchia perché girino su tutte le distribuzioni recenti
- [ ] Bisarca usa i componenti del pacchetto (poi quelli di sistema); rileva la versione di QEMU e abilita ciò che le versioni nuove permettono (es. «Salva lo stato» con virtiofs da QEMU 8.2)
- [ ] Prestazioni: KVM, CPU host, virtio dove l'ospite lo supporta, cache e I/O dei dischi (io_uring/aio), memoria e hugepages dove possibile — misurate, non a tentativi
- [ ] Windows: QEMU 11.2 per Windows (WHPX), swtpm, OVMF, nello stesso zip/installatore (si collega alla tappa 3)
- [ ] Prova completa del pacchetto su un sistema pulito (senza QEMU installato)

## 4. Sistema e schermo
- [ ] Limite di esecuzione della CPU (cgroup)
- [ ] Puntatori multitocco
- [ ] Password del desktop remoto (VNC)
- [ ] Registrazione video dello schermo

## 5. Rete e generale
- [ ] «Rete con NAT» condivisa fra più macchine
- [ ] Bridge e «Scheda solo host» senza configurazione manuale (con il gestore delle reti, tappa 2)
- [ ] «Rete cloud [SPERIMENTALE]» nell'elenco (solo voce, come VirtualBox senza cloud configurato)
- [ ] Cifratura dei dischi (LUKS di QEMU, password all'avvio)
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
