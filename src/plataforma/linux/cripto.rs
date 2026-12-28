//! Azar, SHA-256 y cifrado ligado a esta cuenta en este equipo.
//!
//! Lo que en Windows hace DPAPI aquí lo hace systemd desde su versión 256: cifra con una llave que solo el
//! administrador puede leer y anota de qué cuenta es. Donde no está, queda el archivo solo con los permisos que
//! impiden abrirlo desde otra cuenta, que es lo que hacen casi todos los programas de Linux.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use crate::nucleo::codificar::{base64, de_base64};
use crate::nucleo::json::{Escritor, Lector};

/// Bytes al azar. Si el sistema no puede darlos no hay forma segura de seguir.
pub fn azar<const N: usize>() -> [u8; N] {
    let mut salida = [0; N];
    let mut listos = 0;
    while listos < N {
        let n = unsafe { libc::getrandom(salida[listos..].as_mut_ptr() as _, N - listos, 0) };
        if n > 0 {
            listos += n as usize;
        } else {
            let motivo = io::Error::last_os_error();
            assert!(motivo.kind() == io::ErrorKind::Interrupted, "el sistema no entregó números al azar");
        }
    }
    salida
}

pub fn sha256(datos: &[u8]) -> [u8; 32] {
    let resumen = ring::digest::digest(&ring::digest::SHA256, datos);
    resumen.as_ref().try_into().expect("un SHA-256 mide 32 bytes")
}

const SERVICIO: &str = "/run/systemd/io.systemd.Credentials";
/// Separa estos datos de los que cifren otros programas de la misma cuenta.
const NOMBRE: &str = "sonus";
/// Cómo empieza el archivo, según quién lo protege.
const CON_SYSTEMD: &[u8] = b"sonus-systemd-1\n";
const CON_PERMISOS: &[u8] = b"sonus-permisos-1\n";

pub fn proteger(datos: &[u8]) -> Option<Vec<u8>> {
    proteger_con(Path::new(SERVICIO), datos)
}

pub fn desproteger(datos: &[u8]) -> Option<Vec<u8>> {
    desproteger_con(Path::new(SERVICIO), datos)
}

fn proteger_con(servicio: &Path, datos: &[u8]) -> Option<Vec<u8>> {
    let pedido =
        || Escritor::nuevo().texto("name", NOMBRE).texto("data", &base64(datos)).texto("scope", "user");
    // Con la llave del equipo y sin el chip TPM, que puede tardar un segundo y cambiar con una actualización del
    // equipo. Las primeras versiones no dejan elegir.
    let cifrado = llamar(servicio, "Encrypt", &pedido().texto("withKey", "host").fin(), "blob")
        .or_else(|| llamar(servicio, "Encrypt", &pedido().fin(), "blob"));
    // Antes de confiar en lo cifrado se comprueba que se pueda leer.
    if let Some(cifrado) = cifrado
        && descifrar(servicio, &cifrado).as_deref() == Some(datos)
    {
        return Some([CON_SYSTEMD, cifrado.as_bytes()].concat());
    }
    Some([CON_PERMISOS, datos].concat())
}

fn desproteger_con(servicio: &Path, datos: &[u8]) -> Option<Vec<u8>> {
    if let Some(cifrado) = datos.strip_prefix(CON_SYSTEMD) {
        return descifrar(servicio, std::str::from_utf8(cifrado).ok()?);
    }
    datos.strip_prefix(CON_PERMISOS).map(<[u8]>::to_vec)
}

fn descifrar(servicio: &Path, cifrado: &str) -> Option<Vec<u8>> {
    let pedido = Escritor::nuevo().texto("name", NOMBRE).texto("blob", cifrado).texto("scope", "user").fin();
    de_base64(&llamar(servicio, "Decrypt", &pedido, "data")?)
}

/// Llama a un método del servicio y devuelve uno de los textos de la respuesta. El protocolo es Varlink: un JSON
/// terminado en cero por cada mensaje.
fn llamar(servicio: &Path, metodo: &str, parametros: &str, devuelve: &str) -> Option<String> {
    const TOPE: u64 = 256 * 1024;
    let mut s = UnixStream::connect(servicio).ok()?;
    let plazo = Some(Duration::from_secs(5));
    s.set_read_timeout(plazo).ok()?;
    s.set_write_timeout(plazo).ok()?;
    let metodo = format!("io.systemd.Credentials.{metodo}");
    let mut pedido = Escritor::nuevo().texto("method", &metodo).crudo("parameters", parametros).fin();
    pedido.push('\0');
    s.write_all(pedido.as_bytes()).ok()?;
    let mut respuesta = Vec::new();
    let mut trozo = [0; 4096];
    while respuesta.last() != Some(&0) {
        let n = s.read(&mut trozo).ok()?;
        respuesta.extend_from_slice(&trozo[..n]);
        if n == 0 || respuesta.len() as u64 > TOPE {
            return None;
        }
    }
    respuesta.pop();
    let mut hallado = None;
    let mut falla = false;
    let mut l = Lector::nuevo(&respuesta);
    l.objeto(|l, clave| match clave {
        "error" => {
            falla = true;
            l.saltar()
        }
        "parameters" => l.objeto(|l, clave| {
            if clave == devuelve {
                hallado = Some(l.texto()?.into_owned());
                return Ok(());
            }
            l.saltar()
        }),
        _ => l.saltar(),
    })
    .ok()?;
    hallado.filter(|_| !falla)
}

