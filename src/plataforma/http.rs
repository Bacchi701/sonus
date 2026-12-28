//! HTTPS. Solo habla con Spotify, siempre cifrado, sin seguir redirecciones y sin guardar cookies.
//!
//! Aquí está lo que vale en cualquier sistema: con quién se habla y qué se puede pedir. Quien se conecta es
//! WinHTTP en Windows y rustls en Linux.

#[cfg(target_os = "linux")]
#[path = "linux/cliente.rs"]
mod cliente;
#[cfg(windows)]
#[path = "winhttp.rs"]
mod cliente;

pub use cliente::Http;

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

fn bien_armada(p: &Peticion) -> bool {
    let cabeceras_bien =
        p.cabeceras.split("\r\n").all(|l| l.bytes().all(|b| b == b' ' || b.is_ascii_graphic()));
    permitido(p.servidor) && limpia(p.ruta) && cabeceras_bien
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Falla {
    /// No se pudo conectar o se cortó. Lleva el código del sistema.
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
    if let Ok(base) = std::env::var("SONUS_SIMULACION") {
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
    Destino { servidor: servidor.into(), puerto: 443, segura: true, antes_de_la_ruta: String::new() }
}

impl Http {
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
        if bien_armada(p) { self.hablar(p, recibir) } else { Err(Falla::Prohibida) }
    }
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
