//! El llavero que el núcleo le guarda a cada cuenta. Lo comparten los programas de esa cuenta, vive en la memoria del núcleo,
//! que no va a dar al intercambio, y se pierde al apagar el equipo. Cerrar la sesión no lo borra.

use std::ffi::{CString, c_long};

use libc::{KEY_SPEC_THREAD_KEYRING, KEY_SPEC_USER_KEYRING, SYS_add_key, SYS_keyctl, syscall};
use libc::{KEYCTL_LINK, KEYCTL_READ, KEYCTL_SEARCH, KEYCTL_UNLINK};

#[derive(Debug, Clone, Copy)]
pub struct Llavero(i32);

impl Llavero {
    pub const DE_LA_CUENTA: Self = Self(KEY_SPEC_USER_KEYRING);

    /// Donde no se puede, como en un contenedor, no pasa nada: después no estará.
    pub fn guardar(self, nombre: &str, dato: &[u8]) {
        let Ok(nombre) = CString::new(nombre) else { return };
        let (tipo, nombre) = (c"user".as_ptr(), nombre.as_ptr());
        unsafe { syscall(SYS_add_key, tipo, nombre, dato.as_ptr(), dato.len(), self.0) };
    }

    /// Solo si mide justo eso.
    pub fn leer<const N: usize>(self, nombre: &str) -> Option<[u8; N]> {
        let cual = self.buscar(nombre)?;
        let mut dato = [0_u8; N];
        let largo = unsafe {
            // Lo que guardó otro programa solo lo entrega si está al alcance de un llavero propio.
            syscall(SYS_keyctl, KEYCTL_LINK, self.0, KEY_SPEC_THREAD_KEYRING);
            syscall(SYS_keyctl, KEYCTL_READ, cual, dato.as_mut_ptr(), N)
        };
        (largo == N as c_long).then_some(dato)
    }

    pub fn borrar(self, nombre: &str) {
        if let Some(cual) = self.buscar(nombre) {
            unsafe { syscall(SYS_keyctl, KEYCTL_UNLINK, cual, self.0) };
        }
    }

    fn buscar(self, nombre: &str) -> Option<c_long> {
        let nombre = CString::new(nombre).ok()?;
        let (tipo, nombre) = (c"user".as_ptr(), nombre.as_ptr());
        let cual = unsafe { syscall(SYS_keyctl, KEYCTL_SEARCH, self.0, tipo, nombre, 0) };
        (cual > 0).then_some(cual)
    }

    /// Uno vacío y aparte del de la cuenta, que dura lo que dure la prueba.
    #[cfg(test)]
    pub fn de_prueba() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static CUANTOS: AtomicU32 = AtomicU32::new(0);
        let nombre = CString::new(format!("sonus-{}", CUANTOS.fetch_add(1, Ordering::Relaxed))).unwrap();
        let (tipo, nada) = (c"keyring".as_ptr(), std::ptr::null::<u8>());
        let id =
            unsafe { syscall(SYS_add_key, tipo, nombre.as_ptr(), nada, 0_usize, KEY_SPEC_THREAD_KEYRING) };
        assert!(id > 0, "aquí el núcleo no da llaveros: {}", std::io::Error::last_os_error());
        Self(id as i32)
    }
}

#[cfg(test)]
mod pruebas {
    use std::thread;

    use super::*;

    #[test]
    fn lo_que_guarda_un_programa_lo_lee_otro_de_la_misma_cuenta() {
        /// Un hilo sin nada en común con los demás ve lo mismo que otro programa abierto por el escritorio.
        fn aparte<R: Send + 'static>(f: impl FnOnce(Llavero, &str) -> R + Send + 'static) -> R {
            let nombre = format!("sonus:prueba-{}", std::process::id());
            let hilo = thread::spawn(move || {
                let nueva = std::ptr::null::<u8>();
                assert!(unsafe { syscall(SYS_keyctl, libc::KEYCTL_JOIN_SESSION_KEYRING, nueva) } > 0);
                f(Llavero::DE_LA_CUENTA, &nombre)
            });
            hilo.join().unwrap()
        }
        assert_eq!(aparte(|l, nombre| l.leer::<4>(nombre)), None);
        aparte(|l, nombre| l.guardar(nombre, b"dato"));
        assert_eq!(aparte(|l, nombre| l.leer(nombre)), Some(*b"dato"));
        assert_eq!(aparte(|l, nombre| (l.leer::<3>(nombre), l.leer::<5>(nombre))), (None, None));
        aparte(|l, nombre| l.guardar(nombre, b"otro"));
        assert_eq!(aparte(|l, nombre| l.leer(nombre)), Some(*b"otro"));
        aparte(|l, nombre| l.borrar(nombre));
        assert_eq!(aparte(|l, nombre| l.leer::<4>(nombre)), None);
    }

    #[test]
    fn los_de_prueba_no_se_mezclan() {
        let (uno, otro) = (Llavero::de_prueba(), Llavero::de_prueba());
        uno.guardar("a", b"1");
        assert_eq!((uno.leer("a"), otro.leer::<1>("a")), (Some(*b"1"), None));
        assert_eq!(Llavero::DE_LA_CUENTA.leer::<1>("a"), None);
    }
}
