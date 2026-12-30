// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Riquadro «Anteprima» dei Dettagli: lo schermo della macchina in piccolo,
//! aggiornato come in VirtualBox (ogni secondo, o l'intervallo scelto col tasto
//! destro). Una macchina in pausa o salvata si vede in grigio.

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::util::tr;
use crate::config::Globale;
use crate::esecuzione::{self, cartella_run, file_stato};
use crate::vm::{StatoVm, Vm};

const LARGHEZZA: usize = 200;
const ALTEZZA_MASSIMA: usize = 200;
/// Voci del menu e millisecondi (0 = ferma).
const INTERVALLI: [(&str, u32); 6] = [
    ("Aggiornamento disabilitato", 0),
    ("Ogni 0.5 sec", 500),
    ("Ogni 1 sec", 1000),
    ("Ogni 2 sec", 2000),
    ("Ogni 5 sec", 5000),
    ("Ogni 10 sec", 10000),
];

/// Immagine a tre byte per punto (rosso, verde, blu).
#[derive(Clone, Debug, PartialEq)]
pub struct Immagine {
    l: usize,
    a: usize,
    punti: Vec<u8>,
}

/// Legge un PPM binario (P6), il formato di `screendump`.
fn leggi_ppm(b: &[u8]) -> Option<Immagine> {
    let mut i = 0;
    let mut parole = Vec::new();
    while parole.len() < 4 {
        while b.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        if b[i] == b'#' {
            while *b.get(i)? != b'\n' {
                i += 1;
            }
            continue;
        }
        let da = i;
        while !b.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        parole.push(std::str::from_utf8(&b[da..i]).ok()?);
    }
    let (l, a) = (parole[1].parse::<usize>().ok()?, parole[2].parse::<usize>().ok()?);
    if parole[0] != "P6" || parole[3] != "255" || l == 0 || a == 0 {
        return None;
    }
    let punti = b.get(i + 1..(i + 1).checked_add(l.checked_mul(a)?.checked_mul(3)?)?)?.to_vec();
    Some(Immagine { l, a, punti })
}

