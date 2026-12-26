//! Cliente WebSocket mínimo (RFC 6455) para hablar con Soloist en este mismo equipo.
//!
//! Aquí solo está el formato: quien llama pone los bytes. Así se prueba sin red.

use std::net::SocketAddrV4;

use super::codificar::{base64, sha1};

/// Un mensaje de Soloist no debería pasar de unos cientos de KB, ni siquiera con la cola completa.
const MENSAJE_MAXIMO: usize = 4 * 1024 * 1024;
const RESPUESTA_MAXIMA: usize = 8 * 1024;
const SELLO: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ErrorWs {
    Rechazado,
    TramaInvalida,
    DemasiadoGrande,
}

impl std::fmt::Display for ErrorWs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Rechazado => "el motor rechazó la conexión",
            Self::TramaInvalida => "el motor envió datos que no se entienden",
            Self::DemasiadoGrande => "el motor envió un mensaje demasiado grande",
        })
    }
}

impl std::error::Error for ErrorWs {}

/// Petición de apertura. `azar` son 16 bytes aleatorios.
pub fn saludo(servidor: SocketAddrV4, azar: &[u8; 16]) -> String {
    format!(
        "GET / HTTP/1.1\r\nHost: {servidor}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        base64(azar)
    )
}

/// Respuesta que debe dar el servidor a la clave del cliente.
pub fn aceptacion(clave: &str) -> String {
    base64(&sha1(format!("{clave}{SELLO}").as_bytes()))
}

/// Revisa la respuesta al saludo. Devuelve cuántos bytes ocupa, o `None` si falta por llegar.
pub fn revisar_saludo(recibido: &[u8], azar: &[u8; 16]) -> Result<Option<usize>, ErrorWs> {
    let Some(fin) = recibido.windows(4).position(|v| v == b"\r\n\r\n") else {
        return if recibido.len() > RESPUESTA_MAXIMA { Err(ErrorWs::DemasiadoGrande) } else { Ok(None) };
    };
    let texto = std::str::from_utf8(&recibido[..fin]).map_err(|_| ErrorWs::Rechazado)?;
    let mut lineas = texto.split("\r\n");
    let estado = lineas.next().unwrap_or_default();
    if estado.split(' ').nth(1) != Some("101") {
        return Err(ErrorWs::Rechazado);
    }
    let esperado = aceptacion(&base64(azar));
    let correcto = lineas.filter_map(|l| l.split_once(':')).any(|(clave, valor)| {
        clave.trim().eq_ignore_ascii_case("sec-websocket-accept") && valor.trim() == esperado
    });
    if correcto { Ok(Some(fin + 4)) } else { Err(ErrorWs::Rechazado) }
}

const TEXTO: u8 = 1;
const CIERRE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

