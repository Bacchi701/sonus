//! El cliente de HTTPS en Linux: rustls con los certificados del sistema.
//!
//! El ejecutable no depende de ninguna biblioteca, así que tampoco usa el OpenSSL que haya instalado.

use std::io::{self, Read};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::CertificateDer;
use rustls_native_certs::{load_certs_from_paths, load_native_certs};
use ureq::config::{Config, IpFamily};
use ureq::http::{Request, Uri};
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Error};

use super::{Destino, Falla, Peticion, destino};

const AGENTE: &str = concat!("Sonus/", env!("CARGO_PKG_VERSION"));
/// Una conexión que llevaba rato quieta falla de inmediato. Si tardó más que esto, el problema es otro y
/// repetir solo haría esperar el doble.
const FALLA_INMEDIATA: Duration = Duration::from_secs(2);

pub struct Http {
    agente: Agent,
    /// Sin cifrar y sin intermediarios. Solo lo usan las pruebas, contra un servidor de este mismo equipo.
    local: bool,
}

impl Http {
    pub fn nuevo() -> Result<Self, Falla> {
        let local = !destino(super::API).segura;
        Ok(Self { agente: agente(local)?, local })
    }

    pub(super) fn hablar(
        &mut self,
        p: &Peticion,
        recibir: &mut dyn FnMut(&[u8], Option<u32>) -> bool,
    ) -> Result<(u16, Option<u32>), Falla> {
        self.hablar_con(&destino(p.servidor), p, recibir)
    }

    fn hablar_con(
        &mut self,
        d: &Destino,
        p: &Peticion,
        recibir: &mut dyn FnMut(&[u8], Option<u32>) -> bool,
    ) -> Result<(u16, Option<u32>), Falla> {
        let comienzo = Instant::now();
        let respuesta = match self.enviar(d, p) {
            // El servidor pudo haber cerrado una conexión que llevaba rato quieta. Una lectura se puede
            // repetir sin consecuencias.
            Err(Error::Io(_) | Error::Protocol(_) | Error::ConnectionFailed)
                if p.metodo == "GET" && comienzo.elapsed() < FALLA_INMEDIATA =>
            {
                self.agente = agente(self.local)?;
                self.enviar(d, p)
            }
            r => r,
        };
        let mut respuesta = respuesta.map_err(falla)?;
        let numero = |clave: &str| respuesta.headers().get(clave)?.to_str().ok()?.trim().parse::<u32>().ok();
        let (estado, reintentar) = (respuesta.status().as_u16(), numero("retry-after"));
        let total = numero("content-length");
        if total.is_some_and(|t| t as usize > p.tope) {
            return Err(Falla::Grande);
        }
        let mut lector = respuesta.body_mut().as_reader();
        let mut buf = vec![0_u8; 16 * 1024];
        let mut suma = 0;
        loop {
            let n = match lector.read(&mut buf) {
                Ok(0) => return Ok((estado, reintentar)),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(falla(e.into())),
            };
            suma += n;
            if suma > p.tope {
                return Err(Falla::Grande);
            }
            if !recibir(&buf[..n], total) {
                return Err(Falla::Conexion(libc::ECANCELED as u32));
            }
        }
    }

    fn enviar(&self, d: &Destino, p: &Peticion) -> Result<ureq::http::Response<ureq::Body>, Error> {
        let protocolo = if d.segura { "https" } else { "http" };
        let uri = format!("{protocolo}://{}:{}{}{}", d.servidor, d.puerto, d.antes_de_la_ruta, p.ruta);
        let mut pedido = Request::builder().method(p.metodo).uri(uri);
        for (clave, valor) in p.cabeceras.split("\r\n").filter_map(|l| l.split_once(':')) {
            pedido = pedido.header(clave.trim(), valor.trim());
        }
        // Un GET o un DELETE con cuerpo vacío no es lo mismo que sin cuerpo.
        if p.cuerpo.is_empty() && !matches!(p.metodo, "POST" | "PUT") {
            self.agente.run(pedido.body(()).map_err(Error::Http)?)
        } else {
            self.agente.run(pedido.body(p.cuerpo).map_err(Error::Http)?)
        }
    }
}

