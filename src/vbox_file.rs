// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Importazione diretta delle macchine di VirtualBox: il file .vbox, i suoi
//! dischi con le istantanee, le variabili UEFI e il TPM. Qui si legge soltanto:
//! la macchina di VirtualBox resta com'è.

use std::fs;
use std::path::{Component, Path, PathBuf};

use gtk::glib;

use crate::config::Globale;
use crate::ovf::{self, Applicazione, Disco, Fonte, Macchina, PREFISSO};
use crate::vm::*;
use crate::xml::{self, Nodo};
use crate::{media, strati, vbox};

/// Variabili UEFI e TPM di adesso (`istantanea` None) o di un'istantanea.
#[derive(Clone, Debug, Default)]
pub struct Firmati {
    pub istantanea: Option<String>,
    pub uefi: Option<Vec<u8>>,
    /// (è un TPM 2.0, stato di libtpms)
    pub tpm: Option<(bool, Vec<u8>)>,
}

/// Cartella con la configurazione di VirtualBox.
fn cartella_virtualbox() -> PathBuf {
    if let Some(c) = std::env::var_os("VBOX_USER_HOME").filter(|c| !c.is_empty()) {
        return c.into();
    }
    let casa = glib::home_dir();
    [glib::user_config_dir().join("VirtualBox"), casa.join(".VirtualBox"), casa.join("Library/VirtualBox")]
        .into_iter()
        .find(|c| c.join("VirtualBox.xml").is_file())
        .unwrap_or_else(|| casa.join(".VirtualBox"))
}

fn leggi_xml(p: &Path) -> Result<Nodo, String> {
    let m = fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
    if m.len() > 32 << 20 {
        return Err("Il file non è una macchina di VirtualBox.".into());
    }
    let b = fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let n = xml::leggi(&b).map_err(|e| format!("Il file non è una macchina di VirtualBox: {e}."))?;
    if n.nome == "VirtualBox" { Ok(n) } else { Err("Il file non è una macchina di VirtualBox.".into()) }
}

fn registro() -> Option<(PathBuf, Nodo)> {
    let d = cartella_virtualbox();
    leggi_xml(&d.join("VirtualBox.xml")).ok().map(|n| (d, n))
}

fn elenco((dir, n): &(PathBuf, Nodo)) -> Vec<PathBuf> {
    let r = n.figlio("Global").and_then(|g| g.figlio("MachineRegistry"));
    r.iter().flat_map(|r| r.tutti("MachineEntry")).filter_map(|m| m.attr("src")).map(|s| dir.join(s)).collect()
}

/// Le macchine del VirtualBox di questo computer: (nome, file .vbox).
pub fn registrate() -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = registro()
        .iter()
        .flat_map(elenco)
        .filter(|p| p.is_file())
        .map(|p| (p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), p))
        .collect();
    v.sort_by_key(|x| x.0.to_lowercase());
    v
}

/// Un disco come lo descrive il registro dei supporti.
#[derive(Clone, Debug)]
struct Registrato {
    uuid: String,
    file: PathBuf,
    padre: Option<String>,
    tipo: String,
    cifrato: bool,
}

fn dischi_di(n: &Nodo, dir: &Path, padre: Option<&str>, v: &mut Vec<Registrato>) {
    for d in n.tutti("HardDisk") {
        let u = vbox::uuid(d.attr("uuid").unwrap_or(""));
        v.push(Registrato {
            uuid: u.clone(),
            file: dir.join(d.attr("location").unwrap_or("")),
            padre: padre.map(str::to_string),
            tipo: d.attr("type").unwrap_or("Normal").into(),
            cifrato: d.tutti("Property").any(|p| p.attr("name").is_some_and(|n| n.starts_with("CRYPT/"))),
        });
        dischi_di(d, dir, Some(&u), v);
    }
}

#[derive(Default)]
struct Supporti {
    dischi: Vec<Registrato>,
    /// Immagini di CD e floppy: (uuid, file).
    immagini: Vec<(String, PathBuf)>,
}

impl Supporti {
    fn aggiungi(&mut self, r: Option<&Nodo>, dir: &Path) {
        let Some(r) = r else { return };
        if let Some(h) = r.figlio("HardDisks") {
            let mut nuovi = Vec::new();
            dischi_di(h, dir, None, &mut nuovi);
            for d in nuovi {
                if !self.dischi.iter().any(|x| x.uuid == d.uuid) {
                    self.dischi.push(d);
                }
            }
        }
        for g in ["DVDImages", "FloppyImages"] {
            for i in r.figlio(g).iter().flat_map(|g| g.tutti("Image")) {
                self.immagini.push((vbox::uuid(i.attr("uuid").unwrap_or("")), dir.join(i.attr("location").unwrap_or(""))));
            }
        }
    }
    fn disco(&self, u: &str) -> Option<&Registrato> {
        self.dischi.iter().find(|d| d.uuid == u)
    }
}

/// La macchina è accesa in VirtualBox: i suoi dischi stanno cambiando.
fn accesa(uuid: &str) -> bool {
    let Ok(v) = fs::read_dir("/proc") else { return false };
    v.flatten().any(|e| {
        let r = fs::read(e.path().join("cmdline")).unwrap_or_default();
        let r = String::from_utf8_lossy(&r).to_lowercase();
        ["virtualboxvm", "vboxheadless", "vboxsdl"].iter().any(|p| r.split('\0').next().unwrap_or("").ends_with(p)) && r.contains(uuid)
    })
}