#[cfg(test)]
mod pruebas {
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::thread;

    use super::*;

    #[test]
    fn sha256_conocido() {
        let hex: String = sha256(b"abc").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn el_azar_no_se_repite() {
        assert_ne!(azar::<32>(), azar::<32>());
        assert_eq!(azar::<0>().len(), 0);
    }

    const SECRETO: &[u8] = br#"{"id_cliente":"abc","renovacion":"permiso de larga duracion"}"#;

    fn contiene(datos: &[u8], parte: &[u8]) -> bool {
        datos.windows(parte.len()).any(|v| v == parte)
    }

    #[test]
    fn sin_systemd_queda_en_el_archivo() {
        let nada = Path::new("/no/existe");
        let guardado = proteger_con(nada, SECRETO).unwrap();
        assert_eq!(desproteger_con(nada, &guardado).unwrap(), SECRETO);
        for ajeno in [&b""[..], b"otra cosa", &guardado[1..]] {
            assert_eq!(desproteger_con(nada, ajeno), None);
        }
    }

    /// Un servicio de mentira. «Cifra» dando vuelta los bytes, y rechaza `withKey` si es de los antiguos.
    fn servicio(nombre: &str, antiguo: bool, danado: bool) -> PathBuf {
        let ruta = std::env::temp_dir().join(format!("sonus-varlink-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_file(&ruta);
        let escucha = UnixListener::bind(&ruta).unwrap();
        thread::spawn(move || {
            for c in escucha.incoming() {
                let mut c = c.unwrap();
                let mut pedido = Vec::new();
                let mut uno = [0];
                while c.read(&mut uno).unwrap() == 1 && uno[0] != 0 {
                    pedido.push(uno[0]);
                }
                let pedido: serde_json::Value = serde_json::from_slice(&pedido).unwrap();
                let (metodo, p) = (pedido["method"].as_str().unwrap(), &pedido["parameters"]);
                assert_eq!((p["name"].as_str(), p["scope"].as_str()), (Some("sonus"), Some("user")));
                let al_reves = |clave: &str| -> String {
                    let mut datos = de_base64(p[clave].as_str().unwrap()).unwrap();
                    datos.reverse();
                    base64(&datos)
                };
                let respuesta = if antiguo && !p["withKey"].is_null() {
                    r#"{"error":"org.varlink.service.InvalidParameter","parameters":{"parameter":"withKey"}}"#
                        .to_string()
                } else if metodo == "io.systemd.Credentials.Encrypt" {
                    assert!(antiguo || p["withKey"] == "host");
                    format!(r#"{{"parameters":{{"blob":"{}"}}}}"#, al_reves("data"))
                } else if danado {
                    r#"{"error":"io.systemd.Credentials.BadFormat","parameters":{"data":"eA=="}}"#.to_string()
                } else {
                    format!(r#"{{"parameters":{{"data":"{}"}}}}"#, al_reves("blob"))
                };
                // En dos partes, como puede llegar de verdad.
                let (a, b) = respuesta.as_bytes().split_at(9);
                c.write_all(a).unwrap();
                thread::sleep(Duration::from_millis(20));
                c.write_all(b).unwrap();
                c.write_all(&[0]).unwrap();
            }
        });
        ruta
    }

    #[test]
    fn con_systemd_no_queda_a_la_vista() {
        for antiguo in [false, true] {
            let s = servicio(if antiguo { "antiguo" } else { "nuevo" }, antiguo, false);
            let guardado = proteger_con(&s, SECRETO).unwrap();
            assert!(guardado.starts_with(CON_SYSTEMD));
            assert!(!contiene(&guardado, b"permiso") && !contiene(&guardado, base64(SECRETO).as_bytes()));
            assert_eq!(desproteger_con(&s, &guardado).unwrap(), SECRETO);
            assert_eq!(desproteger_con(Path::new("/no/existe"), &guardado), None);
        }
    }

    /// Con el servicio de verdad, donde lo hay: systemd 256 o más nuevo, y no en un contenedor.
    #[test]
    fn el_systemd_de_este_equipo_lo_cifra() {
        if !Path::new(SERVICIO).exists() {
            return;
        }
        let guardado = proteger(SECRETO).unwrap();
        assert!(guardado.starts_with(CON_SYSTEMD), "{}", String::from_utf8_lossy(&guardado));
        assert!(!contiene(&guardado, b"permiso"));
        assert_eq!(desproteger(&guardado).as_deref(), Some(SECRETO));
    }

    #[test]
    fn si_despues_no_se_podria_leer_no_se_cifra() {
        let s = servicio("danado", false, true);
        let guardado = proteger_con(&s, SECRETO).unwrap();
        assert!(guardado.starts_with(CON_PERMISOS), "mejor sin cifrar que perdido");
        assert_eq!(desproteger_con(&s, &guardado).unwrap(), SECRETO);
    }
}