fn agente(local: bool) -> Result<Agent, Falla> {
    let plazo = |s| Some(Duration::from_secs(s));
    let configuracion = Agent::config_builder()
        .user_agent(AGENTE)
        .https_only(!local)
        .http_status_as_error(false)
        // Sin redirecciones: el permiso nunca sale hacia otro servidor.
        .max_redirects(0)
        .timeout_resolve(plazo(10))
        .timeout_connect(plazo(10))
        .timeout_send_request(plazo(15))
        .timeout_send_body(plazo(15))
        .timeout_recv_response(plazo(20))
        .timeout_per_read(plazo(20))
        .input_buffer_size(16 * 1024)
        .output_buffer_size(16 * 1024);
    let configuracion = if local {
        configuracion.proxy(None)
    } else {
        #[expect(deprecated, reason = "solo le falta resistir a los computadores cuánticos, y pesa menos")]
        let cifrado = Arc::new(rustls::crypto::ring::default_provider());
        configuracion.tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::Rustls)
                .unversioned_rustls_crypto_provider(cifrado)
                .root_certs(RootCerts::Specific(Arc::new(certificados()?)))
                .build(),
        )
    };
    Ok(Agent::with_parts(configuracion.build(), DefaultConnector::default(), Nombres::default()))
}

/// Los certificados en los que confía este equipo.
fn certificados() -> Result<Vec<Certificate<'static>>, Falla> {
    let hallados = if openssl_probe::has_ssl_cert_env_vars() {
        // La persona dijo cuáles son.
        load_native_certs().certs
    } else {
        let lugares = openssl_probe::probe();
        leer_certificados(lugares.cert_file.as_deref(), &lugares.cert_dir)
    };
    if hallados.is_empty() {
        // Falta el paquete ca-certificates: ningún programa puede comprobar con quién habla.
        return Err(Falla::Certificado(libc::ENOENT as u32));
    }
    Ok(hallados.iter().map(|c| Certificate::from_der(c).to_owned()).collect())
}

/// Las distribuciones los traen dos veces: todos en un archivo, y sueltos en una carpeta. Los sueltos son cientos, y leerlos
/// uno por uno demora la primera conexión, así que se buscan solo si falta el archivo.
fn leer_certificados(archivo: Option<&Path>, carpetas: &[PathBuf]) -> Vec<CertificateDer<'static>> {
    let juntos = load_certs_from_paths(archivo, None).certs;
    if !juntos.is_empty() {
        return juntos;
    }
    carpetas.iter().flat_map(|c| load_certs_from_paths(None, Some(c)).certs).collect()
}

fn falla(e: Error) -> Falla {
    let del_sistema = |e: &io::Error| e.raw_os_error().unwrap_or(libc::EIO) as u32;
    match &e {
        Error::Io(e) => match e.get_ref().and_then(|i| i.downcast_ref::<rustls::Error>()) {
            Some(e) => de_cifrado(e),
            None => Falla::Conexion(del_sistema(e)),
        },
        Error::Rustls(e) => de_cifrado(e),
        Error::Timeout(_) => Falla::Conexion(libc::ETIMEDOUT as u32),
        Error::HostNotFound => Falla::Conexion(libc::EADDRNOTAVAIL as u32),
        _ => Falla::Conexion(libc::EPROTO as u32),
    }
}

fn de_cifrado(e: &rustls::Error) -> Falla {
    match e {
        rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented => {
            Falla::Certificado(libc::EBADMSG as u32)
        }
        _ => Falla::Conexion(libc::EPROTO as u32),
    }
}

/// Averigua la dirección de un servidor.
///
/// Un ejecutable que no usa las bibliotecas del sistema pregunta directo al servidor de nombres, y no se entera
/// si el equipo los busca de otra forma. Ahí se le pide a `getent`, que sí la conoce.
#[derive(Debug, Default)]
struct Nombres(DefaultResolver);

