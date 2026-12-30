//! El icono junto al reloj, los menús y las teclas multimedia del teclado.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE,
    VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_LARGE_ICON, NIIF_NOSOUND, NIIF_USER, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

use super::sistema::{ancho, copiar_en};
use crate::nucleo::app::{Comando, Opcion};

pub const WM_BANDEJA: u32 = WM_APP + 2;

pub struct Bandeja {
    ventana: HWND,
    icono: HICON,
    icono_grande: HICON,
}

impl Bandeja {
    pub fn nueva(ventana: HWND, icono: HICON, icono_grande: HICON) -> Self {
        Self { ventana, icono, icono_grande }
    }

    fn datos(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.ventana,
            uID: 1,
            ..Default::default()
        }
    }

    /// Pone el icono. También sirve para reponerlo cuando se reinicia el Explorador.
    pub fn poner(&self, leyenda: &str) {
        let mut d = self.datos();
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_BANDEJA;
        d.hIcon = self.icono;
        copiar_en(&mut d.szTip, leyenda);
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &d);
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &d);
        }
    }

    pub fn decir(&self, leyenda: &str) {
        let mut d = self.datos();
        d.uFlags = NIF_TIP | NIF_SHOWTIP;
        copiar_en(&mut d.szTip, leyenda);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    pub fn avisar(&self, titulo: &str, texto: &str) {
        let mut d = self.datos();
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND;
        d.hBalloonIcon = self.icono_grande;
        copiar_en(&mut d.szInfoTitle, titulo);
        copiar_en(&mut d.szInfo, texto);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    pub fn quitar(&self) {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &self.datos()) };
    }
}

/// Pide que los menús sean del mismo color que la app.
///
/// Windows sabe dibujarlos en oscuro, pero solo lo ofrece con estas dos funciones sin nombre. Si una
/// versión no las tiene, los menús quedan claros y nada más.
fn colorear_menus(oscuro: bool) {
    const ELEGIR_MODO: usize = 135;
    const OLVIDAR_COLORES: usize = 136;
    unsafe {
        let temas = LoadLibraryExW(w!("uxtheme.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if temas.is_null() {
            return;
        }
        let elegir = GetProcAddress(temas, ELEGIR_MODO as *const u8);
        let olvidar = GetProcAddress(temas, OLVIDAR_COLORES as *const u8);
        if let (Some(elegir), Some(olvidar)) = (elegir, olvidar) {
            type Cualquiera = unsafe extern "system" fn() -> isize;
            type Elegir = unsafe extern "system" fn(i32) -> i32;
            type Olvidar = unsafe extern "system" fn();
            // 2 es siempre oscuro y 3 siempre claro.
            std::mem::transmute::<Cualquiera, Elegir>(elegir)(if oscuro { 2 } else { 3 });
            std::mem::transmute::<Cualquiera, Olvidar>(olvidar)();
        }
    }
}

/// Muestra un menú y devuelve lo que se eligió. No vuelve hasta que se cierra, y mientras tanto la
/// ventana sigue recibiendo mensajes: hay que llamarla sin tener prestado el estado.
pub fn menu(ventana: HWND, opciones: &[Opcion], p: POINT, oscuro: bool) -> Option<Comando> {
    colorear_menus(oscuro);
    unsafe {
        let mut comandos = Vec::new();
        let menu = armar(opciones, &mut comandos);
        if menu.is_null() {
            return None;
        }
        // La primera es la que hace el clic normal.
        SetMenuDefaultItem(menu, 0, 1);
        // Sin esto el menú no se cierra al pulsar en otra parte.
        SetForegroundWindow(ventana);
        let estilo = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let elegida = TrackPopupMenuEx(menu, estilo, p.x, p.y, ventana, null()) as usize;
        PostMessageW(ventana, WM_NULL, 0, 0);
        // Se lleva también los submenús.
        DestroyMenu(menu);
        comandos.get(elegida.checked_sub(1)?).copied()
    }
}

/// Crea un menú con sus submenús. El número de cada opción es su lugar en `comandos`, contado desde uno.
unsafe fn armar(opciones: &[Opcion], comandos: &mut Vec<Comando>) -> HMENU {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return menu;
        }
        // Un «&» en el nombre de una canción no es un atajo.
        let rotulo = |texto: &str| ancho(&texto.replace('&', "&&"));
        let segun = |activa: bool| if activa { MF_ENABLED } else { MF_GRAYED };
        for o in opciones {
            match o {
                Opcion::Separador => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
                Opcion::Comando { comando, texto, activa, marcada } => {
                    comandos.push(*comando);
                    let estilo =
                        MF_STRING | segun(*activa) | if *marcada { MF_CHECKED } else { MF_UNCHECKED };
                    AppendMenuW(menu, estilo, comandos.len(), rotulo(texto).as_ptr());
                }
                Opcion::Submenu { texto, opciones, activa } => {
                    let otro = armar(opciones, comandos);
                    if !otro.is_null()
                        && AppendMenuW(menu, MF_POPUP | segun(*activa), otro as usize, rotulo(texto).as_ptr())
                            == 0
                    {
                        DestroyMenu(otro);
                    }
                }
            }
        }
        menu
    }
}

const TECLAS: [(u16, Comando); 4] = [
    (VK_MEDIA_PLAY_PAUSE, Comando::Alternar),
    (VK_MEDIA_STOP, Comando::Detener),
    (VK_MEDIA_NEXT_TRACK, Comando::Siguiente),
    (VK_MEDIA_PREV_TRACK, Comando::Anterior),
];

/// Recibe las teclas multimedia aunque se esté usando otro programa.
pub fn teclas_multimedia(ventana: HWND, si: bool) {
    for (i, (tecla, _)) in TECLAS.iter().enumerate() {
        unsafe {
            if si {
                RegisterHotKey(ventana, i as i32, MOD_NOREPEAT, *tecla as u32);
            } else {
                UnregisterHotKey(ventana, i as i32);
            }
        }
    }
}

pub fn comando_de_tecla(cual: usize) -> Option<Comando> {
    TECLAS.get(cual).map(|t| t.1)
}
