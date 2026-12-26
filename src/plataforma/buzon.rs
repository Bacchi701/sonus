//! Cómo avisan los hilos de trabajo al hilo de la ventana.
//!
//! Los avisos van en una cola propia y a la ventana solo le llega un toque para que la revise. Así
//! ningún otro programa puede colar un puntero mandando el mismo mensaje.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::nucleo::api::{Asunto, Respuesta};
use crate::nucleo::app::{AvisoMotor, AvisoSesion};
use crate::nucleo::lienzo::Imagen;

pub const WM_AVISO: u32 = WM_APP + 1;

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
static VENTANA: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

pub fn abrir(ventana: HWND) {
    VENTANA.store(ventana, Ordering::Release);
}

pub fn dejar(aviso: Aviso) {
    let mut cola = COLA.lock().unwrap();
    cola.push_back(aviso);
    // Con uno en la cola ya hay un toque en camino.
    if cola.len() == 1 {
        unsafe { PostMessageW(VENTANA.load(Ordering::Acquire), WM_AVISO, 0, 0) };
    }
}

pub fn recoger() -> VecDeque<Aviso> {
    std::mem::take(&mut *COLA.lock().unwrap())
}