/// L'UUID che fa vedere al sistema lo stesso valore di prima (ci si legano le
/// licenze). VirtualBox scrive i primi tre campi rovesciati o no secondo
/// `SmbiosUuidLittleEndian`, e dichiara SMBIOS 2.5; QEMU li rovescia sempre e
/// dichiara una versione più nuova. Windows legge i byte come sono, Linux li
/// interpreta secondo la versione: misurato con tutti e due i valori.
fn uuid_hardware(m: &Nodo) -> String {
    let hw = m.figlio("Hardware");
    let u = hw.and_then(|h| h.attr("uuid")).or(m.attr("uuid")).map(vbox::uuid).unwrap_or_default();
    let rovesciati = hw.and_then(|h| h.figlio("BIOS")).and_then(|b| b.figlio("SmbiosUuidLittleEndian")).and_then(|s| s.si("enabled")) == Some(true);
    let windows = crate::so::cerca(m.attr("OSType").unwrap_or("")).famiglia == "Microsoft Windows";
    if windows == rovesciati || u.len() != 36 || !u.is_ascii() {
        return u;
    }
    let gira = |s: &str| (0..s.len() / 2).rev().map(|i| &s[i * 2..i * 2 + 2]).collect::<String>();
    format!("{}-{}-{}{}", gira(&u[..8]), gira(&u[9..13]), gira(&u[14..18]), &u[18..])
}

/// Contenuto di una variabile UEFI, dal formato «autenticato» di edk2.
fn variabile(b: &[u8], nome: &str) -> Option<Vec<u8>> {
    let cerca: Vec<u8> = nome.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let n = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()) as usize);
    let mut i = 0x64;
    while b.get(i..i + 2) == Some(&[0xaa, 0x55]) {
        let (ln, ld) = (n(i + 36)?, n(i + 40)?);
        let dati = i.checked_add(60)?.checked_add(ln)?;
        let fine = dati.checked_add(ld)?;
        // 0x3f: valida, non sostituita né cancellata
        if b.get(i + 2) == Some(&0x3f) && b.get(i + 60..dati) == Some(&cerca) {
            return b.get(dati..fine).map(<[u8]>::to_vec);
        }
        i = fine.next_multiple_of(4);
    }
    None
}

/// Legge un file .nvram: le sole variabili UEFI, o un archivio che ha anche il TPM.
fn leggi_nvram(p: &Path) -> Option<Firmati> {
    if fs::metadata(p).ok()?.len() > 64 << 20 {
        return None;
    }
    let b = fs::read(p).ok()?;
    let mut f = Firmati::default();
    if b.get(0x28..0x2c) == Some(b"_FVH") {
        f.uefi = Some(b);
        return Some(f);
    }
    for v in ovf::voci_tar(&mut fs::File::open(p).ok()?).ok()? {
        let dati = || b.get(v.inizio as usize..(v.inizio + v.lungo) as usize).map(<[u8]>::to_vec);
        if v.nome == "efi/nvram" {
            f.uefi = dati().filter(|d| d.get(0x28..0x2c) == Some(b"_FVH"));
        } else if v.nome.ends_with("/permall") {
            // la 2.0 comincia col suo segno; la 1.2 no
            f.tpm = dati().filter(|d| d.len() > 16).map(|d| (d.get(2..6) == Some(&[0xab, 0x36, 0x47, 0x23]), d));
        }
    }
    Some(f)
}

/// Le variabili si possono usare se il volume è fatto come quello del nostro firmware.
pub fn uefi_compatibile(nostro: &[u8], b: &[u8]) -> bool {
    b.len() == nostro.len() && b.get(..0x60) == nostro.get(..0x60)
}

/// Lo stato del TPM come lo vuole swtpm: (nome del file, contenuto).
pub fn stato_tpm(due: bool, dati: &[u8]) -> (&'static str, Vec<u8>) {
    let lungo = dati.len() as u32;
    let mut v = vec![2, 1, 0, 10, 0, 0];
    v.extend((lungo + 16).to_be_bytes());
    v.extend([0, 1]);
    v.extend(lungo.to_be_bytes());
    v.extend(dati);
    (if due { "tpm2-00.permall" } else { "tpm-00.permall" }, v)
}

fn nvram(m: &Nodo) -> Option<&str> {
    let hw = m.figlio("Hardware")?;
    hw.figlio("NVRAM").or_else(|| hw.figlio("BIOS")?.figlio("NVRAM"))?.attr("path").filter(|p| !p.is_empty())
}

