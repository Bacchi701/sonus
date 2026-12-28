//! El cliente de HTTPS que ya trae Windows, WinHTTP.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;

use super::super::sistema::ancho;
use super::{Destino, Falla, Peticion, destino};

fn error() -> Falla {
    match unsafe { GetLastError() } {
        n @ (ERROR_WINHTTP_SECURE_FAILURE
        | ERROR_WINHTTP_SECURE_CHANNEL_ERROR
        | ERROR_WINHTTP_SECURE_CERT_DATE_INVALID
        | ERROR_WINHTTP_SECURE_CERT_CN_INVALID
        | ERROR_WINHTTP_SECURE_INVALID_CA) => Falla::Certificado(n),
        n => Falla::Conexion(n),
    }
}

struct Mango(*mut c_void);

// Los identificadores de WinHTTP se pueden usar desde cualquier hilo, uno a la vez.
unsafe impl Send for Mango {}

impl Mango {
    fn nuevo(p: *mut c_void) -> Result<Self, Falla> {
        if p.is_null() { Err(error()) } else { Ok(Self(p)) }
    }

    fn opcion(&self, opcion: u32, valor: u32) -> bool {
        unsafe { WinHttpSetOption(self.0, opcion, &valor as *const u32 as _, 4) != 0 }
    }
}

impl Drop for Mango {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub struct Http {
    // Primero se cierran las conexiones y después la sesión.
    conexiones: Vec<(Box<str>, Mango)>,
    sesion: Mango,
}

impl Http {
    pub fn nuevo() -> Result<Self, Falla> {
        unsafe {
            let agente = ancho(concat!("Sonus/", env!("CARGO_PKG_VERSION")));
            let mut p = WinHttpOpen(agente.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0);
            if p.is_null() {
                p = WinHttpOpen(agente.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0);
            }
            let sesion = Mango::nuevo(p)?;
            // Windows 10 no conoce TLS 1.3 y rechaza la combinación; ahí basta con 1.2.
            let tls12 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
            if !sesion.opcion(WINHTTP_OPTION_SECURE_PROTOCOLS, tls12 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3)
                && !sesion.opcion(WINHTTP_OPTION_SECURE_PROTOCOLS, tls12)
            {
                return Err(error());
            }
            sesion.opcion(
                WINHTTP_OPTION_DECOMPRESSION,
                WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE,
            );
            WinHttpSetTimeouts(sesion.0, 10_000, 10_000, 15_000, 20_000);
            Ok(Self { conexiones: Vec::new(), sesion })
        }
    }

    pub(super) fn hablar(
        &mut self,
        p: &Peticion,
        recibir: &mut dyn FnMut(&[u8], Option<u32>) -> bool,
    ) -> Result<(u16, Option<u32>), Falla> {
        match self.enviar(p) {
            // El servidor pudo haber cerrado una conexión que llevaba rato quieta. Una lectura se
            // puede repetir sin consecuencias.
            Err(Falla::Conexion(ERROR_WINHTTP_CONNECTION_ERROR | ERROR_WINHTTP_INVALID_SERVER_RESPONSE))
                if p.metodo == "GET" =>
            {
                self.conexiones.clear();
                leer(self.enviar(p)?, p.tope, recibir)
            }
            r => leer(r?, p.tope, recibir),
        }
    }

    fn conexion(&mut self, d: &Destino) -> Result<*mut c_void, Falla> {
        if let Some((_, c)) = self.conexiones.iter().find(|(s, _)| **s == *d.servidor) {
            return Ok(c.0);
        }
        let nombre = ancho(&d.servidor);
        let c = Mango::nuevo(unsafe { WinHttpConnect(self.sesion.0, nombre.as_ptr(), d.puerto, 0) })?;
        let p = c.0;
        self.conexiones.push((d.servidor.as_str().into(), c));
        Ok(p)
    }

    fn enviar(&mut self, p: &Peticion) -> Result<Mango, Falla> {
        let d = destino(p.servidor);
        let conexion = self.conexion(&d)?;
        let metodo = ancho(p.metodo);
        let ruta = ancho(&format!("{}{}", d.antes_de_la_ruta, p.ruta));
        let banderas = WINHTTP_FLAG_ESCAPE_DISABLE
            | WINHTTP_FLAG_ESCAPE_DISABLE_QUERY
            | if d.segura { WINHTTP_FLAG_SECURE } else { 0 };
        unsafe {
            let r = Mango::nuevo(WinHttpOpenRequest(
                conexion,
                metodo.as_ptr(),
                ruta.as_ptr(),
                null(),
                null(),
                null(),
                banderas,
            ))?;
            // Sin redirecciones: el permiso nunca sale hacia otro servidor. Sin cookies ni las
            // credenciales de Windows.
            let apagar = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
            if !r.opcion(WINHTTP_OPTION_DISABLE_FEATURE, apagar) {
                return Err(error());
            }
            let cabeceras = ancho(p.cabeceras);
            let largo = p.cuerpo.len() as u32;
            let cuerpo = if p.cuerpo.is_empty() { null() } else { p.cuerpo.as_ptr() as *const c_void };
            if WinHttpSendRequest(r.0, cabeceras.as_ptr(), u32::MAX, cuerpo, largo, largo, 0) == 0
                || WinHttpReceiveResponse(r.0, null_mut()) == 0
            {
                return Err(error());
            }
            Ok(r)
        }
    }
}

fn leer(
    r: Mango,
    tope: usize,
    recibir: &mut dyn FnMut(&[u8], Option<u32>) -> bool,
) -> Result<(u16, Option<u32>), Falla> {
    let estado = numero(&r, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0) as u16;
    let reintentar = numero(&r, WINHTTP_QUERY_RETRY_AFTER);
    let total = numero(&r, WINHTTP_QUERY_CONTENT_LENGTH);
    if total.is_some_and(|t| t as usize > tope) {
        return Err(Falla::Grande);
    }
    let mut buf = vec![0_u8; 16 * 1024];
    let mut suma = 0;
    loop {
        let mut n = 0;
        if unsafe { WinHttpReadData(r.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut n) } == 0 {
            return Err(error());
        }
        if n == 0 {
            return Ok((estado, reintentar));
        }
        suma += n as usize;
        if suma > tope {
            return Err(Falla::Grande);
        }
        if !recibir(&buf[..n as usize], total) {
            return Err(Falla::Conexion(ERROR_WINHTTP_OPERATION_CANCELLED));
        }
    }
}

fn numero(r: &Mango, cual: u32) -> Option<u32> {
    let mut valor = 0_u32;
    let mut largo = 4_u32;
    let bien = unsafe {
        WinHttpQueryHeaders(
            r.0,
            cual | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut valor as *mut u32 as _,
            &mut largo,
            null_mut(),
        )
    };
    (bien != 0).then_some(valor)
}
