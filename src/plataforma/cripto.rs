//! Azar, SHA-256 y cifrado ligado a la cuenta de Windows. Todo lo hace Windows.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, BCryptHash,
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

/// Bytes al azar. Si Windows no puede darlos no hay forma segura de seguir.
pub fn azar<const N: usize>() -> [u8; N] {
    let mut salida = [0; N];
    let estado = unsafe {
        BCryptGenRandom(null_mut(), salida.as_mut_ptr(), N as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
    };
    assert!(estado >= 0, "Windows no entregó números al azar");
    salida
}

pub fn sha256(datos: &[u8]) -> [u8; 32] {
    let mut salida = [0; 32];
    let estado = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            datos.as_ptr(),
            datos.len() as u32,
            salida.as_mut_ptr(),
            salida.len() as u32,
        )
    };
    assert!(estado >= 0, "Windows no pudo calcular un SHA-256");
    salida
}

/// Separa estos datos de los que cifren otros programas de la misma cuenta. Conserva el primer nombre de
/// la app: con otro texto no se podría leer el permiso ya guardado.
const SAL: &[u8] = b"Chincol, permiso de Spotify, version 1";

fn blob(datos: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: datos.len() as u32, pbData: datos.as_ptr() as *mut u8 }
}

/// Copia lo que devolvió Windows y borra el original antes de soltarlo.
unsafe fn tomar(b: CRYPT_INTEGER_BLOB) -> Option<Vec<u8>> {
    if b.pbData.is_null() {
        return None;
    }
    let trozo = std::slice::from_raw_parts_mut(b.pbData, b.cbData as usize);
    let copia = trozo.to_vec();
    trozo.fill(0);
    LocalFree(b.pbData as _);
    Some(copia)
}

/// Windows cifra al momento. En Linux puede que antes haya que esperar.
pub fn preparar() {}

/// Cifra con DPAPI: solo la misma cuenta de Windows en el mismo equipo puede leerlo.
pub fn proteger(datos: &[u8]) -> Option<Vec<u8>> {
    let mut salida = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    unsafe {
        let bien = CryptProtectData(
            &blob(datos),
            null(),
            &blob(SAL),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut salida,
        );
        if bien == 0 { None } else { tomar(salida) }
    }
}

pub fn desproteger(datos: &[u8]) -> Option<Vec<u8>> {
    let mut salida = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    unsafe {
        let bien = CryptUnprotectData(
            &blob(datos),
            null_mut(),
            &blob(SAL),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut salida,
        );
        if bien == 0 { None } else { tomar(salida) }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn sha256_conocido() {
        let hex: String = sha256(b"abc").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn el_azar_no_se_repite() {
        assert_ne!(azar::<32>(), azar::<32>());
    }

    #[test]
    fn cifra_y_descifra() {
        let secreto = b"permiso de larga duracion";
        let cifrado = proteger(secreto).unwrap();
        assert!(!cifrado.windows(secreto.len()).any(|v| v == secreto));
        assert_eq!(desproteger(&cifrado).unwrap(), secreto);
        let mut roto = cifrado.clone();
        *roto.last_mut().unwrap() ^= 1;
        assert_eq!(desproteger(&roto), None);
        assert_eq!(desproteger(b""), None);
    }
}
