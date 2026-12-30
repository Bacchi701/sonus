//! Entrar con Spotify desde el navegador (OAuth con PKCE) y renovar el permiso.
//!
//! La contraseña se escribe en la página de Spotify, nunca aquí. El permiso de larga duración queda
//! cifrado para la cuenta del equipo (ver `cripto`); el de una hora vive solo en la memoria.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::archivos;
use super::buzon::{self, Aviso};
use super::cripto;
use super::http::{self, Http, Peticion};
use super::red::Red;
use super::sistema;
use crate::nucleo::app::{AvisoSesion, RETORNO_LOCAL};
use crate::nucleo::codificar::{base64_url, formulario, parametro};
use crate::nucleo::json::{Escritor, Lector};
use crate::nucleo::{modelo, rutas};

const PLAZO: Duration = Duration::from_secs(5 * 60);

/// Lo que se guarda para no tener que entrar de nuevo.
#[derive(Clone, PartialEq, Eq)]
pub struct Credencial {
    pub id_cliente: String,
    pub renovacion: String,
}

#[derive(Clone)]
pub struct Acceso {
    pub token: String,
    pub vence: Instant,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FallaPermiso {
    SinInternet,
    /// Venció, o se retiró el permiso desde la cuenta de Spotify.
    Revocado,
    Otra(String),
}

impl Credencial {
    pub fn leer() -> Option<Self> {
        let datos = cripto::desproteger(&archivos::leer(&archivos::ruta(archivos::SESION), 16 * 1024)?)?;
        let mut c = Self { id_cliente: String::new(), renovacion: String::new() };
        let mut l = Lector::nuevo(&datos);
        l.objeto(|l, clave| {
            match clave {
                "id_cliente" => c.id_cliente = l.texto()?.into_owned(),
                "renovacion" => c.renovacion = l.texto()?.into_owned(),
                _ => l.saltar()?,
            }
            Ok(())
        })
        .ok()?;
        (!c.id_cliente.is_empty() && !c.renovacion.is_empty()).then_some(c)
    }

    pub fn guardar(&self) {
        let texto = Escritor::nuevo()
            .texto("id_cliente", &self.id_cliente)
            .texto("renovacion", &self.renovacion)
            .fin();
        let guardada = cripto::proteger(texto.as_bytes())
            .is_some_and(|d| archivos::guardar(&archivos::ruta(archivos::SESION), &d).is_ok());
        if !guardada {
            archivos::anotar("no se pudo guardar el permiso de Spotify");
        }
    }
}

fn pedir_permiso(
    http: &mut Http,
    id: &str,
    anterior: &str,
    campos: &[(&str, &str)],
) -> Result<(Credencial, Acceso), FallaPermiso> {
    let cuerpo = formulario(campos);
    let r = http
        .pedir(&Peticion {
            metodo: "POST",
            servidor: http::CUENTAS,
            ruta: "/api/token",
            cabeceras: "Content-Type: application/x-www-form-urlencoded\r\nAccept: application/json",
            cuerpo: cuerpo.as_bytes(),
            tope: 64 * 1024,
        })
        .map_err(|e| {
            archivos::anotar(&format!("permiso: {e}"));
            FallaPermiso::SinInternet
        })?;
    interpretar(id, anterior, r.estado, &r.cuerpo)
}

fn interpretar(
    id: &str,
    anterior: &str,
    estado: u16,
    cuerpo: &[u8],
) -> Result<(Credencial, Acceso), FallaPermiso> {
    if estado == 200 {
        let p = modelo::permiso(cuerpo).ok().filter(|p| !p.acceso.is_empty() && imprimible(&p.acceso));
        let Some(p) = p else {
            return Err(FallaPermiso::Otra("Spotify respondió algo que no se entiende.".into()));
        };
        // Si no manda uno nuevo, sigue valiendo el que había.
        let renovacion = if p.renovacion.is_empty() { anterior.to_string() } else { p.renovacion };
        let vence = Instant::now() + Duration::from_secs(p.segundos.saturating_sub(60).max(30) as u64);
        return Ok((Credencial { id_cliente: id.into(), renovacion }, Acceso { token: p.acceso, vence }));
    }
    let falla = modelo::falla(cuerpo);
    archivos::anotar(&format!("permiso: error {estado} {}", falla.codigo));
    Err(match falla.codigo.as_str() {
        "invalid_grant" => FallaPermiso::Revocado,
        "invalid_client" => {
            FallaPermiso::Otra("Spotify no reconoce ese Client ID. Revísalo y vuelve a intentar.".into())
        }
        _ if estado >= 500 || estado == 429 => FallaPermiso::SinInternet,
        _ => FallaPermiso::Otra(format!("Spotify no dio el permiso (error {estado}).")),
    })
}

fn imprimible(texto: &str) -> bool {
    texto.bytes().all(|b| b.is_ascii_graphic())
}

pub fn renovar(http: &mut Http, c: &Credencial) -> Result<(Credencial, Acceso), FallaPermiso> {
    let campos = [
        ("grant_type", "refresh_token"),
        ("refresh_token", c.renovacion.as_str()),
        ("client_id", c.id_cliente.as_str()),
    ];
    pedir_permiso(http, &c.id_cliente, &c.renovacion, &campos)
}

// ---- Entrada desde el navegador ---------------------------------------------------------------

/// Una entrada en curso. Al soltarla se cancela.
pub struct Entrada {
    pub vuelta: u32,
    cancelada: Arc<AtomicBool>,
}

impl Entrada {
    pub fn iniciar(vuelta: u32, id: String, red: Red) -> Self {
        let cancelada = Arc::new(AtomicBool::new(false));
        let senal = cancelada.clone();
        let _ = thread::Builder::new().name("entrada".into()).stack_size(256 * 1024).spawn(move || {
            let aviso = match entrar(&id, &senal) {
                Ok((credencial, acceso)) => {
                    if senal.load(Ordering::Acquire) {
                        return;
                    }
                    // En este orden una renovación atrasada de la cuenta anterior ya no puede pisar lo que se guarda.
                    red.entrar(credencial.clone(), Some(acceso));
                    credencial.guardar();
                    AvisoSesion::Lista
                }
                Err(None) => AvisoSesion::Cancelada,
                Err(Some(motivo)) => AvisoSesion::Fallo(motivo),
            };
            buzon::dejar(Aviso::Sesion(vuelta, aviso));
        });
        Self { vuelta, cancelada }
    }
}

impl Drop for Entrada {
    fn drop(&mut self) {
        self.cancelada.store(true, Ordering::Release);
    }
}

/// Lo que trae el navegador al volver.
#[derive(Debug, PartialEq, Eq)]
enum Vuelta {
    Codigo(String),
    Negado,
    /// No es la respuesta que se espera: se contesta con ese estado y se sigue esperando.
    Ajena(u16),
}

fn camino() -> &'static str {
    let resto = RETORNO_LOCAL.split_once("://").map_or("", |p| p.1);
    resto.find('/').map_or("/", |i| &resto[i..])
}

