// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Schermo remoto: porta sulla rete uno dei due server VNC locali di QEMU,
//! quello con la password o quello senza. QEMU sa aprire un server VNC solo
//! all'avvio; così invece si accende, si spegne e si cambia a macchina accesa.
//! Lo fa un processo a parte (`bisarca --remoto <cartella>`), che finisce con
//! la macchina.

use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::vm::Vm;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Parametri {
    /// Diverso a ogni avvio: chi vede un numero non suo smette.
    turno: String,
    porta: u16,
    socket: PathBuf,
    multiple: bool,
}

fn file(run: &Path) -> PathBuf {
    run.join("remoto.json")
}

fn apri(porta: u16) -> std::io::Result<TcpListener> {
    // «::» su Linux accetta anche IPv4
    TcpListener::bind((Ipv6Addr::UNSPECIFIED, porta)).or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, porta)))
}

/// La porta si può usare? Dopo uno spegnimento aspetta che si liberi.
pub fn porta_libera(porta: u16, attesa: Duration) -> Result<(), String> {
    let inizio = Instant::now();
    loop {
        match apri(porta) {
            Ok(_) => return Ok(()),
            Err(e) if inizio.elapsed() >= attesa => return Err(format!("La porta {porta} dello schermo remoto non si può usare: {e}")),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// Accende lo schermo remoto secondo le impostazioni. Se serve una password,
/// QEMU deve già averla.
pub fn avvia(vm: &Vm, run: &Path) -> Result<(), String> {
    let porta = crate::qemu::porta_remota(vm)?;
    porta_libera(porta, Duration::from_secs(3))?;
    let senza = vm.schermo.autenticazione_remota == "Nessuna";
    let p = Parametri {
        turno: gtk::glib::uuid_string_random().to_string(),
        porta,
        socket: run.join(if senza { "registra.sock" } else { "remoto.sock" }),
        multiple: vm.schermo.connessioni_multiple,
    };
    std::fs::write(file(run), serde_json::to_string(&p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if cfg!(test) {
        // nei test l'eseguibile è quello dei test
        let run = run.to_path_buf();
        std::thread::spawn(move || servi(&run).unwrap_or_else(|e| eprintln!("schermo remoto: {e}")));
        return Ok(());
    }
    let log = std::fs::File::create(run.join("remoto.log")).map_err(|e| e.to_string())?;
    let mut figlio = std::process::Command::new(crate::motore::bisarca().map_err(|e| e.to_string())?)
        .arg("--remoto")
        .arg(run)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|e| format!("schermo remoto: {e}"))?;
    std::thread::spawn(move || figlio.wait());
    Ok(())
}

/// Spegne lo schermo remoto: chi è collegato viene scollegato.
pub fn ferma(run: &Path) {
    let _ = std::fs::remove_file(file(run));
}

fn leggi(run: &Path) -> Option<Parametri> {
    serde_json::from_str(&std::fs::read_to_string(file(run)).ok()?).ok()
}

/// `bisarca --remoto <cartella>`: lavora finché le impostazioni restano le sue
/// e la macchina è accesa.
#[cfg(unix)]
pub fn servi(run: &Path) -> Result<(), String> {
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    let p = leggi(run).ok_or("mancano i parametri")?;
    let ascolto = apri(p.porta).map_err(|e| format!("porta {}: {e}", p.porta))?;
    ascolto.set_nonblocking(true).map_err(|e| e.to_string())?;
    let fine = Arc::new(AtomicBool::new(false));
    let collegati = Arc::new(AtomicUsize::new(0));
    // all'avvio della macchina QEMU può non essere ancora pronto
    let inizio = Instant::now();
    let viva = || p.socket.exists() && (inizio.elapsed() < Duration::from_secs(20) || UnixStream::connect(&p.socket).is_ok());
    let mut controllo = Instant::now();
    loop {
        if controllo.elapsed() > Duration::from_millis(300) {
            controllo = Instant::now();
            let avviata = p.socket.exists() || inizio.elapsed() > Duration::from_secs(20);
            if leggi(run).as_ref() != Some(&p) || (avviata && collegati.load(Ordering::Relaxed) == 0 && !viva()) {
                fine.store(true, Ordering::Relaxed);
                // il tempo di chiudere i collegamenti aperti
                std::thread::sleep(Duration::from_millis(400));
                return Ok(());
            }
        }
        let Ok((cliente, _)) = ascolto.accept() else {
            std::thread::sleep(Duration::from_millis(30));
            continue;
        };
        if !p.multiple && collegati.load(Ordering::Relaxed) > 0 {
            continue; // come VirtualBox: uno alla volta
        }
        let _ = cliente.set_nonblocking(false);
        let _ = cliente.set_nodelay(true);
        let Ok(qemu) = UnixStream::connect(&p.socket) else { continue };
        let (Ok(mut c2), Ok(mut q2)) = (cliente.try_clone(), qemu.try_clone()) else { continue };
        collegati.fetch_add(1, Ordering::Relaxed);
        let (fine, collegati) = (fine.clone(), collegati.clone());
        std::thread::spawn(move || {
            let (mut c, mut q) = (cliente, qemu);
            let chiuso = Arc::new(AtomicBool::new(false));
            let segna = |ch: Arc<AtomicBool>, copia: Box<dyn FnOnce() + Send>| {
                std::thread::spawn(move || {
                    copia();
                    ch.store(true, Ordering::Relaxed);
                })
            };
            let (c3, q3) = (c.try_clone(), q.try_clone());
            segna(chiuso.clone(), Box::new(move || drop(std::io::copy(&mut c2, &mut q2))));
            segna(chiuso.clone(), Box::new(move || drop(std::io::copy(&mut q, &mut c))));
            while !chiuso.load(Ordering::Relaxed) && !fine.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
            }
            if let (Ok(c), Ok(q)) = (c3, q3) {
                let _ = c.shutdown(Shutdown::Both);
                let _ = q.shutdown(Shutdown::Both);
            }
            collegati.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

#[cfg(not(unix))]
pub fn servi(_run: &Path) -> Result<(), String> {
    Err("Lo schermo remoto su Windows arriverà con la tappa 3.".into())
}

#[cfg(all(test, unix))]
mod test {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::os::unix::net::UnixListener;

    #[test]
    fn porta_verso_il_socket_e_si_ferma() {
        let run = std::env::temp_dir().join(format!("bisarca-remoto-{}", std::process::id()));
        std::fs::create_dir_all(&run).unwrap();
        let server = UnixListener::bind(run.join("remoto.sock")).unwrap();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut s = s;
                    let mut b = [0; 4];
                    while s.read_exact(&mut b).is_ok() {
                        b.reverse();
                        let _ = s.write_all(&b);
                    }
                });
            }
        });
        let porta = (5950..5990).find(|p| porta_libera(*p, Duration::ZERO).is_ok()).unwrap();
        let mut vm = Vm::default();
        vm.schermo.porta_remota = porta.to_string();
        vm.schermo.autenticazione_remota = "Password".into();
        avvia(&vm, &run).unwrap();
        let collega = || {
            for _ in 0..50 {
                if let Ok(s) = TcpStream::connect(("127.0.0.1", porta)) {
                    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    return s;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("non risponde");
        };
        let mut a = collega();
        let mut b = [0; 4];
        a.write_all(b"ciao").unwrap();
        a.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"oaic");
        // senza «connessioni multiple» il secondo resta fuori
        assert_eq!(collega().read(&mut b).unwrap_or(0), 0);
        ferma(&run);
        assert_eq!(a.read(&mut b).unwrap_or(0), 0, "spegnendolo si scollega chi c'è");
        porta_libera(porta, Duration::from_secs(3)).unwrap();
        std::fs::remove_dir_all(&run).unwrap();
    }
}
