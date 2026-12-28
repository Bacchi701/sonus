//! Cómo avisan los hilos de trabajo al hilo de la ventana.
//!
//! Los avisos van en una cola propia y a la ventana solo le llega un toque para que la revise. Así
//! ningún otro programa puede colar un puntero mandando el mismo mensaje.

use std::collections::VecDeque;
use std::sync::Mutex;

use crate::nucleo::api::{Asunto, Respuesta};
use crate::nucleo::app::{AvisoMotor, AvisoSesion};
use crate::nucleo::lienzo::Imagen;

pub use toque::*;

pub enum Aviso {
    Api(Asunto, Respuesta),
    Caratula(u64, Option<Imagen>),
    /// No se alcanzó a pedir; se puede volver a intentar.
    CaratulaPendiente(u64),
    /// El número distingue este intento de otro que ya se canceló.
    Sesion(u32, AvisoSesion),
    Motor(u32, AvisoMotor),
}

static COLA: Mutex<VecDeque<Aviso>> = Mutex::new(VecDeque::new());

pub fn dejar(aviso: Aviso) {
    let mut cola = COLA.lock().unwrap();
    cola.push_back(aviso);
    // Con uno en la cola ya hay un toque en camino.
    if cola.len() == 1 {
        tocar();
    }
}

pub fn recoger() -> VecDeque<Aviso> {
    std::mem::take(&mut *COLA.lock().unwrap())
}

/// En Windows el toque es un mensaje.
#[cfg(windows)]
mod toque {
    use std::sync::atomic::{AtomicPtr, Ordering};

    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

    pub const WM_AVISO: u32 = WM_APP + 1;

    static VENTANA: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

    pub fn abrir(ventana: HWND) {
        VENTANA.store(ventana, Ordering::Release);
    }

    pub(super) fn tocar() {
        unsafe { PostMessageW(VENTANA.load(Ordering::Acquire), WM_AVISO, 0, 0) };
    }
}

/// En Linux, un contador por el que se puede esperar junto con lo demás.
#[cfg(target_os = "linux")]
mod toque {
    use std::io;
    use std::os::fd::RawFd;
    use std::sync::atomic::{AtomicI32, Ordering};

    static CONTADOR: AtomicI32 = AtomicI32::new(-1);

    /// Dura lo mismo que el programa.
    pub fn abrir() -> io::Result<RawFd> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        CONTADOR.store(fd, Ordering::Release);
        Ok(fd)
    }

    /// Lo deja en cero. Va antes de recoger, para que un aviso que llegue entremedio vuelva a tocar.
    pub fn callar() {
        let mut n = 0_u64;
        unsafe { libc::read(CONTADOR.load(Ordering::Acquire), &mut n as *mut u64 as _, 8) };
    }

    pub(super) fn tocar() {
        let uno = 1_u64;
        unsafe { libc::write(CONTADOR.load(Ordering::Acquire), &uno as *const u64 as _, 8) };
    }
}