fn puerto_registrado() -> u16 {
    RETORNO_LOCAL
        .rsplit(':')
        .next()
        .and_then(|r| r.split('/').next())
        .and_then(|p| p.parse().ok())
        .unwrap_or(0)
}

/// Lee la petición del navegador y comprueba que venga de esta misma entrada.
fn leer_vuelta(peticion: &str, puerto: u16, estado: &str) -> Vuelta {
    let mut lineas = peticion.split("\r\n");
    let mut primera = lineas.next().unwrap_or_default().split(' ');
    let (metodo, destino) = (primera.next().unwrap_or_default(), primera.next().unwrap_or_default());
    // Una página ajena podría llegar aquí con otro nombre que apunte a este equipo.
    let servidor = lineas
        .filter_map(|l| l.split_once(':'))
        .find(|(clave, _)| clave.eq_ignore_ascii_case("host"))
        .map_or("", |(_, valor)| valor.trim());
    if metodo != "GET" || servidor != format!("127.0.0.1:{puerto}") {
        return Vuelta::Ajena(400);
    }
    let (ruta, consulta) = destino.split_once('?').unwrap_or((destino, ""));
    if ruta != camino() {
        return Vuelta::Ajena(404);
    }
    if parametro(consulta, "state").as_deref() != Some(estado) {
        return Vuelta::Ajena(400);
    }
    match parametro(consulta, "code") {
        Some(codigo) if !codigo.is_empty() => Vuelta::Codigo(codigo),
        _ => Vuelta::Negado,
    }
}

fn escuchar() -> std::io::Result<(TcpListener, u16)> {
    // Con PKCE, Spotify acepta cualquier puerto de este equipo si la ruta coincide.
    let escucha = TcpListener::bind((Ipv4Addr::LOCALHOST, puerto_registrado()))
        .or_else(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))?;
    escucha.set_nonblocking(true)?;
    let puerto = escucha.local_addr()?.port();
    Ok((escucha, puerto))
}

