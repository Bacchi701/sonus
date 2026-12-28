//! Descarga e instala Soloist desde los servidores de Spotify.
//!
//! Corre en un proceso aparte (`Sonus.exe --instalar-motor`) que le cuenta a la app cómo va por su
//! salida estándar. Lo que se descarga lo abre y lo revisa `paquete`, que cambia con el sistema.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

use super::archivos;
use super::http::{self, Http, Peticion};
use super::motor::carpeta;
use super::paquete;
use super::proceso::{Orden, SIN_CONSOLA, Trabajo, lanzar};
use crate::nucleo::app::AvisoMotor;

pub const ARGUMENTO: &str = "--instalar-motor";
const TOPE: usize = 120 * 1024 * 1024;

/// Por qué no se pudo instalar.
#[derive(Debug, PartialEq)]
pub enum Tropiezo {
    Motivo(String),
    /// Al sistema le falta una biblioteca, que se instala con esta orden.
    #[cfg_attr(windows, expect(dead_code, reason = "allí no puede faltar nada"))]
    Falta(String),
}

impl From<String> for Tropiezo {
    fn from(motivo: String) -> Self {
        Self::Motivo(motivo)
    }
}

/// Entiende una línea del proceso que instala.
pub fn leer_linea(linea: &str) -> Option<AvisoMotor> {
    let (que, resto) = linea.trim_end().split_once(' ')?;
    match que {
        "avance" => {
            let (hecho, total) = resto.split_once(' ')?;
            Some(AvisoMotor::Avance { hecho: hecho.parse().ok()?, total: total.parse().ok()? })
        }
        "listo" => Some(AvisoMotor::Instalado { fecha: resto.parse().ok()? }),
        "falta" => Some(AvisoMotor::FaltaBiblioteca(resto.into())),
        "fallo" => Some(AvisoMotor::Fallo(resto.into())),
        _ => None,
    }
}

/// Lo que hace el proceso aparte.
pub fn correr() {
    let contar = |linea: String| {
        let mut salida = io::stdout();
        let _ = writeln!(salida, "{linea}").and_then(|()| salida.flush());
    };
    match instalar(&mut |hecho, total| contar(format!("avance {hecho} {total}"))) {
        Ok(fecha) => contar(format!("listo {fecha}")),
        Err(tropiezo) => {
            let (que, texto) = match &tropiezo {
                Tropiezo::Motivo(texto) => ("fallo", texto),
                Tropiezo::Falta(orden) => ("falta", orden),
            };
            archivos::anotar(&format!("instalación: {que}: {texto}"));
            contar(format!("{que} {texto}"));
        }
    }
}

fn instalar(avance: &mut dyn FnMut(u32, u32)) -> Result<i64, Tropiezo> {
    let nuevo = carpeta("nuevo");
    let _ = fs::remove_dir_all(&nuevo);
    fs::create_dir_all(&nuevo).map_err(|e| format!("No se pudo crear la carpeta del motor: {e}."))?;
    let resultado = preparar(&nuevo, avance);
    if resultado.is_err() {
        let _ = fs::remove_dir_all(&nuevo);
    }
    resultado
}

fn preparar(nuevo: &Path, avance: &mut dyn FnMut(u32, u32)) -> Result<i64, Tropiezo> {
    let bajado = nuevo.join(paquete::ARCHIVO);
    descargar(&bajado, avance)?;
    paquete::abrir(&bajado, nuevo)?;
    let exe = nuevo.join(paquete::PROGRAMA);
    let fecha = fecha_de_version(&exe)?;
    cambiar(nuevo, &carpeta("actual"))?;
    Ok(fecha)
}

fn descargar(destino: &Path, avance: &mut dyn FnMut(u32, u32)) -> Result<(), String> {
    let sin_red = |e: http::Falla| {
        archivos::anotar(&format!("descarga: {e}"));
        "No se pudo descargar el motor de Spotify. Revisa tu conexión y vuelve a intentarlo.".to_string()
    };
    let mut archivo = File::create(destino).map_err(|e| format!("No se pudo guardar la descarga: {e}."))?;
    let peticion = Peticion {
        metodo: "GET",
        servidor: http::DESCARGA_MOTOR,
        ruta: paquete::RUTA,
        cabeceras: "",
        cuerpo: b"",
        tope: TOPE,
    };
    let mut disco = Ok(());
    let (mut hecho, mut contado) = (0_u32, 0);
    let (estado, _) = Http::nuevo()
        .and_then(|mut h| {
            h.recibir(&peticion, &mut |trozo, total| {
                disco = archivo.write_all(trozo);
                hecho += trozo.len() as u32;
                let total = total.unwrap_or(0);
                let parte = (hecho as u64 * 100).checked_div(total as u64).unwrap_or(0);
                if parte != contado {
                    contado = parte;
                    avance(hecho, total);
                }
                disco.is_ok()
            })
        })
        .map_err(sin_red)?;
    disco.map_err(|e| format!("No se pudo guardar la descarga: {e}."))?;
    if estado != 200 {
        return Err(format!("Spotify no entregó el motor (error {estado}). Inténtalo más tarde."));
    }
    archivo.sync_all().map_err(|e| format!("No se pudo guardar la descarga: {e}."))
}

