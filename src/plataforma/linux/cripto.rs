//! Azar, SHA-256 y cifrado ligado a esta cuenta en este equipo.
//!
//! Lo que en Windows hace DPAPI aquí lo hace systemd desde su versión 256: cifra para esta cuenta, con una llave que solo
//! el administrador puede leer y con el chip TPM, si el equipo lo tiene. Con un chip cada pedido puede tomar segundos, así
//! que no cifra los datos sino la llave con que los cifra la app, y basta preguntarle una vez. Donde no está, queda el
//! archivo solo con los permisos que impiden abrirlo desde otra cuenta, que es lo que hacen casi todos los programas de
//! Linux.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};

use super::llavero::Llavero;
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
/// Más de lo que se toma el chip TPM más lento.
const PLAZO: Duration = Duration::from_secs(30);
/// Separa estos datos de los que cifren otros programas de la misma cuenta.
const NOMBRE: &str = "sonus";
/// Cómo empieza el archivo, según quién lo protege.
const CON_SYSTEMD: &[u8] = b"sonus-systemd-1\n";
const CON_PERMISOS: &[u8] = b"sonus-permisos-1\n";

static COFRE: LazyLock<Cofre> = LazyLock::new(|| Cofre::nuevo(SERVICIO, Llavero::DE_LA_CUENTA));

/// Deja lista la llave, que en un equipo con chip TPM puede tardar unos segundos. Después `proteger` es inmediato.
pub fn preparar() {
    COFRE.preparar();
}

pub fn proteger(datos: &[u8]) -> Option<Vec<u8>> {
    Some(COFRE.proteger(datos))
}

/// Si la llave no se ha leído todavía, puede tardar lo mismo que `preparar`.
pub fn desproteger(datos: &[u8]) -> Option<Vec<u8>> {
    COFRE.desproteger(datos)
}

/// Lo que se cifre después lleva otra llave, y de esta no queda nada.
pub fn olvidar() {
    COFRE.olvidar();
}

/// La llave con que se cifra. La inventa la app, y en el disco solo queda como la devolvió systemd.
struct Llave {
    cifrada: String,
    clara: [u8; 32],
}

impl Llave {
    fn nueva(cofre: &Cofre) -> Option<Self> {
        let clara = azar();
        // Con qué cifrarla lo elige systemd. Si se le pide algo en particular, lo cifra para el sistema y no para esta
        // cuenta, y después no la deja leerlo.
        let pedido =
            Escritor::nuevo().texto("name", NOMBRE).texto("data", &base64(&clara)).texto("scope", "user");
        let cifrada = cofre.pedir("Encrypt", &pedido.fin(), "blob").filter(|c| !c.contains('\n'))?;
        // Antes de confiar en ella se comprueba que se pueda recuperar.
        Self::leer(cofre, &cifrada).filter(|l| l.clara == clara)
    }

    fn leer(cofre: &Cofre, cifrada: &str) -> Option<Self> {
        let pedido =
            Escritor::nuevo().texto("name", NOMBRE).texto("blob", cifrada).texto("scope", "user").fin();
        let clara: [u8; 32] = de_base64(&cofre.pedir("Decrypt", &pedido, "data")?)?.try_into().ok()?;
        cofre.llavero.guardar(NOMBRE, &clara);
        Some(Self { cifrada: cifrada.into(), clara })
    }

    fn aes(&self) -> Option<LessSafeKey> {
        Some(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &self.clara).ok()?))
    }

    /// El archivo completo: con qué llave se abre, un número que no se repite y los datos cifrados.
    fn cerrar(&self, datos: &[u8]) -> Option<Vec<u8>> {
        let numero = azar::<NONCE_LEN>();
        let mut datos = datos.to_vec();
        let nonce = Nonce::assume_unique_for_key(numero);
        self.aes()?.seal_in_place_append_tag(nonce, Aad::empty(), &mut datos).ok()?;
        Some([CON_SYSTEMD, self.cifrada.as_bytes(), b"\n", &numero, &datos].concat())
    }

    fn abrir(&self, sobre: &[u8]) -> Option<Vec<u8>> {
        let (numero, datos) = sobre.split_first_chunk::<NONCE_LEN>()?;
        let mut datos = datos.to_vec();
        let nonce = Nonce::assume_unique_for_key(*numero);
        Some(self.aes()?.open_in_place(nonce, Aad::empty(), &mut datos).ok()?.to_vec())
    }
}

