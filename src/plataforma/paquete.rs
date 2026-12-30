//! El paquete de Soloist para Windows: un zip con un programa firmado. Nada se instala si no lleva la firma
//! digital de Spotify AB.

use std::ffi::c_void;
use std::fs;
use std::io;
use std::path::Path;
use std::ptr::null_mut;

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

use super::archivos;
use super::instalador::Tropiezo;
use super::proceso::{Orden, SIN_CONSOLA, Trabajo, lanzar};
use super::sistema::{ancho_ruta, carpeta_de_windows};

pub const RUTA: &str = "/soloist_release_windows_x86_64.zip";
pub const ARCHIVO: &str = "soloist.zip";
pub const PROGRAMA: &str = "soloist.exe";
const LICENCIAS: &str = "THIRD_PARTY_LICENSES.txt";
const FIRMANTE: &str = "Spotify AB";

/// Saca el programa de lo descargado y comprueba quién lo firmó.
pub fn abrir(zip: &Path, nuevo: &Path) -> Result<(), String> {
    extraer(zip, nuevo, PROGRAMA).map_err(|e| {
        archivos::anotar(&format!("extraer: {e}"));
        "No se pudo abrir el archivo descargado. Vuelve a intentarlo.".to_string()
    })?;
    // Sin este archivo el motor funciona igual.
    let _ = extraer(zip, nuevo, LICENCIAS);
    let _ = fs::remove_file(zip);
    match firmante(&nuevo.join(PROGRAMA)) {
        Ok(quien) if quien == FIRMANTE => Ok(()),
        otro => {
            archivos::anotar(&format!("firma: {otro:?}"));
            Err("El archivo descargado no lleva la firma de Spotify, así que no se instaló.".into())
        }
    }
}

/// En Windows el motor no depende de nada que pueda faltar.
pub fn explicar(_queja: &str) -> Option<Tropiezo> {
    None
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
        Some(0) if es_un_archivo(&destino.join(nombre)) => Ok(()),
        codigo => Err(format!("{nombre}: tar terminó con {codigo:?}")),
    }
}

/// Un enlace no sirve: se revisaría la firma de lo que hay hoy al otro lado, y mañana se abriría otra cosa.
fn es_un_archivo(ruta: &Path) -> bool {
    fs::symlink_metadata(ruta).is_ok_and(|m| m.is_file())
}

/// Comprueba la firma digital y devuelve la organización que firmó.
fn firmante(exe: &Path) -> Result<String, i32> {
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
        let estado = WinVerifyTrust(null_mut(), &mut accion, &mut datos as *mut _ as *mut c_void);
        let quien = if estado == 0 { organizacion(&datos) } else { None };
        datos.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(null_mut(), &mut accion, &mut datos as *mut _ as *mut c_void);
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

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn un_programa_sin_firma_no_pasa() {
        let exe = std::env::current_exe().unwrap();
        assert_ne!(firmante(&exe).ok().as_deref(), Some(FIRMANTE));
    }

    #[test]
    fn un_enlace_no_pasa_por_el_programa() {
        let carpeta = std::env::temp_dir().join(format!("sonus-enlace-{}", std::process::id()));
        fs::create_dir_all(&carpeta).unwrap();
        let (verdadero, enlace) = (carpeta.join("verdadero.exe"), carpeta.join(PROGRAMA));
        fs::write(&verdadero, "x").unwrap();
        assert!(es_un_archivo(&verdadero) && !es_un_archivo(&carpeta) && !es_un_archivo(&enlace));
        // Windows solo deja crear enlaces a un administrador o en el modo de desarrollador.
        match std::os::windows::fs::symlink_file(&verdadero, &enlace) {
            Ok(()) => assert!(!es_un_archivo(&enlace)),
            Err(e) => eprintln!("sin permiso para crear enlaces: {e}"),
        }
        let _ = fs::remove_dir_all(&carpeta);
    }
}
