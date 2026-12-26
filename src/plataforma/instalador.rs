//! Descarga e instala Soloist desde los servidores de Spotify.
//!
//! Corre en un proceso aparte (`Chincol.exe --instalar-motor`) que le cuenta a la app cómo va por su
//! salida estándar. Nada se instala si no lleva la firma digital de Spotify AB.

use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CERT_E_REVOCATION_FAILURE, CRYPT_E_NO_REVOCATION_CHECK, CRYPT_E_REVOCATION_OFFLINE,
};
use windows_sys::Win32::Security::Cryptography::{
    CERT_NAME_ATTR_TYPE, CertGetNameStringW, szOID_ORGANIZATION_NAME,
};
use windows_sys::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
    WTD_DISABLE_MD2_MD4, WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT, WTD_REVOKE_NONE, WTD_REVOKE_WHOLECHAIN,
    WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
};

use super::http::{self, Http, Peticion};
use super::motor::{SIN_CONSOLA, carpeta};
use super::proceso::{Orden, Trabajo, lanzar};
use super::sistema::{ancho_ruta, carpeta_de_windows};
use super::{archivos, sistema};
use crate::nucleo::app::AvisoMotor;

pub const ARGUMENTO: &str = "--instalar-motor";
const RUTA: &str = "/soloist_release_windows_x86_64.zip";
const TOPE: usize = 120 * 1024 * 1024;
const FIRMANTE: &str = "Spotify AB";
const PROGRAMA: &str = "soloist.exe";
const LICENCIAS: &str = "THIRD_PARTY_LICENSES.txt";

/// Entiende una línea del proceso que instala.
pub fn leer_linea(linea: &str) -> Option<AvisoMotor> {
    let (que, resto) = linea.trim_end().split_once(' ')?;
    match que {
        "avance" => {
            let (hecho, total) = resto.split_once(' ')?;
            Some(AvisoMotor::Avance { hecho: hecho.parse().ok()?, total: total.parse().ok()? })
        }
        "listo" => Some(AvisoMotor::Instalado { fecha: resto.parse().ok()? }),
        "fallo" => Some(AvisoMotor::Fallo(resto.into())),
        _ => None,
    }
}

/// Lo que hace el proceso aparte.
pub fn correr() {
    let contar = |linea: String| {
        let mut salida = io::stdout();
        let _ = writeln!(salida, "{linea}").and_then(|()| salida.flush());
    };
    match instalar(&mut |hecho, total| contar(format!("avance {hecho} {total}"))) {
        Ok(fecha) => contar(format!("listo {fecha}")),
        Err(motivo) => {
            archivos::anotar(&format!("instalación: {motivo}"));
            contar(format!("fallo {motivo}"));
        }
    }
}

fn instalar(avance: &mut dyn FnMut(u32, u32)) -> Result<i64, String> {
    let nuevo = carpeta("nuevo");
    let _ = fs::remove_dir_all(&nuevo);
    fs::create_dir_all(&nuevo).map_err(|e| format!("No se pudo crear la carpeta del motor: {e}."))?;
    let resultado = preparar(&nuevo, avance);
    if resultado.is_err() {
        let _ = fs::remove_dir_all(&nuevo);
    }
    resultado
}

fn preparar(nuevo: &Path, avance: &mut dyn FnMut(u32, u32)) -> Result<i64, String> {
    let zip = nuevo.join("soloist.zip");
    descargar(&zip, avance)?;
    extraer(&zip, nuevo, PROGRAMA).map_err(|e| {
        archivos::anotar(&format!("extraer: {e}"));
        "No se pudo abrir el archivo descargado. Vuelve a intentarlo.".to_string()
    })?;
    // Sin este archivo el motor funciona igual.
    let _ = extraer(&zip, nuevo, LICENCIAS);
    let _ = fs::remove_file(&zip);
    let exe = nuevo.join(PROGRAMA);
    match firmante(&exe) {
        Ok(quien) if quien == FIRMANTE => {}
        otro => {
            archivos::anotar(&format!("firma: {otro:?}"));
            return Err("El archivo descargado no lleva la firma de Spotify, así que no se instaló.".into());
        }
    }
    let fecha = fecha_de_version(&exe)?;
    cambiar(nuevo, &carpeta("actual"))?;
    Ok(fecha)
}