/// Recuerda la llave para no volver a preguntarle a systemd. Mientras la app está abierta la tiene ella, y después queda en
/// el llavero de la cuenta hasta que se apague el equipo. Eso no se la muestra a nadie más: a cualquier programa de la misma
/// cuenta systemd también se la entregaría.
struct Cofre {
    servicio: PathBuf,
    llavero: Llavero,
    /// Vacío si todavía no se busca, y `Some(None)` si no hay cómo tener una.
    llave: Mutex<Option<Option<Llave>>>,
}

impl Cofre {
    fn nuevo(servicio: &str, llavero: Llavero) -> Self {
        Self { servicio: servicio.into(), llavero, llave: Mutex::new(None) }
    }

    fn preparar(&self) {
        self.con_llave(|_| ());
    }

    fn olvidar(&self) {
        *self.llave.lock().unwrap() = None;
        self.llavero.borrar(NOMBRE);
    }

    fn con_llave<R>(&self, usar: impl FnOnce(Option<&Llave>) -> R) -> R {
        let mut llave = self.llave.lock().unwrap();
        usar(llave.get_or_insert_with(|| Llave::nueva(self)).as_ref())
    }

    fn proteger(&self, datos: &[u8]) -> Vec<u8> {
        let cerrado = self.con_llave(|llave| llave?.cerrar(datos));
        cerrado.unwrap_or_else(|| [CON_PERMISOS, datos].concat())
    }

    fn desproteger(&self, datos: &[u8]) -> Option<Vec<u8>> {
        let Some(resto) = datos.strip_prefix(CON_SYSTEMD) else {
            return datos.strip_prefix(CON_PERMISOS).map(<[u8]>::to_vec);
        };
        let fin = resto.iter().position(|b| *b == b'\n')?;
        let (cifrada, sobre) = (std::str::from_utf8(&resto[..fin]).ok()?, &resto[fin + 1..]);
        let mut llave = self.llave.lock().unwrap();
        if !llave.iter().flatten().any(|l| l.cifrada == cifrada) {
            // La del llavero puede ser de otro permiso.
            let recordada = self.llavero.leer(NOMBRE).map(|clara| Llave { cifrada: cifrada.into(), clara });
            let recordada = recordada.filter(|l| l.abrir(sobre).is_some());
            *llave = Some(Some(recordada.or_else(|| Llave::leer(self, cifrada))?));
        }
        llave.as_ref()?.as_ref()?.abrir(sobre)
    }

    /// Llama a un método del servicio y devuelve uno de los textos de la respuesta. El protocolo es Varlink: un JSON
    /// terminado en cero por cada mensaje.
    fn pedir(&self, metodo: &str, parametros: &str, devuelve: &str) -> Option<String> {
        const TOPE: u64 = 256 * 1024;
        let mut s = UnixStream::connect(&self.servicio).ok()?;
        let plazo = Some(PLAZO);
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
}

#[cfg(test)]
mod pruebas {
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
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

    fn contiene(pajar: &[u8], aguja: &[u8]) -> bool {
        pajar.windows(aguja.len()).any(|v| v == aguja)
    }

