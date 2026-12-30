// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Socket Unix su ogni sistema. Windows 10 (dalla 1803) e 11 li hanno, e QEMU
//! li usa, ma la libreria standard di Rust no: qui hanno la stessa forma che
//! su Linux, così il resto del programma è uno solo.

#[cfg(unix)]
pub use std::os::unix::net::{UnixListener, UnixStream};

#[cfg(windows)]
pub use finestre::{UnixListener, UnixStream};

#[cfg(windows)]
mod finestre {
    use std::io::{self, Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::os::windows::io::{AsRawSocket, FromRawSocket, IntoRawSocket, RawSocket};
    use std::path::Path;
    use std::time::Duration;

    const AF_UNIX: i32 = 1;
    const SOCK_STREAM: i32 = 1;
    const NESSUNO: RawSocket = RawSocket::MAX;
    /// WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT
    const MODO: u32 = 0x01 | 0x80;
    /// Byte di WSAPROTOCOL_INFOW.
    const INFO: usize = 628;

    #[repr(C)]
    struct Indirizzo {
        famiglia: u16,
        percorso: [u8; 108],
    }

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSASocketW(famiglia: i32, tipo: i32, protocollo: i32, info: *const u8, gruppo: u32, modo: u32) -> RawSocket;
        fn WSADuplicateSocketW(s: RawSocket, processo: u32, info: *mut u8) -> i32;
        fn connect(s: RawSocket, a: *const Indirizzo, lungo: i32) -> i32;
        fn bind(s: RawSocket, a: *const Indirizzo, lungo: i32) -> i32;
        fn listen(s: RawSocket, coda: i32) -> i32;
        fn accept(s: RawSocket, a: *mut Indirizzo, lungo: *mut i32) -> RawSocket;
        fn closesocket(s: RawSocket) -> i32;
        fn WSAGetLastError() -> i32;
    }

    fn errore() -> io::Error {
        io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
    }

