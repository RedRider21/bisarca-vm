// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Immagini 3D: QEMU le disegna sulla scheda video e ne passa solo un
//! riferimento (dmabuf). GTK 4.6 non sa mostrarlo, quindi un filo a parte le
//! rilegge con EGL, senza finestre: va con X11, Wayland e qualunque GTK.
//! EGL e GLES si caricano all'uso: senza, il resto del programma funziona.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::mpsc;

/// Immagine sulla scheda video.
pub struct Dmabuf {
    /// Piani: descrittore, inizio, passo.
    pub piani: Vec<(OwnedFd, u32, u32)>,
    pub fourcc: u32,
    pub modificatore: u64,
    /// Dimensioni della memoria e parte da mostrare (x, y, l, a).
    pub l: u32,
    pub a: u32,
    pub parte: (u32, u32, u32, u32),
    /// La prima riga in memoria è quella in basso (QEMU lo chiama `y0_top`).
    pub capovolta: bool,
}

pub enum Ordine {
    Nuova(Dmabuf),
    Rileggi,
}

/// Larghezza, altezza e pixel BGRA senza spazi, dalla riga in alto.
pub type Letta = Result<(usize, usize, Vec<u8>), String>;

/// Avvia il filo che legge; `f` è chiamata lì dentro a ogni immagine letta.
pub fn avvia(f: impl Fn(Letta) + Send + 'static) -> mpsc::Sender<Ordine> {
    let (tx, rx) = mpsc::channel::<Ordine>();
    std::thread::spawn(move || {
        let egl = match Egl::nuovo() {
            Ok(e) => e,
            Err(e) => return f(Err(e)),
        };
        let mut attuale: Option<(c_uint, Dmabuf)> = None;
        while let Ok(primo) = rx.recv() {
            // conta solo l'ultima immagine arrivata
            for o in std::iter::once(primo).chain(rx.try_iter()) {
                if let Ordine::Nuova(d) = o {
                    match egl.importa(&d) {
                        Ok(t) => {
                            if let Some((vecchia, _)) = attuale.replace((t, d)) {
                                unsafe { (egl.elimina)(1, &vecchia) };
                            }
                        }
                        Err(e) => f(Err(e)),
                    }
                }
            }
            if let Some((t, d)) = &attuale {
                f(Ok(egl.leggi(*t, d)));
            }
        }
    });
    tx
}

type Punt = *mut c_void;

struct Egl {
    schermo: Punt,
    crea_immagine: unsafe extern "C" fn(Punt, Punt, c_uint, Punt, *const c_int) -> Punt,
    distruggi_immagine: unsafe extern "C" fn(Punt, Punt) -> c_uint,
    immagine_in_texture: unsafe extern "C" fn(c_uint, Punt),
    genera: unsafe extern "C" fn(c_int, *mut c_uint),
    elimina: unsafe extern "C" fn(c_int, *const c_uint),
    lega: unsafe extern "C" fn(c_uint, c_uint),
    aggancia: unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint, c_int),
    leggi_pixel: unsafe extern "C" fn(c_int, c_int, c_int, c_int, c_uint, c_uint, Punt),
}

const TEXTURE_2D: c_uint = 0x0DE1;
const FRAMEBUFFER: c_uint = 0x8D40;

impl Egl {
    fn nuovo() -> Result<Egl, String> {
        unsafe {
            let apri = |n: &CStr| {
                let l = libc::dlopen(n.as_ptr(), libc::RTLD_NOW);
                if l.is_null() { Err(format!("manca {}", n.to_string_lossy())) } else { Ok(l) }
            };
            let (e, g) = (apri(c"libEGL.so.1")?, apri(c"libGLESv2.so.2")?);
            let indirizzo: unsafe extern "C" fn(*const c_char) -> Punt = std::mem::transmute(simbolo(e, c"eglGetProcAddress")?);
            let ext = |n: &CStr| Some(indirizzo(n.as_ptr())).filter(|p| !p.is_null()).ok_or(format!("manca {}", n.to_string_lossy()));

            let schermo_di: unsafe extern "C" fn(c_uint, Punt, *const c_int) -> Punt = std::mem::transmute(ext(c"eglGetPlatformDisplayEXT")?);
            let inizia: unsafe extern "C" fn(Punt, *mut c_int, *mut c_int) -> c_uint = std::mem::transmute(simbolo(e, c"eglInitialize")?);
            let api: unsafe extern "C" fn(c_uint) -> c_uint = std::mem::transmute(simbolo(e, c"eglBindAPI")?);
            let contesto: unsafe extern "C" fn(Punt, Punt, Punt, *const c_int) -> Punt = std::mem::transmute(simbolo(e, c"eglCreateContext")?);
            let corrente: unsafe extern "C" fn(Punt, Punt, Punt, Punt) -> c_uint = std::mem::transmute(simbolo(e, c"eglMakeCurrent")?);
            let nullo = std::ptr::null_mut();

            // EGL_PLATFORM_SURFACELESS_MESA
            let schermo = schermo_di(0x31DD, nullo, std::ptr::null());
            let (mut a, mut b) = (0, 0);
            if schermo.is_null() || inizia(schermo, &mut a, &mut b) == 0 || api(0x30A0) == 0 {
                return Err("EGL non disponibile".into());
            }
            // OpenGL ES 2, senza configurazione (EGL_KHR_no_config_context)
            let c = contesto(schermo, nullo, nullo, [0x3098, 2, 0x3038].as_ptr());
            if c.is_null() || corrente(schermo, nullo, nullo, c) == 0 {
                return Err("OpenGL ES non disponibile".into());
            }
            let egl = Egl {
                schermo,
                crea_immagine: std::mem::transmute::<Punt, _>(ext(c"eglCreateImageKHR")?),
                distruggi_immagine: std::mem::transmute::<Punt, _>(ext(c"eglDestroyImageKHR")?),
                immagine_in_texture: std::mem::transmute::<Punt, _>(ext(c"glEGLImageTargetTexture2DOES")?),
                genera: std::mem::transmute::<Punt, _>(simbolo(g, c"glGenTextures")?),
                elimina: std::mem::transmute::<Punt, _>(simbolo(g, c"glDeleteTextures")?),
                lega: std::mem::transmute::<Punt, _>(simbolo(g, c"glBindTexture")?),
                aggancia: std::mem::transmute::<Punt, _>(simbolo(g, c"glFramebufferTexture2D")?),
                leggi_pixel: std::mem::transmute::<Punt, _>(simbolo(g, c"glReadPixels")?),
            };
            let genera_fb: unsafe extern "C" fn(c_int, *mut c_uint) = std::mem::transmute(simbolo(g, c"glGenFramebuffers")?);
            let lega_fb: unsafe extern "C" fn(c_uint, c_uint) = std::mem::transmute(simbolo(g, c"glBindFramebuffer")?);
            let mut fb = 0;
            genera_fb(1, &mut fb);
            lega_fb(FRAMEBUFFER, fb);
            Ok(egl)
        }
    }

