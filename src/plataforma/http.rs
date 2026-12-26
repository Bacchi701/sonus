//! HTTPS con WinHTTP, el cliente que ya trae Windows.
//!
//! Solo habla con Spotify, siempre cifrado, sin seguir redirecciones y sin guardar cookies.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;

use super::sistema::ancho;

pub const API: &str = "api.spotify.com";
pub const CUENTAS: &str = "accounts.spotify.com";
pub const DESCARGA_MOTOR: &str = "soloist-builds.spotifycdn.com";

/// Únicos servidores con los que la app acepta hablar.
pub fn permitido(servidor: &str) -> bool {
    let imagenes = [".scdn.co", ".spotifycdn.com"];
    let solo_nombre = servidor.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    matches!(servidor, API | CUENTAS) || solo_nombre && imagenes.iter().any(|fin| servidor.ends_with(fin))
}

/// Separa `https://servidor/ruta`. `None` si no es HTTPS o no es de Spotify.
pub fn separar(url: &str) -> Option<(&str, &str)> {
    let resto = url.strip_prefix("https://")?;
    let corte = resto.find('/')?;
    let (servidor, ruta) = resto.split_at(corte);
    (permitido(servidor) && limpia(ruta)).then_some((servidor, ruta))
}

/// Nada que pueda colarse como otra línea de la petición.
fn limpia(texto: &str) -> bool {
    texto.bytes().all(|b| b.is_ascii_graphic())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Falla {
    /// No se pudo conectar o se cortó. Lleva el código de Windows.
    Conexion(u32),
    /// El certificado no convence.
    Certificado(u32),
    Grande,
    /// La petición estaba mal armada o iba a otro servidor.
    Prohibida,
}

impl std::fmt::Display for Falla {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conexion(n) => write!(f, "sin conexión (código {n})"),
            Self::Certificado(n) => write!(f, "el certificado del servidor no es válido (código {n})"),
            Self::Grande => f.write_str("la respuesta es demasiado grande"),
            Self::Prohibida => f.write_str("dirección no permitida"),
        }
    }
}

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

pub struct Peticion<'a> {
    pub metodo: &'a str,
    pub servidor: &'a str,
    pub ruta: &'a str,
    /// Líneas `Clave: valor` separadas por `\r\n`.
    pub cabeceras: &'a str,
    pub cuerpo: &'a [u8],
    /// Tamaño máximo de la respuesta.
    pub tope: usize,
}

pub struct Respuesta {
    pub estado: u16,
    /// Segundos que el servidor pide esperar.
    pub reintentar: Option<u32>,
    pub cuerpo: Vec<u8>,
}

/// A dónde conectarse de verdad. En las pruebas todo va a un servidor de mentira en este equipo.
struct Destino {
    servidor: String,
    puerto: u16,
    segura: bool,
    antes_de_la_ruta: String,
}

fn destino(servidor: &str) -> Destino {
    #[cfg(feature = "simulacion")]
    if let Ok(base) = std::env::var("CHINCOL_SIMULACION") {
        let segura = base.starts_with("https://");
        let resto = base.split_once("://").map_or(&*base, |p| p.1);
        let (local, puerto) = resto.split_once(':').unwrap_or((resto, "80"));
        return Destino {
            servidor: local.into(),
            puerto: puerto.parse().unwrap_or(80),
            segura,
            antes_de_la_ruta: format!("/{servidor}"),
        };
    }
    Destino {
        servidor: servidor.into(),
        puerto: INTERNET_DEFAULT_HTTPS_PORT,
        segura: true,
        antes_de_la_ruta: String::new(),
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
            let agente = ancho(concat!("Chincol/", env!("CARGO_PKG_VERSION")));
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

    pub fn pedir(&mut self, p: &Peticion) -> Result<Respuesta, Falla> {
        let mut cuerpo = Vec::new();
        let (estado, reintentar) = self.recibir(p, &mut |trozo, _| {
            cuerpo.extend_from_slice(trozo);
            true
        })?;
        Ok(Respuesta { estado, reintentar, cuerpo })
    }

    /// Entrega la respuesta por partes, junto con el tamaño total si el servidor lo dijo.
    /// `recibir` devuelve falso para cortar.
    pub fn recibir(
        &mut self,
        p: &Peticion,
        recibir: &mut dyn FnMut(&[u8], Option<u32>) -> bool,
    ) -> Result<(u16, Option<u32>), Falla> {
        let cabeceras_bien =
            p.cabeceras.split("\r\n").all(|l| l.bytes().all(|b| b == b' ' || b.is_ascii_graphic()));
        if !permitido(p.servidor) || !limpia(p.ruta) || !cabeceras_bien {
            return Err(Falla::Prohibida);
        }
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

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_habla_con_spotify_y_cifrado() {
        assert_eq!(separar("https://i.scdn.co/image/ab67"), Some(("i.scdn.co", "/image/ab67")));
        assert_eq!(
            separar("https://image-cdn-ak.spotifycdn.com/image/x?y=1"),
            Some(("image-cdn-ak.spotifycdn.com", "/image/x?y=1"))
        );
        for mala in [
            "http://i.scdn.co/image/ab67",
            "https://i.scdn.co.malo.example/image",
            "https://malo.example/.scdn.co",
            "https://malo.example?.scdn.co/x",
            "https://malo.example#.scdn.co/x",
            "https://malo.example\\.scdn.co/x",
            "https://usuario@i.scdn.co/x",
            "https://i.scdn.co:8443/x",
            "https://i.scdn.co/a b",
            "https://i.scdn.co",
            "file:///C:/x",
            "",
        ] {
            assert_eq!(separar(mala), None, "{mala}");
        }
        assert!(permitido(API) && permitido(CUENTAS) && permitido(DESCARGA_MOTOR));
        assert!(!permitido("localhost") && !permitido("open.spotify.com"));
    }

    #[test]
    fn rechaza_cabeceras_con_saltos_de_linea() {
        let Ok(mut h) = Http::nuevo() else { return };
        let p = Peticion {
            metodo: "GET",
            servidor: API,
            ruta: "/v1/me",
            cabeceras: "Authorization: Bearer a\nX: b",
            cuerpo: b"",
            tope: 10,
        };
        assert_eq!(h.pedir(&p).err(), Some(Falla::Prohibida));
        assert_eq!(
            h.pedir(&Peticion { cabeceras: "", servidor: "example.com", ..p }).err(),
            Some(Falla::Prohibida)
        );
    }
}