    #[test]
    fn sin_systemd_queda_con_sus_permisos() {
        let cofre = Cofre::nuevo("/no/existe", Llavero::de_prueba());
        let guardado = cofre.proteger(SECRETO);
        assert!(guardado.starts_with(CON_PERMISOS));
        assert_eq!(cofre.desproteger(&guardado).unwrap(), SECRETO);
        for ajeno in [&b""[..], b"sonus", b"otro-formato\n", b"sonus-systemd-1\n", b"sonus-systemd-1\nAA==\n"]
        {
            assert_eq!(cofre.desproteger(ajeno), None);
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Como {
        Bien,
        /// Cifra, pero después no puede leer lo que cifró.
        NoLee,
        /// Entrega lo cifrado en varias líneas, que en el archivo no caben.
        EnLineas,
    }

    /// Un servicio de mentira. «Cifra» dando vuelta los bytes, y anota qué se le pide.
    struct Falso {
        ruta: PathBuf,
        pedidos: Arc<Mutex<Vec<String>>>,
        llavero: Llavero,
    }

    impl Falso {
        fn nuevo(nombre: &str, como: Como) -> Self {
            let ruta = std::env::temp_dir().join(format!("sonus-varlink-{nombre}-{}", std::process::id()));
            let _ = std::fs::remove_file(&ruta);
            let escucha = UnixListener::bind(&ruta).unwrap();
            let pedidos = Arc::new(Mutex::new(Vec::new()));
            let anotados = pedidos.clone();
            thread::spawn(move || {
                for conexion in escucha.incoming() {
                    anotados.lock().unwrap().push(Self::contestar(conexion.unwrap(), como));
                }
            });
            Self { ruta, pedidos, llavero: Llavero::de_prueba() }
        }

        fn contestar(mut c: UnixStream, como: Como) -> String {
            let (mut pedido, mut b) = (Vec::new(), [0]);
            while c.read(&mut b).unwrap() == 1 && b[0] != 0 {
                pedido.push(b[0]);
            }
            let pedido: serde_json::Value = serde_json::from_slice(&pedido).unwrap();
            let (metodo, p) = (pedido["method"].as_str().unwrap(), &pedido["parameters"]);
            assert_eq!((p["name"].as_str(), p["scope"].as_str()), (Some("sonus"), Some("user")));
            assert!(
                p["withKey"].is_null(),
                "si se elige la llave, lo cifra para el sistema y no se puede leer"
            );
            let al_reves = |clave: &str| {
                let mut datos = de_base64(&p[clave].as_str().unwrap().replace('\n', ""))?;
                datos.reverse();
                Some(base64(&datos))
            };
            let (clave, resultado) = if metodo == "io.systemd.Credentials.Encrypt" {
                let corte = if como == Como::EnLineas { "\\n" } else { "" };
                ("blob", al_reves("data").map(|b| b + corte))
            } else {
                ("data", al_reves("blob"))
            };
            let falla = resultado.is_none() || clave == "data" && como == Como::NoLee;
            let error = if falla { r#""error":"io.systemd.Credentials.BadFormat","# } else { "" };
            let resultado = resultado.unwrap_or_default();
            let respuesta = format!(r#"{{{error}"parameters":{{"{clave}":"{resultado}"}}}}"#);
            // Llega en pedazos.
            let (a, resto) = respuesta.as_bytes().split_at(9);
            c.write_all(a).unwrap();
            c.flush().unwrap();
            c.write_all(resto).unwrap();
            c.write_all(&[0]).unwrap();
            metodo.rsplit('.').next().unwrap().to_string()
        }

        /// Lo que hace la app al abrirse: no se acuerda de nada.
        fn cofre(&self) -> Cofre {
            Cofre::nuevo(self.ruta.to_str().unwrap(), self.llavero)
        }

        /// La persona apaga el equipo y lo enciende de nuevo.
        fn reiniciar(&mut self) {
            self.llavero = Llavero::de_prueba();
        }

        fn pedidos(&self) -> Vec<String> {
            std::mem::take(&mut self.pedidos.lock().unwrap())
        }
    }

    #[test]
    fn con_systemd_no_queda_a_la_vista() {
        let s = Falso::nuevo("sano", Como::Bien);
        let guardado = s.cofre().proteger(SECRETO);
        assert!(guardado.starts_with(CON_SYSTEMD));
        assert!(!contiene(&guardado, b"permiso") && !contiene(&guardado, base64(SECRETO).as_bytes()));
        assert_eq!(s.cofre().desproteger(&guardado).unwrap(), SECRETO);
        assert_eq!(Cofre::nuevo("/no/existe", Llavero::de_prueba()).desproteger(&guardado), None);
        let (llave, sobre) = (CON_SYSTEMD.len(), CON_SYSTEMD.len() + base64(&[0; 32]).len());
        assert_ne!(guardado[llave..sobre], s.cofre().proteger(SECRETO)[llave..sobre], "la llave es al azar");
        // Lo que cambió en el disco no pasa por bueno: ni la llave ni nada de lo que va después.
        for i in [llave].into_iter().chain(sobre..guardado.len()) {
            let mut roto = guardado.clone();
            roto[i] ^= 1;
            assert_eq!(s.cofre().desproteger(&roto), None, "byte {i}");
        }
        assert_eq!(s.cofre().desproteger(&guardado[..guardado.len() - 1]), None);
    }

    /// Con un chip TPM cada pedido puede tardar segundos, y el permiso se guarda cada hora.
    #[test]
    fn a_systemd_se_le_pregunta_lo_menos_posible() {
        let mut s = Falso::nuevo("contado", Como::Bien);
        let cofre = s.cofre();
        cofre.preparar();
        assert_eq!(
            s.pedidos(),
            ["Encrypt", "Decrypt"],
            "inventa la llave y comprueba que se pueda recuperar"
        );
        let (uno, otro) = (cofre.proteger(SECRETO), cofre.proteger(SECRETO));
        assert_eq!(cofre.desproteger(&uno).unwrap(), SECRETO);
        assert_eq!(s.pedidos(), [""; 0], "ya la tiene");
        assert_ne!(uno, otro, "el mismo permiso no se ve igual dos veces");

        let despues = s.cofre();
        assert_eq!(despues.desproteger(&otro).unwrap(), SECRETO);
        let tercero = despues.proteger(b"el de una hora mas tarde");
        assert_eq!(s.pedidos(), [""; 0], "la recuerda el sistema mientras el equipo siga encendido");

        s.reiniciar();
        let otro_dia = s.cofre();
        assert_eq!(otro_dia.desproteger(&tercero).unwrap(), b"el de una hora mas tarde");
        let cuarto = otro_dia.proteger(SECRETO);
        assert_eq!(s.pedidos(), ["Decrypt"], "sigue con la misma llave");
        let con_otra = s.cofre();
        con_otra.preparar();
        assert_eq!(con_otra.desproteger(&cuarto).unwrap(), SECRETO, "vale la del archivo");
    }

    #[test]
    fn si_la_recordada_no_abre_el_archivo_se_pregunta_de_nuevo() {
        let s = Falso::nuevo("ajena", Como::Bien);
        let guardado = s.cofre().proteger(SECRETO);
        s.pedidos();
        s.llavero.guardar(NOMBRE, &[7; 32]);
        assert_eq!(s.cofre().desproteger(&guardado).unwrap(), SECRETO);
        assert_eq!(s.pedidos(), ["Decrypt"]);
    }

    #[test]
    fn al_borrar_los_datos_tampoco_queda_la_llave() {
        let s = Falso::nuevo("olvidada", Como::Bien);
        let cofre = s.cofre();
        cofre.proteger(SECRETO);
        assert!(s.llavero.leer::<32>(NOMBRE).is_some());
        cofre.olvidar();
        assert_eq!(s.llavero.leer::<32>(NOMBRE), None);
        s.pedidos();
        cofre.proteger(SECRETO);
        assert_eq!(s.pedidos(), ["Encrypt", "Decrypt"], "para la cuenta que entre después hace otra");
    }

    /// Con el servicio de verdad, donde lo hay: systemd 256 o más nuevo, y no en un contenedor.
    #[test]
    fn el_systemd_de_este_equipo_lo_cifra() {
        if !Path::new(SERVICIO).exists() {
            return eprintln!("en este equipo no está {SERVICIO}");
        }
        let guardado = Cofre::nuevo(SERVICIO, Llavero::de_prueba()).proteger(SECRETO);
        assert!(guardado.starts_with(CON_SYSTEMD), "{}", String::from_utf8_lossy(&guardado[..24]));
        assert!(!contiene(&guardado, b"permiso") && !contiene(&guardado, base64(SECRETO).as_bytes()));
        assert_eq!(Cofre::nuevo(SERVICIO, Llavero::de_prueba()).desproteger(&guardado).unwrap(), SECRETO);
    }

    #[test]
    fn si_despues_no_se_podria_leer_no_se_cifra() {
        for (nombre, como) in [("danado", Como::NoLee), ("en-lineas", Como::EnLineas)] {
            let s = Falso::nuevo(nombre, como);
            let cofre = s.cofre();
            let guardado = cofre.proteger(SECRETO);
            assert!(guardado.starts_with(CON_PERMISOS), "mejor sin cifrar que perdido");
            assert_eq!(cofre.desproteger(&guardado).unwrap(), SECRETO);
            s.pedidos();
            cofre.proteger(SECRETO);
            assert_eq!(s.pedidos(), [""; 0], "no insiste cada vez que guarda");
        }
    }

    #[test]
    fn si_la_llave_de_antes_ya_no_sirve_hace_otra() {
        let (antes, ahora) = (Falso::nuevo("antes", Como::Bien), Falso::nuevo("ahora", Como::Bien));
        let guardado = antes.cofre().proteger(SECRETO);
        let cofre = Falso::nuevo("cambiado", Como::NoLee).cofre();
        assert_eq!(cofre.desproteger(&guardado), None);
        let cofre = Cofre { servicio: ahora.ruta.clone(), ..cofre };
        assert!(cofre.proteger(SECRETO).starts_with(CON_SYSTEMD), "no quedó pensando que no hay servicio");
    }
}