fn descargar(zip: &Path, avance: &mut dyn FnMut(u32, u32)) -> Result<(), String> {
    let sin_red = |e: http::Falla| {
        archivos::anotar(&format!("descarga: {e}"));
        "No se pudo descargar el motor de Spotify. Revisa tu conexión y vuelve a intentarlo.".to_string()
    };
    let mut archivo = File::create(zip).map_err(|e| format!("No se pudo guardar la descarga: {e}."))?;
    let peticion = Peticion {
        metodo: "GET",
        servidor: http::DESCARGA_MOTOR,
        ruta: RUTA,
        cabeceras: "",
        cuerpo: b"",
        tope: TOPE,
    };
    let mut disco = Ok(());
    let (mut hecho, mut contado) = (0_u32, 0);
    let (estado, _) = Http::nuevo()
        .and_then(|mut h| {
            h.recibir(&peticion, &mut |trozo, total| {
                disco = archivo.write_all(trozo);
                hecho += trozo.len() as u32;
                let total = total.unwrap_or(0);
                let parte = (hecho as u64 * 100).checked_div(total as u64).unwrap_or(0);
                if parte != contado {
                    contado = parte;
                    avance(hecho, total);
                }
                disco.is_ok()
            })
        })
        .map_err(sin_red)?;
    disco.map_err(|e| format!("No se pudo guardar la descarga: {e}."))?;
    if estado != 200 {
        return Err(format!("Spotify no entregó el motor (error {estado}). Inténtalo más tarde."));
    }
    archivo.sync_all().map_err(|e| format!("No se pudo guardar la descarga: {e}."))
}

/// Saca un solo archivo del zip con el `tar` que trae Windows.
fn extraer(zip: &Path, destino: &Path, nombre: &str) -> Result<(), String> {
    let error = |e: io::Error| e.to_string();
    let trabajo = Trabajo::nuevo().map_err(error)?;
    let proceso = lanzar(Orden {
        exe: &carpeta_de_windows().join("tar.exe"),
        argumentos: &["-xf", &zip.to_string_lossy(), "-C", &destino.to_string_lossy(), nombre],
        carpeta: destino,
        trabajo: &trabajo,
        con_entrada: false,
        con_salida: false,
        registro: None,
        banderas: SIN_CONSOLA,
    })
    .map_err(error)?;
    match proceso.esperar(120_000) {
        Some(0) if destino.join(nombre).is_file() => Ok(()),
        codigo => Err(format!("{nombre}: tar terminó con {codigo:?}")),
    }
}

/// Comprueba la firma digital y devuelve la organización que firmó.
pub fn firmante(exe: &Path) -> Result<String, i32> {
    match revisar_firma(exe, true) {
        // Si no se puede preguntar por certificados anulados, la firma igual se comprueba.
        Err(CERT_E_REVOCATION_FAILURE | CRYPT_E_REVOCATION_OFFLINE | CRYPT_E_NO_REVOCATION_CHECK) => {
            revisar_firma(exe, false)
        }
        r => r,
    }
}

fn revisar_firma(exe: &Path, anulados: bool) -> Result<String, i32> {
    let ruta = ancho_ruta(exe);
    let mut archivo = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: ruta.as_ptr(),
        hFile: null_mut(),
        pgKnownSubject: null_mut(),
    };
    let mut datos = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: if anulados { WTD_REVOKE_WHOLECHAIN } else { WTD_REVOKE_NONE },
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut archivo },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_DISABLE_MD2_MD4 | if anulados { WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT } else { 0 },
        ..Default::default()
    };
    let mut accion = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    unsafe {
        let estado = WinVerifyTrust(sistema::NINGUNA, &mut accion, &mut datos as *mut _ as *mut c_void);
        let quien = if estado == 0 { organizacion(&datos) } else { None };
        datos.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(sistema::NINGUNA, &mut accion, &mut datos as *mut _ as *mut c_void);
        if estado == 0 { Ok(quien.unwrap_or_default()) } else { Err(estado) }
    }
}

/// Organización del certificado con el que se firmó, ya comprobado.
unsafe fn organizacion(datos: &WINTRUST_DATA) -> Option<String> {
    let proveedor = WTHelperProvDataFromStateData(datos.hWVTStateData);
    if proveedor.is_null() {
        return None;
    }
    let firma = WTHelperGetProvSignerFromChain(proveedor, 0, 0, 0);
    if firma.is_null() {
        return None;
    }
    let certificado = WTHelperGetProvCertFromChain(firma, 0);
    if certificado.is_null() || (*certificado).pCert.is_null() {
        return None;
    }
    let mut buf = [0_u16; 256];
    let oid = szOID_ORGANIZATION_NAME as *const c_void;
    let n = CertGetNameStringW(
        (*certificado).pCert,
        CERT_NAME_ATTR_TYPE,
        0,
        oid,
        buf.as_mut_ptr(),
        buf.len() as u32,
    );
    Some(String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)]))
}