impl Resolver for Nombres {
    fn resolve(&self, uri: &Uri, c: &Config, plazo: NextTimeout) -> Result<ResolvedSocketAddrs, Error> {
        let directo = self.0.resolve(uri, c, plazo);
        if directo.as_ref().is_ok_and(|d| !d.is_empty()) {
            return directo;
        }
        let (Some(servidor), puerto) = (uri.host(), uri.port_u16().unwrap_or(443)) else { return directo };
        let solo_v4 = c.ip_family() == IpFamily::Ipv4Only;
        let mut hallados = self.empty();
        for d in preguntar(servidor).into_iter().filter(|d| !solo_v4 || d.is_ipv4()).take(8) {
            hallados.push(SocketAddr::new(d, puerto));
        }
        if hallados.is_empty() { directo } else { Ok(hallados) }
    }
}

fn preguntar(servidor: &str) -> Vec<IpAddr> {
    let salida = Command::new("getent")
        .args(["ahosts", servidor])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|s| String::from_utf8_lossy(&s.stdout).into_owned());
    direcciones(&salida.unwrap_or_default())
}

/// `getent` da una línea por cada forma de conectarse, así que las direcciones vienen repetidas.
fn direcciones(salida: &str) -> Vec<IpAddr> {
    let mut lista = Vec::new();
    for d in salida.lines().filter_map(|l| l.split_whitespace().next()?.parse().ok()) {
        if !lista.contains(&d) {
            lista.push(d);
        }
    }
    lista
}

#[cfg(test)]
mod pruebas {
    use std::fs;
    use std::io::Write;
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::sync::mpsc::{Receiver, channel};
    use std::thread;

    use super::*;
    use crate::nucleo::codificar::base64;

    /// Atiende en este equipo: a cada petición le contesta lo que diga `contestar`, y si devuelve verdadero
    /// mantiene la conexión. Entrega las peticiones tal como llegaron.
    fn servidor(
        mut contestar: impl FnMut(usize, &mut TcpStream) -> bool + Send + 'static,
    ) -> (Destino, Receiver<String>) {
        let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = escucha.local_addr().unwrap().port();
        let (deja, recibe) = channel();
        thread::spawn(move || {
            let mut cuantas = 0;
            for conexion in escucha.incoming() {
                let mut c = conexion.unwrap();
                while let Some(p) = leer_peticion(&mut c) {
                    let _ = deja.send(p);
                    cuantas += 1;
                    if !contestar(cuantas, &mut c) {
                        let _ = c.shutdown(Shutdown::Both);
                        break;
                    }
                }
            }
        });
        let d =
            Destino { servidor: "127.0.0.1".into(), puerto, segura: false, antes_de_la_ruta: "/x".into() };
        (d, recibe)
    }

    fn leer_peticion(c: &mut TcpStream) -> Option<String> {
        let mut todo = Vec::new();
        let mut uno = [0];
        while !todo.ends_with(b"\r\n\r\n") {
            if c.read(&mut uno).ok()? == 0 {
                return None;
            }
            todo.push(uno[0]);
        }
        let texto = String::from_utf8(todo).unwrap();
        let largo = texto
            .lines()
            .find_map(|l| l.to_lowercase().strip_prefix("content-length:")?.trim().parse().ok())
            .unwrap_or(0);
        let mut cuerpo = vec![0; largo];
        c.read_exact(&mut cuerpo).ok()?;
        Some(texto + &String::from_utf8(cuerpo).unwrap())
    }

    fn cliente() -> Http {
        Http { agente: agente(true).unwrap(), local: true }
    }

    const PETICION: Peticion = Peticion {
        metodo: "GET",
        servidor: super::super::API,
        ruta: "/v1/me?a=b%20c",
        cabeceras: "Authorization: Bearer abc\r\nAccept: application/json",
        cuerpo: b"",
        tope: 1000,
    };

    type Resultado = Result<(u16, Option<u32>, Vec<u8>, Option<u32>), Falla>;