/// Legge un file .vbox. Non scrive niente.
pub fn leggi(file: &Path, glob: &Globale) -> Result<Applicazione, String> {
    let file = fs::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let radice = leggi_xml(&file)?;
    if radice.figlio("MachineEncrypted").is_some() {
        return Err("La macchina è cifrata: in VirtualBox togli prima la cifratura (Impostazioni → Generale → Cifratura disco), poi importala.".into());
    }
    let m = radice.figlio("Machine").ok_or("Il file non è una macchina di VirtualBox.")?;
    let mut m = m.clone();
    // la versione sta nell'elemento esterno
    if let Some(v) = radice.attr("version") {
        m.attributi.push(("version".into(), v.into()));
    }
    let dir = file.parent().unwrap_or(Path::new("/")).to_path_buf();
    let uuid = vbox::uuid(m.attr("uuid").unwrap_or(""));
    if uuid.len() == 36 && accesa(&uuid) {
        return Err("La macchina è accesa in VirtualBox: spegnila prima di importarla.".into());
    }
    let reg = registro();
    let sue = reg.as_ref().map(elenco).unwrap_or_default();
    // una macchina di questo computer tiene i suoi collegamenti; una arrivata
    // da fuori no, come un file OVA
    let mia = sue.iter().any(|p| fs::canonicalize(p).is_ok_and(|p| p == file));

    let mut supporti = Supporti::default();
    supporti.aggiungi(m.figlio("MediaRegistry"), &dir);
    if mia {
        // registri del programma e delle altre macchine: basi dei cloni collegati, ISO
        if let Some((d, n)) = &reg {
            supporti.aggiungi(n.figlio("Global").and_then(|g| g.figlio("MediaRegistry")), d);
        }
        for p in sue.iter().filter(|p| **p != file) {
            if let Ok(n) = leggi_xml(p) {
                supporti.aggiungi(n.figlio("Machine").and_then(|m| m.figlio("MediaRegistry")), p.parent().unwrap_or(Path::new("/")));
            }
        }
    }

    // ---- la macchina e le sue istantanee ----
    let mut avvisi = Vec::new();
    let mut vm = vbox::macchina(&m);
    vm.uuid_hardware = uuid_hardware(&m);
    let mut firmati = Vec::new();
    let vicino = file.with_extension("nvram");
    let mut leggi_firmati = |p: Option<PathBuf>, istantanea: Option<String>| {
        if let Some(f) = p.filter(|p| p.is_file()).and_then(|p| leggi_nvram(&p)) {
            firmati.push(Firmati { istantanea, ..f });
        }
    };
    leggi_firmati(Some(nvram(&m).map(|p| dir.join(p)).unwrap_or(vicino)), None);
    let mut accese = Vec::new();
    if let Some(s) = m.figlio("Snapshot") {
        vm.istantanee = Some(istantanea(s, &m, &vm, &dir, &mut accese, &mut leggi_firmati));
        vm.istantanea_corrente = m.attr("currentSnapshot").map(vbox::uuid).filter(|u| vm.istantanee.as_ref().unwrap().trova(u).is_some());
        vm.dischi_modificati = m.si("currentStateModified").unwrap_or(true);
    }
    for f in &firmati {
        if let Some(b) = &f.uefi {
            let sicuro = variabile(b, "SecureBootEnable").is_some_and(|v| v == [1]) && variabile(b, "PK").is_some();
            match &f.istantanea {
                None => vm.sistema.secure_boot = sicuro,
                Some(u) => {
                    if let Some(x) = vm.istantanee.as_mut().and_then(|r| r.trova_mut(u)).and_then(|i| i.macchina.as_mut()) {
                        x.sistema.secure_boot = sicuro;
                    }
                }
            }
        }
    }
    if m.attr("stateFile").is_some_and(|s| !s.is_empty()) {
        avvisi.push(format!("«{}» ha uno stato salvato, che solo VirtualBox può riprendere: in Bisarca ripartirà come dopo uno spegnimento improvviso. Per non perdere il lavoro aperto, avviala in VirtualBox, spegnila e poi importala.", vm.nome));
    }
    if !accese.is_empty() {
        avvisi.push(format!("Le istantanee fatte a macchina accesa ({}) si importano senza la memoria: ripristinandole, la macchina ripartirà dal disco di quel momento.", accese.join(", ")));
    }

    // ---- dischi: le basi prima dei differenziali ----
    let mut dischi: Vec<Disco> = Vec::new();
    let mut errore = None;
    let mut mancanti: Vec<String> = Vec::new();
    vm.per_ogni(&mut |v| {
        for d in v.archiviazione.iter_mut().flat_map(|c| &mut c.dispositivi) {
            let Some(u) = d.supporto.as_deref().and_then(|s| s.strip_prefix(vbox::PREFISSO_UUID)) else { continue };
            if d.tipo == TipoDispositivo::DiscoFisso {
                match aggiungi_disco(u, &supporti, &mut dischi, (!mia).then_some(dir.as_path())) {
                    Ok(i) => d.supporto = Some(format!("{PREFISSO}{i}")),
                    Err(e) => {
                        errore.get_or_insert(e);
                    }
                }
                continue;
            }
            // le immagini si usano dove stanno, come fa VirtualBox
            let f = supporti.immagini.iter().find(|i| i.0 == u).map(|i| &i.1);
            let viso = f.is_some_and(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("viso")));
            let buono = f.filter(|f| f.is_file() && !viso && (mia || dentro(f, &dir)));
            if buono.is_none() {
                let n = f.and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| u.into());
                if !mancanti.contains(&n) {
                    mancanti.push(n);
                }
            }
            d.supporto = buono.map(|f| f.to_string_lossy().into_owned());
        }
    });
    if let Some(e) = errore {
        return Err(e);
    }
    if !mancanti.is_empty() {
        avvisi.push(format!("Il lettore resta vuoto per le immagini che non ci sono o che Bisarca non può usare: {}.", mancanti.join(", ")));
    }
    if dischi.iter().any(|d| d.tipo == media::CONDIVISIBILE) {
        avvisi.push("Un disco condivisibile viene copiato come disco Writethrough, usato solo da questa macchina.".into());
        dischi.iter_mut().filter(|d| d.tipo == media::CONDIVISIBILE).for_each(|d| d.tipo = media::WRITETHROUGH.into());
    }

    // ---- ciò che dipende dal computer ----
    let interfacce = crate::host::interfacce_rete();
    if mia {
        ovf::adatta_reti(&mut vm, glob, &interfacce, &mut avvisi);
    } else {
        ovf::rendi_portabile(&mut vm, &mut avvisi);
        ovf::adatta_reti(&mut vm, glob, &interfacce, &mut avvisi);
    }
    if let Some(r) = vm.istantanee.as_mut() {
        r.per_ogni(&mut |v| {
            if !mia {
                ovf::rendi_portabile(v, &mut Vec::new());
            }
            ovf::adatta_reti(v, glob, &interfacce, &mut Vec::new());
        });
    }
    vm.nome = ovf::nome_libero(&vm.nome, &glob.cartella_macchine, &ovf::nomi_usati(glob));
    let macchina = Macchina {
        vm,
        prodotto: String::new(),
        indirizzo_prodotto: String::new(),
        venditore: String::new(),
        indirizzo_venditore: String::new(),
        versione: String::new(),
        licenza: String::new(),
        cartella: glob.cartella_macchine.clone(),
        vbox: Some(m),
        firmati,
    };
    Ok(Applicazione { fonte: Fonte::Cartella(dir), dischi, macchine: vec![macchina], manifesto: Vec::new(), firmata: false, avvisi, virtualbox: true })
}

