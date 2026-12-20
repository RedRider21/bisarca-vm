<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- Copyright (C) 2026 RedRider21 -->
# Bisarca VM — elenco dei punti da coprire

Confronto fatto il 20/12/2026 con VirtualBox 7.2.24 (Impostazioni vere + `VBoxManage modifyvm`).
Si spunta un punto solo quando è fatto **e provato**. Ordine concordato: dall'alto in basso.

## 1. USB (in corso)
- [ ] Permesso di usare i dispositivi USB del computer (regola udev una tantum con pkexec, come `vboxusers` di VirtualBox); avviso nella pagina USB e all'avvio
- [ ] Finestra «Dettagli filtro USB» con i 9 campi: Nome, ID venditore, ID prodotto, Revisione, Produttore, Prodotto, Num. di serie, Porta, Remoto
- [ ] Pulsante «Modifica» e doppio clic sul filtro; elenco con casella + nome come VirtualBox
- [ ] Filtri con campi vuoti = qualsiasi valore; caratteri jolly e intervalli
- [ ] «Aggiungi da dispositivo» compila tutti i campi (anche revisione, produttore, prodotto, numero di serie)
- [ ] All'avvio la macchina prende i dispositivi collegati che corrispondono ai filtri
- [ ] A macchina accesa: dispositivo inserito → passa alla macchina; tolto → sparisce
- [ ] Prova reale con Alpine

## 2. Cartelle condivise
- [ ] «Montaggio automatico» e «Punto di montaggio» davvero applicati (ospite Linux: `/media/sf_NOME` o il punto scelto, tramite l'agente ospite)
- [ ] Ospiti Windows: virtiofs (virtiofsd senza root) + driver virtio-win
- [ ] Prova reale con Alpine

## 3. Archiviazione
- [ ] Controller mancanti: PIIX3 (IDE), ICH6 (IDE), BusLogic (SCSI), LsiLogic SAS (SAS) — menu «Aggiungi controller» con gli 11 di VirtualBox nello stesso ordine
- [ ] Lettore ottico del computer (lettore host) e casella «Passthrough»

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

## 7. Poi
- [ ] Prove non presidiate di Ubuntu e Windows
- [ ] Tappa 2: finestra della macchina, istantanee, gestore dei supporti e delle reti
- [ ] Tappa 3: versione Windows con QEMU incluso
- [ ] Tappa 4: traduzioni, riga di comando

## Fatto (dal 20/12/2026)
- [x] Gruppi, Ordina, Cerca, Crea scorciatoia sul desktop (`--startvm`) — 0.4.2
- [x] Ctrl+A e tasti di scrittura nei campi di testo — 0.4.2
- [x] Logo della Home staccato dal bordo — 0.4.2
- [x] Menu Aiuto collegato: guida (anche offline), sito, segnalazioni, discussioni (attivate); `--version`, `--help`