    fn pedir(h: &mut Http, d: &Destino, p: &Peticion) -> Resultado {
        let (mut cuerpo, mut total) = (Vec::new(), None);
        let (estado, reintentar) = h.hablar_con(d, p, &mut |trozo, t| {
            cuerpo.extend_from_slice(trozo);
            total = t;
            true
        })?;
        Ok((estado, reintentar, cuerpo, total))
    }

    #[test]
    fn manda_lo_que_se_le_pide_y_nada_mas() {
        let (d, recibidas) = servidor(|_, c| {
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nhola").unwrap();
            true
        });
        let mut h = cliente();
        assert_eq!(pedir(&mut h, &d, &PETICION).unwrap(), (200, None, b"hola".to_vec(), Some(4)));
        let p = recibidas.recv().unwrap();
        assert!(p.starts_with("GET /x/v1/me?a=b%20c HTTP/1.1\r\n"), "{p}");
        let baja = p.to_lowercase();
        for linea in ["authorization: bearer abc", "accept: application/json", "accept-encoding: gzip"] {
            assert!(baja.contains(linea), "falta {linea}: {p}");
        }
        assert!(p.contains(AGENTE));
        assert!(!baja.contains("cookie") && !baja.contains("content-length"), "{p}");

        // Con cuerpo, y también cuando un PUT no lleva nada.
        pedir(&mut h, &d, &Peticion { metodo: "PUT", cuerpo: br#"{"a":1}"#, ..PETICION }).unwrap();
        let p = recibidas.recv().unwrap();
        assert!(p.starts_with("PUT ") && p.ends_with("\r\n\r\n{\"a\":1}"), "{p}");
        pedir(&mut h, &d, &Peticion { metodo: "PUT", ..PETICION }).unwrap();
        assert!(recibidas.recv().unwrap().to_lowercase().contains("content-length: 0"));
        pedir(&mut h, &d, &Peticion { metodo: "DELETE", ..PETICION }).unwrap();
        assert!(recibidas.recv().unwrap().starts_with("DELETE "));
    }

    #[test]
    fn los_errores_y_las_redirecciones_llegan_tal_cual() {
        let (d, recibidas) = servidor(|n, c| {
            let r: &[u8] = match n {
                1 => b"HTTP/1.1 429 Too Many\r\nRetry-After: 7\r\nContent-Length: 2\r\n\r\nno",
                2 => b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/robo\r\nContent-Length: 0\r\n\r\n",
                _ => b"HTTP/1.1 204 No Content\r\n\r\n",
            };
            c.write_all(r).unwrap();
            true
        });
        let mut h = cliente();
        assert_eq!(pedir(&mut h, &d, &PETICION).unwrap(), (429, Some(7), b"no".to_vec(), Some(2)));
        assert_eq!(pedir(&mut h, &d, &PETICION).unwrap().0, 302, "no se va a otro servidor con el permiso");
        assert_eq!(pedir(&mut h, &d, &PETICION).unwrap().0, 204);
        assert_eq!(recibidas.try_iter().count(), 3);
    }

    #[test]
    fn abre_lo_comprimido_y_lo_que_llega_por_partes() {
        let (d, _r) = servidor(|_, c| {
            let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            z.write_all(&[b'a'; 900]).unwrap();
            let z = z.finish().unwrap();
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nTransfer-Encoding: chunked\r\n\r\n")
                .unwrap();
            for parte in z.chunks(7) {
                write!(c, "{:x}\r\n", parte.len()).unwrap();
                c.write_all(parte).unwrap();
                c.write_all(b"\r\n").unwrap();
            }
            c.write_all(b"0\r\n\r\n").unwrap();
            true
        });
        let r = pedir(&mut cliente(), &d, &PETICION).unwrap();
        assert_eq!((r.0, r.2.len(), r.3), (200, 900, None));
        assert!(r.2.iter().all(|b| *b == b'a'));
        // El tope cuenta lo que sale, no lo que viaja: una bomba comprimida tampoco pasa.
        let corto = Peticion { tope: 500, ..PETICION };
        assert_eq!(pedir(&mut cliente(), &d, &corto).unwrap_err(), Falla::Grande);
    }

    #[test]
    fn lo_demasiado_grande_no_se_descarga() {
        let (d, _r) = servidor(|_, c| {
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5000\r\n\r\n").unwrap();
            true
        });
        let comienzo = Instant::now();
        assert_eq!(pedir(&mut cliente(), &d, &PETICION).unwrap_err(), Falla::Grande);
        assert!(comienzo.elapsed() < Duration::from_secs(5), "basta con lo que dice la cabecera");
    }

    #[test]
    fn repite_una_lectura_si_la_conexion_se_habia_cerrado() {
        // Contesta la primera y corta justo al llegar la segunda, sin responder.
        let (d, recibidas) = servidor(|n, c| {
            if n == 2 || n == 4 {
                return false;
            }
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nsi").unwrap();
            true
        });
        let mut h = cliente();
        assert_eq!(pedir(&mut h, &d, &PETICION).unwrap().0, 200);
        assert_eq!(pedir(&mut h, &d, &PETICION).unwrap().2, b"si", "se pidió otra vez");
        assert_eq!(recibidas.try_iter().count(), 3);
        // Una orden no se repite: pudo haberse cumplido.
        let orden = Peticion { metodo: "PUT", ..PETICION };
        assert!(matches!(pedir(&mut h, &d, &orden), Err(Falla::Conexion(_))));
        assert_eq!(recibidas.try_iter().count(), 1);
    }

    #[test]
    fn quien_recibe_puede_cortar() {
        let (d, _r) = servidor(|_, c| {
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nhola").unwrap();
            true
        });
        let r = cliente().hablar_con(&d, &PETICION, &mut |_, _| false);
        assert_eq!(r, Err(Falla::Conexion(libc::ECANCELED as u32)));
    }

    #[test]
    fn sin_cifrar_no_habla_con_nadie() {
        let (d, recibidas) = servidor(|_, _| false);
        let Ok(mut h) = Http::nuevo() else { return };
        assert!(matches!(pedir(&mut h, &d, &PETICION), Err(Falla::Conexion(_))));
        assert_eq!(recibidas.try_iter().count(), 0, "no salió ni un byte");
    }

    #[test]
    fn los_certificados_se_leen_de_un_solo_archivo_si_lo_hay() {
        let carpeta = std::env::temp_dir().join(format!("sonus-certificados-{}", std::process::id()));
        let (juntos, sueltos) = (carpeta.join("juntos.crt"), carpeta.join("sueltos"));
        fs::create_dir_all(&sueltos).unwrap();
        let certificado = |datos: &[u8]| {
            format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", base64(datos))
        };
        fs::write(&juntos, certificado(b"primero") + &certificado(b"segundo")).unwrap();
        fs::write(sueltos.join("0a1b2c3d.0"), certificado(b"suelto")).unwrap();
        let leidos = |archivo: &Path| {
            let hallados = leer_certificados(Some(archivo), std::slice::from_ref(&sueltos));
            hallados.iter().map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>()
        };
        assert_eq!(leidos(&juntos), ["primero", "segundo"]);
        // Si ese archivo falta o no sirve, quedan los sueltos.
        assert_eq!(leidos(&carpeta.join("no-existe")), ["suelto"]);
        fs::write(&juntos, "").unwrap();
        assert_eq!(leidos(&juntos), ["suelto"]);
        fs::remove_dir_all(carpeta).unwrap();
    }

    #[test]
    fn entiende_lo_que_dice_getent() {
        let salida = "35.186.224.24   STREAM edge-web.dual-gslb.spotify.com\n\
                      35.186.224.24   DGRAM  \n35.186.224.24   RAW    \n\
                      2600:1901:1:388::  STREAM \n";
        let lista = direcciones(salida);
        assert_eq!(lista.len(), 2);
        assert_eq!(lista[0].to_string(), "35.186.224.24");
        assert!(lista[1].is_ipv6());
        assert!(direcciones("").is_empty());
    }
}