/// `Err(None)` si se canceló o venció el plazo.
fn entrar(id: &str, cancelada: &AtomicBool) -> Result<(Credencial, Acceso), Option<String>> {
    let no_se_pudo = |e: std::io::Error| Some(format!("No se pudo recibir la respuesta del navegador: {e}."));
    let (escucha, puerto) = escuchar().map_err(no_se_pudo)?;
    let verificador = base64_url(&cripto::azar::<64>());
    let desafio = base64_url(&cripto::sha256(verificador.as_bytes()));
    let estado = base64_url(&cripto::azar::<24>());
    let retorno = format!("http://127.0.0.1:{puerto}{}", camino());
    let consulta = formulario(&[
        ("client_id", id),
        ("response_type", "code"),
        ("redirect_uri", &retorno),
        ("state", &estado),
        ("scope", &rutas::PERMISOS.join(" ")),
        ("code_challenge_method", "S256"),
        ("code_challenge", &desafio),
    ]);
    abrir_navegador(&format!("https://{}/authorize?{consulta}", http::CUENTAS));
    // Aprovecha que la persona está en el navegador, para que después guardar el permiso sea inmediato.
    cripto::preparar();

    let limite = Instant::now() + PLAZO;
    let (mut navegador, codigo) = loop {
        if cancelada.load(Ordering::Acquire) || Instant::now() > limite {
            return Err(None);
        }
        let mut conexion = match escucha.accept() {
            Ok((c, _)) => c,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(150));
                continue;
            }
            Err(e) => return Err(no_se_pudo(e)),
        };
        let Some(peticion) = leer_peticion(&mut conexion) else { continue };
        match leer_vuelta(&peticion, puerto, &estado) {
            Vuelta::Codigo(codigo) => break (conexion, codigo),
            Vuelta::Negado => {
                responder(
                    &mut conexion,
                    200,
                    "No se dio el permiso",
                    "Puedes cerrar esta pestaña y volver a intentarlo desde Sonus.",
                );
                return Err(Some("No se dio el permiso en Spotify.".into()));
            }
            Vuelta::Ajena(numero) => {
                responder(&mut conexion, numero, "Nada por aquí", "Esta dirección solo la usa Sonus.")
            }
        }
    };
    let resultado = Http::nuevo().map_err(|_| FallaPermiso::SinInternet).and_then(|mut h| {
        let campos = [
            ("grant_type", "authorization_code"),
            ("code", codigo.as_str()),
            ("redirect_uri", retorno.as_str()),
            ("client_id", id),
            ("code_verifier", verificador.as_str()),
        ];
        pedir_permiso(&mut h, id, "", &campos)
    });
    match resultado {
        Ok((c, _)) if c.renovacion.is_empty() => {
            responder(&mut navegador, 200, "Algo falló", "Vuelve a Sonus e inténtalo otra vez.");
            Err(Some("Spotify no entregó un permiso duradero.".into()))
        }
        Ok(todo) => {
            responder(
                &mut navegador,
                200,
                "Listo",
                "Tu biblioteca quedó conectada. Ya puedes cerrar esta pestaña.",
            );
            Ok(todo)
        }
        Err(falla) => {
            let motivo = match falla {
                FallaPermiso::SinInternet => "No hubo conexión con Spotify. Inténtalo otra vez.".to_string(),
                FallaPermiso::Revocado => "Spotify no aceptó la respuesta. Inténtalo otra vez.".to_string(),
                FallaPermiso::Otra(m) => m,
            };
            responder(&mut navegador, 200, "Algo falló", &motivo);
            Err(Some(motivo))
        }
    }
}

#[cfg(not(feature = "simulacion"))]
fn abrir_navegador(url: &str) {
    sistema::navegar(url);
}

/// En las pruebas el servidor de mentira hace de navegador: recibe la dirección y responde.
#[cfg(feature = "simulacion")]
fn abrir_navegador(url: &str) {
    let ruta = url.split_once(http::CUENTAS).map_or("", |p| p.1).to_string();
    if std::env::var_os("SONUS_SIMULACION").is_none() {
        return sistema::navegar(url);
    }
    thread::spawn(move || {
        let _ = Http::nuevo().and_then(|mut h| {
            h.pedir(&Peticion {
                metodo: "GET",
                servidor: http::CUENTAS,
                ruta: &ruta,
                cabeceras: "",
                cuerpo: b"",
                tope: 65536,
            })
        });
    });
}

