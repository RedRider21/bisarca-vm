# Bisarca VM

**Bisarca VM** è un gestore di macchine virtuali con un'interfaccia che chi usa
VirtualBox riconosce al primo sguardo: stessa finestra principale, stessi menu,
stesse impostazioni e stesse procedure guidate. Sotto, al posto
dell'hypervisor di Oracle, lavora **QEMU** (con KVM su Linux e WHPX su Windows).

> La bisarca è il camion che trasporta tante macchine insieme. Bisarca VM
> trasporta le tue macchine virtuali.
> (In inglese: *Bisarca, Italian for "car carrier": it carries all your virtual machines.*)

![Bisarca VM: la Home del gestore](docs/schermate/home.png)

Bisarca VM è un progetto indipendente: non è affiliato a Oracle né a VirtualBox.
VirtualBox è un marchio registrato di Oracle.

## Scarica

**Sito:** https://redrider21.github.io/bisarca-vm/ (italiano e inglese) ·
**Guida:** https://redrider21.github.io/bisarca-vm/guida.html (anche nello zip, si apre con Aiuto → Contenuto o F1)

Versione portatile per Linux x86_64 (non serve installarla):
[bisarca-vm-0.7.0-linux-x86_64.zip](https://github.com/RedRider21/bisarca-vm/releases/download/v0.7.0/bisarca-vm-0.7.0-linux-x86_64.zip)
([SHA256SUMS](https://github.com/RedRider21/bisarca-vm/releases/download/v0.7.0/SHA256SUMS), tutte le versioni in
[Releases](https://github.com/RedRider21/bisarca-vm/releases)).

1. Scompatta lo zip dove vuoi.
2. Avvia `./bisarca`, oppure `./installa.sh` per controllare l'accelerazione KVM e aggiungere «Bisarca VM» al menu (senza sudo).
   Dopo la 0.7.0 `installa.sh` lascia anche scegliere fra QEMU incluso, quello già presente nel sistema e quello della distribuzione da scaricare (con TPM, UEFI e virtiofsd a scelta), e installa le librerie mancanti con apt, dnf, pacman o zypper, chiedendo prima.
   Provato su Fedora Workstation 45 (GNOME, Wayland, SELinux attivo): con la prossima versione lo zip parte senza installare nulla.
   Provato anche su openSUSE Tumbleweed (KDE, Wayland), dove pure non serve installare nulla, e su Arch, dove `installa.sh` ha installato GTK con pacman.

**Non serve installare altro**: lo zip (23 MB) contiene nella cartella `motore/` QEMU 11.2.0, swtpm 0.10.2 con
libtpms 0.10.3 (TPM 2.0 per Windows 11), virtiofsd 1.15.0 e WinFsp 2.2 (cartelle condivise di Windows), spice-server 0.16.0 (appunti condivisi e scheda QXL), il firmware UEFI
edk2 2026.11 con Secure Boot e le librerie meno diffuse che servono, con le loro licenze. I sorgenti dei componenti
compilati da noi sono allegati a ogni release, gli altri sono elencati in `motore/licenze/SORGENTI.txt`. Se `motore/` manca,
Bisarca usa il QEMU installato nel sistema. I dischi usano io_uring quando il sistema lo permette (misurato:
scritture più veloci del 20-35% rispetto al modo classico).

Requisiti: GTK 4.6 e glibc 2.35 o successive (Ubuntu 22.04, Linux Mint 21, Debian 12, Fedora 36 e successive).
La versione per Windows arriverà con la tappa 3, con un installatore che comprende QEMU.
Il pacchetto si crea con `strumenti/crea-pacchetto.sh` (in `dist/`); il motore con
`strumenti/costruisci-motore.sh` (download controllati con SHA-256 e firma GPG di QEMU, compilazione su Ubuntu 22.04
o derivate perché giri su quella base e sulle successive).

## Schermate

| Gestore | Menu col tasto destro |
|---|---|
| ![Finestra principale](docs/schermate/gestore.png) | ![Menu della macchina](docs/schermate/menu-tasto-destro.png) |
| **Nuova macchina virtuale** | **Impostazioni** |
| ![Procedura Nuova macchina virtuale](docs/schermate/nuova-macchina.png) | ![Finestra Impostazioni](docs/schermate/impostazioni.png) |
| **Preferenze** | **Clona** |
| ![Finestra Preferenze](docs/schermate/preferenze.png) | ![Clona macchina virtuale](docs/schermate/clona.png) |
| **Gruppi** | |
| ![Gruppi e Sposta nel gruppo](docs/schermate/gruppi.png) | |

Schermate prese con macchine di prova.

## Repository

Il repository principale è [RedRider21/bisarca-vm](https://github.com/RedRider21/bisarca-vm):
segnalazioni, proposte e versioni si gestiscono lì.

## Stato

Versione da scaricare: **0.7.0**. In sviluppo: **0.8.0** (tappa 2 di 4).

> **Già pronte nel codice, arrivano con la 0.8.0** (lo zip 0.7.0 non le contiene): finestra della macchina come
> VirtualBox, istantanee, registri, risorse, strumenti Rete e Supporti, Gestore file, appunti condivisi con le immagini, trascinamento di file,
> impostazioni a macchina accesa, importazione da VirtualBox e OVA/OVF, esportazione in OVA/OVF, modalità Base/Esperto per tutto il programma, selezione di più macchine.
> Nella tabella le funzioni più grandi hanno la nota «dopo la 0.7.0».

| Funzione | Stato |
|---|---|
| Scheda Dettagli come VirtualBox: i titoli delle sezioni aprono le Impostazioni su quella sezione; un clic su Nome, Sistema operativo, Memoria di base, Ordine di avvio, Scheda grafica, Driver e Controller audio, Controller USB e sui lettori ottici/floppy apre il riquadro (con la sua barretta del titolo) o il menu per cambiarli al volo; la freccia che compare sul titolo richiude o riapre la sezione, e le sezioni chiuse vengono ricordate | ✅ |
| Finestra principale: strumenti, elenco macchine, scheda Dettagli, menu, menu col tasto destro sulle macchine e scorciatoie da tastiera come VirtualBox 7.2 | ✅ |
| Tipi di sistema operativo: tutti i 228 di VirtualBox 7.2 (196 su un computer x86, 32 e 64 bit; gli ARM solo su un computer ARM), con gli stessi valori consigliati e la stessa scelta automatica dal nome | ✅ |
| Pagina Home | ✅ |
| Icone in tutti i menu, come VirtualBox; macchine «Inaccessibili» in elenco con l'errore, Aggiorna e Rimuovi | ✅ |
| Modalità Base/Esperto per tutto il programma, come VirtualBox: si sceglie dalla Home al primo avvio, dalle Preferenze o dalle Impostazioni e vale subito. In Base spariscono gli strumenti Supporti e Rete, «Clona», «Sposta» e il Gestore file, e la procedura «Nuova» va a pagine | ✅ |
| Configurazione su disco (`Bisarca.json` + un file `.bvm` per VM) | ✅ |
| Finestra Impostazioni: tutte le 10 sezioni, modalità Base/Esperto, ricerca, avvisi, rinomina della VM | ✅ |
| Procedura "Nuova macchina virtuale": sezioni richiudibili in Esperto, pagine con Indietro, Avanti e riepilogo in Base, riconoscimento del sistema dal nome e dalla ISO, installazione non presidiata (dati raccolti), creazione del disco con qemu-img (QCOW2, VDI, VHD, VMDK, RAW) | ✅ |
| Avvio delle VM con QEMU su Linux: Avvia (normale / senza interfaccia), Pausa, Reset, Spegnimento ACPI, Spegni, Salva lo stato e ripresa, Scarta lo stato; stato aggiornato nell'elenco, ricollegamento alle VM accese alla riapertura, avvisi per le impostazioni che QEMU non permette, errori con il registro `Logs/Bisarca.log` | ✅ |
| Tutte le impostazioni provate con QEMU vero (38 configurazioni): [VERIFICA-IMPOSTAZIONI.md](VERIFICA-IMPOSTAZIONI.md) | ✅ |
| Rimuovi (solo dall'elenco o eliminando tutti i file, con i dischi non usati da altre macchine) e Apri una macchina esistente (`.bvm`) | ✅ |
| Installazione non presidiata: Ubuntu dalla 20.04 (autoinstall), Debian dalla 10 (preseed), Fedora / Red Hat dalla 8 (kickstart), Windows 10/11/Server dal 2016 (Autounattend.xml), tutti a 64 bit; la macchina parte da sola dopo la procedura, si riavvia dal disco a installazione finita; password solo cifrate nei file di Linux, dati cancellati alla fine | ✅ collaudata con Debian 13.8 (anche con Secure Boot), Fedora 45 Server e Ubuntu Server 26.04.1 (dopo la 0.7.0; anche con Secure Boot e senza rete) e Windows 11 LTSC (dopo la 0.7.0; Secure Boot, TPM 2.0, driver e agenti dal CD virtio-win); Ubuntu Desktop da collaudare |
| Clona (Macchina → Clona, Ctrl+O) come VirtualBox 7.2: nome e percorso, clone completo (copia dei dischi con qemu-img, anche da VDI/VMDK/VHD) o collegato (dischi differenziali QCOW2 sopra i dischi della macchina d'origine, che diventano di sola lettura), criterio degli indirizzi MAC, «Mantieni i nomi dei dischi», «Mantieni UUID hardware»; copia anche NVRAM UEFI e TPM; eliminando le macchine le basi in comune restano finché qualcuno le usa. Dopo la 0.7.0 si clona anche da un'istantanea, con tutto l'albero delle istantanee o solo un ramo | ✅ |
| Controller di archiviazione come VirtualBox 7.2: menu «Aggiungi controller» con le 11 voci nello stesso ordine (AHCI, PIIX4, PIIX3, ICH6, LsiLogic, BusLogic, I82078, LsiLogic SAS, USB, NVMe, virtio-scsi; grigie quelle di un bus già presente), nome del modello al controller nuovo, menu «Tipo» che converte il controller in un altro bus tenendo i dischi. LsiLogic SAS = `mptsas1068`, lo stesso chip LSI SAS 1068 (dischi con WWN, senza il quale Linux non li vede); BusLogic non esiste in QEMU: diventa LSI 53C895A con un avviso | ✅ |
| Lettore ottico del computer come VirtualBox: le unità (`/dev/sr*`) compaiono nel menu del lettore come «Host Drive MODELLO (sr0)», con la casella «Passthrough» per masterizzare (in QEMU richiede un controller SCSI o USB: `scsi-block`; su IDE/SATA il lettore funziona senza masterizzazione, con un avviso). Non ancora provato con un lettore vero | ✅ |
| Lettori ottici sul controller USB (dopo la 0.7.0): avvio con BIOS e UEFI, cambio del disco, aggiunta e rimozione a macchina accesa. Ogni dispositivo USB ha una porta fissa, così lo stato salvato si riapre anche dopo averne tolti o aggiunti | ✅ Linux |
| Cartelle condivise come VirtualBox 7.2 (virtio-9p): con «Montaggio automatico» l'ospite Linux le trova montate in `/media/sf_NOME` o nel punto scelto, in sola lettura se richiesto, e rimontate dopo un riavvio; serve `qemu-guest-agent` nell'ospite (il corrispettivo delle Guest Additions; l'installazione non presidiata lo mette da sola). Provato con Alpine 3.25. Ospiti Windows: virtiofs con `virtiofsd` (Rust, senza root) avviato da Bisarca e incluso nel pacchetto; con «Montaggio automatico» Windows le trova come unità (da `Z:` a scendere, o la lettera scelta), anche dopo un riavvio; servono i driver virtio-win e WinFsp, che l'installazione non presidiata mette da sola. Provato con Windows 11: due cartelle, scrittura, sola lettura, cartella aggiunta a macchina accesa, riavvio, stato salvato. Con QEMU ≤ 8.1 «Salva lo stato» non è possibile con virtiofs: messaggio chiaro, la macchina continua. Ospiti Linux: prima di salvare lo stato Bisarca smonta le cartelle 9p con l'agente ospite (QEMU non salva con 9p montato) e alla ripresa il montaggio automatico le rimonta | ✅ |
| Limite di esecuzione della CPU (con il QEMU incluso, che ha un comando aggiunto da Bisarca: `strumenti/patch/`), puntatori multitocco (Linux e Windows; provati con tocchi simulati, non con uno schermo a tocco vero), password dello schermo remoto (VNC) | ✅ |
| Rete con NAT condivisa e Rete interna fra più macchine: uno switch scritto in Rust, senza permessi di amministratore; nella rete con NAT ci sono DHCP, DNS e uscita verso Internet | ✅ Linux |
| Strumento Rete, come il gestore di rete di VirtualBox: crea, modifica e rimuove reti con NAT e solo host, indirizzi IPv4 e IPv6 a scelta, server DHCP, inoltro delle porte IPv4 e IPv6 che si cambia anche a macchine accese, nessun limite di 16 macchine per rete | ✅ Linux |
| Scheda con bridge (cavo e Wi-Fi) e Scheda solo host con DHCP: al primo avvio Bisarca chiede la password per installare `bisarca-rete`, un piccolo programma che apre soltanto la scheda di rete; il resto gira senza permessi | ✅ Linux |
| Modalità promiscua delle schede di rete (dopo la 0.7.0): Nega, Permetti MV, Permetti tutto, con le regole di VirtualBox; ogni scheda ha un indirizzo MAC proprio | ✅ |
| Cifratura dei dischi (Generale → Cifratura del disco): LUKS con AES-XTS, password chiesta all'avvio; si cambiano password e cifrario o si toglie la cifratura. Dopo la 0.7.0 anche con i cloni collegati: disco di base e cloni cambiano insieme | ✅ |
| Registrazione dello schermo e dell'audio come VirtualBox (Schermo → Registrazione): file WebM (video AV1, audio Opus) nella cartella della macchina o dove si sceglie; Video/Audio, Solo video, Solo audio; continua anche se si chiude Bisarca e termina quando la macchina si spegne; un filmato esistente non viene sovrascritto. Tutto in Rust, senza programmi esterni. Dopo la 0.7.0: nel filmato c'è anche il puntatore del mouse e, con più schermi, si sceglie quali registrare (un file per ognuno). Limiti: il puntatore richiede il QEMU incluso; il testo che scorre veloce risulta sgranato finché lo schermo non si ferma | ✅ Linux |
| USB come VirtualBox 7.2: controller 1.1/2.0/3.0; filtri con la finestra «Dettagli filtro USB» (nome, ID venditore, ID prodotto, revisione, produttore, prodotto, numero di serie, porta, remoto; campi vuoti = qualsiasi, `*` `?`, intervalli `a-b`, elenchi `a,b`); «Aggiungi da dispositivo» compila tutti i campi; all'avvio la macchina prende i dispositivi che corrispondono e a macchina accesa quelli inseriti dopo (tolti → tornano al computer); permesso concesso una volta sola con «Consenti l'accesso...» (regola udev, come `vboxusers`). Provato con Alpine 3.25 e una webcam | ✅ |
| Menu Aiuto come VirtualBox: Contenuto/F1 apre la guida (copia locale nello zip, altrimenti quella in linea), Documentazione in linea, Sito web, Tracciamento bug, Discussioni; link alla guida e al sito anche nella Home e in Informazioni; `bisarca --version` e `--help` | ✅ |
| Crea scorciatoia sul desktop come VirtualBox 7.2 (anche per tutto un gruppo): Linux `<Desktop>/<nome>.desktop`, Windows collegamento `.lnk`; il doppio clic esegue `bisarca --startvm "{uuid}"` e apre solo la macchina (il gestore resta nascosto e il programma termina quando la macchina si spegne); se il gestore è già aperto, la avvia lui | ✅ |
| Cerca (Ctrl+F) come VirtualBox 7.2: barra in fondo all'elenco con chiudi, campo, precedente e successivo; cerca nei nomi delle macchine senza distinguere maiuscole e minuscole, contatore «n/totale», le altre macchine diventano grigie, il gruppo della trovata si apre, campo rosso se non trova nulla, Invio = successiva, Esc chiude | ✅ |
| Nei campi di testo della finestra principale Ctrl+A/C/V/X/Z/Y servono per scrivere anche se sono scorciatoie del programma (Ctrl+A = Apri) | ✅ |
| Ordina (Macchina/Gruppo → Ordina) come VirtualBox 7.2: con una macchina selezionata mette in ordine alfabetico il livello in cui si trova (prima i gruppi, poi le macchine), con un gruppo il suo contenuto; non scende nei sottogruppi; l'ordine resta salvato | ✅ |
| Gruppi di macchine come VirtualBox 7.2: gruppi e sottogruppi nell'elenco (prima i gruppi, poi le macchine), freccia per aprirli e chiuderli (anche doppio clic e tasti ←/→), contatori di sottogruppi e macchine, stato aperto/chiuso ricordato; menu **Gruppo** al posto di Macchina quando è selezionato un gruppo, anche col tasto destro; **Sposta nel gruppo** (Nuovo gruppo, Nessun gruppo, gruppi esistenti), **Rinomina gruppo** direttamente nell'intestazione, **Separa gruppo**; Dettagli del gruppo con tutte le sue macchine; Avvia, Pausa, Reset e Ferma agiscono su tutte le macchine del gruppo; Nuova/Apri macchina con un gruppo selezionato la mettono in quel gruppo; riga «Gruppi» nei Dettagli | ✅ |
| Selezione di più macchine e gruppi insieme (Ctrl+clic, Maiusc+clic, Maiusc+frecce): Avvia, Pausa, Reset, Ferma, Scarta, Rimuovi, Sposta nel gruppo e scorciatoie valgono per tutte | ✅ |
| Trascinamento nell'elenco come VirtualBox 7.2: su un gruppo (ci entra), su una macchina (nasce un gruppo nuovo), sul bordo di una riga (cambia posto o esce dal gruppo); anche i gruppi e, in più rispetto all'originale, tutte le righe selezionate insieme | ✅ |
| Sposta (Macchina → Sposta) come VirtualBox 7.2: scelta della cartella di destinazione, poi la cartella della macchina (file, dischi, NVRAM, TPM, stato salvato, registri) va lì; anche su un altro disco (copia e poi cancellazione dell'originale solo a copia riuscita); percorsi aggiornati nella macchina, nelle altre macchine che usano gli stessi dischi e nel registro; i dischi differenziali dei cloni collegati vengono ricollegati alla base spostata | ✅ |
| Avvisi e conferme con «Non mostrare ancora questo messaggio» (cattura del mouse, schermo intero, scalata, reset, spegnimento, avvio di più macchine, avvisi all'accensione…) e File → Ripristina tutti gli avvisi | ✅ |
| Guida in italiano e inglese inclusa nel pacchetto (F1); il pulsante Aiuto di ogni finestra la apre sull'argomento giusto | ✅ |
| Controlla aggiornamenti: dal menu File o in automatico con la frequenza scelta nelle Preferenze; legge le versioni pubblicate su GitHub e dà il collegamento per scaricare, senza installare nulla da solo | ✅ |
| Finestra Preferenze (File → Preferenze, Ctrl+G) come VirtualBox 7.2: Generale (cartella predefinita delle macchine, libreria di autenticazione), Input (tutte le scorciatoie del gestore e della finestra della macchina, modificabili con doppio clic, tasto Host, avviso se due voci hanno la stessa scorciatoia), Aggiornamento, Lingua, Schermo (dimensione massima dello schermo del guest, fattore di scala, ridimensionamento dei caratteri), Proxy; modalità Base/Esperto e ricerca | ✅ Per ora vengono solo salvate: lingua (tappa 4), libreria di autenticazione, fattore di scala generale e «Alza la finestra sotto il puntatore» |
| Finestra della macchina come VirtualBox 7.2 (dopo la 0.7.0): menu File, Macchina, Visualizza, Inserimento, Dispositivi, Aiuto; barra di stato; tasto Host (Ctrl destro) e sue scorciatoie; schermo intero con minibarra, modalità scalata, scala 100-200%, ridimensionamento dello schermo del guest, più schermi, mouse catturato, 3D, cattura schermata, cambio del disco ottico, cavo di rete; alla chiusura si sceglie fra salvare lo stato, spegnimento ACPI e spegnere; «Mostra» la riapre. | ✅ Linux |
| Impostazioni con la macchina accesa o con lo stato salvato (dopo la 0.7.0): restano attivi gli stessi campi di VirtualBox 7.2 e le modifiche valgono da subito: rete, cavo e inoltro delle porte, dischi e lettori SATA, USB e virtio-scsi «a caldo», disco nel lettore, limite della CPU, cartelle condivise (anche «di passaggio», fino allo spegnimento), schermo remoto, registrazione, uscita e ingresso audio, filtri USB, interfaccia. Quello che QEMU non può cambiare subito viene detto: dischi IDE/SCSI/NVMe, la prima cartella condivisa in Windows | ✅ Linux |
| Trascinamento di file e cartelle fra computer e macchina, nei due sensi o in uno solo (dopo la 0.7.0): cadono sulla finestra che sta sotto il mouse, o sulla Scrivania se quella non li accetta. Provato con un ospite Linux (X11, 64 bit); serve l'agente QEMU (`qemu-guest-agent`) nella macchina; ospiti Windows: solo verso la macchina, sulla Scrivania, ancora da provare | ✅ Linux |
| Gestore file (dopo la 0.7.0), nella scheda del gestore e in Macchina → Gestore file: file del computer e della macchina affiancati; copia nei due sensi con avanzamento e annullamento, anche col mouse; nuova cartella, rinomina, elimina, taglia, copia, incolla, proprietà, file nascosti, percorsi visitati, registro. Si lavora coi permessi dell'utente scelto. Provato con un ospite Linux; serve `qemu-guest-agent`. Windows da provare | ✅ Linux |
| Appunti condivisi (dopo la 0.7.0): testo e immagini, nei due sensi o in uno solo, direzione scelta anche a macchina accesa (Dispositivi → Appunti condivisi); nella macchina serve `spice-vdagent` (in Windows spice-guest-tools). Provati con spice-vdagent 0.22.1 in un ospite Linux; Windows da provare | ✅ Linux |
| Istantanee come VirtualBox 7.2 (dopo la 0.7.0), con la macchina spenta, salvata o accesa: un albero di stati con impostazioni, dischi, memoria, variabili UEFI e TPM. Scheda Istantanee con Crea, Elimina, Ripristina, Proprietà e Clona, menu e scorciatoie dell'originale; `Host+T` nella finestra della macchina e «Ripristina l'istantanea corrente» quando la si spegne. Funzionano con ogni formato di disco, con i dischi cifrati e con i cloni collegati; si eliminano anche a macchina accesa. Come in VirtualBox non si elimina un'istantanea da cui ne dipendono più di una. Provate con un ospite Linux (BIOS, UEFI con TPM, dischi cifrati), Windows da provare | ✅ Linux |
| Strumento Supporti come VirtualBox 7.2 (dopo la 0.7.0): dischi fissi (con i differenziali ad albero), ottici e floppy; Aggiungi, Crea, Copia (anche in un altro formato), Sposta, Rimuovi, Rilascia, Cerca, Proprietà con tipo, posizione, descrizione e ingrandimento. Crea dischi, floppy e immagini ISO da file del computer. Dal lettore nei Dettagli si apre il selettore dei dischi. Un disco si può solo ingrandire, come in VirtualBox | ✅ Linux |
| Scheda Registri come VirtualBox 7.2 (dopo la 0.7.0): i registri dell'ultimo avvio e dei tre precedenti, anche di più macchine insieme; Trova, Filtro, Segnalibri, Preferenze, Salva, Aggiorna, Ricarica; si sgancia in una finestra e si apre anche da Macchina → Mostra log. Col filtro restano i numeri di riga originali (VirtualBox rinumera) | ✅ Linux |
| Utilizzo delle risorse come VirtualBox 7.2 (dopo la 0.7.0): scheda con i grafici degli ultimi due minuti (processore, RAM, rete, disco), anche di più macchine; colori a scelta, esportazione in un file di testo; strumento Risorse con il computer e la tabella di tutte le macchine (ordine e colonne a scelta); gli stessi grafici in Macchina → Informazioni di sessione. La RAM ha bisogno del driver balloon nell'ospite (in Linux c'è già, in Windows è in virtio-win); la rete si vede in tutte le macchine col QEMU incluso, con un altro QEMU serve `qemu-guest-agent` | ✅ Linux |
| Strumento Estensioni (dopo la 0.7.0): i componenti che Bisarca usa (QEMU, KVM, TPM, UEFI, cartelle condivise, permessi USB e di rete), con versione, provenienza e che cosa fare per quelli che mancano. Strumento Cloud: spiega che le macchine restano sul computer | ✅ Linux |
| Importa applicazione virtuale come VirtualBox 7.2 (dopo la 0.7.0): file OVA e OVF 0.9, 1.0 e 2.0, anche con più macchine; impostazioni modificabili prima di importare, licenza, indirizzi MAC, dischi convertiti in QCOW2 o lasciati nel loro formato, controllo delle impronte. Provata con file esportati da VirtualBox 7.2.24 (dischi identici all'originale, macchina avviata); i file di VMware sono provati solo con un esempio ricostruito. La firma digitale non viene verificata | ✅ Linux |
| Importazione diretta delle macchine di VirtualBox (dopo la 0.7.0): si scelgono da un elenco o dal file `.vbox`, e l'originale non viene toccato. Passano impostazioni, dischi VDI, VMDK e VHD, albero delle istantanee, cloni collegati, variabili UEFI, TPM, indirizzi MAC e UUID. Provata con macchine di VirtualBox 7.2.24: ogni disco e ogni istantanea identici all'originale. Non passano gli stati salvati, la memoria delle istantanee fatte a macchina accesa e i dischi cifrati. Con un Windows vero è da provare | ✅ Linux |
| Esporta applicazione virtuale come VirtualBox 7.2 (dopo la 0.7.0): file OVA e OVF 0.9, 1.0 e 2.0, anche con più macchine; indirizzi MAC, manifesto, immagini ISO, descrizione e licenza. Provata reimportando i pacchetti in VirtualBox 7.2.24: dischi identici nei tre formati e macchina avviata. Come in VirtualBox restano fuori istantanee, variabili UEFI e TPM. Con VMware è da provare | ✅ Linux |

## Scritto ex novo per Bisarca

QEMU è il motore, ma da solo non offre tutto quello che chi viene da VirtualBox si aspetta. Queste parti le abbiamo
scritte noi: tutto in Rust, tranne quattro piccole aggiunte in C dentro QEMU, per il limite della CPU, per l'audio, per il traffico di rete e per i dischi SATA a macchina accesa, più due correzioni a QEMU: l'USB 3.0 senza APIC e il multitocco, che con Windows non funzionava.

| Parte | Che cosa aggiunge a QEMU |
|---|---|
| **Limite di esecuzione della CPU** | Un comando nuovo dentro QEMU (circa 40 righe in C, in `strumenti/patch/`): si cambia anche a macchina accesa. |
| **Audio a macchina accesa** | Un secondo comando dentro QEMU (circa 130 righe in C): uscita e ingresso si accendono e si spengono subito. Con PulseAudio il microfono del computer si apre solo mentre la macchina registra. |
| **Dischi SATA a macchina accesa** | Il controller SATA di QEMU (AHCI) accetta dischi solo prima dell'avvio e ha 6 porte. Con circa 150 righe in C i dischi e i lettori si collegano e si tolgono anche a macchina accesa, con gli stessi avvisi di un controller vero, e le porte arrivano a 30 come in VirtualBox. |
| **Registrazione di video e audio** | Filmati WebM (AV1 + Opus) dello schermo della macchina, avviati e fermati quando vuoi: un file per ogni schermo scelto, con il puntatore del mouse disegnato da Bisarca, perché QEMU lo dà a parte. I codificatori sono le librerie Rust rav1e e opus-rs. |
| **Reti fra macchine** | Uno switch Ethernet con DHCP, DNS, modalità promiscua e inoltro delle porte IPv4 e IPv6, per «Rete interna» e «Rete con NAT». L'uscita verso Internet usa libslirp, la stessa libreria di QEMU. |
| **Bridge e solo host** | Anche con il Wi-Fi. Solo il piccolo `bisarca-rete`, che apre la scheda di rete, ha permessi speciali. |
| **Impostazioni a macchina accesa** | Rete, inoltro delle porte, dischi e lettori SATA, USB e virtio-scsi, cartelle condivise, schermo remoto e registrazione cambiano senza riavviare. QEMU offre i comandi di base; di Bisarca sono il coordinamento, i posti pronti per le cartelle e il ripristino dello stato salvato con i dispositivi giusti. |
| **Istantanee ad albero** | QEMU tiene solo istantanee in fila, dentro dischi QCOW2. Bisarca costruisce l'albero di VirtualBox con dischi differenziali, qualunque sia il formato, e comanda QEMU perché memoria e dischi siano dello stesso istante mentre la macchina continua a lavorare; quando se ne elimina una, i dischi si riuniscono anche a macchina accesa. |
| **Dischi ottici, floppy e tipi di disco** | Immagini ISO create dai file del computer (al posto dei VISO, che QEMU non legge), floppy FAT12 già formattati, i tipi Invariabile, Writethrough, Condivisibile e Collegamento multiplo di VirtualBox, e l'ingrandimento dei dischi VDI, VHD e VMDK, che `qemu-img` non fa. |
| **Schermo remoto a comando** | Il server VNC è di QEMU, che però lo apre solo all'avvio: un programma di Bisarca lo accende, lo spegne e ne cambia porta e password quando vuoi. |
| **Trascinamento di file** | Fra computer e macchina, nei due sensi, con un aiutante per gli ospiti Linux e uno per Windows, che fa cadere i file nel programma sotto il puntatore. Passa dall'agente di QEMU. |
| **Gestore file** | I file del computer e quelli della macchina affiancati, con copia, spostamento e proprietà. |
| **Registri della macchina** | Il visualizzatore e il registro degli eventi: QEMU li scrive in JSON, Bisarca li traduce in frasi (pausa, riavvii, spegnimenti, errori dei dischi). |
| **Utilizzo delle risorse** | Grafici, tabella ed esportazione. I numeri grezzi vengono dal sistema e da QEMU, che però non contava il traffico di rete: il contatore è nostro. Bisarca li legge ogni secondo e calcola percentuali e velocità. |
| **Appunti con le immagini** | Testo e immagini, con la direzione a scelta. Nella macchina serve spice-vdagent, che esisteva già. |
| **Cartelle condivise automatiche** | Montate da sole negli ospiti Linux e Windows (in Windows come unità, da `Z:` a scendere), smontate e rimontate quando si salva e si riprende lo stato. Il trasporto (virtio-9p e virtiofs) è di QEMU. |
| **Filtri USB** | I dispositivi che corrispondono a un filtro passano da soli alla macchina e poi tornano al computer. |
| **Installazione non presidiata** | File di risposta per Ubuntu, Debian, Fedora e Windows, con lettori ISO 9660 e UDF scritti da noi e la ISO originale mai modificata. |
| **Cifratura completa** | La cifratura LUKS è di QEMU; di Bisarca sono la conversione dei dischi, il cambio di password e la gestione dei cloni collegati. |
| **Finestra della macchina** | Menu, barra di stato, tasto Host, schermo intero, modalità scalata e più schermi. QEMU passa le immagini, anche 3D; tutto il resto è di Bisarca. |
| **Importazione OVA/OVF** | QEMU converte i dischi ma non legge le macchine. Di Bisarca sono il lettore degli archivi OVA, quello delle descrizioni OVF e delle impostazioni di VirtualBox, e il controllo delle impronte SHA. I dischi si convertono direttamente dall'archivio, senza estrarli prima. |
| **Istantanee di VirtualBox** | QEMU non sa leggere i dischi differenziali di VirtualBox: rifiuta VDI e VHD, e legge male i VMDK. Un convertitore in Rust li trasforma in differenziali QCOW2 con lo stesso contenuto. Nostri sono anche il lettore dei file `.vbox` e il passaggio delle variabili UEFI e del TPM. |
| **Esportazione OVA e OVF** | QEMU converte i dischi ma non conosce questi pacchetti. Nostri sono la descrizione della macchina nelle tre versioni del formato, con la configurazione completa per VirtualBox, e l'archivio, in cui i dischi si scrivono compressi direttamente al loro posto, senza copie provvisorie. |
| **Gestore delle macchine** | Impostazioni, procedura «Nuova», Clona, Sposta, Gruppi, strumento Rete, guida e controllo degli aggiornamenti. |

**Non sono nostri**, e li ringraziamo: QEMU, KVM, libslirp, SPICE e spice-vdagent, swtpm e libtpms, virtiofsd, WinFsp, i driver virtio-win, il firmware
edk2, GTK, rav1e e opus-rs.

## Differenze rispetto a VirtualBox

Le impostazioni sono le stesse, ma alcune voci corrispondono a funzioni di QEMU:

| Impostazione | In Bisarca VM |
|---|---|
| Schede di rete | i modelli di VirtualBox emulati da QEMU (PCnet-PCI II e FAST III, Intel PRO/1000 MT Desktop / T Server / MT Server, virtio-net, Ethernet USB) più e1000e e RTL8139 |
| Scheda grafica | VGA standard, VMSVGA, VirtIO GPU, QXL, Cirrus |
| Accelerazione 3D | solo con VirtIO GPU su Linux (virgl) |
| Schermo remoto | server VNC di QEMU (al posto di VRDP) |
| Sistema → Accelerazione | in più la scelta del motore: automatico, KVM, WHPX, emulazione TCG |
| Cifratura del disco | LUKS (AES-XTS a 256 o 128 bit) su tutti i dischi, password chiesta all'avvio e mai salvata; quelli in altri formati diventano QCOW2 |
| Finestra della macchina | di Bisarca, con il QEMU incluso; con un QEMU senza schermo D-Bus, o con `BISARCA_FINESTRA=qemu`, si usa quella di QEMU |

Confronto completo funzione per funzione: [CONFRONTO-QEMU-VIRTUALBOX.md](CONFRONTO-QEMU-VIRTUALBOX.md).

## Compilare e avviare

Servono Rust (1.89 o successivo), le librerie di sviluppo di GTK 4.6 o successivo e `nasm`
(per le parti veloci del codificatore video).

```sh
# Debian / Ubuntu / Mint
sudo apt install libgtk-4-dev nasm qemu-system-x86 qemu-utils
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

## Provarlo sul proprio computer (Linux)

In attesa dei pacchetti (tappa 3):

```sh
strumenti/installa-locale.sh            # controlla QEMU, qemu-img, qemu-io, swtpm, OVMF e KVM,
                                        # compila e aggiunge «Bisarca VM» al menu delle applicazioni
strumenti/installa-locale.sh --rimuovi  # toglie la voce dal menu
```

Le macchine vanno in `~/Bisarca VMs`, la configurazione in `~/.config/BisarcaVM`. VirtualBox e le sue
macchine non vengono toccati.