/// Rimpicciolisce alla misura del riquadro, facendo la media dei punti.
fn riduci(i: &Immagine) -> Immagine {
    let a = (i.a * LARGHEZZA / i.l).clamp(1, ALTEZZA_MASSIMA);
    let mut punti = Vec::with_capacity(LARGHEZZA * a * 3);
    for y in 0..a {
        let y0 = y * i.a / a;
        let y1 = ((y + 1) * i.a / a).max(y0 + 1);
        for x in 0..LARGHEZZA {
            let x0 = x * i.l / LARGHEZZA;
            let x1 = ((x + 1) * i.l / LARGHEZZA).max(x0 + 1);
            let mut s = [0u32; 3];
            for r in y0..y1 {
                for p in i.punti[(r * i.l + x0) * 3..(r * i.l + x1) * 3].chunks_exact(3) {
                    s.iter_mut().zip(p).for_each(|(s, p)| *s += *p as u32);
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            punti.extend(s.map(|s| (s / n) as u8));
        }
    }
    Immagine { l: LARGHEZZA, a, punti }
}

/// Grigia e più scura: non è lo schermo di una macchina che lavora.
fn spegni(i: &mut Immagine) {
    for p in i.punti.chunks_exact_mut(3) {
        let g = ((p[0] as u32 * 11 + p[1] as u32 * 16 + p[2] as u32 * 5) / 64) as u8;
        p.fill(g);
    }
}

fn da_texture(t: &gdk::Texture) -> Immagine {
    let (l, a) = (t.width() as usize, t.height() as usize);
    let mut b = vec![0u8; l * a * 4];
    t.download(&mut b, l * 4);
    // B8G8R8A8 nei computer x86
    Immagine { l, a, punti: b.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect() }
}

/// Lo schermo di quando si è salvato lo stato, accanto al file dello stato.
pub fn file_salvata(percorso: &Path) -> PathBuf {
    file_stato(percorso).with_extension("stato.png")
}

/// Da chiamare prima di salvare lo stato. Non per le macchine cifrate: sul
/// disco resterebbe in chiaro ciò che c'era sullo schermo.
pub fn fotografa(vm: &Vm, sock: &Path, percorso: &Path) {
    let f = file_salvata(percorso);
    if vm.cifra_dischi {
        let _ = std::fs::remove_file(f);
    } else {
        let _ = esecuzione::comando(sock, "screendump", serde_json::json!({ "filename": f.to_string_lossy(), "format": "png" }));
    }
}

fn file_3d(uuid: &str) -> (PathBuf, PathBuf) {
    let d = cartella_run(uuid);
    (d.join("anteprima.vuole"), d.join("anteprima3d.ppm"))
}

fn recente(f: &Path) -> bool {
    std::fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|e| e < Duration::from_secs(15))
}

/// Con l'accelerazione 3D QEMU non sa fotografare lo schermo: lo dà la
/// finestra della macchina, se il gestore l'ha chiesto da poco.
pub fn dalla_finestra(uuid: &str, t: Option<gdk::Texture>) {
    let (vuole, foto) = file_3d(uuid);
    if let (true, Some(t)) = (recente(&vuole), t) {
        let i = riduci(&da_texture(&t));
        let mut b = format!("P6\n{} {}\n255\n", i.l, i.a).into_bytes();
        b.extend(&i.punti);
        let tmp = foto.with_extension("tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(tmp, foto);
        }
    }
}

/// Schermo attuale di una macchina accesa (blocca: fuori dal ciclo di GTK).
fn scatta(uuid: &str, tre_d: bool) -> Option<Immagine> {
    let d = cartella_run(uuid);
    if tre_d {
        let (vuole, foto) = file_3d(uuid);
        let _ = std::fs::write(vuole, "");
        // vecchia = finestra chiusa: vale quello che dà QEMU
        if let Some(i) = std::fs::read(&foto).ok().filter(|_| recente(&foto)).and_then(|b| leggi_ppm(&b)) {
            return Some(i);
        }
    }
    // un nome per processo: due gestori non si pestano il file
    let f = d.join(format!("anteprima-{}.ppm", std::process::id()));
    esecuzione::comando(&d.join("qmp.sock"), "screendump", serde_json::json!({ "filename": f.to_string_lossy() })).ok()?;
    let b = std::fs::read(&f).ok();
    let _ = std::fs::remove_file(&f);
    leggi_ppm(&b?).map(|i| riduci(&i))
}

/// La cornice con lo schermo; finché non c'è un'immagine mostra il nome.
pub fn cornice(vm: &Vm) -> gtk::Box {
    let cornice = gtk::Box::new(gtk::Orientation::Vertical, 0);
    cornice.add_css_class("anteprima-cornice");
    cornice.set_halign(gtk::Align::Center);
    cornice.set_valign(gtk::Align::Start);
    cornice.set_margin_start(6);
    cornice.set_margin_end(6);
    // L'etichetta stessa fa da schermo: nessun figlio con vexpand, che in GTK4
    // si propagherebbe ai contenitori e allungherebbe tutta la riga.
    let nome = gtk::Label::new(Some(&vm.nome));
    nome.add_css_class("anteprima-schermo");
    nome.set_size_request(LARGHEZZA as i32, 112);
    nome.set_wrap(true);
    nome.set_justify(gtk::Justification::Center);
    cornice.append(&nome);
    let foto = gtk::Picture::new();
    foto.set_can_shrink(false);
    foto.set_visible(false);
    cornice.append(&foto);

    let tasto = gtk::GestureClick::new();
    tasto.set_button(gdk::BUTTON_SECONDARY);
    tasto.connect_pressed(|g, _, x, y| {
        g.set_state(gtk::EventSequenceState::Claimed);
        if let Some(w) = g.widget() {
            menu(&w, x, y);
        }
    });
    cornice.add_controller(tasto);

    let accesa = matches!(vm.stato, StatoVm::InEsecuzione | StatoVm::InPausa);
    if accesa || vm.stato == StatoVm::Salvata {
        let (c, f, n) = (cornice.downgrade(), foto.downgrade(), nome.downgrade());
        let (uuid, stato, tre_d) = (vm.uuid.clone(), vm.stato, vm.schermo.accelerazione_3d);
        glib::spawn_future_local(async move {
            loop {
                // il riquadro si rifà a ogni cambio di macchina o di stato: con lui finisce il giro
                if c.upgrade().is_none() {
                    break;
                }
                let ms = intervallo();
                if ms > 0 && c.upgrade().is_some_and(|c| c.is_mapped()) {
                    let u = uuid.clone();
                    let i = gio::spawn_blocking(move || {
                        if accesa {
                            return scatta(&u, tre_d);
                        }
                        let p = Globale::carica().macchine.into_iter().find(|m| m.uuid == u)?.percorso;
                        gdk::Texture::from_filename(file_salvata(&p)).ok().map(|t| riduci(&da_texture(&t)))
                    });
                    let i = i.await.ok().flatten();
                    let (Some(foto), Some(nome)) = (f.upgrade(), n.upgrade()) else { break };
                    if let Some(mut i) = i {
                        if stato != StatoVm::InEsecuzione {
                            spegni(&mut i);
                        }
                        let t = gdk::MemoryTexture::new(i.l as i32, i.a as i32, gdk::MemoryFormat::R8g8b8, &glib::Bytes::from_owned(i.punti), i.l * 3);
                        foto.set_paintable(Some(&t));
                    }
                    foto.set_visible(foto.paintable().is_some());
                    nome.set_visible(!foto.is_visible());
                    if !accesa {
                        break;
                    }
                }
                glib::timeout_future(Duration::from_millis(if ms == 0 { 1000 } else { ms as u64 })).await;
            }
        });
    }
    cornice
}

thread_local! {
    static INTERVALLO: Cell<Option<u32>> = const { Cell::new(None) };
}

fn intervallo() -> u32 {
    INTERVALLO.get().unwrap_or_else(|| {
        let v = Globale::carica().anteprima_ms;
        INTERVALLO.set(Some(v));
        v
    })
}

fn menu(ancora: &gtk::Widget, x: f64, y: f64) {
    let modello = gio::Menu::new();
    for (testo, ms) in INTERVALLI {
        modello.append(Some(&tr(testo)), Some(&format!("anteprima.ogni::{ms}")));
    }
    let a = gio::SimpleAction::new_stateful("ogni", Some(glib::VariantTy::STRING), &intervallo().to_string().to_variant());
    a.connect_activate(|a, v| {
        let Some(v) = v else { return };
        a.set_state(v);
        let ms = v.str().and_then(|s| s.parse().ok()).unwrap_or(1000);
        INTERVALLO.set(Some(ms));
        let mut g = Globale::carica();
        g.anteprima_ms = ms;
        let _ = g.salva();
    });
    let gruppo = gio::SimpleActionGroup::new();
    gruppo.add_action(&a);
    let pop = gtk::PopoverMenu::from_model(Some(&modello));
    pop.insert_action_group("anteprima", Some(&gruppo));
    pop.set_has_arrow(false);
    pop.set_halign(gtk::Align::Start);
    pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    pop.set_parent(ancora);
    super::util::apri_al_volo(&pop);
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn legge_riduce_e_spegne() {
        let mut b = b"P6\n# prova\n400 300\n255\n".to_vec();
        for y in 0..300 {
            for x in 0..400 {
                b.extend(if x < 200 { [200, 100, 0] } else { [0, 0, if y < 150 { 250 } else { 50 }] });
            }
        }
        let i = leggi_ppm(&b).unwrap();
        assert_eq!((i.l, i.a), (400, 300));
        let mut r = riduci(&i);
        assert_eq!((r.l, r.a, r.punti.len()), (200, 150, 200 * 150 * 3));
        assert_eq!((&r.punti[..3], &r.punti[199 * 3..200 * 3], &r.punti[r.punti.len() - 3..]), (&[200, 100, 0][..], &[0, 0, 250][..], &[0, 0, 50][..]));
        spegni(&mut r);
        assert_eq!(&r.punti[..3], &[59, 59, 59]);
        // più piccola del riquadro, troncata, altro formato
        assert_eq!(riduci(&Immagine { l: 2, a: 1, punti: vec![9; 6] }).punti[0], 9);
        assert!(leggi_ppm(&b[..500]).is_none() && leggi_ppm(b"P5\n1 1\n255\n0").is_none() && leggi_ppm(b"").is_none());
    }
}
