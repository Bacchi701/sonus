//! Una sola copia de la app a la vez. La segunda le pide a la primera que se muestre, y termina.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::archivos;
use super::sistema::ID;
use super::superficie::oido;

/// Lo que se demora en salir una copia que ya venía cerrándose, contando la despedida del motor.
const SALIDA: Duration = Duration::from_secs(10);

/// Lo que una copia le pide a la que ya está abierta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recado {
    /// Con el permiso del escritorio para pasar adelante, si lo entregó.
    Mostrar(Option<String>),
    Salir,
}

impl Recado {
    fn como_texto(&self) -> String {
        match self {
            Self::Mostrar(Some(permiso)) => format!("mostrar {permiso}"),
            Self::Mostrar(None) => "mostrar".into(),
            Self::Salir => "salir".into(),
        }
    }

    fn leer(texto: &[u8]) -> Option<Self> {
        let texto =
            str::from_utf8(texto).ok().filter(|t| t.bytes().all(|b| b == b' ' || b.is_ascii_graphic()))?;
        match texto.split_once(' ').unwrap_or((texto, "")) {
            ("mostrar", "") => Some(Self::Mostrar(None)),
            ("mostrar", permiso) => Some(Self::Mostrar(Some(permiso.into()))),
            ("salir", "") => Some(Self::Salir),
            _ => None,
        }
    }
}

/// La marca de ser la única. Dura hasta que se suelta o el proceso termina, aunque sea de golpe.
pub struct Unica {
    _marca: File,
    recados: Option<UnixDatagram>,
    ruta: PathBuf,
}

/// Una carpeta que solo puede abrir la persona.
fn carpeta() -> PathBuf {
    let sesion = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let aparte = cfg!(feature = "simulacion") && std::env::var_os("SONUS_DATOS").is_some();
    sesion.filter(|r| !aparte && r.is_absolute() && r.is_dir()).unwrap_or_else(|| archivos::base().into())
}

impl Unica {
    /// `None` si ya hay otra copia abierta.
    pub fn tomar() -> Option<Self> {
        Self::tomar_en(&carpeta())
    }

    /// Para cuando la otra copia ya está saliendo.
    pub fn esperar() -> Option<Self> {
        let hasta = Instant::now() + SALIDA;
        loop {
            match Self::tomar() {
                None if Instant::now() < hasta => thread::sleep(Duration::from_millis(50)),
                otra => return otra,
            }
        }
    }

    fn tomar_en(carpeta: &Path) -> Option<Self> {
        let ruta = carpeta.join(format!("{ID}.lock"));
        let mut opciones = OpenOptions::new();
        opciones.write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW);
        // Si no se puede ni crear, es mejor abrir la app que no abrirla.
        let marca = opciones.open(ruta).or_else(|_| File::open("/dev/null")).ok()?;
        marca.try_lock().ok()?;
        let ruta = carpeta.join(format!("{ID}.sock"));
        let _ = std::fs::remove_file(&ruta);
        let recados = escuchar(&ruta).inspect_err(|e| archivos::anotar(&format!("copia única: {e}"))).ok();
        Some(Self { _marca: marca, recados, ruta })
    }

    pub fn oido(&self) -> Option<libc::pollfd> {
        self.recados.as_ref().map(|r| oido(r.as_raw_fd(), false))
    }

    pub fn recados(&self) -> Vec<Recado> {
        let mut texto = [0; 1024];
        let Some(recados) = &self.recados else { return Vec::new() };
        std::iter::from_fn(|| recados.recv(&mut texto).ok().map(|n| Recado::leer(&texto[..n])))
            .flatten()
            .collect()
    }

    /// Desde aquí, quien la llame sabe que va saliendo.
    pub fn callar(&mut self) {
        if self.recados.take().is_some() {
            let _ = std::fs::remove_file(&self.ruta);
        }
    }
}

impl Drop for Unica {
    fn drop(&mut self) {
        self.callar();
    }
}

fn escuchar(ruta: &Path) -> io::Result<UnixDatagram> {
    let recados = UnixDatagram::bind(ruta)?;
    recados.set_nonblocking(true)?;
    Ok(recados)
}

/// Falso si no hay nadie escuchando.
pub fn llamar(recado: &Recado) -> bool {
    llamar_en(&carpeta(), recado)
}

fn llamar_en(carpeta: &Path, recado: &Recado) -> bool {
    let ruta = carpeta.join(format!("{ID}.sock"));
    UnixDatagram::unbound().is_ok_and(|s| s.send_to(recado.como_texto().as_bytes(), ruta).is_ok())
}

/// Para reemplazar el programa o quitarlo: le pide salir a la copia abierta y espera a que termine.
pub fn cerrar_la_abierta() -> Option<Unica> {
    llamar(&Recado::Salir);
    let unica = Unica::esperar();
    if unica.is_none() {
        archivos::anotar("la app que estaba abierta no se cerró");
    }
    unica
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn carpeta_de_prueba(nombre: &str) -> PathBuf {
        let c = std::env::temp_dir().join(format!("sonus-unica-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&c);
        std::fs::create_dir_all(&c).unwrap();
        c
    }

    #[test]
    fn la_segunda_copia_llama_a_la_primera() {
        let c = carpeta_de_prueba("llama");
        let primera = Unica::tomar_en(&c).unwrap();
        assert!(Unica::tomar_en(&c).is_none(), "la marca ya está tomada");
        let recados = [Recado::Mostrar(None), Recado::Mostrar(Some("kwin-7".into())), Recado::Salir];
        assert!(recados.iter().all(|r| llamar_en(&c, r)));
        assert_eq!(primera.recados(), recados);
        assert_eq!(primera.recados(), []);
        drop(primera);
        assert!(!llamar_en(&c, &Recado::Mostrar(None)), "ya no escucha nadie");
        assert!(Unica::tomar_en(&c).is_some());
        std::fs::remove_dir_all(c).unwrap();
    }

    #[test]
    fn la_que_va_saliendo_no_recibe_mas_pero_sigue_siendo_la_unica() {
        let c = carpeta_de_prueba("sale");
        let mut primera = Unica::tomar_en(&c).unwrap();
        primera.callar();
        assert!(!llamar_en(&c, &Recado::Mostrar(None)));
        assert!(Unica::tomar_en(&c).is_none());
        std::fs::remove_dir_all(c).unwrap();
    }

    #[test]
    fn un_corte_de_luz_no_impide_volver_a_abrirla() {
        let c = carpeta_de_prueba("corte");
        let primera = Unica::tomar_en(&c).unwrap();
        // Se va sin limpiar: quedan los dos archivos, pero nadie tiene la marca.
        let Unica { _marca, recados, .. } = &primera;
        _marca.unlock().unwrap();
        assert!(recados.is_some());
        std::mem::forget(primera);
        let segunda = Unica::tomar_en(&c).unwrap();
        assert!(llamar_en(&c, &Recado::Salir));
        assert_eq!(segunda.recados(), [Recado::Salir]);
        std::fs::remove_dir_all(c).unwrap();
    }

    #[test]
    fn no_hace_caso_a_lo_que_no_entiende() {
        for malo in ["", "otra cosa", "salir ya", "mostrar\n", "mostrar a\0b", "MOSTRAR", "mostrar ñ"] {
            assert_eq!(Recado::leer(malo.as_bytes()), None, "{malo:?}");
        }
        assert_eq!(Recado::leer(&[0xFF, 0xFE]), None);
    }
}
