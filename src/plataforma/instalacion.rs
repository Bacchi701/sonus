//! Deja la app instalada como cualquier otra: en el menú Inicio y en Aplicaciones instaladas.
//!
//! No hay un instalador aparte. El mismo ejecutable, abierto desde cualquier otra carpeta, se copia a
//! `%LOCALAPPDATA%\Programs\Sonus` y abre esa copia. Abrir uno más nuevo la actualiza. Todo queda en la
//! cuenta de la persona, así que no hacen falta permisos de administrador.

use std::ffi::c_void;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONQUESTION, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
};
use windows_sys::core::{GUID, HRESULT, PCWSTR};

use super::sistema::{self, ancho, ancho_ruta};
use super::{anfitrion, archivos};
use crate::nucleo::app::NOMBRE;

pub const DESINSTALAR: &str = "--desinstalar";
const SIN_PREGUNTAR: &str = "--sin-preguntar";
const INSTALADA: &str = "--instalada";
const ACTUALIZADA: &str = "--actualizada";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const FICHA: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Sonus";

fn carpeta_de(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(PathBuf::from).filter(|r| r.is_absolute())
}

fn carpeta() -> Option<PathBuf> {
    Some(carpeta_de("LOCALAPPDATA")?.join("Programs").join(NOMBRE))
}

fn acceso() -> Option<PathBuf> {
    let menu = carpeta_de("APPDATA")?.join("Microsoft\\Windows\\Start Menu\\Programs");
    Some(menu.join(format!("{NOMBRE}.lnk")))
}

/// Lo que se le cuenta a la persona cuando la copia recién instalada se abre por primera vez.
pub fn novedad(argumento: &str) -> Option<&'static str> {
    match argumento {
        INSTALADA => Some("Sonus quedó instalado. Ya puedes borrar el archivo que descargaste."),
        ACTUALIZADA => Some("Sonus quedó actualizado. Ya puedes borrar el archivo que descargaste."),
        _ => None,
    }
}

/// Si esta no es la copia instalada, la instala o la actualiza y la abre. Verdadero si ya se abrió la
/// otra y esta no tiene nada más que hacer.
pub fn ceder(en_bandeja: bool) -> bool {
    // La versión de pruebas se usa desde donde se compila, salvo que se pida lo contrario.
    #[cfg(feature = "simulacion")]
    if std::env::var_os("SONUS_INSTALAR").is_none() {
        return false;
    }
    let (Ok(esta), Some(carpeta)) = (std::env::current_exe(), carpeta()) else { return false };
    let instalada = carpeta.join(format!("{NOMBRE}.exe"));
    if misma(&esta, &instalada) {
        return false;
    }
    let argumento = match instalar(&esta, &instalada) {
        Ok(argumento) => argumento,
        Err(e) => {
            // Sin instalar funciona igual, así que se sigue desde aquí.
            archivos::anotar(&format!("no se pudo instalar: {e}"));
            return false;
        }
    };
    let argumento = if en_bandeja { Some("--bandeja") } else { argumento };
    Command::new(&instalada).args(argumento).current_dir(&carpeta).spawn().is_ok()
}

fn misma(a: &Path, b: &Path) -> bool {
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

fn instalar(esta: &Path, instalada: &Path) -> io::Result<Option<&'static str>> {
    let habia = instalada.is_file();
    let datos = fs::read(esta)?;
    if habia {
        let version = sistema::leer_texto(FICHA, "DisplayVersion").unwrap_or_default();
        if numeros(&version) > numeros(VERSION) || fs::read(instalada).is_ok_and(|d| d == datos) {
            // Abrir otra vez el archivo descargado, o uno antiguo, solo muestra la que ya está.
            return Ok(None);
        }
    }
    anfitrion::cerrar_la_abierta();
    let mut intentos = 0;
    // El programa recién cerrado y el antivirus sueltan el archivo un momento después.
    while let Err(e) = archivos::guardar(instalada, &datos) {
        intentos += 1;
        if intentos == 25 {
            return Err(e);
        }
        thread::sleep(Duration::from_millis(200));
    }
    registrar(instalada, datos.len());
    if let Some(acceso) = acceso()
        && let Err(e) = crear_acceso(&acceso, instalada)
    {
        archivos::anotar(&format!("no se pudo crear el acceso del menú Inicio: 0x{e:08X}"));
    }
    sistema::mudar_inicio(instalada);
    Ok(Some(if habia { ACTUALIZADA } else { INSTALADA }))
}

/// `1.10.0` es más nueva que `1.9.3`.
fn numeros(version: &str) -> [u32; 3] {
    let mut partes = version.split('.').map(|p| p.parse().unwrap_or(0));
    std::array::from_fn(|_| partes.next().unwrap_or(0))
}

/// La ficha que Windows muestra en Aplicaciones instaladas.
fn registrar(instalada: &Path, largo: usize) {
    let exe = instalada.display();
    let quitar = format!("\"{exe}\" {DESINSTALAR}");
    let textos = [
        ("DisplayName", NOMBRE.to_string()),
        ("DisplayVersion", VERSION.to_string()),
        ("DisplayIcon", exe.to_string()),
        ("InstallLocation", instalada.parent().unwrap_or(instalada).display().to_string()),
        ("QuietUninstallString", format!("{quitar} {SIN_PREGUNTAR}")),
        ("UninstallString", quitar),
    ];
    for (nombre, texto) in textos {
        sistema::escribir_texto(FICHA, nombre, &texto);
    }
    for (nombre, numero) in [("EstimatedSize", largo.div_ceil(1024) as u32), ("NoModify", 1), ("NoRepair", 1)]
    {
        sistema::escribir_numero(FICHA, nombre, numero);
    }
}