fn dentro(f: &Path, dir: &Path) -> bool {
    !f.components().any(|c| c == Component::ParentDir) && fs::canonicalize(f).is_ok_and(|f| f.starts_with(dir))
}

fn istantanea(s: &Nodo, m: &Nodo, adesso: &Vm, dir: &Path, accese: &mut Vec<String>, firmati: &mut dyn FnMut(Option<PathBuf>, Option<String>)) -> Istantanea {
    let uuid = vbox::uuid(s.attr("uuid").unwrap_or(""));
    // dentro c'è lo stesso `Hardware` della macchina, ma non il tipo di sistema
    let mut n = s.clone();
    n.figli.retain(|f| f.nome != "Snapshots" && f.nome != "Description");
    n.attributi.retain(|a| a.0 != "name" && a.0 != "uuid");
    n.attributi.extend(m.attributi.iter().filter(|a| ["uuid", "OSType", "version", "name"].contains(&a.0.as_str())).cloned());
    let mut vm = vbox::macchina(&n);
    vm.uuid_hardware = uuid_hardware(&n);
    vm.descrizione = adesso.descrizione.clone();
    vm.gruppo = adesso.gruppo.clone();
    let nome = s.attr("name").unwrap_or("").to_string();
    if s.attr("stateFile").is_some_and(|f| !f.is_empty()) {
        accese.push(format!("«{nome}»"));
    }
    firmati(nvram(s).map(|p| dir.join(p)), Some(uuid.clone()));
    Istantanea {
        uuid,
        nome,
        descrizione: s.testo_di("Description").unwrap_or("").into(),
        creata: s.attr("timeStamp").and_then(|t| glib::DateTime::from_iso8601(t, None).ok()).map(|d| d.to_unix()).unwrap_or(0),
        online: false,
        macchina: Some(Box::new(vm)),
        interrotta: false,
        figli: s.figlio("Snapshots").iter().flat_map(|f| f.tutti("Snapshot")).map(|f| istantanea(f, m, adesso, dir, accese, firmati)).collect(),
    }
}

/// Mette nell'elenco un disco dopo le sue basi e ne dà il posto.
fn aggiungi_disco(u: &str, s: &Supporti, dischi: &mut Vec<Disco>, solo_in: Option<&Path>) -> Result<usize, String> {
    if let Some(i) = dischi.iter().position(|d| d.uuid == u) {
        return Ok(i);
    }
    let r = s.disco(u).ok_or_else(|| format!("Un disco della macchina non è nel registro di VirtualBox ({u}): apri la macchina in VirtualBox e controlla l'archiviazione."))?;
    let nome = r.file.display();
    let info = fs::metadata(&r.file).ok().filter(|m| m.is_file()).ok_or_else(|| format!("Manca il disco «{nome}»."))?;
    if r.cifrato {
        return Err(format!("Il disco «{nome}» è cifrato: in VirtualBox togli prima la cifratura (Impostazioni → Generale → Cifratura disco), poi importa la macchina."));
    }
    let padre = r.padre.as_deref().map(|p| aggiungi_disco(p, s, dischi, solo_in)).transpose()?;
    let t = strati::identita(&r.file).map_err(|e| format!("{nome}: {e}"))?;
    if let Some(dir) = solo_in {
        if !dentro(&r.file, dir) {
            return Err(format!("Il disco «{nome}» è fuori dalla cartella della macchina. Se la macchina è tua, aggiungila prima a VirtualBox (Macchina → Apri)."));
        }
        ovf::controlla_disco(&r.file)?;
    }
    if let Some(p) = padre {
        let base = dischi[p].percorso.as_ref().unwrap();
        // l'impronta di modifica non conta: con le istantanee fatte a macchina
        // accesa VirtualBox stesso la lascia diversa
        if let (Some(t), Ok(Some(b))) = (&t, strati::identita(base)) {
            if t.base.as_ref() != Some(&b.uuid) {
                return Err(format!("Il disco «{nome}» non è nato dal disco «{}» che VirtualBox indica come sua base.", base.display()));
            }
        }
    } else if t.as_ref().is_some_and(|t| t.base.is_some()) {
        return Err(format!("Il disco «{nome}» è un differenziale, ma VirtualBox non indica il suo disco di base."));
    }
    dischi.push(Disco {
        id: u.into(),
        capacita: info.len(),
        uuid: u.into(),
        tipo: match r.tipo.as_str() {
            "Immutable" | "Readonly" => media::INVARIABILE,
            "Writethrough" => media::WRITETHROUGH,
            "Shareable" => media::CONDIVISIBILE,
            "MultiAttach" => media::MULTIPLO,
            _ => media::NORMALE,
        }
        .into(),
        percorso: Some(r.file.clone()),
        padre,
        ..Default::default()
    });
    Ok(dischi.len() - 1)
}

