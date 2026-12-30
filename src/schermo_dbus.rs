// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Collegamento allo schermo di QEMU (`-display dbus,p2p=yes`): immagine,
//! puntatore, tastiera e mouse. Il canale è un socket privato consegnato a QEMU
//! con QMP (`getfd` + `add_client`), senza passare dal bus di sessione.
//!
//! Tutte le chiamate a QEMU sono asincrone: QEMU a sua volta ci interroga
//! mentre registra gli schermi e una nostra attesa lo bloccherebbe.

#[cfg(unix)]
use std::os::fd::{AsRawFd, OwnedFd};
use crate::presa::UnixStream;
use std::path::Path;
use std::rc::Rc;

use gtk::gio::{self, prelude::*};
use gtk::glib::{self, Variant};

const BASE: &str = "/org/qemu/Display1";

const XML_ASCOLTO: &str = r#"<node>
<interface name="org.qemu.Display1.Listener">
 <method name="Scanout"><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="ay" direction="in"/></method>
 <method name="Update"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="ay" direction="in"/></method>
 <method name="ScanoutDMABUF"><arg type="h" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="t" direction="in"/><arg type="b" direction="in"/></method>
 <method name="UpdateDMABUF"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
 <method name="Disable"/>
 <method name="MouseSet"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
 <method name="CursorDefine"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="ay" direction="in"/></method>
 <property name="Interfaces" type="as" access="read"/>
</interface>
<interface name="org.qemu.Display1.Listener.Unix.Map">
 <method name="ScanoutMap"><arg type="h" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
 <method name="UpdateMap"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
</interface>
<interface name="org.qemu.Display1.Listener.Win32.Map">
 <method name="ScanoutMap"><arg type="t" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
 <method name="UpdateMap"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
</interface>
<interface name="org.qemu.Display1.Listener.Unix.ScanoutDMABUF2">
 <method name="ScanoutDMABUF2"><arg type="ah" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="au" direction="in"/><arg type="au" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="u" direction="in"/><arg type="t" direction="in"/><arg type="b" direction="in"/></method>
</interface>
</node>"#;

/// Modi più veloci di ricevere l'immagine, che QEMU usa se li offriamo.
#[cfg(unix)]
const FACOLTATIVE: &[&str] = &["org.qemu.Display1.Listener.Unix.Map", "org.qemu.Display1.Listener.Unix.ScanoutDMABUF2"];
#[cfg(windows)]
const FACOLTATIVE: &[&str] = &["org.qemu.Display1.Listener.Win32.Map"];

/// Memoria dell'immagine: copiata dai messaggi o condivisa con QEMU.
pub enum Memoria {
    Copia(Vec<u8>),
    #[cfg(unix)]
    Condivisa { base: *mut libc::c_void, lunga: usize, inizio: usize },
    #[cfg(windows)]
    Condivisa { vista: crate::sistema_windows::Vista, inizio: usize },
}

