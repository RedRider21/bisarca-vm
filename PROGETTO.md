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
| VirtualBox | QEMU | Linux | Windows |
|---|---|---|---|
| Dischi VDI/VMDK/VHD | qemu-img (legge i VDI originali) | ✅ | ✅ |
| Istantanee, cloni collegati | qcow2 interne / backing file | ✅ | ✅ |
| NAT + port forwarding | `-netdev user,hostfwd=` | ✅ | ✅ |
| Scheda con bridge / solo host | tap + bridge | ✅ (permessi) | ⚠️ TAP-Windows |
| Rete interna | socket mcast fra VM | ✅ | ✅ |
| Cartelle condivise | virtiofs / 9p / SMB | ✅ | ⚠️ SMB |
| Appunti, trascinamento, ridimensionamento | SPICE + spice-vdagent | ✅ | ✅ |
| USB host | passthrough / usbredir | ✅ | ⚠️ |
| Accelerazione 3D | virgl | ✅ | ❌ |
| Guest Additions | virtio-win, qemu-guest-agent, spice-guest-tools | ✅ | ✅ |
| Import/export OVA/OVF | parser OVF + qemu-img | ✅ | ✅ |
| **Import VM VirtualBox (.vbox)** | lettura XML + dischi | ✅ | ✅ |
| Seamless, VRDE, teleport | — | ❌ | ❌ |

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
- **Preferenze**: Generale, Input, Aggiornamento, Lingua, Schermo, Proxy...
- **Finestra VM**: menu File, Macchina, Visualizza, Inserimento, Dispositivi, Aiuto; barra di stato con icone
  dispositivi e "Ctrl destro" (tasto host); dialogo "nessun supporto di avvio" con scelta DVD.

## Tappe
1. **Finestra principale + Impostazioni + Nuova VM** (dati salvati in configurazione nostra); avvio VM con QEMU su Linux.
2. Finestra della VM (schermo, menu, barra di stato), istantanee, gestore supporti, rete.
3. Import da VirtualBox (.vbox/VDI) e OVA; porting Windows con installer che include QEMU.
4. CLI stile `VBoxManage`, traduzioni, documentazione.

## Architettura del codice (tappa 1)
- `src/vm.rs` modello di una VM (stesse impostazioni di VirtualBox, nomi dei dispositivi QEMU)
- `src/so.rs` catalogo SO ospiti con gli **stessi id OSType di VirtualBox** (import .vbox diretto)
- `src/config.rs` `Bisarca.json` (VM registrate, supporti, cartella macchine) + file `.bvm` JSON per VM;
  `BISARCA_USER_HOME` per una configurazione isolata; scrittura atomica
- `src/ui/` finestra principale (`finestra.rs`), barra menu dinamica per strumento (`menu.rs`),
  scheda Dettagli (`dettagli.rs`), icone incorporate (`icone.rs`, generate da `build.rs`), `data/style.css`
- Le azioni (gio::SimpleAction) comandano sia pulsanti sia menu: abilitare/disabilitare l'azione, non il widget.
- Attenzione GTK4: `vexpand` su un figlio si propaga ai contenitori (bug dell'anteprima risolto così).

## Finestra Impostazioni (0.2.0)
- `src/ui/impostazioni/`: `mod.rs` (finestra, Base/Esperto ricordata nella sessione, ricerca sui testi
  di ogni sezione, navigazione ↔ scorrimento, avvisi aggiornati ogni 0,5 s, OK con rinomina+salvataggio),
  `campi.rs` (gruppi, righe, tendine, cursore con barra verde/arancio/rossa), `generale.rs` (Generale,
  Sistema), `periferiche.rs` (Schermo, Audio, Rete + inoltro porte, Porte seriali), `archiviazione.rs`,
  `altre.rs` (USB con filtri dai dispositivi reali, Cartelle condivise, Interfaccia utente).
- Si modifica una copia della VM (`Rc<RefCell<Vm>>`); solo OK scrive su disco.
- `config::rinomina_vm`: come VirtualBox rinomina cartella e file .bvm e aggiorna i percorsi dei dischi.
- `host.rs` (RAM/CPU/interfacce/USB dell'host, anche Windows per la RAM), `supporti.rs` (`qemu-img info`).
- Modalità Base nasconde: Cifratura, Chipset, Puntamento, I/O APIC, Cap CPU, Accelerazione, Monitor,
  Schermo remoto, Registrazione, e le sezioni Porte seriali e Interfaccia utente.

## Importazione / esportazione (tappa 3, confermata con l'utente il 15/12/2026)
- Importa .ova/.ovf (VirtualBox, VMware...) con la stessa procedura guidata di VirtualBox.
- Importazione diretta delle VM VirtualBox esistenti: lettura .vbox + dischi VDI (usati così o convertiti in qcow2).
- Esporta .ova/.ovf standard, reimportabili in VirtualBox/VMware.

## Ambiente di sviluppo
- Rust 1.98.1, GTK 4.6.9 (`libgtk-4-dev`), QEMU 7.0, quickemu/quickget in /usr/local/bin.
- VirtualBox 7.2.24 installato come riferimento (copia di sicurezza della 6.1: `~/VirtualBox-backup-6.1-2026-12-15`).
- Per nuove schermate: Xephyr `:5` + VirtualBox con `VBOX_USER_HOME` isolato (MAI la configurazione reale)
  e `QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1`; pilotaggio XTest + AT-SPI.