/// Scrive variabili UEFI e TPM accanto alla macchina importata. Dà un avviso
/// se le variabili sono fatte in un altro modo e si parte da zero.
pub fn scrivi_firmati(vm: &Vm, percorso: &Path, firmati: &[Firmati], modello: Option<&[u8]>) -> Result<(), String> {
    for f in firmati {
        let (nv, tpm) = match &f.istantanea {
            None => (crate::esecuzione::file_nvram(percorso), percorso.with_file_name("tpm")),
            Some(u) => (crate::istantanee::accessorio(vm, percorso, u, "nvram"), crate::istantanee::accessorio(vm, percorso, u, "tpm")),
        };
        if let Some(b) = f.uefi.as_ref().filter(|b| modello.is_some_and(|m| uefi_compatibile(m, b))) {
            if let Some(d) = nv.parent() {
                fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            fs::write(&nv, b).map_err(|e| format!("{}: {e}", nv.display()))?;
        }
        if let Some((due, b)) = &f.tpm {
            let (nome, dati) = stato_tpm(*due, b);
            fs::create_dir_all(&tpm).map_err(|e| format!("{}: {e}", tpm.display()))?;
            crate::esecuzione::scrivi_privato(&tpm.join(nome), &dati).map_err(|e| format!("{}: {e}", tpm.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::clonazione::CriterioMac;
    use crate::ovf::Opzioni;
    use crate::supporti;
    use crate::strati::test::scrivi;
    use std::process::Command;
    use std::sync::atomic::AtomicBool;

    fn qemu(a: &[&str]) {
        let o = Command::new(supporti::qemu_img()).args(a).output().unwrap();
        assert!(o.status.success(), "{a:?}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    }

    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    fn op(istantanee: bool, qcow2: bool) -> Opzioni {
        Opzioni { mac: CriterioMac::Nuovi, qcow2, dati_aggiuntivi: false, istantanee }
    }

    const NO: AtomicBool = AtomicBool::new(false);

    /// Una variabile UEFI nel formato di edk2.
    fn var(nome: &str, dati: &[u8]) -> Vec<u8> {
        let n: Vec<u8> = nome.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let mut v = vec![0xaa, 0x55, 0x3f, 0];
        v.resize(36, 0);
        v.extend((n.len() as u32).to_le_bytes());
        v.extend((dati.len() as u32).to_le_bytes());
        v.resize(60, 0);
        v.extend(&n);
        v.extend(dati);
        v.resize(v.len().next_multiple_of(4), 0xff);
        v
    }

    fn macchina_di_prova(d: &Path) -> PathBuf {
        let c = d.join("Mia");
        fs::create_dir_all(c.join("Snapshots")).unwrap();
        scrivi(&c.join("a.vdi"), 1, 1, None, 4 << 20, &[Some(Some(1)), Some(Some(2)), None, None]);
        scrivi(&c.join("Snapshots/{u2}.vdi"), 4, 2, Some(1), 4 << 20, &[None, Some(Some(3)), None, None]);
        scrivi(&c.join("Snapshots/{u3}.vdi"), 4, 3, Some(1), 4 << 20, &[Some(None), None, Some(Some(4)), None]);
        let hw = |ram: u32, u: &str| {
            format!(
                r#"<Hardware><Memory RAMSize="{ram}"/><Network><Adapter slot="0" enabled="true" MACAddress="0800270A0B0C" type="82540EM"><NAT/></Adapter></Network>
                <SharedFolders><SharedFolder name="c" hostPath="/x"/></SharedFolders><Firmware type="EFI"/>
                <StorageControllers><StorageController name="S" type="AHCI" PortCount="2"><AttachedDevice type="HardDisk" port="0" device="0"><Image uuid="{{{u}}}"/></AttachedDevice>
                <AttachedDevice type="DVD" port="1" device="0"><Image uuid="{{cd}}"/></AttachedDevice></StorageController></StorageControllers></Hardware>"#
            )
        };
        let x = format!(
            r#"<VirtualBox version="1.19-linux"><Machine uuid="{{01020304-0506-0708-090a-0b0c0d0e0f10}}" name="Mia" OSType="Debian_64" currentSnapshot="{{S1}}" stateFile="Snapshots/x.sav">
            <MediaRegistry><HardDisks><HardDisk uuid="{{u1}}" location="a.vdi" format="VDI" type="Normal"><HardDisk uuid="{{u2}}" location="Snapshots/{{u2}}.vdi" format="VDI"/><HardDisk uuid="{{u3}}" location="Snapshots/{{u3}}.vdi" format="VDI"/></HardDisk></HardDisks>
            <DVDImages><Image uuid="{{cd}}" location="/non/esiste.iso"/></DVDImages></MediaRegistry>
            <Snapshot uuid="{{S1}}" name="Prima" timeStamp="2026-12-28T17:57:46Z"><Description>x</Description>{}<Snapshots><Snapshot uuid="{{S2}}" name="Dopo" timeStamp="2026-12-28T17:57:47Z" stateFile="y">{}</Snapshot></Snapshots></Snapshot>{}</Machine></VirtualBox>"#,
            hw(512, "u1"),
            hw(640, "u2"),
            hw(768, "u3")
        );
        let f = c.join("Mia.vbox");
        fs::write(&f, x).unwrap();
        f
    }

    #[test]
    fn macchina_con_istantanee() {
        let d = std::env::temp_dir().join(format!("bisarca-vbox-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let f = macchina_di_prova(&d);
        let glob = Globale { cartella_macchine: d.join("VM"), ..Default::default() };
        let mut app = leggi(&f, &glob).unwrap();
        assert_eq!((app.dischi.len(), app.dischi[0].padre, app.dischi[1].padre), (3, None, Some(0)));
        let m = &app.macchine[0].vm;
        let u = |so: &str, si: bool| uuid_hardware(&xml::leggi(format!(r#"<Machine uuid="{{01020304-0506-0708-090a-0b0c0d0e0f10}}" OSType="{so}"><Hardware><BIOS><SmbiosUuidLittleEndian enabled="{si}"/></BIOS></Hardware></Machine>"#).as_bytes()).unwrap());
        let (diritto, girato) = ("01020304-0506-0708-090a-0b0c0d0e0f10", "04030201-0605-0807-090a-0b0c0d0e0f10");
        assert_eq!((u("Debian_64", true).as_str(), u("Debian_64", false).as_str()), (girato, diritto));
        assert_eq!((u("Windows10_64", true).as_str(), u("Windows10_64", false).as_str()), (diritto, girato));
        assert_eq!(m.uuid_hardware, diritto);
        // arriva da fuori: niente cartelle condivise, nemmeno nelle istantanee
        assert!(m.tutte().iter().all(|v| v.cartelle_condivise.is_empty()));
        let r = m.istantanee.as_ref().unwrap();
        assert_eq!((r.nome.as_str(), r.descrizione.as_str(), r.creata, r.figli[0].nome.as_str()), ("Prima", "x", 1798480666, "Dopo"));
        assert_eq!((r.macchina.as_ref().unwrap().sistema.memoria_mb, r.macchina.as_ref().unwrap().tipo_so.as_str()), (512, "Debian_64"));
        assert_eq!(m.istantanea_corrente.as_deref(), Some("s1"));
        let a = app.avvisi.join("\n");
        assert!(a.contains("stato salvato") && a.contains("«Dopo»") && a.contains("esiste.iso"), "{a}");
        assert_eq!(app.nome_disco(2), "a.vdi");

        // UEFI e TPM di adesso e di un'istantanea
        let modello = crate::qemu::Ovmf::cerca().map(|o| fs::read(o.variabili).unwrap());
        app.macchine[0].firmati = vec![
            Firmati { istantanea: None, uefi: modello.clone(), tpm: Some((true, vec![7; 20])) },
            Firmati { istantanea: Some("s2".into()), uefi: Some(vec![0; 9]), tpm: Some((false, vec![8; 20])) },
        ];

        // ---- con le istantanee ----
        let piani = app.prepara(&app.macchine, &[(0, 2, "disco mio.x".into())], &op(true, true), &glob).unwrap();
        app.importa(&piani, &|_| {}, &NO).unwrap();
        let vm = crate::config::carica_vm(&piani[0].percorso_vm).unwrap();
        let casa = piani[0].percorso_vm.parent().unwrap();
        let disco = |v: &Vm| v.archiviazione[0].dispositivi[0].supporto.clone().unwrap();
        let i = vm.istantanee.as_ref().unwrap();
        let (prima, dopo) = (i.macchina.as_deref().unwrap(), i.figli[0].macchina.as_deref().unwrap());
        assert_eq!(disco(prima), s(&casa.join("disco mio.qcow2")));
        assert_eq!((supporti::base(Path::new(&disco(&vm))), supporti::base(Path::new(&disco(dopo)))), (Some(disco(prima).into()), Some(disco(prima).into())));
        // lo stesso indirizzo nuovo ovunque
        assert!(vm.rete[0].mac != "0800270A0B0C" && vm.rete[0].mac == prima.rete[0].mac && prima.uuid == vm.uuid);
        let byte = |f: &str| {
            let g = d.join("g.raw");
            qemu(&["convert", "-O", "raw", f, &s(&g)]);
            let b = fs::read(g).unwrap();
            [b[0], b[1 << 20], b[2 << 20], b[3 << 20]]
        };
        assert_eq!((byte(&disco(prima)), byte(&disco(dopo)), byte(&disco(&vm))), ([1, 2, 0, 0], [1, 3, 0, 0], [0, 2, 4, 0]));
        assert_eq!(fs::read(casa.join("tpm/tpm2-00.permall")).unwrap()[..18], [2, 1, 0, 10, 0, 0, 0, 0, 0, 36, 0, 1, 0, 0, 0, 20, 7, 7]);
        assert!(crate::istantanee::accessorio(&vm, &piani[0].percorso_vm, "s2", "tpm").join("tpm-00.permall").is_file());
        assert_eq!(crate::esecuzione::file_nvram(&piani[0].percorso_vm).is_file(), modello.is_some());
        assert!(!crate::istantanee::accessorio(&vm, &piani[0].percorso_vm, "s2", "nvram").exists(), "variabili di un'altra misura");
        // l'albero importato funziona come uno di Bisarca
        crate::istantanee::ripristina(&piani[0].percorso_vm, "s2", &Default::default()).unwrap();
        assert_eq!(byte(&disco(&crate::config::carica_vm(&piani[0].percorso_vm).unwrap())), [1, 3, 0, 0]);

        // ---- solo adesso, nel formato di partenza ----
        let glob = Globale { cartella_macchine: d.join("VM2"), ..Default::default() };
        let mut app = leggi(&f, &glob).unwrap();
        let piani = app.prepara(&app.macchine, &[], &op(false, false), &glob).unwrap();
        app.importa(&piani, &|_| {}, &NO).unwrap();
        let vm = crate::config::carica_vm(&piani[0].percorso_vm).unwrap();
        assert!(vm.istantanee.is_none() && vm.istantanea_corrente.is_none());
        assert_eq!(disco(&vm), s(&d.join("VM2/Mia/a.vdi")));
        assert_eq!(byte(&disco(&vm)), [0, 2, 4, 0]);
        assert_eq!(fs::read_dir(d.join("VM2/Mia")).unwrap().count(), 2, "restano file provvisori");

        // un disco Invariabile resta base di un differenziale anche da solo
        app.dischi[0].tipo = media::INVARIABILE.into();
        let glob = Globale { cartella_macchine: d.join("VM3"), ..Default::default() };
        let piani = app.prepara(&{ let mut m = app.macchine.clone(); m[0].cartella = d.join("VM3"); m }, &[], &op(false, true), &glob).unwrap();
        app.importa(&piani, &|_| {}, &NO).unwrap();
        assert_eq!(piani[0].copie.len(), 2);
        let mut g = glob.clone();
        ovf::registra(&mut g, &piani, &app);
        assert_eq!(g.supporto(&s(&d.join("VM3/Mia/a.qcow2"))).unwrap().tipo, media::INVARIABILE);

        // l'originale non è cambiato; una base modificata dopo si rifiuta
        scrivi(&d.join("Mia/a.vdi"), 1, 9, None, 4 << 20, &[None; 4]);
        assert!(leggi(&f, &glob).unwrap_err().contains("non è nato"));
        fs::remove_file(d.join("Mia/a.vdi")).unwrap();
        assert!(leggi(&f, &glob).unwrap_err().contains("Manca il disco"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn file_rifiutati_e_variabili() {
        let d = std::env::temp_dir().join(format!("bisarca-vbox-no-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("m")).unwrap();
        let glob = Globale { cartella_macchine: d.join("VM"), ..Default::default() };
        let prova = |x: &str| {
            fs::write(d.join("m/x.vbox"), x).unwrap();
            leggi(&d.join("m/x.vbox"), &glob).unwrap_err()
        };
        let con = |disco: &str| format!(r#"<VirtualBox><Machine name="x"><MediaRegistry><HardDisks>{disco}</HardDisks></MediaRegistry><Hardware><StorageControllers><StorageController type="AHCI" name="S"><AttachedDevice type="HardDisk" port="0"><Image uuid="{{u}}"/></AttachedDevice></StorageController></StorageControllers></Hardware></Machine></VirtualBox>"#);
        assert!(prova("ciao").contains("non è una macchina"));
        assert!(prova("<VirtualBox><MachineEncrypted/></VirtualBox>").contains("cifrata"));
        assert!(prova(&con("")).contains("non è nel registro"));
        // un file del computer spacciato per disco
        fs::write(d.join("segreto"), [1u8; 1024]).unwrap();
        fs::write(d.join("m/dentro"), [1u8; 1024]).unwrap();
        for l in ["../segreto", &s(&d.join("segreto"))] {
            assert!(prova(&con(&format!(r#"<HardDisk uuid="{{u}}" location="{l}"/>"#))).contains("fuori dalla cartella"));
        }
        assert!(prova(&con(r#"<HardDisk uuid="{u}" location="dentro"/>"#)).contains("non è riconosciuto"));
        assert!(prova(&con(r#"<HardDisk uuid="{u}" location="dentro"><Property name="CRYPT/KeyStore" value="x"/></HardDisk>"#)).contains("cifrato"));

        let mut b = vec![0u8; 0x64];
        b.extend(var("PK", &[5; 7]));
        b.extend(var("SecureBootEnable", &[1]));
        assert_eq!((variabile(&b, "SecureBootEnable"), variabile(&b, "PK").map(|v| v.len()), variabile(&b, "db")), (Some(vec![1]), Some(7), None));
        // cancellata, troncata
        b[0x66] = 0x3c;
        assert_eq!(variabile(&b, "PK"), None);
        b[0x64 + 40..0x64 + 44].copy_from_slice(&[0xff; 4]);
        assert_eq!(variabile(&b, "SecureBootEnable"), None);
        fs::remove_dir_all(d).unwrap();
    }

    /// `BISARCA_VBOX=<file.vbox> [BISARCA_VBOX_RIF=<cartella>] cargo test -- --ignored --nocapture vbox_vera`:
    /// i dischi importati si confrontano con `<nome del disco>.raw`.
    #[test]
    #[ignore]
    fn vbox_vera() {
        let f = PathBuf::from(std::env::var("BISARCA_VBOX").expect("BISARCA_VBOX"));
        let rif = std::env::var("BISARCA_VBOX_RIF").map(PathBuf::from).ok();
        let d = f.parent().unwrap().with_file_name(format!("importata-{}", std::process::id()));
        for (n, (ist, qcow2)) in [(true, true), (true, false), (false, true), (false, false)].into_iter().enumerate() {
            let glob = Globale { cartella_macchine: d.join(n.to_string()), ..Default::default() };
            let app = leggi(&f, &glob).unwrap();
            if n == 0 {
                println!("avvisi: {:#?}\n{}", app.avvisi, serde_json::to_string(&app.macchine[0].vm).unwrap());
            }
            let piani = app.prepara(&app.macchine, &[], &op(ist, qcow2), &glob).unwrap();
            let t = std::time::Instant::now();
            let ultimo = std::cell::Cell::new(0.0);
            app.importa(&piani, &|x| { assert!(x >= ultimo.get() - 1e-9 && x <= 1.0 + 1e-9, "{x} dopo {}", ultimo.get()); ultimo.set(x) }, &NO).unwrap();
            println!("istantanee {ist}, qcow2 {qcow2}: {:?}", t.elapsed());
            for (i, a) in &piani[0].copie {
                let nome = app.dischi[*i].percorso.as_ref().unwrap().file_name().unwrap().to_string_lossy().into_owned();
                print!("  {nome} → {}", a.file_name().unwrap().to_string_lossy());
                if let Some(r) = rif.as_ref().map(|r| r.join(format!("{nome}.raw"))).filter(|r| r.is_file()) {
                    qemu(&["compare", "-f", "raw", "-F", &supporti::formato_qemu(a), &s(&r), &s(a)]);
                    print!("  identico");
                }
                if a.extension().is_some_and(|e| e == "qcow2") {
                    qemu(&["check", &s(a)]);
                }
                println!();
            }
        }
        fs::remove_dir_all(d).unwrap();
    }

    /// Un Windows vero preparato con VirtualBox: importato in `BISARCA_FUORI` e avviato
    /// fino alla risposta dell'agente, poi resta acceso finché non compare «basta».
    /// `BISARCA_VBOX=<file.vbox> BISARCA_FUORI=<cartella> cargo test -- --ignored --nocapture windows_da_virtualbox`
    #[test]
    #[ignore]
    #[cfg(unix)]
    fn windows_da_virtualbox() {
        use crate::esecuzione::*;
        use std::time::{Duration, Instant};
        let (Some(f), Some(fuori)) = (std::env::var_os("BISARCA_VBOX").map(PathBuf::from), std::env::var_os("BISARCA_FUORI").map(PathBuf::from)) else { return };
        let glob = Globale { cartella_macchine: fuori.clone(), ..Default::default() };
        let app = leggi(&f, &glob).unwrap();
        println!("avvisi: {:#?}", app.avvisi);
        let piani = app.prepara(&app.macchine, &[], &op(true, true), &glob).unwrap();
        let t = Instant::now();
        app.importa(&piani, &|_| (), &NO).unwrap();
        println!("importata in {:.0} s", t.elapsed().as_secs_f32());
        let vm = crate::config::carica_vm(&piani[0].percorso_vm).unwrap();
        println!("{}", serde_json::to_string(&vm).unwrap());
        let (mut s, avvisi) = avvia(&vm, &piani[0].percorso_vm, crate::qemu::Schermata::Nessuna, &Default::default()).unwrap();
        println!("avvisi: {avvisi:?}\nCARTELLA {}", cartella_run(&vm.uuid).display());
        let qga = cartella_run(&vm.uuid).join("qga.sock");
        let t = Instant::now();
        while agente(&qga, "guest-get-osinfo").is_none() {
            assert!(s.viva() && t.elapsed() < Duration::from_secs(400), "{}", coda_registro(&piani[0].percorso_vm, 9));
            std::thread::sleep(Duration::from_secs(2));
        }
        println!("PRONTA dopo {:.0} s", t.elapsed().as_secs_f32());
        while s.viva() && !fuori.join("basta").exists() {
            std::thread::sleep(Duration::from_secs(1));
        }
        let _ = agente(&qga, "guest-shutdown");
        let t = Instant::now();
        while s.viva() && t.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(!s.viva(), "non si è spento");
        s.chiudi();
    }
}
