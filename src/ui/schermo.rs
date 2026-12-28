// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Il riquadro con lo schermo della macchina: disegna l'immagine di QEMU e
//! gli passa tastiera e mouse.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene};

use crate::schermo_dbus::{self, Collegamento, Evento, Immagine};

thread_local! {
    /// Ultima posizione orizzontale mandata, da 0 a 1 (vale per tutti gli schermi).
    static MANDATA: Cell<f64> = const { Cell::new(0.0) };
    /// Gli schermi dell'ospite sono affiancati (sì) o duplicati (no)?
    static AFFIANCATI: Cell<bool> = const { Cell::new(true) };
}

/// QEMU accetta dieci dita.
const DITA: usize = 10;

/// Numero (da 0) del dito con questa sequenza: il primo libero quando si appoggia,
/// lo stesso finché non si alza. `None`: non si manda niente.
fn posto_del_dito(dita: &mut Vec<Option<usize>>, sequenza: usize, fase: u32) -> Option<usize> {
    dita.resize(DITA, None);
    let gia = dita.iter().position(|d| *d == Some(sequenza));
    match (fase, gia) {
        (0, None) => {
            let n = dita.iter().position(Option::is_none)?;
            dita[n] = Some(sequenza);
            Some(n)
        }
        (0, _) => None,
        (2, Some(n)) => {
            dita[n] = None;
            Some(n)
        }
        (_, n) => n,
    }
}

