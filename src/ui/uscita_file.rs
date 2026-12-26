// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Contenuto di un trascinamento che esce dalla macchina: i file si copiano
//! solo quando il programma su cui cadono li chiede.

use std::cell::RefCell;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};

use crate::trascina::{self, Voce};

const TIPO: &str = "text/uri-list";

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Contenuto {
        pub(super) qga: RefCell<PathBuf>,
        pub(super) voci: RefCell<Vec<Voce>>,
        pub(super) finestra: glib::WeakRef<gtk::Window>,
        /// Già copiati: un secondo programma che li chiede non li ricopia.
        pub(super) pronti: RefCell<Option<Vec<PathBuf>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Contenuto {
        const NAME: &'static str = "BisarcaContenuto";
        type Type = super::Contenuto;
        type ParentType = gdk::ContentProvider;
    }

    impl ObjectImpl for Contenuto {}

    impl ContentProviderImpl for Contenuto {
        fn formats(&self) -> gdk::ContentFormats {
            gdk::ContentFormats::new(&[TIPO])
        }

        fn write_mime_type_future(&self, _tipo: &str, uscita: &gio::OutputStream, pri: glib::Priority) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let (o, uscita) = (self.obj().clone(), uscita.clone());
            Box::pin(async move {
                let errore = |e: &str| glib::Error::new(gio::IOErrorEnum::Failed, e);
                let i = o.imp();
                if i.pronti.borrow().is_none() {
                    let (qga, voci) = (i.qga.borrow().clone(), i.voci.borrow().clone());
                    let dove = trascina::cartella_arrivi().join(glib::uuid_string_random().as_str());
                    let av = Arc::new(trascina::Avanzamento::default());
                    let attesa = super::super::macchina::finestra_avanzamento(i.finestra.upgrade().as_ref(), "Copia dei file sul computer", &av);
                    let r = gio::spawn_blocking(move || trascina::preleva(&qga, &voci, &dove, &av)).await.unwrap_or_else(|_| Err("errore interno".into()));
                    attesa.destroy();
                    match r {
                        Ok(v) => *i.pronti.borrow_mut() = Some(v),
                        Err(e) => {
                            eprintln!("trascinamento: {e}");
                            return Err(errore(&e));
                        }
                    }
                }
                let testo: String = i.pronti.borrow().iter().flatten().map(|p| format!("{}\r\n", gio::File::for_path(p).uri())).collect();
                uscita.write_all_future(testo.into_bytes(), pri).await.map(|_| ()).map_err(|(_, e)| e)
            })
        }
    }
}

glib::wrapper! {
    pub struct Contenuto(ObjectSubclass<imp::Contenuto>) @extends gdk::ContentProvider;
}

impl Contenuto {
    pub fn nuovo(qga: PathBuf, voci: Vec<Voce>, finestra: &gtk::Window) -> Contenuto {
        let c: Contenuto = glib::Object::new();
        *c.imp().qga.borrow_mut() = qga;
        *c.imp().voci.borrow_mut() = voci;
        c.imp().finestra.set(Some(finestra));
        c
    }
}
