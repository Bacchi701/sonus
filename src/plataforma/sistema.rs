//! Piezas sueltas de Windows: textos, reloj, registro, portapapeles y navegador.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GetTickCount64};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows_sys::core::w;

use crate::nucleo::app::NOMBRE;
use crate::nucleo::reproduccion::Reloj;

/// Texto en UTF-16 terminado en cero, como lo piden las funciones de Windows.
pub fn ancho(texto: &str) -> Vec<u16> {
    texto.encode_utf16().chain([0]).collect()
}

pub fn ancho_ruta(ruta: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    ruta.as_os_str().encode_wide().chain([0]).collect()
}

/// Copia un texto a un campo de largo fijo, cortándolo si no cabe y sin partir un carácter.
pub fn copiar_en(destino: &mut [u16], texto: &str) {
    let mut n = 0;
    for c in texto.chars() {
        if n + c.len_utf16() >= destino.len() {
            break;
        }
        n += c.encode_utf16(&mut destino[n..]).len();
    }
    destino[n..].fill(0);
}

pub fn reloj() -> Reloj {
    let epoca = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    // Este contador sigue avanzando mientras el equipo está suspendido.
    Reloj { mono: unsafe { GetTickCount64() }, epoca }
}

pub fn carpeta_de_windows() -> PathBuf {
    let mut buf = [0_u16; 260];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    PathBuf::from(String::from_utf16_lossy(&buf[..n.min(buf.len())]))
}

/// Abre una página en el navegador. Se le encarga a otro proceso porque hacerlo desde aquí dejaría
/// cargados varios megabytes de componentes de Windows.
pub fn navegar(url: &str) {
    // Las direcciones se arman aquí, pero esta es la última puerta antes de otro programa.
    let segura = url.starts_with("https://") && url.bytes().all(|b| b.is_ascii_graphic() && b != b'"');
    if !segura {
        return;
    }
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let _ = Command::new(carpeta_de_windows().join("rundll32.exe"))
        .raw_arg("url.dll,FileProtocolHandler")
        .raw_arg(url)
        .spawn();
}

pub fn copiar(ventana: HWND, texto: &str) -> bool {
    let datos = ancho(texto);
    unsafe {
        if OpenClipboard(ventana) == 0 {
            return false;
        }
        EmptyClipboard();
        let bloque = GlobalAlloc(GMEM_MOVEABLE, datos.len() * 2);
        let mut listo = false;
        if !bloque.is_null() {
            let p = GlobalLock(bloque) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(datos.as_ptr(), p, datos.len());
                GlobalUnlock(bloque);
                // Si el portapapeles lo acepta, el bloque pasa a ser suyo.
                listo = !SetClipboardData(CF_UNICODETEXT as u32, bloque as _).is_null();
            }
            if !listo {
                GlobalFree(bloque);
            }
        }
        CloseClipboard();
        listo
    }
}

/// Verdadero si las apps deben ir en oscuro según la configuración de Windows.
pub fn prefiere_oscuro() -> bool {
    let mut valor = 1_u32;
    let mut largo = 4_u32;
    let estado = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut valor as *mut u32 as _,
            &mut largo,
        )
    };
    estado == ERROR_SUCCESS && valor == 0
}

const INICIO: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

fn orden_de_inicio() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" --bandeja", exe.display()))
}

/// Lo que Windows abre al iniciar con ese nombre.
fn inicio_de(nombre: &str) -> Option<String> {
    let nombre = ancho(nombre);
    let mut buf = [0_u16; 600];
    let mut largo = size_of_val(&buf) as u32;
    let estado = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            INICIO,
            nombre.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr() as _,
            &mut largo,
        )
    };
    let texto = String::from_utf16_lossy(&buf[..(largo as usize / 2).saturating_sub(1).min(buf.len())]);
    (estado == ERROR_SUCCESS).then_some(texto)
}

/// Verdadero solo si lo que se inicia es esta misma copia del programa.
pub fn inicia_con_windows() -> bool {
    inicio_de(NOMBRE).is_some_and(|i| Some(i) == orden_de_inicio())
}

/// Si la app partía con Windows con otro nombre, ahora parte esta copia.
pub fn heredar_inicio(anterior: &str) {
    if inicio_de(anterior).is_some() {
        iniciar_con_windows(true);
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, INICIO, ancho(anterior).as_ptr()) };
    }
}

pub fn iniciar_con_windows(si: bool) {
    let nombre = ancho(NOMBRE);
    unsafe {
        if !si {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, INICIO, nombre.as_ptr());
        } else if let Some(orden) = orden_de_inicio() {
            let orden = ancho(&orden);
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                INICIO,
                nombre.as_ptr(),
                REG_SZ,
                orden.as_ptr() as _,
                (orden.len() * 2) as u32,
            );
        }
    }
}
