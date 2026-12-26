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

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Schermo {
        pub(super) immagine: RefCell<Option<Immagine>>,
        pub(super) texture: RefCell<Option<gdk::Texture>>,
        /// L'immagine è cambiata dopo l'ultima texture.
        pub(super) vecchia: Cell<bool>,
        pub(super) scala: Cell<bool>,
        /// Sfondo nero intorno all'immagine (schermo intero).
        pub(super) nero: Cell<bool>,
        pub(super) collegamento: RefCell<Option<(Rc<Collegamento>, u32)>>,
        pub(super) assoluto: Cell<bool>,
        pub(super) puntatore: RefCell<Option<gdk::Cursor>>,
        pub(super) ultimo: Cell<(f64, f64)>,
        pub(super) premuti: RefCell<Vec<u32>>,
        pub(super) tasti_mouse: RefCell<Vec<u32>>,
        pub(super) residuo: Cell<(f64, f64)>,
        pub(super) cambio: RefCell<Option<Rc<dyn Fn(i32, i32)>>>,
        pub(super) fotogrammi: Cell<u32>,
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
        let k = if self.imp().scala.get() { (w / l).min(h / a) } else { 1.0 };
        (((w - l * k) / 2.0).max(0.0).floor(), ((h - a * k) / 2.0).max(0.0).floor(), k)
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
    pub fn chiedi(&self, l: u32, a: u32) {
        self.con(|c, n| c.dimensione(n, l, a));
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
        c.ascolta(schermo, Rc::new(move |ev| if let Some(s) = w.upgrade() { s.evento(ev) })).await
    }

    fn evento(&self, ev: Evento) {
        let i = self.imp();
        match ev {
            Evento::Immagine(im) => {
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
            Evento::Cambiata(r) => {
                if let (Some(r), Some(im)) = (r, i.immagine.borrow_mut().as_mut()) {
                    schermo_dbus::aggiorna(im, r);
                }
                i.vecchia.set(true);
                self.queue_draw();
            }
            Evento::Spento => {
                *i.immagine.borrow_mut() = None;
                *i.texture.borrow_mut() = None;
                self.queue_draw();
            }
            Evento::Puntatore(l, a, hx, hy, dati) => {
                if l > 0 && a > 0 && dati.len() >= (l * a * 4) as usize {
                    let t = gdk::MemoryTexture::new(l, a, gdk::MemoryFormat::B8g8r8a8, &glib::Bytes::from_owned(dati), l as usize * 4);
                    let c = gdk::Cursor::from_texture(&t, hx.clamp(0, l - 1), hy.clamp(0, a - 1), None);
                    self.set_cursor(Some(&c));
                    *i.puntatore.borrow_mut() = Some(c);
                }
            }
            Evento::Posizione(_, _, visibile) => {
                if visibile {
                    self.set_cursor(i.puntatore.borrow().as_ref());
                } else {
                    self.set_cursor_from_name(Some("none"));
                }
            }
        }
    }

    fn con(&self, f: impl FnOnce(&Collegamento, u32)) {
        if let Some((c, n)) = self.imp().collegamento.borrow().as_ref() {
            f(c, *n);
        }
    }

    fn mosso(&self, x: f64, y: f64) {
        let i = self.imp();
        let (ux, uy) = i.ultimo.replace((x, y));
        let (px, py, k) = self.posa();
        let (l, a) = self.dimensione_macchina();
        if l == 0 {
            return;
        }
        if i.assoluto.get() {
            let gx = ((x - px) / k).clamp(0.0, (l - 1) as f64) as u32;
            let gy = ((y - py) / k).clamp(0.0, (a - 1) as f64) as u32;
            self.con(|c, n| c.mouse_in(n, gx, gy));
        } else {
            // si tengono i decimali, altrimenti i movimenti lenti si perdono
            let (rx, ry) = i.residuo.get();
            let (dx, dy) = ((x - ux) / k + rx, (y - uy) / k + ry);
            i.residuo.set((dx.fract(), dy.fract()));
            if dx.trunc() != 0.0 || dy.trunc() != 0.0 {
                self.con(|c, n| c.mouse_di(n, dx as i32, dy as i32));
            }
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