    fn importa(&self, d: &Dmabuf) -> Result<c_uint, String> {
        let mut v: Vec<c_int> = vec![0x3057, d.l as c_int, 0x3056, d.a as c_int, 0x3271, d.fourcc as c_int];
        // per piano: descrittore, inizio, passo, modificatore (basso e alto)
        const PIANI: [[c_int; 5]; 4] = [
            [0x3272, 0x3273, 0x3274, 0x3443, 0x3444],
            [0x3275, 0x3276, 0x3277, 0x3445, 0x3446],
            [0x3278, 0x3279, 0x327A, 0x3447, 0x3448],
            [0x3440, 0x3441, 0x3442, 0x3449, 0x344A],
        ];
        for (nomi, (fd, inizio, passo)) in PIANI.iter().zip(&d.piani) {
            v.extend([nomi[0], fd.as_raw_fd(), nomi[1], *inizio as c_int, nomi[2], *passo as c_int]);
            // DRM_FORMAT_MOD_INVALID: non dichiarato
            if d.modificatore != 0x00ff_ffff_ffff_ffff {
                v.extend([nomi[3], d.modificatore as u32 as c_int, nomi[4], (d.modificatore >> 32) as u32 as c_int]);
            }
        }
        v.push(0x3038);
        unsafe {
            let nullo = std::ptr::null_mut();
            let im = (self.crea_immagine)(self.schermo, nullo, 0x3270, nullo, v.as_ptr());
            if im.is_null() {
                return Err(format!("immagine della scheda video non importabile (formato {:#x}, modificatore {:#x})", d.fourcc, d.modificatore));
            }
            let mut t = 0;
            (self.genera)(1, &mut t);
            (self.lega)(TEXTURE_2D, t);
            (self.immagine_in_texture)(TEXTURE_2D, im);
            (self.distruggi_immagine)(self.schermo, im); // resta viva la texture
            Ok(t)
        }
    }

    fn leggi(&self, t: c_uint, d: &Dmabuf) -> (usize, usize, Vec<u8>) {
        let (x, y, l, a) = d.parte;
        let mut v = vec![0u8; l as usize * a as usize * 4];
        unsafe {
            (self.aggancia)(FRAMEBUFFER, 0x8CE0, TEXTURE_2D, t, 0);
            // GL_BGRA_EXT, GL_UNSIGNED_BYTE
            (self.leggi_pixel)(x as c_int, y as c_int, l as c_int, a as c_int, 0x80E1, 0x1401, v.as_mut_ptr().cast());
        }
        if d.capovolta {
            let passo = l as usize * 4;
            v = v.chunks_exact(passo).rev().flatten().copied().collect();
        }
        (l as usize, a as usize, v)
    }
}

fn simbolo(l: Punt, n: &CStr) -> Result<Punt, String> {
    let p = unsafe { libc::dlsym(l, n.as_ptr()) };
    if p.is_null() { Err(format!("manca {}", n.to_string_lossy())) } else { Ok(p) }
}

/// Si possono leggere qui le immagini della scheda video?
pub fn disponibile() -> bool {
    static R: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // in un filo a parte: il contesto non deve restare su quello grafico
    *R.get_or_init(|| std::thread::spawn(|| Egl::nuovo().is_ok()).join().unwrap_or(false))
}