/// Le pregunta al programa de qué día es. De paso confirma que este equipo puede abrirlo.
fn fecha_de_version(exe: &Path) -> Result<i64, Tropiezo> {
    let leer = || -> io::Result<String> {
        let trabajo = Trabajo::nuevo()?;
        let mut p = lanzar(Orden {
            exe,
            argumentos: &["--version"],
            carpeta: exe.parent().unwrap_or(exe),
            trabajo: &trabajo,
            con_entrada: false,
            con_salida: true,
            registro: None,
            banderas: SIN_CONSOLA,
        })?;
        let salida = p.salida.take();
        if p.esperar(20_000).is_none() {
            trabajo.terminar();
        }
        let mut texto = Vec::new();
        if let Some(s) = salida {
            s.take(64 * 1024).read_to_end(&mut texto)?;
        }
        Ok(String::from_utf8_lossy(&texto).into_owned())
    };
    let texto = leer().map_err(|e| {
        paquete::explicar(&e.to_string())
            .unwrap_or_else(|| format!("El motor no se pudo abrir en este equipo: {e}.").into())
    })?;
    fecha_en(&texto).ok_or_else(|| {
        archivos::anotar(&format!("versión: {}", texto.lines().next().unwrap_or_default()));
        paquete::explicar(&texto)
            .unwrap_or_else(|| "El motor no se pudo abrir en este equipo.".to_string().into())
    })
}

/// `soloist 2.1.1.16 build 1798221707 (20261225) (...)`
fn fecha_en(version: &str) -> Option<i64> {
    let fecha = version.split_once(" build ")?.1.split_whitespace().next()?.parse().ok()?;
    (fecha > 1_600_000_000).then_some(fecha)
}

/// Deja la versión nueva en el lugar de la anterior. Si algo falla, vuelve la que había.
fn cambiar(nuevo: &Path, actual: &Path) -> Result<(), String> {
    let vieja = actual.with_file_name("anterior");
    let _ = fs::remove_dir_all(&vieja);
    if actual.exists() {
        mover(actual, &vieja).map_err(|e| {
            archivos::anotar(&format!("cambiar: {e}"));
            "La versión anterior del motor está en uso. Cierra Sonus, ábrelo de nuevo y vuelve a intentarlo."
                .to_string()
        })?;
    }
    if let Err(e) = mover(nuevo, actual) {
        let _ = mover(&vieja, actual);
        return Err(format!("No se pudo instalar el motor: {e}."));
    }
    let _ = fs::remove_dir_all(&vieja);
    Ok(())
}

/// El antivirus suele retener un momento los archivos recién escritos.
fn mover(de: &Path, a: &Path) -> io::Result<()> {
    let mut intentos = 0;
    loop {
        match fs::rename(de, a) {
            Err(e) if intentos == 25 => return Err(e),
            Err(_) => intentos += 1,
            Ok(()) => return Ok(()),
        }
        thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn entiende_al_proceso_que_instala() {
        assert_eq!(leer_linea("avance 5 10"), Some(AvisoMotor::Avance { hecho: 5, total: 10 }));
        assert_eq!(leer_linea("listo 1798221707\r"), Some(AvisoMotor::Instalado { fecha: 1_798_221_707 }));
        assert_eq!(leer_linea("fallo Sin espacio."), Some(AvisoMotor::Fallo("Sin espacio.".into())));
        assert_eq!(leer_linea("falta sudo algo"), Some(AvisoMotor::FaltaBiblioteca("sudo algo".into())));
        for mala in ["", "avance", "avance x y", "listo", "listo hoy", "otra cosa"] {
            assert_eq!(leer_linea(mala), None, "{mala}");
        }
    }

    #[test]
    fn lee_la_fecha_de_la_version() {
        let real = "soloist 2.1.1.16 build 1798221707 (20261225) (gf827bc67b2) (windows/x86_64)\r\n";
        assert_eq!(fecha_en(real), Some(1_798_221_707));
        assert_eq!(fecha_en("soloist 2 build hoy"), None);
        assert_eq!(fecha_en(""), None);
    }

    #[test]
    fn cambiar_reemplaza_la_carpeta() {
        let base = std::env::temp_dir().join(format!("sonus-cambio-{}", std::process::id()));
        let (nuevo, actual) = (base.join("nuevo"), base.join("actual"));
        for (carpeta, texto) in [(&nuevo, "b"), (&actual, "a")] {
            fs::create_dir_all(carpeta).unwrap();
            fs::write(carpeta.join("x"), texto).unwrap();
        }
        cambiar(&nuevo, &actual).unwrap();
        assert_eq!(fs::read_to_string(actual.join("x")).unwrap(), "b");
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
        fs::remove_dir_all(base).unwrap();
    }
}
