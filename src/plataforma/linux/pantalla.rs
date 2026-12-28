//! La sesión termina cuando se va la pantalla. Como la app puede estar sin ventana, mantiene con ella una conexión en la
//! que nunca dice nada, solo para enterarse.

use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use x11rb::rust_connection::RustConnection;

const CORTES: libc::c_short = libc::POLLHUP | libc::POLLERR | libc::POLLNVAL;

pub enum Testigo {
    Wayland(UnixStream),
    X11(Box<RustConnection>),
}

impl Testigo {
    /// `None` si no hay ninguna pantalla.
    pub fn nuevo() -> Option<Self> {
        let ruta = std::env::var_os("WAYLAND_DISPLAY").map(PathBuf::from).and_then(|nombre| {
            // Si es una ruta completa, `join` se queda con ella.
            Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(nombre))
        });
        let de_x11 = || Some(Self::X11(Box::new(RustConnection::connect(None).ok()?.0)));
        ruta.and_then(|r| Self::de_wayland(&r)).or_else(de_x11)
    }

    fn de_wayland(ruta: &Path) -> Option<Self> {
        Some(Self::Wayland(UnixStream::connect(ruta).ok()?))
    }

    fn descriptor(&self) -> RawFd {
        match self {
            Self::Wayland(s) => s.as_raw_fd(),
            Self::X11(c) => c.stream().as_raw_fd(),
        }
    }

    /// No pregunta por nada, así que solo suena si se corta.
    pub fn oido(&self) -> libc::pollfd {
        libc::pollfd { fd: self.descriptor(), events: 0, revents: 0 }
    }

    /// Verdadero si se cortó, o si se corta en los próximos milisegundos.
    pub fn cortado(&self, espera: i32) -> bool {
        let mut o = self.oido();
        unsafe { libc::poll(&mut o, 1, espera) };
        o.revents & CORTES != 0
    }
}

#[cfg(test)]
mod pruebas {
    use std::io::Write;
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn se_entera_solo_del_corte() {
        let carpeta = std::env::temp_dir().join(format!("sonus-pantalla-{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        let ruta = carpeta.join("wayland-9");
        let puerta = UnixListener::bind(&ruta).unwrap();
        let t = Testigo::de_wayland(&ruta).unwrap();
        let (mut escritorio, _) = puerta.accept().unwrap();
        escritorio.write_all(b"algo que nadie va a leer").unwrap();
        assert!(!t.cortado(0));
        drop(escritorio);
        assert!(t.cortado(1000));

        // El escritorio se reinicia, pero la puerta sigue abierta.
        let t = Testigo::de_wayland(&ruta).unwrap();
        assert!(!t.cortado(0));
        drop(puerta);
        assert!(t.cortado(1000));
        assert!(Testigo::de_wayland(&ruta).is_none(), "se terminó la sesión");
        std::fs::remove_dir_all(carpeta).unwrap();
    }
}
