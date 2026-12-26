//! Lo que la app guarda en este equipo, todo dentro de una sola carpeta.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::nucleo::app::NOMBRE;

pub const AJUSTES: &str = "ajustes.json";
pub const SESION: &str = "sesion.bin";
pub const CACHE: &str = "cache";
pub const MOTOR: &str = "soloist";
const REGISTRO: &str = "registro.txt";
const REGISTRO_MAXIMO: u64 = 64 * 1024;

const CACHE_MAXIMO: u64 = 40 * 1024 * 1024;
const CACHE_DIAS: u64 = 30;

/// Carpeta de cuando la app se llamaba Chincol.
const ANTERIOR: &str = "Chincol";

/// `%LOCALAPPDATA%\Sonus`. No viaja con el perfil a otros equipos.
pub fn base() -> &'static Path {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        #[cfg(feature = "simulacion")]
        if let Some(r) = std::env::var_os("SONUS_DATOS") {
            return r.into();
        }
        elegir(&std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir))
    })
}

/// Quien ya usaba la app con su primer nombre sigue con la misma carpeta. No se muda porque el permiso del
/// firewall es para el motor en ese lugar, y Windows volvería a preguntar.
fn elegir(perfil: &Path) -> PathBuf {
    let anterior = perfil.join(ANTERIOR);
    if anterior.join(AJUSTES).is_file() { anterior } else { perfil.join(NOMBRE) }
}

pub fn ruta(nombre: &str) -> PathBuf {
    base().join(nombre)
}

/// Lee un archivo completo. Uno más grande que `tope` no es nuestro, o está dañado.
pub fn leer(ruta: &Path, tope: u64) -> Option<Vec<u8>> {
    let archivo = File::open(ruta).ok()?;
    let largo = archivo.metadata().ok()?.len();
    if largo > tope {
        return None;
    }
    let mut datos = Vec::with_capacity(largo as usize);
    archivo.take(tope).read_to_end(&mut datos).ok()?;
    Some(datos)
}

/// Escribe en otro archivo y después lo cambia de nombre: un corte de luz deja el anterior intacto.
pub fn guardar(ruta: &Path, datos: &[u8]) -> io::Result<()> {
    if let Some(carpeta) = ruta.parent() {
        fs::create_dir_all(carpeta)?;
    }
    let temporal = ruta.with_extension("nuevo");
    let mut archivo = File::create(&temporal)?;
    archivo.write_all(datos)?;
    archivo.sync_all()?;
    drop(archivo);
    fs::rename(&temporal, ruta)
}

/// Deja una línea en el registro. Nunca lleva permisos, claves ni lo que se escucha.
pub fn anotar(texto: &str) {
    let ruta = ruta(REGISTRO);
    let lleno = fs::metadata(&ruta).is_ok_and(|m| m.len() > REGISTRO_MAXIMO);
    let segundos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = fs::create_dir_all(base());
    if let Ok(mut f) = OpenOptions::new().create(true).write(true).append(!lleno).truncate(lleno).open(ruta) {
        let _ = writeln!(f, "{} {texto}", fecha(segundos));
    }
}