    fn indirizzo(p: &Path) -> io::Result<Indirizzo> {
        // Windows vuole il percorso in UTF-8, con lo zero finale
        let t = p.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "percorso del socket non valido"))?;
        let mut percorso = [0; 108];
        if t.len() >= percorso.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("percorso del socket troppo lungo: {t}")));
        }
        percorso[..t.len()].copy_from_slice(t.as_bytes());
        Ok(Indirizzo { famiglia: AF_UNIX as u16, percorso })
    }

    /// Crea un socket e gli applica `f` (connect o bind).
    fn nuovo(p: &Path, f: unsafe extern "system" fn(RawSocket, *const Indirizzo, i32) -> i32) -> io::Result<RawSocket> {
        // la libreria standard avvia Winsock al primo socket suo: lo si fa nascere
        static AVVIATO: std::sync::Once = std::sync::Once::new();
        AVVIATO.call_once(|| drop(std::net::UdpSocket::bind("127.0.0.1:0")));
        let a = indirizzo(p)?;
        unsafe {
            let s = WSASocketW(AF_UNIX, SOCK_STREAM, 0, std::ptr::null(), 0, MODO);
            if s == NESSUNO {
                return Err(errore());
            }
            if f(s, &a, size_of::<Indirizzo>() as i32) != 0 {
                let e = errore();
                closesocket(s);
                return Err(e);
            }
            Ok(s)
        }
    }

    /// Per Windows un socket collegato è uguale qualunque sia la famiglia:
    /// lettura, scrittura, attese e copie le fa già `TcpStream`.
    pub struct UnixStream(TcpStream);

    impl UnixStream {
        pub fn connect(p: impl AsRef<Path>) -> io::Result<UnixStream> {
            nuovo(p.as_ref(), connect).map(|s| UnixStream(unsafe { TcpStream::from_raw_socket(s) }))
        }

        /// Due socket collegati fra loro (Windows non ha `socketpair`).
        pub fn pair() -> io::Result<(UnixStream, UnixStream)> {
            use std::sync::atomic::{AtomicU32, Ordering};
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!("bisarca-{}-{}.sock", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_file(&p);
            let r = UnixListener::bind(&p).and_then(|a| {
                let uno = UnixStream::connect(&p)?;
                Ok((uno, a.accept()?.0))
            });
            let _ = std::fs::remove_file(&p);
            r
        }

        pub fn try_clone(&self) -> io::Result<UnixStream> {
            self.0.try_clone().map(UnixStream)
        }

        pub fn set_read_timeout(&self, t: Option<Duration>) -> io::Result<()> {
            self.0.set_read_timeout(t)
        }

        pub fn set_write_timeout(&self, t: Option<Duration>) -> io::Result<()> {
            self.0.set_write_timeout(t)
        }

        pub fn set_nonblocking(&self, si: bool) -> io::Result<()> {
            self.0.set_nonblocking(si)
        }

        pub fn shutdown(&self, come: Shutdown) -> io::Result<()> {
            self.0.shutdown(come)
        }

        /// Dati con cui il processo `pid` apre una copia di questo socket.
        pub fn per_processo(&self, pid: u32) -> io::Result<Vec<u8>> {
            // allineata come la struttura di Windows
            let mut info = [0u32; INFO / 4];
            if unsafe { WSADuplicateSocketW(self.0.as_raw_socket(), pid, info.as_mut_ptr().cast()) } != 0 {
                return Err(errore());
            }
            Ok(info.iter().flat_map(|x| x.to_ne_bytes()).collect())
        }
    }

    impl IntoRawSocket for UnixStream {
        fn into_raw_socket(self) -> RawSocket {
            self.0.into_raw_socket()
        }
    }

    impl Read for UnixStream {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.0.read(b)
        }
    }

    impl Write for UnixStream {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for &UnixStream {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            (&self.0).read(b)
        }
    }

    impl Write for &UnixStream {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            (&self.0).write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    pub struct UnixListener(TcpListener);

    impl UnixListener {
        pub fn bind(p: impl AsRef<Path>) -> io::Result<UnixListener> {
            let s = nuovo(p.as_ref(), bind)?;
            let a = UnixListener(unsafe { TcpListener::from_raw_socket(s) });
            if unsafe { listen(s, 128) } != 0 { Err(errore()) } else { Ok(a) }
        }

        /// Il secondo valore non dice niente: c'è per avere la forma di Linux.
        pub fn accept(&self) -> io::Result<(UnixStream, ())> {
            let s = unsafe { accept(self.0.as_raw_socket(), std::ptr::null_mut(), std::ptr::null_mut()) };
            if s == NESSUNO { Err(errore()) } else { Ok((UnixStream(unsafe { TcpStream::from_raw_socket(s) }), ())) }
        }

        pub fn incoming(&self) -> impl Iterator<Item = io::Result<UnixStream>> + '_ {
            std::iter::from_fn(|| Some(self.accept().map(|(s, _)| s)))
        }

        pub fn set_nonblocking(&self, si: bool) -> io::Result<()> {
            self.0.set_nonblocking(si)
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn va_e_torna() {
        let d = std::env::temp_dir().join(format!("bisarca-presa-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let ascolto = UnixListener::bind(d.join("a.sock")).unwrap();
        let mut a = UnixStream::connect(d.join("a.sock")).unwrap();
        let mut b = ascolto.accept().unwrap().0;
        a.write_all(b"ciao").unwrap();
        let mut v = [0; 4];
        b.read_exact(&mut v).unwrap();
        assert_eq!(&v, b"ciao");
        let (mut a, mut b) = UnixStream::pair().unwrap();
        b.try_clone().unwrap().write_all(b"tre!").unwrap();
        a.read_exact(&mut v).unwrap();
        assert_eq!(&v, b"tre!");
        drop(a);
        assert_eq!(b.read(&mut v).unwrap(), 0);
        let _ = std::fs::remove_dir_all(d);
    }
}