fn leer_peticion(conexion: &mut TcpStream) -> Option<String> {
    conexion.set_nonblocking(false).ok()?;
    conexion.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    conexion.set_write_timeout(Some(Duration::from_secs(3))).ok()?;
    let mut datos = Vec::new();
    let mut buf = [0; 2048];
    while !datos.windows(4).any(|v| v == b"\r\n\r\n") {
        let n = conexion.read(&mut buf).ok().filter(|n| *n > 0)?;
        datos.extend_from_slice(&buf[..n]);
        if datos.len() > 32 * 1024 {
            return None;
        }
    }
    String::from_utf8(datos).ok()
}

/// `titulo` y `texto` son frases de la app, sin caracteres especiales de HTML.
fn responder(conexion: &mut TcpStream, estado: u16, titulo: &str, texto: &str) {
    let cuerpo = format!(
        "<!doctype html><html lang=\"es\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <title>{titulo}</title><style>body{{margin:0;min-height:100vh;display:grid;place-content:center;gap:8px;\
         padding:24px;background:#1D2F5E;color:#F4F6FB;font:18px/1.5 \"Segoe UI\",system-ui,sans-serif}}\
         h1{{margin:0;font:600 40px/1.2 Bahnschrift,\"Segoe UI\",sans-serif;color:#F2C879}}p{{margin:0;max-width:28em}}</style>\
         <h1>{titulo}</h1><p>{texto}</p></html>"
    );
    let motivo = if estado == 200 { "OK" } else { "Error" };
    let _ = write!(
        conexion,
        "HTTP/1.1 {estado} {motivo}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n{cuerpo}",
        cuerpo.len()
    );
    let _ = conexion.flush();
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn pedido(destino: &str, servidor: &str) -> String {
        format!("GET {destino} HTTP/1.1\r\nHost: {servidor}\r\nAccept: */*\r\n\r\n")
    }

    #[test]
    fn solo_acepta_la_respuesta_de_esta_entrada() {
        let leer = |destino: &str, servidor: &str| leer_vuelta(&pedido(destino, servidor), 8898, "xyz");
        assert_eq!(leer("/chincol?code=abc&state=xyz", "127.0.0.1:8898"), Vuelta::Codigo("abc".into()));
        assert_eq!(leer("/chincol?error=access_denied&state=xyz", "127.0.0.1:8898"), Vuelta::Negado);
        assert_eq!(leer("/chincol?code=abc&state=otro", "127.0.0.1:8898"), Vuelta::Ajena(400));
        assert_eq!(leer("/chincol?code=abc", "127.0.0.1:8898"), Vuelta::Ajena(400));
        assert_eq!(leer("/favicon.ico", "127.0.0.1:8898"), Vuelta::Ajena(404));
        // Un nombre ajeno que resuelve a este equipo no sirve.
        assert_eq!(leer("/chincol?code=abc&state=xyz", "malo.example:8898"), Vuelta::Ajena(400));
        assert_eq!(
            leer_vuelta(
                "POST /chincol?code=a&state=xyz HTTP/1.1\r\nHost: 127.0.0.1:8898\r\n\r\n",
                8898,
                "xyz"
            ),
            Vuelta::Ajena(400)
        );
        assert_eq!(leer_vuelta("", 8898, "xyz"), Vuelta::Ajena(400));
    }

    #[test]
    fn la_direccion_registrada_se_lee_bien() {
        assert_eq!((camino(), puerto_registrado()), ("/chincol", 8898));
    }

    #[test]
    fn entiende_las_respuestas_del_servicio_de_cuentas() {
        let bien = br#"{"access_token":"A","token_type":"Bearer","expires_in":3600,"scope":"x"}"#;
        let (c, a) = interpretar("id", "vieja", 200, bien).ok().unwrap();
        assert_eq!((c.renovacion.as_str(), a.token.as_str()), ("vieja", "A"));
        let rota = br#"{"access_token":"A","refresh_token":"B","expires_in":3600}"#;
        assert_eq!(interpretar("id", "vieja", 200, rota).ok().unwrap().0.renovacion, "B");
        // Un permiso con saltos de línea podría colar otra cabecera.
        assert!(interpretar("id", "", 200, b"{\"access_token\":\"A\\r\\nX: 1\"}").is_err());
        let error = |estado, cuerpo: &str| interpretar("id", "", estado, cuerpo.as_bytes()).err().unwrap();
        assert_eq!(
            error(400, r#"{"error":"invalid_grant","error_description":"Refresh token revoked"}"#),
            FallaPermiso::Revocado
        );
        assert!(matches!(error(400, r#"{"error":"invalid_client"}"#), FallaPermiso::Otra(_)));
        assert_eq!(error(503, ""), FallaPermiso::SinInternet);
    }
}