/// Dopo aver mandato la posizione `u` (0-1), l'ospite ha messo il puntatore a
/// `x` su uno schermo largo `l` che comincia a `inizio` di un desktop largo
/// `totale`: gli schermi sono affiancati o duplicati? None se non si capisce.
fn disposizione(u: f64, x: f64, l: f64, inizio: f64, totale: f64) -> Option<bool> {
    let duplicati = (u * l - x).abs();
    let affiancati = (u * totale - inizio - x).abs();
    // margini larghi: il puntatore ha un punto attivo e arriva in ritardo
    match (affiancati < 32.0 && duplicati > 64.0, duplicati < 32.0 && affiancati > 64.0) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Schermo {
        pub(super) immagine: RefCell<Option<Immagine>>,
        pub(super) texture: RefCell<Option<gdk::Texture>>,
        /// I pixel della texture, per riconoscere gli aggiornamenti che non cambiano niente.
        pub(super) mostrata: RefCell<Option<glib::Bytes>>,
        /// L'immagine è cambiata dopo l'ultima texture.
        pub(super) vecchia: Cell<bool>,
        pub(super) scala: Cell<bool>,
        /// Ingrandimento in percento quando non è in scala (0 = 100).
        pub(super) fattore: Cell<u32>,
        /// Con più schermi: inizio di questo e dimensione di tutto il desktop.
        pub(super) parte: Cell<Option<(i32, i32, i32)>>,
        /// Sfondo nero intorno all'immagine (schermo intero).
        pub(super) nero: Cell<bool>,
        pub(super) collegamento: RefCell<Option<(Rc<Collegamento>, u32)>>,
        pub(super) assoluto: Cell<bool>,
        pub(super) multitocco: Cell<bool>,
        /// Dita appoggiate: la posizione nell'elenco è il numero per la macchina.
        pub(super) dita: RefCell<Vec<Option<usize>>>,
        pub(super) al_clic: RefCell<Option<Rc<dyn Fn() -> bool>>>,
        pub(super) puntatore: RefCell<Option<gdk::Cursor>>,
        pub(super) ultimo: Cell<(f64, f64)>,
        pub(super) premuti: RefCell<Vec<u32>>,
        pub(super) tasti_mouse: RefCell<Vec<u32>>,
        /// Mouse relativo dato alla macchina (puntatore nascosto e trattenuto).
        pub(super) catturato: Cell<bool>,
        /// Dove arriverà il puntatore dopo averlo riportato al centro.
        pub(super) ritorno: Cell<Option<(f64, f64)>>,
        pub(super) alla_cattura: RefCell<Option<Rc<dyn Fn()>>>,
        /// Il mouse è uscito dal riquadro col tasto premuto: forse si trascinano file.
        pub(super) uscita: RefCell<Option<Rc<dyn Fn()>>>,
        pub(super) uscito: Cell<bool>,
        pub(super) residuo: Cell<(f64, f64)>,
        pub(super) cambio: RefCell<Option<Rc<dyn Fn(i32, i32)>>>,
        pub(super) fotogrammi: Cell<u32>,
        /// Filo che legge le immagini 3D, se servono; e se sta leggendo.
        pub(super) lettore: RefCell<Option<std::sync::mpsc::Sender<crate::egl::Ordine>>>,
        pub(super) legge: Cell<bool>,
        /// È cambiata mentre leggeva: va riletta.
        pub(super) ancora: Cell<bool>,
        /// L'immagine attuale è 3D.
        pub(super) tre_d: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Schermo {
        const NAME: &'static str = "BisarcaSchermo";
        type Type = super::Schermo;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Schermo {}

    impl WidgetImpl for Schermo {
        fn measure(&self, verso: gtk::Orientation, _per: i32) -> (i32, i32, i32, i32) {
            let (l, a) = self.immagine.borrow().as_ref().map(|i| (i.l as i32, i.a as i32)).unwrap_or((720, 400));
            let n = if verso == gtk::Orientation::Horizontal { l } else { a };
            let n = (n as f64 * self.obj().ingrandimento()) as i32;
            // non in scala: il minimo è l'immagine, se non ci sta si scorre
            (if self.scala.get() { 1 } else { n }, n, -1, -1)
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let w = self.obj();
            let tutto = graphene::Rect::new(0.0, 0.0, WidgetExt::width(&*w) as f32, WidgetExt::height(&*w) as f32);
            if self.nero.get() {
                s.append_color(&gdk::RGBA::BLACK, &tutto);
            }
            if self.vecchia.take() {
                *self.texture.borrow_mut() = self.immagine.borrow().as_ref().map(|i| {
                    let dati = glib::Bytes::from_owned(i.in_bgra());
                    *self.mostrata.borrow_mut() = Some(dati.clone());
                    gdk::MemoryTexture::new(i.l as i32, i.a as i32, gdk::MemoryFormat::B8g8r8a8Premultiplied, &dati, i.l * 4).upcast()
                });
                self.fotogrammi.set(self.fotogrammi.get().wrapping_add(1));
            }
            if let Some(t) = self.texture.borrow().as_ref() {
                let (x, y, k) = w.posa();
                s.push_clip(&tutto);
                s.append_texture(t, &graphene::Rect::new(x as f32, y as f32, (t.width() as f64 * k) as f32, (t.height() as f64 * k) as f32));
                s.pop();
            }
        }
    }
}

glib::wrapper! {
    pub struct Schermo(ObjectSubclass<imp::Schermo>) @extends gtk::Widget, @implements gtk::Buildable, gtk::ConstraintTarget;
}

impl Schermo {
    pub fn nuovo() -> Schermo {
        let s: Schermo = glib::Object::builder().property("focusable", true).property("hexpand", true).property("vexpand", true).build();
        s.imp().assoluto.set(true);
        s.comandi();
        s
    }

    /// Dove sta l'immagine nel riquadro: (x, y, scala). Centrata, come VirtualBox.
    fn posa(&self) -> (f64, f64, f64) {
        let (l, a) = self.dimensione_macchina();
        let (w, h) = (WidgetExt::width(self) as f64, WidgetExt::height(self) as f64);
        let (l, a) = (l.max(1) as f64, a.max(1) as f64);
        let k = if self.imp().scala.get() { (w / l).min(h / a) } else { self.ingrandimento() };
        (((w - l * k) / 2.0).max(0.0).floor(), ((h - a * k) / 2.0).max(0.0).floor(), k)
    }

    pub fn ingrandimento(&self) -> f64 {
        match self.imp().fattore.get() {
            0 => 1.0,
            f => f.clamp(25, 400) as f64 / 100.0,
        }
    }

    pub fn imposta_fattore(&self, percento: u32) {
        self.imp().fattore.set(percento);
        self.queue_resize();
    }

    /// (inizio, larghezza e altezza del desktop) se la macchina ha più schermi.
    pub fn imposta_parte(&self, parte: Option<(i32, i32, i32)>) {
        self.imp().parte.set(parte);
    }

    pub fn dimensione_macchina(&self) -> (i32, i32) {
        self.imp().immagine.borrow().as_ref().map(|i| (i.l as i32, i.a as i32)).unwrap_or((0, 0))
    }

    /// Chiamata quando la macchina cambia risoluzione.
    pub fn al_cambio(&self, f: impl Fn(i32, i32) + 'static) {
        *self.imp().cambio.borrow_mut() = Some(Rc::new(f));
    }

    pub fn fotogrammi(&self) -> u32 {
        self.imp().fotogrammi.get()
    }

    pub fn imposta_scala(&self, si: bool) {
        self.imp().scala.set(si);
        self.queue_resize();
    }

    /// Chiede alla macchina una risoluzione (serve un driver grafico adatto).
    /// `x` è l'inizio dello schermo sul desktop.
    pub fn chiedi(&self, x: i32, l: u32, a: u32) {
        self.con(|c, n| c.dimensione(n, x, l, a));
    }

    pub fn imposta_sfondo_nero(&self, si: bool) {
        self.imp().nero.set(si);
        self.queue_draw();
    }

    pub fn texture(&self) -> Option<gdk::Texture> {
        self.imp().texture.borrow().clone()
    }

    pub fn mouse_assoluto(&self) -> bool {
        self.imp().assoluto.get()
    }

    pub async fn collega(&self, c: Rc<Collegamento>, schermo: u32) -> Result<(), String> {
        self.imp().assoluto.set(c.mouse_assoluto(schermo).await);
        *self.imp().collegamento.borrow_mut() = Some((c.clone(), schermo));
        let w = self.downgrade();
        c.al_cambio_mouse(schermo, move |assoluto| {
            if let Some(s) = w.upgrade() {
                s.imp().assoluto.set(assoluto);
                if assoluto {
                    s.cattura_mouse(false);
                }
                s.avvisa_cattura();
            }
        })
        .await;
        let w = self.downgrade();
        c.ascolta(schermo, Rc::new(move |ev| if let Some(s) = w.upgrade() { s.evento(ev) })).await
    }

    fn immagine(&self, im: Immagine) {
        let i = self.imp();
        let nuova = (im.l as i32, im.a as i32);
        let prima = self.dimensione_macchina();
        *i.immagine.borrow_mut() = Some(im);
        i.vecchia.set(true);
        if prima != nuova {
            self.queue_resize();
            let f = i.cambio.borrow().clone();
            if let Some(f) = f {
                f(nuova.0, nuova.1);
            }
        }
        self.queue_draw();
    }

    fn leggi_3d(&self, ordine: crate::egl::Ordine) {
        let i = self.imp();
        let w: glib::SendWeakRef<Schermo> = self.downgrade().into();
        let lettore = i.lettore.borrow_mut().get_or_insert_with(|| {
            crate::egl::avvia(move |r| {
                let w = w.clone();
                glib::MainContext::default().invoke(move || {
                    if let Some(s) = w.upgrade() {
                        s.letta(r);
                    }
                });
            })
        }).clone();
        i.legge.set(true);
        let _ = lettore.send(ordine);
    }

    fn letta(&self, r: crate::egl::Letta) {
        let i = self.imp();
        i.legge.set(false);
        match r {
            Ok((l, a, dati)) if i.tre_d.get() => {
                self.immagine(Immagine { l, a, passo: l * 4, formato: 0x2002_0888, memoria: schermo_dbus::Memoria::Copia(dati) });
                if i.ancora.take() {
                    self.leggi_3d(crate::egl::Ordine::Rileggi);
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("3D: {e}"),
        }
    }

    fn evento(&self, ev: Evento) {
        let i = self.imp();
        match ev {
            Evento::Dmabuf(d) => {
                i.tre_d.set(true);
                self.leggi_3d(crate::egl::Ordine::Nuova(d));
            }
            Evento::CambiataDmabuf => {
                if i.legge.get() {
                    i.ancora.set(true);
                } else {
                    self.leggi_3d(crate::egl::Ordine::Rileggi);
                }
            }
            Evento::Immagine(im) => {
                i.tre_d.set(false);
                self.immagine(im);
            }
            Evento::Cambiata(r) => {
                if i.immagine.borrow_mut().as_mut().is_some_and(|im| schermo_dbus::aggiorna(im, r)) {
                    i.vecchia.set(true);
                    self.queue_draw();
                }
            }
            // la VMSVGA in modo testo ne manda 35 al secondo anche a schermo fermo
            Evento::CambiataMappa(x, y, l, a) => {
                let ferma = !i.vecchia.get()
                    && matches!((&*i.immagine.borrow(), &*i.mostrata.borrow()), (Some(im), Some(m)) if im.uguale(m, (x, y, l, a)));
                if !ferma {
                    i.vecchia.set(true);
                    self.queue_draw();
                }
            }
            Evento::Spento => {
                *i.immagine.borrow_mut() = None;
                *i.texture.borrow_mut() = None;
                *i.mostrata.borrow_mut() = None;
                self.queue_resize();
                self.queue_draw();
                let f = i.cambio.borrow().clone();
                if let Some(f) = f {
                    f(0, 0);
                }
            }
            Evento::Puntatore(l, a, hx, hy, dati) => {
                if l > 0 && a > 0 && dati.len() >= (l * a * 4) as usize {
                    let t = gdk::MemoryTexture::new(l, a, gdk::MemoryFormat::B8g8r8a8Premultiplied, &glib::Bytes::from_owned(schermo_dbus::moltiplicata(dati)), l as usize * 4);
                    let c = gdk::Cursor::from_texture(&t, hx.clamp(0, l - 1), hy.clamp(0, a - 1), None);
                    *i.puntatore.borrow_mut() = Some(c);
                    self.mostra_puntatore(true);
                }
            }
            Evento::Posizione(x, _, visibile) => {
                if let (true, Some((inizio, tl, _))) = (visibile, i.parte.get()) {
                    if let Some(si) = disposizione(MANDATA.get(), x as f64, self.dimensione_macchina().0 as f64, inizio as f64, tl as f64) {
                        AFFIANCATI.set(si);
                    }
                }
                self.mostra_puntatore(visibile);
            }
        }
    }

    fn con(&self, f: impl FnOnce(&Collegamento, u32)) {
        if let Some((c, n)) = self.imp().collegamento.borrow().as_ref() {
            f(c, *n);
        }
    }

    /// Puntatore del PC sopra lo schermo: la forma scelta dalla macchina.
    /// Con il mouse relativo non catturato resta la freccia.
    fn mostra_puntatore(&self, visibile: bool) {
        let i = self.imp();
        if i.catturato.get() {
            // il puntatore lo disegna la macchina, dove crede che sia
            self.set_cursor_from_name(Some("none"));
        } else if !i.assoluto.get() {
            self.set_cursor(None);
        } else if visibile {
            self.set_cursor(i.puntatore.borrow().as_ref());
        } else {
            self.set_cursor_from_name(Some("none"));
        }
    }

    /// Chiamata quando il mouse passa alla macchina o torna al PC.
    pub fn alla_cattura(&self, f: impl Fn() + 'static) {
        *self.imp().alla_cattura.borrow_mut() = Some(Rc::new(f));
    }

    /// Chiamata prima di ogni pressione del mouse: se risponde falso la macchina non la riceve.
    pub fn al_clic(&self, f: impl Fn() -> bool + 'static) {
        *self.imp().al_clic.borrow_mut() = Some(Rc::new(f));
    }

    /// Un clic prenderebbe il mouse del PC?
    pub fn da_catturare(&self) -> bool {
        let i = self.imp();
        !i.assoluto.get() && !i.catturato.get() && i.immagine.borrow().is_some() && crate::puntatore_x11::disponibile()
    }

    fn avvisa_cattura(&self) {
        let f = self.imp().alla_cattura.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    pub fn mouse_catturato(&self) -> bool {
        self.imp().catturato.get()
    }

    pub fn cattura_mouse(&self, si: bool) {
        let i = self.imp();
        let si = si && !i.assoluto.get() && i.immagine.borrow().is_some() && crate::puntatore_x11::disponibile();
        if i.catturato.replace(si) != si {
            i.ritorno.set(None);
            i.residuo.set((0.0, 0.0));
            self.mostra_puntatore(true);
            self.avvisa_cattura();
        }
    }

    /// Mouse relativo: si mandano gli spostamenti e, lontano dal centro, si
    /// riporta indietro il puntatore perché non esca dalla finestra.
    fn trattieni(&self, x: f64, y: f64) {
        let i = self.imp();
        let (w, h) = (WidgetExt::width(self) as f64, WidgetExt::height(self) as f64);
        let limite = w.min(h) / 5.0;
        if let Some((rx, ry)) = i.ritorno.get() {
            // il salto verso il centro non è un movimento della mano
            if (x - rx).hypot(y - ry) < limite {
                i.ritorno.set(None);
                i.ultimo.set((x, y));
            }
            return;
        }
        let (dx, dy) = (w / 2.0 - x, h / 2.0 - y);
        if dx.hypot(dy) > limite * 1.5 {
            let k = self.scale_factor();
            i.ritorno.set(Some((w / 2.0, h / 2.0)));
            crate::puntatore_x11::sposta_di(dx as i32 * k, dy as i32 * k);
        }
    }

    /// Chiamata (una volta per pressione) quando si trascina fuori dal riquadro.
    pub fn all_uscita(&self, f: impl Fn() + 'static) {
        *self.imp().uscita.borrow_mut() = Some(Rc::new(f));
    }

    /// Il tasto sinistro è premuto nella macchina?
    pub fn trascina(&self) -> bool {
        self.imp().tasti_mouse.borrow().contains(&0)
    }

    /// Dal riquadro ai punti che la macchina si aspetta.
    fn nella_macchina(&self, x: f64, y: f64) -> (f64, f64) {
        let (px, py, k) = self.posa();
        let (l, a) = self.dimensione_macchina();
        let mut gx = ((x - px) / k).clamp(0.0, (l - 1).max(0) as f64);
        let mut gy = ((y - py) / k).clamp(0.0, (a - 1).max(0) as f64);
        // la tavoletta copre tutto il desktop, non il singolo schermo
        if let Some((inizio, tl, ta)) = self.imp().parte.get().filter(|_| AFFIANCATI.get()) {
            gx = (gx + inizio as f64) * l as f64 / tl.max(1) as f64;
            gy = gy * a as f64 / ta.max(1) as f64;
        }
        (gx, gy)
    }

    /// La macchina ha un puntatore multitocco?
    pub fn imposta_multitocco(&self, si: bool) {
        self.imp().multitocco.set(si);
    }

    /// Un dito sullo schermo del computer: fase 0 appoggiato, 1 spostato, 2 alzato.
    /// Senza multitocco il primo dito vale come il tasto sinistro del mouse.
    fn dito(&self, sequenza: usize, fase: u32, x: f64, y: f64) {
        let i = self.imp();
        let Some(n) = posto_del_dito(&mut i.dita.borrow_mut(), sequenza, fase) else { return };
        if fase == 0 {
            self.grab_focus();
        }
        if i.multitocco.get() {
            let (gx, gy) = self.nella_macchina(x, y);
            self.con(|c, s| c.tocco(s, fase, n as u64, gx, gy));
        } else if n == 0 && i.assoluto.get() {
            self.mosso(x, y);
            if fase != 1 {
                let mut t = i.tasti_mouse.borrow_mut();
                t.retain(|b| *b != 0);
                if fase == 0 {
                    t.push(0);
                }
                drop(t);
                self.con(|c, s| c.tasto_mouse(s, 0, fase == 0));
            }
        }
    }

    pub fn mosso(&self, x: f64, y: f64) {
        let i = self.imp();
        // la parte visibile: se lo schermo è più grande della finestra si scorre
        let fuori = self.parent().and_then(|p| self.translate_coordinates(&p, x, y).map(|c| (p, c))).is_some_and(|(p, (x, y))| {
            x < 0.0 || y < 0.0 || x >= WidgetExt::width(&p) as f64 || y >= WidgetExt::height(&p) as f64
        });
        if !self.trascina() {
            i.uscito.set(false);
        } else if fuori && i.assoluto.get() && !i.uscito.replace(true) {
            let f = i.uscita.borrow().clone();
            if let Some(f) = f {
                f();
            }
        }
        let (ux, uy) = i.ultimo.replace((x, y));
        let k = self.posa().2;
        let (l, a) = self.dimensione_macchina();
        if l == 0 {
            return;
        }
        if i.assoluto.get() {
            let (gx, gy) = self.nella_macchina(x, y);
            MANDATA.set(gx / l as f64);
            self.con(|c, n| c.mouse_in(n, gx.round().min((l - 1) as f64) as u32, gy.round().min((a - 1) as f64) as u32));
        } else if i.catturato.get() {
            if i.ritorno.get().is_some() {
                return self.trattieni(x, y);
            }
            // si tengono i decimali, altrimenti i movimenti lenti si perdono
            let (rx, ry) = i.residuo.get();
            let (dx, dy) = ((x - ux) / k + rx, (y - uy) / k + ry);
            i.residuo.set((dx.fract(), dy.fract()));
            if dx.trunc() != 0.0 || dy.trunc() != 0.0 {
                self.con(|c, n| c.mouse_di(n, dx as i32, dy as i32));
            }
            self.trattieni(x, y);
        }
    }

    pub fn premi(&self, keycode: u32) {
        if let Some(q) = crate::tasti::per_qemu(keycode) {
            if !self.imp().premuti.borrow().contains(&q) {
                self.imp().premuti.borrow_mut().push(q);
            }
            self.con(|c, n| c.tasto(n, q, true));
        }
    }

    pub fn rilascia(&self, keycode: u32) {
        if let Some(q) = crate::tasti::per_qemu(keycode) {
            // solo se la macchina l'ha visto premere
            let mut p = self.imp().premuti.borrow_mut();
            if let Some(i) = p.iter().position(|x| *x == q) {
                p.remove(i);
                self.con(|c, n| c.tasto(n, q, false));
            }
        }
    }

    /// Manda una combinazione di tasti (codici Linux), per esempio Ctrl+Alt+Canc.
    pub fn combinazione(&self, tasti: &[u32]) {
        for t in tasti {
            self.premi(t + 8);
        }
        for t in tasti.iter().rev() {
            self.rilascia(t + 8);
        }
    }

    /// Lascia tutti i tasti: quando la finestra perde il fuoco il rilascio non arriva più.
    pub fn lascia_tutto(&self) {
        let tasti: Vec<u32> = self.imp().premuti.take();
        let mouse: Vec<u32> = self.imp().tasti_mouse.take();
        self.con(|c, n| {
            tasti.iter().for_each(|q| c.tasto(n, *q, false));
            mouse.iter().for_each(|b| c.tasto_mouse(n, *b, false));
        });
    }

    fn comandi(&self) {
        let moto = gtk::EventControllerMotion::new();
        let w = self.downgrade();
        moto.connect_motion(move |_, x, y| if let Some(s) = w.upgrade() { s.mosso(x, y) });
        let w = self.downgrade();
        moto.connect_enter(move |_, x, y| {
            if let Some(s) = w.upgrade() {
                s.imp().ultimo.set((x, y));
                s.mosso(x, y);
            }
        });
        self.add_controller(moto);

        // pressioni e rilasci del mouse: il controllore grezzo non perde i
        // rilasci fuori dal riquadro, a differenza dei gesti
        let tasti = gtk::EventControllerLegacy::new();
        let w = self.downgrade();
        tasti.connect_event(move |_, ev| {
            let Some(s) = w.upgrade() else { return glib::Propagation::Proceed };
            let fase = match ev.event_type() {
                gdk::EventType::TouchBegin => Some(0),
                gdk::EventType::TouchUpdate => Some(1),
                // «annullato» per QEMU lascerebbe il dito appoggiato
                gdk::EventType::TouchEnd | gdk::EventType::TouchCancel => Some(2),
                _ => None,
            };
            if let Some(fase) = fase {
                let nativo = s.native();
                if let (Some((x, y)), Some(r)) = (ev.position(), nativo) {
                    let (dx, dy) = r.surface_transform();
                    if let Some((x, y)) = r.translate_coordinates(&s, x - dx, y - dy) {
                        s.dito(ev.event_sequence().as_ptr() as usize, fase, x, y);
                    }
                }
                return glib::Propagation::Stop;
            }
            let premuto = match ev.event_type() {
                gdk::EventType::ButtonPress => true,
                gdk::EventType::ButtonRelease => false,
                _ => return glib::Propagation::Proceed,
            };
            let Some(b) = ev.downcast_ref::<gdk::ButtonEvent>().and_then(|b| match b.button() {
                1 => Some(0),
                2 => Some(1),
                3 => Some(2),
                8 => Some(5),
                9 => Some(6),
                _ => None,
            }) else {
                return glib::Propagation::Proceed;
            };
            if premuto {
                s.grab_focus();
                let f = s.imp().al_clic.borrow().clone();
                if f.is_some_and(|f| !f()) {
                    return glib::Propagation::Stop;
                }
                // il primo clic dà il mouse alla macchina, come in VirtualBox
                if !s.imp().assoluto.get() && !s.imp().catturato.get() {
                    s.cattura_mouse(true);
                    return glib::Propagation::Stop;
                }
                s.imp().tasti_mouse.borrow_mut().push(b);
            } else {
                s.imp().tasti_mouse.borrow_mut().retain(|x| *x != b);
            }
            s.con(|c, n| c.tasto_mouse(n, b, premuto));
            glib::Propagation::Stop
        });
        self.add_controller(tasti);

        let rotella = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES | gtk::EventControllerScrollFlags::DISCRETE);
        let w = self.downgrade();
        rotella.connect_scroll(move |_, dx, dy| {
            if let Some(s) = w.upgrade() {
                for (d, meno, piu) in [(dy, 3, 4), (dx, 7, 8)] {
                    let b = if d < 0.0 { meno } else { piu };
                    for _ in 0..d.abs().round() as u32 {
                        s.con(|c, n| {
                            c.tasto_mouse(n, b, true);
                            c.tasto_mouse(n, b, false);
                        });
                    }
                }
            }
            glib::Propagation::Stop
        });
        self.add_controller(rotella);
    }
}

#[cfg(test)]
mod test {
    use super::{disposizione, posto_del_dito};

    #[test]
    fn dita_sullo_schermo() {
        let mut d = vec![];
        assert_eq!(posto_del_dito(&mut d, 7, 1), None);
        assert_eq!((posto_del_dito(&mut d, 7, 0), posto_del_dito(&mut d, 8, 0)), (Some(0), Some(1)));
        // il primo si alza: l'altro tiene il suo numero e il posto si riusa
        assert_eq!((posto_del_dito(&mut d, 7, 2), posto_del_dito(&mut d, 8, 1)), (Some(0), Some(1)));
        assert_eq!((posto_del_dito(&mut d, 9, 0), posto_del_dito(&mut d, 9, 0)), (Some(0), None));
        for n in 20..28 {
            assert!(posto_del_dito(&mut d, n, 0).is_some());
        }
        assert_eq!(posto_del_dito(&mut d, 99, 0), None, "undicesimo dito");
    }

    #[test]
    fn schermi_affiancati_o_duplicati() {
        // due schermi da 1000: si manda 0.3 (cioè 600 su 2000)
        assert_eq!(disposizione(0.3, 598.0, 1000.0, 0.0, 2000.0), Some(true));
        assert_eq!(disposizione(0.3, 298.0, 1000.0, 0.0, 2000.0), Some(false));
        // sul secondo schermo
        assert_eq!(disposizione(0.8, 601.0, 1000.0, 1000.0, 2000.0), Some(true));
        assert_eq!(disposizione(0.8, 801.0, 1000.0, 1000.0, 2000.0), Some(false));
        // vicino all'origine le due ipotesi coincidono; un valore vecchio non dice nulla
        assert_eq!(disposizione(0.01, 12.0, 1000.0, 0.0, 2000.0), None);
        assert_eq!(disposizione(0.3, 900.0, 1000.0, 0.0, 2000.0), None);
    }
}