/// Fecha y hora en UTC, sin depender de la configuración regional.
fn fecha(segundos: u64) -> String {
    let dias = (segundos / 86_400) as i64;
    // Días desde 1970 a fecha civil (algoritmo de Howard Hinnant).
    let z = dias + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dia = doy - (153 * mp + 2) / 5 + 1;
    let mes = if mp < 10 { mp + 3 } else { mp - 9 };
    let ano = yoe + era * 400 + i64::from(mes <= 2);
    let s = segundos % 86_400;
    format!("{ano:04}-{mes:02}-{dia:02} {:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// Borra todo lo que identifica a la persona. El motor instalado se conserva, sin su clave. Falso si
/// algo no se pudo borrar.
pub fn borrar_datos() -> bool {
    let motor = |nombre| ruta(MOTOR).join(nombre);
    let todo =
        [ruta(SESION), ruta(REGISTRO), ruta(CACHE), motor("datos"), motor("cache"), motor("motor.log")];
    borrar(&todo, Duration::from_secs(2))
}

/// Borra la carpeta completa, con el motor y los ajustes. Solo al desinstalar.
pub fn borrar_todo() -> bool {
    borrar(&[base().to_path_buf()], Duration::from_secs(5))
}

/// Insiste un momento, porque el antivirus suele tener abierto lo recién escrito.
pub fn borrar(rutas: &[PathBuf], plazo: Duration) -> bool {
    let limite = Instant::now() + plazo;
    loop {
        let quedan = rutas.iter().filter(|r| {
            let _ = if r.is_dir() { fs::remove_dir_all(r) } else { fs::remove_file(r) };
            r.exists()
        });
        if quedan.count() == 0 {
            return true;
        }
        if Instant::now() >= limite {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Borra las carátulas viejas y, si aún sobran, las que llevan más tiempo sin usarse.
pub fn ordenar_cache() {
    let Ok(lista) = fs::read_dir(ruta(CACHE)) else { return };
    let ahora = SystemTime::now();
    let mut archivos: Vec<(Duration, u64, PathBuf)> = Vec::new();
    for a in lista.flatten() {
        let Ok(m) = a.metadata() else { continue };
        let edad = m.modified().ok().and_then(|t| ahora.duration_since(t).ok()).unwrap_or_default();
        archivos.push((edad, m.len(), a.path()));
    }
    archivos.sort();
    let mut suma = 0;
    for (edad, largo, ruta) in archivos {
        suma += largo;
        if (suma > CACHE_MAXIMO || edad.as_secs() > CACHE_DIAS * 86_400)
            && ruta.extension().is_some_and(|e| e == "jpg" || e == "nuevo")
        {
            let _ = fs::remove_file(ruta);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn fechas_conocidas() {
        assert_eq!(fecha(0), "1970-01-01 00:00:00Z");
        assert_eq!(fecha(951_782_400), "2000-02-29 00:00:00Z");
        assert_eq!(fecha(1_798_276_305), "2026-12-26 09:11:45Z");
    }

    #[test]
    fn quien_viene_de_chincol_conserva_su_carpeta() {
        let perfil = std::env::temp_dir().join(format!("sonus-perfil-{}", std::process::id()));
        assert_eq!(elegir(&perfil), perfil.join("Sonus"));
        fs::create_dir_all(perfil.join("Chincol")).unwrap();
        assert_eq!(elegir(&perfil), perfil.join("Sonus"), "una carpeta vacía no guarda nada");
        guardar(&perfil.join("Chincol").join(AJUSTES), b"{}").unwrap();
        assert_eq!(elegir(&perfil), perfil.join("Chincol"));
        fs::remove_dir_all(perfil).unwrap();
    }

    #[test]
    fn guarda_y_lee_sin_dejar_restos() {
        let carpeta = std::env::temp_dir().join(format!("sonus-prueba-{}", std::process::id()));
        let ruta = carpeta.join("a.json");
        guardar(&ruta, b"uno").unwrap();
        guardar(&ruta, b"dos").unwrap();
        assert_eq!(leer(&ruta, 100).unwrap(), b"dos");
        assert_eq!(leer(&ruta, 2), None, "más grande de lo esperado");
        assert_eq!(fs::read_dir(&carpeta).unwrap().count(), 1);
        fs::remove_dir_all(carpeta).unwrap();
    }

    #[test]
    fn borra_carpetas_y_archivos_y_avisa_si_no_puede() {
        use std::os::windows::fs::OpenOptionsExt;
        let base = std::env::temp_dir().join(format!("sonus-borrar-{}", std::process::id()));
        let (carpeta, suelto) = (base.join("datos"), base.join("sesion.bin"));
        let secreto = carpeta.join("credentials").join("api_key");
        guardar(&secreto, b"x").unwrap();
        guardar(&suelto, b"x").unwrap();
        let todo = [carpeta.clone(), suelto, base.join("no-existe")];
        let tomado = OpenOptions::new().read(true).share_mode(0).open(&secreto).unwrap();
        assert!(!borrar(&todo, Duration::ZERO), "otro programa lo tiene abierto");
        let soltar = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            drop(tomado);
        });
        assert!(borrar(&todo, Duration::from_secs(5)), "insiste hasta que lo sueltan");
        soltar.join().unwrap();
        assert_eq!(fs::read_dir(&base).unwrap().count(), 0);
        fs::remove_dir_all(base).unwrap();
    }
}