/// Le pregunta al programa de qué día es. De paso confirma que este equipo puede abrirlo.
fn fecha_de_version(exe: &Path) -> Result<i64, String> {
    let leer = || -> io::Result<String> {
        let trabajo = Trabajo::nuevo()?;
        let mut p = lanzar(Orden {
            exe,
            argumentos: &["--version"],
            carpeta: exe.parent().unwrap_or(exe),
            trabajo: &trabajo,
            con_entrada: false,
            con_salida: true,
            registro: None,
            banderas: SIN_CONSOLA,
        })?;
        let salida = p.salida.take();
        if p.esperar(20_000).is_none() {
            trabajo.terminar();
        }
        let mut texto = Vec::new();
        if let Some(s) = salida {
            s.take(64 * 1024).read_to_end(&mut texto)?;
        }
        Ok(String::from_utf8_lossy(&texto).into_owned())
    };
    let texto = leer().map_err(|e| format!("El motor no se pudo abrir en este equipo: {e}."))?;
    fecha_en(&texto).ok_or_else(|| {
        archivos::anotar(&format!("versión: {}", texto.lines().next().unwrap_or_default()));
        "El motor no se pudo abrir en este equipo.".into()
    })
}

/// `soloist 2.1.1.16 build 1798221707 (20261225) (...)`
fn fecha_en(version: &str) -> Option<i64> {
    let fecha = version.split_once(" build ")?.1.split_whitespace().next()?.parse().ok()?;
    (fecha > 1_600_000_000).then_some(fecha)
}

/// Deja la versión nueva en el lugar de la anterior. Si algo falla, vuelve la que había.
fn cambiar(nuevo: &Path, actual: &Path) -> Result<(), String> {
    let vieja = actual.with_file_name("anterior");
    let _ = fs::remove_dir_all(&vieja);
    if actual.exists() {
        mover(actual, &vieja).map_err(|e| {
            archivos::anotar(&format!("cambiar: {e}"));
            "La versión anterior del motor está en uso. Cierra Chincol, ábrelo de nuevo y vuelve a intentarlo.".to_string()
        })?;
    }
    if let Err(e) = mover(nuevo, actual) {
        let _ = mover(&vieja, actual);
        return Err(format!("No se pudo instalar el motor: {e}."));
    }
    let _ = fs::remove_dir_all(&vieja);
    Ok(())
}

/// El antivirus suele retener un momento los archivos recién escritos.
fn mover(de: &Path, a: &Path) -> io::Result<()> {
    let mut intentos = 0;
    loop {
        match fs::rename(de, a) {
            Err(e) if intentos == 25 => return Err(e),
            Err(_) => intentos += 1,
            Ok(()) => return Ok(()),
        }
        thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn entiende_al_proceso_que_instala() {
        assert_eq!(leer_linea("avance 5 10"), Some(AvisoMotor::Avance { hecho: 5, total: 10 }));
        assert_eq!(leer_linea("listo 1798221707\r"), Some(AvisoMotor::Instalado { fecha: 1_798_221_707 }));
        assert_eq!(leer_linea("fallo Sin espacio."), Some(AvisoMotor::Fallo("Sin espacio.".into())));
        for mala in ["", "avance", "avance x y", "listo", "listo hoy", "otra cosa"] {
            assert_eq!(leer_linea(mala), None, "{mala}");
        }
    }

    #[test]
    fn lee_la_fecha_de_la_version() {
        let real = "soloist 2.1.1.16 build 1798221707 (20261225) (gf827bc67b2) (windows/x86_64)\r\n";
        assert_eq!(fecha_en(real), Some(1_798_221_707));
        assert_eq!(fecha_en("soloist 2 build hoy"), None);
        assert_eq!(fecha_en(""), None);
    }

    #[test]
    fn cambiar_reemplaza_la_carpeta() {
        let base = std::env::temp_dir().join(format!("chincol-cambio-{}", std::process::id()));
        let (nuevo, actual) = (base.join("nuevo"), base.join("actual"));
        for (carpeta, texto) in [(&nuevo, "b"), (&actual, "a")] {
            fs::create_dir_all(carpeta).unwrap();
            fs::write(carpeta.join("x"), texto).unwrap();
        }
        cambiar(&nuevo, &actual).unwrap();
        assert_eq!(fs::read_to_string(actual.join("x")).unwrap(), "b");
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn un_programa_sin_firma_no_pasa() {
        let exe = std::env::current_exe().unwrap();
        assert_ne!(firmante(&exe).ok().as_deref(), Some(FIRMANTE));
    }
}