fn trama(tipo: u8, datos: &[u8], mascara: [u8; 4]) -> Vec<u8> {
    let mut salida = Vec::with_capacity(datos.len() + 14);
    salida.push(0x80 | tipo);
    match datos.len() {
        n @ 0..=125 => salida.push(0x80 | n as u8),
        n @ 126..=0xFFFF => {
            salida.push(0x80 | 126);
            salida.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            salida.push(0x80 | 127);
            salida.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    salida.extend_from_slice(&mascara);
    salida.extend(datos.iter().enumerate().map(|(i, b)| b ^ mascara[i % 4]));
    salida
}

pub fn trama_texto(texto: &str, mascara: [u8; 4]) -> Vec<u8> {
    trama(TEXTO, texto.as_bytes(), mascara)
}

pub fn trama_pong(datos: &[u8], mascara: [u8; 4]) -> Vec<u8> {
    trama(PONG, datos, mascara)
}

pub fn trama_cierre(mascara: [u8; 4]) -> Vec<u8> {
    trama(CIERRE, &1000_u16.to_be_bytes(), mascara)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Mensaje {
    Texto(String),
    Ping(Vec<u8>),
    Cierre,
}

/// Junta los bytes que van llegando y entrega mensajes completos.
#[derive(Default)]
pub struct Receptor {
    pendiente: Vec<u8>,
    fragmentos: Vec<u8>,
    en_fragmentos: bool,
}

impl Receptor {
    pub fn agregar(&mut self, datos: &[u8]) {
        self.pendiente.extend_from_slice(datos);
    }

    /// Siguiente mensaje completo, o `None` si hacen falta más bytes.
    pub fn siguiente(&mut self) -> Result<Option<Mensaje>, ErrorWs> {
        loop {
            let Some((primero, inicio, largo)) = self.cabecera()? else { return Ok(None) };
            if self.pendiente.len() < inicio + largo {
                return Ok(None);
            }
            let datos = self.pendiente[inicio..inicio + largo].to_vec();
            self.pendiente.drain(..inicio + largo);
            if self.pendiente.is_empty() && self.pendiente.capacity() > 16 * 1024 {
                self.pendiente = Vec::new();
            }

            let final_ = primero & 0x80 != 0;
            match primero & 0x0F {
                PING => return Ok(Some(Mensaje::Ping(datos))),
                PONG => {}
                CIERRE => return Ok(Some(Mensaje::Cierre)),
                tipo @ (0..=2) => {
                    // Un mensaje nuevo no puede empezar en medio de otro, ni continuar uno que no existe.
                    if (tipo == 0) != self.en_fragmentos {
                        return Err(ErrorWs::TramaInvalida);
                    }
                    if self.fragmentos.len() + datos.len() > MENSAJE_MAXIMO {
                        return Err(ErrorWs::DemasiadoGrande);
                    }
                    self.fragmentos.extend_from_slice(&datos);
                    self.en_fragmentos = !final_;
                    if final_ {
                        let completo = std::mem::take(&mut self.fragmentos);
                        return String::from_utf8(completo)
                            .map(|t| Some(Mensaje::Texto(t)))
                            .map_err(|_| ErrorWs::TramaInvalida);
                    }
                }
                _ => return Err(ErrorWs::TramaInvalida),
            }
        }
    }

    /// Devuelve el primer byte, dónde empiezan los datos y cuántos son.
    fn cabecera(&self) -> Result<Option<(u8, usize, usize)>, ErrorWs> {
        let [primero, segundo, resto @ ..] = self.pendiente.as_slice() else { return Ok(None) };
        // El servidor nunca enmascara, y los bits reservados deben venir en cero.
        if primero & 0x70 != 0 || segundo & 0x80 != 0 {
            return Err(ErrorWs::TramaInvalida);
        }
        let (inicio, largo) = match segundo & 0x7F {
            126 => match resto.first_chunk::<2>() {
                Some(b) => (4, u16::from_be_bytes(*b) as u64),
                None => return Ok(None),
            },
            127 => match resto.first_chunk::<8>() {
                Some(b) => (10, u64::from_be_bytes(*b)),
                None => return Ok(None),
            },
            n => (2, n as u64),
        };
        let de_control = primero & 0x08 != 0;
        if de_control && (largo > 125 || primero & 0x80 == 0) {
            return Err(ErrorWs::TramaInvalida);
        }
        if largo > MENSAJE_MAXIMO as u64 {
            return Err(ErrorWs::DemasiadoGrande);
        }
        Ok(Some((*primero, inicio, largo as usize)))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Trama como las que manda un servidor: sin máscara.
    fn del_servidor(primero: u8, datos: &[u8]) -> Vec<u8> {
        let mut t = vec![primero];
        match datos.len() {
            n @ 0..=125 => t.push(n as u8),
            n @ 126..=0xFFFF => {
                t.push(126);
                t.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                t.push(127);
                t.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        t.extend_from_slice(datos);
        t
    }

    #[test]
    fn aceptacion_del_ejemplo_del_rfc() {
        assert_eq!(aceptacion("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn saludo_completo() {
        let azar = *b"the sample nonce";
        let pedido = saludo("127.8.9.10:54575".parse().unwrap(), &azar);
        assert!(pedido.contains("\r\nHost: 127.8.9.10:54575\r\n"));
        assert!(pedido.contains("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"));
        let buena = b"HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nSec-Websocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n\x81";
        assert_eq!(revisar_saludo(buena, &azar), Ok(Some(buena.len() - 1)));
        assert_eq!(revisar_saludo(&buena[..40], &azar), Ok(None));
        assert_eq!(revisar_saludo(b"HTTP/1.1 403 Forbidden\r\n\r\n", &azar), Err(ErrorWs::Rechazado));
        assert_eq!(
            revisar_saludo(b"HTTP/1.1 101 X\r\nSec-WebSocket-Accept: otra\r\n\r\n", &azar),
            Err(ErrorWs::Rechazado)
        );
        assert_eq!(revisar_saludo(&vec![b'a'; 9000], &azar), Err(ErrorWs::DemasiadoGrande));
    }

    #[test]
    fn enmascara_como_el_rfc() {
        assert_eq!(
            trama_texto("Hello", [0x37, 0xFA, 0x21, 0x3D]),
            [0x81, 0x85, 0x37, 0xFA, 0x21, 0x3D, 0x7F, 0x9F, 0x4D, 0x51, 0x58]
        );
        assert_eq!(trama_texto(&"a".repeat(200), [0; 4])[..4], [0x81, 0xFE, 0, 200]);
        assert_eq!(
            trama_texto(&"a".repeat(70_000), [0; 4])[..10],
            [0x81, 0xFF, 0, 0, 0, 0, 0, 1, 0x11, 0x70]
        );
    }

    #[test]
    fn recibe_byte_a_byte() {
        let mut todo = del_servidor(0x81, "¡hola!".as_bytes());
        todo.extend(del_servidor(0x89, b"eco"));
        todo.extend(del_servidor(0x01, b"par"));
        todo.extend(del_servidor(0x8A, b""));
        todo.extend(del_servidor(0x80, b"tido"));
        todo.extend(del_servidor(0x81, &vec![b'x'; 70_000]));
        todo.extend(del_servidor(0x88, &1000_u16.to_be_bytes()));

        let mut r = Receptor::default();
        let mut vistos = Vec::new();
        for b in todo {
            r.agregar(&[b]);
            while let Some(m) = r.siguiente().unwrap() {
                vistos.push(m);
            }
        }
        assert_eq!(
            vistos,
            [
                Mensaje::Texto("¡hola!".into()),
                Mensaje::Ping(b"eco".to_vec()),
                Mensaje::Texto("partido".into()),
                Mensaje::Texto("x".repeat(70_000)),
                Mensaje::Cierre,
            ]
        );
    }

    #[test]
    fn rechaza_tramas_malas() {
        for (nombre, datos) in [
            ("con máscara", vec![0x81, 0x81, 0, 0, 0, 0, b'a']),
            ("bits reservados", vec![0xC1, 0x01, b'a']),
            ("tipo desconocido", vec![0x83, 0x01, b'a']),
            ("continúa sin empezar", vec![0x80, 0x01, b'a']),
            ("no es UTF-8", vec![0x81, 0x01, 0xFF]),
            ("ping partido", vec![0x09, 0x01, b'a']),
            ("control largo", vec![0x89, 126, 0, 200]),
        ] {
            let mut r = Receptor::default();
            r.agregar(&datos);
            assert_eq!(r.siguiente(), Err(ErrorWs::TramaInvalida), "{nombre}");
        }
        let mut r = Receptor::default();
        r.agregar(&[0x81, 127, 0, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(r.siguiente(), Err(ErrorWs::DemasiadoGrande));
    }
}