// ---- Desinstalar --------------------------------------------------------------------------------

/// Lo que abre Windows al pulsar Desinstalar.
pub fn desinstalar(argumento: Option<&str>) {
    let callada = argumento == Some(SIN_PREGUNTAR);
    let pregunta = "¿Desinstalar Sonus?\n\nTambién se borran de este equipo tu permiso de Spotify, la clave del motor y tus ajustes.";
    if !callada && avisar(pregunta, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) != IDYES {
        return;
    }
    anfitrion::cerrar_la_abierta();
    sistema::iniciar_con_windows(false);
    if let Some(acceso) = acceso() {
        let _ = fs::remove_file(acceso);
    }
    let mut quedan = Vec::new();
    if !archivos::borrar_todo() {
        quedan.push(archivos::base().to_path_buf());
    }
    if let Some(carpeta) = carpeta().filter(|c| c.exists()) {
        // Un programa abierto no se puede borrar, pero sí mover. Lo que queda en la carpeta temporal es
        // solo esta copia del programa, y Windows la limpia. Se usa la de esta misma carpeta y no la de `TEMP`,
        // que puede estar en otro disco, y ahí mover no es posible.
        let temporal = carpeta.ancestors().nth(2).unwrap_or(&carpeta).join("Temp");
        let retirada = temporal.join("Sonus-desinstalado.exe");
        let _ = fs::create_dir_all(&temporal);
        // Windows no deja borrar la carpeta en la que está trabajando un programa.
        let _ = std::env::set_current_dir(&temporal);
        let _ = fs::remove_file(&retirada);
        let _ = fs::rename(carpeta.join(format!("{NOMBRE}.exe")), &retirada);
        if !archivos::borrar(std::slice::from_ref(&carpeta), Duration::from_secs(5)) {
            quedan.push(carpeta);
        }
    }
    sistema::borrar_llave(FICHA);
    if !quedan.is_empty() && !callada {
        let lista: Vec<_> = quedan.iter().map(|r| r.display().to_string()).collect();
        let texto = format!(
            "Sonus se desinstaló, pero quedó algo sin borrar. Puedes borrar:\n\n{}",
            lista.join("\n")
        );
        avisar(&texto, MB_ICONERROR);
    }
}

fn avisar(texto: &str, estilo: u32) -> i32 {
    unsafe {
        MessageBoxW(null_mut(), ancho(texto).as_ptr(), ancho(NOMBRE).as_ptr(), estilo | MB_SETFOREGROUND)
    }
}

// ---- El acceso del menú Inicio ------------------------------------------------------------------

const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const I_SHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const I_PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

/// Un objeto COM, que se suelta solo. Se llama a sus funciones por el lugar que ocupan en su tabla.
struct Objeto(*mut c_void);

impl Objeto {
    /// `F` tiene que ser el tipo exacto de la función que está en ese lugar.
    unsafe fn funcion<F: Copy>(&self, lugar: usize) -> F {
        let tabla = *(self.0 as *const *const *const c_void);
        std::mem::transmute_copy(&*tabla.add(lugar))
    }

    unsafe fn poner(&self, lugar: usize, texto: &[u16]) -> Result<(), HRESULT> {
        let f: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT = self.funcion(lugar);
        bien(f(self.0, texto.as_ptr()))
    }
}

impl Drop for Objeto {
    fn drop(&mut self) {
        unsafe {
            let soltar: unsafe extern "system" fn(*mut c_void) -> u32 = self.funcion(2);
            soltar(self.0);
        }
    }
}

fn bien(estado: HRESULT) -> Result<(), HRESULT> {
    if estado >= 0 { Ok(()) } else { Err(estado) }
}

fn crear_acceso(acceso: &Path, programa: &Path) -> Result<(), HRESULT> {
    const DESCRIPCION: usize = 7;
    const CARPETA: usize = 9;
    const PROGRAMA: usize = 20;
    const GUARDAR: usize = 6;
    unsafe {
        bien(CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32))?;
        let hecho = (|| {
            let mut p = null_mut();
            bien(CoCreateInstance(&SHELL_LINK, null_mut(), CLSCTX_INPROC_SERVER, &I_SHELL_LINK, &mut p))?;
            let enlace = Objeto(p);
            enlace.poner(PROGRAMA, &ancho_ruta(programa))?;
            enlace.poner(CARPETA, &ancho_ruta(programa.parent().unwrap_or(programa)))?;
            enlace.poner(DESCRIPCION, &ancho("Tu música de Spotify, sin el peso"))?;
            let pedir: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT =
                enlace.funcion(0);
            let mut p = null_mut();
            bien(pedir(enlace.0, &I_PERSIST_FILE, &mut p))?;
            let archivo = Objeto(p);
            let guardar: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT =
                archivo.funcion(GUARDAR);
            bien(guardar(archivo.0, ancho_ruta(acceso).as_ptr(), 1))
        })();
        CoUninitialize();
        hecho
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn compara_versiones_por_numero() {
        assert!(numeros("1.10.0") > numeros("1.9.3"));
        assert!(numeros("2.0.0") > numeros("1.99.99"));
        assert_eq!(numeros(""), [0, 0, 0]);
        assert!(numeros(VERSION) > [0, 0, 0]);
    }

    #[test]
    fn crea_un_acceso_de_verdad() {
        let acceso = std::env::temp_dir().join(format!("sonus-acceso-{}.lnk", std::process::id()));
        crear_acceso(&acceso, &std::env::current_exe().unwrap()).unwrap();
        let datos = fs::read(&acceso).unwrap();
        assert_eq!(datos[..4], [0x4C, 0, 0, 0], "así empiezan todos los accesos de Windows");
        fs::remove_file(acceso).unwrap();
    }
}