impl Memoria {
    #[cfg(unix)]
    fn condivisa(fd: OwnedFd, inizio: usize, byte: usize) -> Option<Memoria> {
        let lunga = inizio + byte;
        // un file più corto del dichiarato farebbe morire il processo (SIGBUS)
        if std::fs::File::from(fd.try_clone().ok()?).metadata().ok()?.len() < lunga as u64 {
            return None;
        }
        let base = unsafe { libc::mmap(std::ptr::null_mut(), lunga, libc::PROT_READ, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
        (base != libc::MAP_FAILED).then_some(Memoria::Condivisa { base, lunga, inizio })
    }

    pub fn dati(&self) -> &[u8] {
        match self {
            Memoria::Copia(v) => v,
            #[cfg(windows)]
            Memoria::Condivisa { vista, inizio } => &vista.dati()[*inizio..],
            #[cfg(unix)]
            Memoria::Condivisa { base, lunga, inizio } => unsafe { std::slice::from_raw_parts((*base as *const u8).add(*inizio), lunga - inizio) },
        }
    }
}

#[cfg(unix)]
impl Drop for Memoria {
    fn drop(&mut self) {
        if let Memoria::Condivisa { base, lunga, .. } = self {
            unsafe { libc::munmap(*base, *lunga) };
        }
    }
}

/// Immagine dello schermo; `formato` è quello di pixman.
pub struct Immagine {
    pub l: usize,
    pub a: usize,
    pub passo: usize,
    pub formato: u32,
    pub memoria: Memoria,
}

impl Immagine {
    /// Pixel in BGRA con alfa piena, senza spazi fra le righe.
    pub fn in_bgra(&self) -> Vec<u8> {
        let (l, a, dati) = (self.l, self.a, self.memoria.dati());
        let bpp = byte_per_pixel(self.formato);
        let mut v = vec![0u8; l * a * 4];
        for (y, riga) in v.chunks_exact_mut(l * 4).enumerate() {
            let Some(da) = dati.get(y * self.passo..y * self.passo + l * bpp) else { break };
            match bpp {
                4 => {
                    for (d, s) in riga.chunks_exact_mut(4).zip(da.chunks_exact(4)) {
                        d.copy_from_slice(&(u32::from_ne_bytes([s[0], s[1], s[2], s[3]]) | 0xff00_0000).to_ne_bytes());
                    }
                }
                3 => {
                    for (d, s) in riga.chunks_exact_mut(4).zip(da.chunks_exact(3)) {
                        d.copy_from_slice(&[s[0], s[1], s[2], 255]);
                    }
                }
                _ => {
                    // 5-6-5, oppure 5-5-5 (il verde ha 5 bit)
                    let verde6 = (self.formato >> 4) & 0xf == 6;
                    for (d, s) in riga.chunks_exact_mut(4).zip(da.chunks_exact(2)) {
                        let p = u16::from_le_bytes([s[0], s[1]]) as u32;
                        let (r, g) = if verde6 { (p >> 11, (p >> 5 & 63) << 2) } else { (p >> 10 & 31, (p >> 5 & 31) << 3) };
                        d.copy_from_slice(&[((p & 31) << 3) as u8, g as u8, (r << 3) as u8, 255]);
                    }
                }
            }
        }
        v
    }

    /// Il rettangolo è identico a `bgra`, fatta da `in_bgra`? Si ferma alla
    /// prima differenza: con immagini in movimento non costa quasi niente.
    pub fn uguale(&self, bgra: &[u8], (x, y, l, a): (usize, usize, usize, usize)) -> bool {
        let dati = self.memoria.dati();
        // solo i formati a 32 bit, quelli di quasi tutte le macchine
        if byte_per_pixel(self.formato) != 4 || bgra.len() != self.l * self.a * 4 {
            return false;
        }
        let (x, fine) = (x.min(self.l), x.saturating_add(l).min(self.l));
        (y.min(self.a)..y.saturating_add(a).min(self.a)).all(|r| {
            let nostra = &bgra[(r * self.l + x) * 4..(r * self.l + fine) * 4];
            let Some(sua) = dati.get(r * self.passo + x * 4..r * self.passo + fine * 4) else { return false };
            // il quarto byte non conta: in_bgra lo mette a 255
            nostra.chunks_exact(4).zip(sua.chunks_exact(4)).all(|(n, s)| n[..3] == s[..3])
        })
    }
}

fn byte_per_pixel(formato: u32) -> usize {
    ((formato >> 24) as usize).div_ceil(8).clamp(2, 4)
}

pub enum Evento {
    /// Nuova immagine (nuova risoluzione o nuova memoria).
    Immagine(Immagine),
    /// Rettangolo cambiato, coi dati: x, y, l, a, passo, byte.
    Cambiata((usize, usize, usize, usize, usize, Vec<u8>)),
    /// Rettangolo (x, y, l, a) già aggiornato nella memoria condivisa. QEMU lo
    /// manda anche se è identico a prima: vedi `Immagine::uguale`.
    CambiataMappa(usize, usize, usize, usize),
    /// Immagine 3D sulla scheda video, e il suo cambiamento.
    Dmabuf(crate::egl::Dmabuf),
    CambiataDmabuf,
    Spento,
    /// Forma del puntatore: larghezza, altezza, punto attivo, pixel BGRA.
    Puntatore(i32, i32, i32, i32, Vec<u8>),
    /// Posizione del puntatore nella macchina e se si vede.
    Posizione(i32, i32, bool),
}

/// QEMU accetta un collegamento per volta: il nuovo toglie il canale al
/// precedente. Chi si collega (la finestra, la registrazione) tiene questo
/// turno finché ha finito; gli ascolti già registrati restano validi.
struct Turno(std::fs::File);

impl Turno {
    fn aspetta(run: &Path) -> Result<Turno, String> {
        let f = std::fs::File::options().create(true).truncate(false).write(true).open(run.join("schermo.turno")).map_err(e)?;
        while let Err(err) = f.lock() {
            if err.kind() != std::io::ErrorKind::Interrupted {
                return Err(e(err));
            }
        }
        Ok(Turno(f))
    }
}

impl Drop for Turno {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub struct Collegamento {
    conn: gio::DBusConnection,
    #[cfg(windows)]
    pid: u32,
    turno: std::cell::RefCell<Option<Turno>>,
    ascolti: std::cell::RefCell<Vec<gio::DBusConnection>>,
    segnali: std::cell::RefCell<Vec<gio::DBusProxy>>,
}

fn e(x: impl std::fmt::Display) -> String {
    x.to_string()
}

/// Consegna a QEMU un'estremità di un socket: QEMU la usa per D-Bus.
fn consegna(qmp: &Path) -> Result<UnixStream, String> {
    let (nostro, suo) = UnixStream::pair().map_err(e)?;
    let mut q = crate::esecuzione::Qmp::connetti(qmp)?;
    q.consegna("schermo", suo)?;
    q.esegui("add_client", serde_json::json!({ "protocol": "@dbus-display", "fdname": "schermo" }))?;
    Ok(nostro)
}

async fn connessione(s: UnixStream, in_attesa: bool) -> Result<gio::DBusConnection, String> {
    #[cfg(unix)]
    let socket = gio::Socket::from_fd(OwnedFd::from(s)).map_err(e)?;
    #[cfg(windows)]
    let socket = unsafe { gio::Socket::from_raw_socket(s) }.map_err(e)?;
    let mut f = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT;
    if in_attesa {
        f |= gio::DBusConnectionFlags::DELAY_MESSAGE_PROCESSING;
    }
    gio::DBusConnection::new_future(&socket.connection_factory_create_connection(), None, f, None).await.map_err(e)
}

impl Collegamento {
    pub async fn nuovo(qmp: &Path) -> Result<Rc<Collegamento>, String> {
        let q = qmp.to_path_buf();
        let (turno, s) = gio::spawn_blocking(move || {
            let turno = Turno::aspetta(q.parent().unwrap_or(Path::new(".")))?;
            consegna(&q).map(|s| (turno, s))
        })
        .await
        .map_err(|_| "errore interno".to_string())??;
        let conn = connessione(s, false).await?;
        conn.set_exit_on_close(false);
        #[cfg(windows)]
        let pid = std::fs::read_to_string(qmp.with_file_name("pid")).ok().and_then(|p| p.trim().parse().ok()).ok_or("non si sa quale processo è QEMU")?;
        Ok(Rc::new(Collegamento {
            #[cfg(windows)]
            pid,
            conn, turno: std::cell::RefCell::new(Some(turno)), ascolti: Default::default(), segnali: Default::default() }))
    }

    /// Finito di registrare gli ascolti: un altro si può collegare.
    pub fn pronto(&self) {
        self.turno.borrow_mut().take();
    }

    /// Lascia il canale ma continua ad ascoltare, finché si tiene il risultato.
    pub fn solo_ascolti(self: Rc<Self>) -> Vec<gio::DBusConnection> {
        self.ascolti.take()
    }

    /// QEMU ha chiuso il canale: la macchina è finita (o un'altra finestra l'ha preso).
    pub fn alla_chiusura(&self, f: impl Fn() + 'static) {
        self.conn.connect_local("closed", false, move |_| {
            f();
            None
        });
    }

    async fn proprieta(&self, percorso: &str, interfaccia: &str, nome: &str) -> Option<Variant> {
        let r = self
            .conn
            .call_future(None, percorso, "org.freedesktop.DBus.Properties", "Get", Some(&(interfaccia, nome).to_variant()), None, gio::DBusCallFlags::NONE, 5000)
            .await
            .ok()?;
        r.child_value(0).as_variant()
    }

    /// Schermi grafici della macchina (non le console di testo di QEMU).
    pub async fn schermi(&self) -> Vec<u32> {
        let mut v = Vec::new();
        let ids: Vec<u32> = self.proprieta(&format!("{BASE}/VM"), "org.qemu.Display1.VM", "ConsoleIDs").await.and_then(|x| x.get()).unwrap_or_default();
        for i in ids {
            let tipo: Option<String> = self.proprieta(&format!("{BASE}/Console_{i}"), "org.qemu.Display1.Console", "Type").await.and_then(|x| x.get());
            if tipo.as_deref() == Some("Graphic") {
                v.push(i);
            }
        }
        v
    }

    /// Il mouse della macchina è assoluto (tavoletta) o relativo?
    pub async fn mouse_assoluto(&self, schermo: u32) -> bool {
        self.proprieta(&format!("{BASE}/Console_{schermo}"), "org.qemu.Display1.Mouse", "IsAbsolute").await.and_then(|x| x.get()).unwrap_or(true)
    }

    /// Il sistema ospite ha acceso o spento la tavoletta: `f` riceve se il
    /// mouse è assoluto.
    ///
    /// Con un proxy: `subscribe_to_signal` di gio va in panico sui canali
    /// privati, dove i segnali non hanno mittente.
    pub async fn al_cambio_mouse(&self, schermo: u32, f: impl Fn(bool) + 'static) {
        let p = gio::DBusProxy::new_future(&self.conn, gio::DBusProxyFlags::NONE, None, None, &format!("{BASE}/Console_{schermo}"), "org.qemu.Display1.Mouse").await;
        if let Ok(p) = p {
            p.connect_local("g-properties-changed", false, move |v| {
                let d = glib::VariantDict::new(v[1].get::<Variant>().ok().as_ref());
                if let Ok(Some(x)) = d.lookup::<bool>("IsAbsolute") {
                    f(x);
                }
                None
            });
            self.segnali.borrow_mut().push(p);
        }
    }

    /// Dà a QEMU il socket su cui raccontare lo schermo.
    #[cfg(unix)]
    async fn registra(&self, schermo: u32, suo: UnixStream) -> Result<(), String> {
        let fd = gio::UnixFDList::from_array([OwnedFd::from(suo)]);
        self.conn
            .call_with_unix_fd_list_future(
                None,
                &format!("{BASE}/Console_{schermo}"),
                "org.qemu.Display1.Console",
                "RegisterListener",
                Some(&Variant::tuple_from_iter([glib::variant::Handle(0).to_variant()])),
                None,
                gio::DBusCallFlags::NONE,
                10_000,
                Some(&fd),
            )
            .await
            .map(drop)
            .map_err(e)
    }

    #[cfg(windows)]
    async fn registra(&self, schermo: u32, suo: UnixStream) -> Result<(), String> {
        let info = suo.per_processo(self.pid).map_err(e)?;
        self.conn
            .call_future(
                None,
                &format!("{BASE}/Console_{schermo}"),
                "org.qemu.Display1.Console",
                "RegisterListener",
                Some(&(info,).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                10_000,
            )
            .await
            .map(drop)
            .map_err(e)
    }

    /// Chiama `f` a ogni novità dello schermo.
    pub async fn ascolta(&self, schermo: u32, f: Rc<dyn Fn(Evento)>) -> Result<(), String> {
        let (nostro, suo) = UnixStream::pair().map_err(e)?;
        self.registra(schermo, suo).await?;
        let c = connessione(nostro, true).await?;
        c.set_exit_on_close(false);
        let nodo = gio::DBusNodeInfo::for_xml(XML_ASCOLTO).map_err(e)?;
        for nome in std::iter::once("org.qemu.Display1.Listener").chain(FACOLTATIVE.iter().copied()) {
            let i = nodo.lookup_interface(nome).ok_or("interfaccia")?;
            let f = f.clone();
            c.register_object(&format!("{BASE}/Listener"), &i)
                .method_call(move |_, _, _, _, metodo, p, inv| {
                    if let Some(ev) = leggi(metodo, &p, &inv) {
                        f(ev);
                    }
                    inv.return_value(None);
                })
                .property(|_, _, _, _, _| FACOLTATIVE.to_variant())
                .build()
                .map_err(e)?;
        }
        c.start_message_processing();
        self.ascolti.borrow_mut().push(c);
        Ok(())
    }

    fn chiama(&self, schermo: u32, interfaccia: &str, metodo: &str, p: Variant) {
        self.conn.call(
            None,
            &format!("{BASE}/Console_{schermo}"),
            &format!("org.qemu.Display1.{interfaccia}"),
            metodo,
            Some(&p),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
            |_| (),
        );
    }

    pub fn tasto(&self, schermo: u32, codice: u32, premuto: bool) {
        self.chiama(schermo, "Keyboard", if premuto { "Press" } else { "Release" }, (codice,).to_variant());
    }

    /// Tasti del mouse: 0 sinistro, 1 centrale, 2 destro, 3-4 rotella su/giù,
    /// 5-6 laterali, 7-8 rotella a sinistra/destra.
    pub fn tasto_mouse(&self, schermo: u32, tasto: u32, premuto: bool) {
        self.chiama(schermo, "Mouse", if premuto { "Press" } else { "Release" }, (tasto,).to_variant());
    }

    pub fn mouse_in(&self, schermo: u32, x: u32, y: u32) {
        self.chiama(schermo, "Mouse", "SetAbsPosition", (x, y).to_variant());
    }

    /// Un dito sullo schermo: fase 0 appoggiato, 1 spostato, 2 alzato.
    pub fn tocco(&self, schermo: u32, fase: u32, dito: u64, x: f64, y: f64) {
        self.chiama(schermo, "MultiTouch", "SendEvent", (fase, dito, x, y).to_variant());
    }

    pub fn mouse_di(&self, schermo: u32, dx: i32, dy: i32) {
        self.chiama(schermo, "Mouse", "RelMotion", (dx, dy).to_variant());
    }

    /// Dimensione della finestra: chi ha il driver adatto adegua la risoluzione.
    /// `x` è dove comincia lo schermo sul desktop; 0x0 lo spegne.
    pub fn dimensione(&self, schermo: u32, x: i32, l: u32, a: u32) {
        // 96 punti per pollice
        let mm = |p: u32| (p as f64 * 25.4 / 96.0).round().min(65535.0) as u16;
        self.chiama(schermo, "Console", "SetUIInfo", (mm(l), mm(a), x, 0i32, l, a).to_variant());
    }
}

fn leggi(metodo: &str, p: &Variant, inv: &gio::DBusMethodInvocation) -> Option<Evento> {
    let u = |i: usize| p.child_value(i).get::<u32>().unwrap_or(0) as usize;
    let i = |i: usize| p.child_value(i).get::<i32>().unwrap_or(0);
    let n = |k: usize| usize::try_from(i(k)).unwrap_or(0);
    let byte = |i: usize| p.child_value(i).fixed_array::<u8>().map(|b| b.to_vec()).unwrap_or_default();
    let sensata = |l: usize, a: usize, passo: usize, formato: usize| (1..=16384).contains(&l) && (1..=16384).contains(&a) && passo >= l * byte_per_pixel(formato as u32) && passo <= 1 << 18;
    match metodo {
        "Scanout" if sensata(u(0), u(1), u(2), u(3)) => {
            Some(Evento::Immagine(Immagine { l: u(0), a: u(1), passo: u(2), formato: u(3) as u32, memoria: Memoria::Copia(byte(4)) }))
        }
        "ScanoutMap" if sensata(u(2), u(3), u(4), u(5)) => {
            #[cfg(unix)]
            let memoria = {
                let fd = inv.message().unix_fd_list()?.get(p.child_value(0).get::<glib::variant::Handle>()?.0).ok()?;
                Memoria::condivisa(fd, u(1), u(4) * u(3))?
            };
            #[cfg(windows)]
            let memoria = {
                let _ = inv;
                Memoria::Condivisa { vista: crate::sistema_windows::Vista::apri(p.child_value(0).get()?, u(1) + u(4) * u(3))?, inizio: u(1) }
            };
            Some(Evento::Immagine(Immagine { l: u(2), a: u(3), passo: u(4), formato: u(5) as u32, memoria }))
        }
        "Update" => Some(Evento::Cambiata((n(0), n(1), n(2), n(3), u(4), byte(6)))),
        "UpdateMap" => Some(Evento::CambiataMappa(n(0), n(1), n(2), n(3))),
        #[cfg(unix)]
        "ScanoutDMABUF" => {
            let fd = inv.message().unix_fd_list()?.get(p.child_value(0).get::<glib::variant::Handle>()?.0).ok()?;
            let (l, a) = (u(1) as u32, u(2) as u32);
            Some(Evento::Dmabuf(crate::egl::Dmabuf {
                piani: vec![(fd, 0, u(3) as u32)],
                fourcc: u(4) as u32,
                modificatore: p.child_value(5).get()?,
                l,
                a,
                parte: (0, 0, l, a),
                capovolta: p.child_value(6).get()?,
            }))
        }
        #[cfg(unix)]
        "ScanoutDMABUF2" => {
            let fd = inv.message().unix_fd_list()?;
            let (inizi, passi): (Vec<u32>, Vec<u32>) = (p.child_value(5).get()?, p.child_value(6).get()?);
            let mut piani = Vec::new();
            for (k, h) in p.child_value(0).iter().enumerate() {
                piani.push((fd.get(h.get::<glib::variant::Handle>()?.0).ok()?, *inizi.get(k)?, *passi.get(k)?));
            }
            Some(Evento::Dmabuf(crate::egl::Dmabuf {
                piani,
                fourcc: u(8) as u32,
                modificatore: p.child_value(11).get()?,
                l: u(9) as u32,
                a: u(10) as u32,
                parte: (u(1) as u32, u(2) as u32, u(3) as u32, u(4) as u32),
                capovolta: p.child_value(12).get()?,
            }))
        }
        #[cfg(unix)]
        "UpdateDMABUF" => Some(Evento::CambiataDmabuf),
        "Disable" => Some(Evento::Spento),
        "MouseSet" => Some(Evento::Posizione(i(0), i(1), i(2) != 0)),
        "CursorDefine" => Some(Evento::Puntatore(i(0), i(1), i(2), i(3), byte(4))),
        _ => None,
    }
}

/// Pixel BGRA del puntatore moltiplicati per l'alfa. Linux li manda già così,
/// altri no, e QEMU non lo dice: se un colore supera l'alfa non lo erano.
pub fn moltiplicata(mut dati: Vec<u8>) -> Vec<u8> {
    if dati.chunks_exact(4).any(|p| p[..3].iter().any(|c| *c > p[3])) {
        for p in dati.chunks_exact_mut(4) {
            let a = p[3] as u32;
            p[..3].iter_mut().for_each(|c| *c = (*c as u32 * a / 255) as u8);
        }
    }
    dati
}

/// Copia un rettangolo ricevuto dentro l'immagine tenuta da noi; dice se è cambiata.
pub fn aggiorna(im: &mut Immagine, r: (usize, usize, usize, usize, usize, Vec<u8>)) -> bool {
    let (x, y, l, a, passo, dati) = r;
    let (bpp, passo_im) = (byte_per_pixel(im.formato), im.passo);
    if x + l > im.l || y + a > im.a {
        return false;
    }
    let mut cambiata = false;
    if let Memoria::Copia(v) = &mut im.memoria {
        for k in 0..a {
            let (d, s) = ((y + k) * passo_im + x * bpp, k * passo);
            if let (Some(d), Some(s)) = (v.get_mut(d..d + l * bpp), dati.get(s..s + l * bpp)) {
                if d != s {
                    d.copy_from_slice(s);
                    cambiata = true;
                }
            }
        }
    }
    cambiata
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn formati_dei_pixel() {
        let im = |formato, passo, d: &[u8]| Immagine { l: 1, a: 2, passo, formato, memoria: Memoria::Copia(d.to_vec()) }.in_bgra();
        assert_eq!(im(0x20020888, 8, &[1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0, 9, 9, 9, 9]), [1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(im(0x18020888, 4, &[1, 2, 3, 9, 4, 5, 6, 9]), [1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(im(0x10020565, 2, &[0x1f, 0x00, 0xe0, 0x07]), [248, 0, 0, 255, 0, 252, 0, 255]);
        assert_eq!(im(0x10020555, 2, &[0x00, 0x7c, 0xe0, 0x03]), [0, 0, 248, 255, 0, 248, 0, 255]);
    }

    #[test]
    fn rettangoli() {
        let mut im = Immagine { l: 3, a: 2, passo: 12, formato: 0x20020888, memoria: Memoria::Copia(vec![0; 24]) };
        assert!(aggiorna(&mut im, (1, 1, 2, 1, 8, vec![7; 8])));
        assert!(!aggiorna(&mut im, (1, 1, 2, 1, 8, vec![7; 8])));
        assert_eq!(im.memoria.dati()[12..], [0, 0, 0, 0, 7, 7, 7, 7, 7, 7, 7, 7]);
        assert!(!aggiorna(&mut im, (2, 1, 2, 1, 8, vec![1; 8]))); // fuori: ignorato
        assert_eq!(im.memoria.dati()[20], 7);
    }

    #[test]
    fn rettangolo_identico() {
        // righe da 12 byte più 4 di spazio, che non contano
        let mut im = Immagine { l: 3, a: 2, passo: 16, formato: 0x20020888, memoria: Memoria::Copia(vec![5; 32]) };
        let vista = im.in_bgra();
        let tutto = (0, 0, 3, 2);
        assert!(im.uguale(&vista, tutto) && im.uguale(&vista, (1, 1, 99, 99)));
        let mut tocca = |i: usize| if let Memoria::Copia(v) = &mut im.memoria { v[i] = 6 };
        tocca(12); // spazio a fine riga
        tocca(3); // quarto byte
        tocca(16 + 8); // terzo punto della seconda riga
        assert!(!im.uguale(&vista, tutto) && !im.uguale(&vista, (2, 1, 1, 1)));
        assert!(im.uguale(&vista, (0, 0, 3, 1)) && im.uguale(&vista, (0, 1, 2, 1)));
        assert!(!im.uguale(&vista[4..], (0, 0, 1, 1)));
        im.formato = 0x10020565;
        assert!(!im.uguale(&vista, (0, 0, 1, 1)));
    }
}
