//! Lo que la app guarda en este equipo, todo dentro de una sola carpeta. En Linux, lo que se puede volver a
//! descargar va aparte, en la de las cachés.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

pub const AJUSTES: &str = "ajustes.json";
pub const SESION: &str = "sesion.bin";
pub const CACHE: &str = "cache";
pub const MOTOR: &str = "soloist";
const REGISTRO: &str = "registro.txt";
const REGISTRO_MAXIMO: u64 = 64 * 1024;

const CACHE_MAXIMO: u64 = 40 * 1024 * 1024;
const CACHE_DIAS: u64 = 30;

/// Carpeta de cuando la app se llamaba Chincol, que solo existió en Windows.
#[cfg(any(windows, test))]
const ANTERIOR: &str = "Chincol";

/// `%LOCALAPPDATA%\Sonus` en Windows, que no viaja con el perfil a otros equipos, y `~/.local/share/sonus` en
/// Linux.
pub fn base() -> &'static Path {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        #[cfg(feature = "simulacion")]
        if let Some(r) = std::env::var_os("SONUS_DATOS") {
            return r.into();
        }
        #[cfg(windows)]
        return elegir(
            &std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir),
        );
        #[cfg(target_os = "linux")]
        super::sistema::carpeta_propia("XDG_DATA_HOME", ".local/share")
    })
}

/// Quien ya usaba la app con su primer nombre sigue con la misma carpeta. No se muda porque el permiso del
/// firewall es para el motor en ese lugar, y Windows volvería a preguntar.
#[cfg(any(windows, test))]
fn elegir(perfil: &Path) -> PathBuf {
    let anterior = perfil.join(ANTERIOR);
    if anterior.join(AJUSTES).is_file() { anterior } else { perfil.join(crate::nucleo::app::NOMBRE) }
}

pub fn ruta(nombre: &str) -> PathBuf {
    #[cfg(target_os = "linux")]
    if nombre == CACHE && std::env::var_os("SONUS_DATOS").is_none_or(|_| !cfg!(feature = "simulacion")) {
        return super::sistema::carpeta_propia("XDG_CACHE_HOME", ".cache");
    }
    base().join(nombre)
}

/// En Linux la carpeta personal suele estar a la vista de las demás cuentas del equipo, así que lo de la app se
/// crea solo para esta. En Windows ya es así.
pub fn crear_carpeta(ruta: &Path) -> io::Result<()> {
    let mut carpeta = fs::DirBuilder::new();
    #[cfg(target_os = "linux")]
    std::os::unix::fs::DirBuilderExt::mode(&mut carpeta, 0o700);
    carpeta.recursive(true).create(ruta)
}

fn crear(ruta: &Path) -> io::Result<File> {
    let mut opciones = OpenOptions::new();
    #[cfg(target_os = "linux")]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opciones, 0o600);
    opciones.write(true).create(true).truncate(true).open(ruta)
}

/// Deja listas las carpetas de la app, y cerradas para las demás cuentas aunque ya existieran.
#[cfg(target_os = "linux")]
pub fn preparar() {
    use std::os::unix::fs::PermissionsExt;
    for carpeta in [base().to_path_buf(), ruta(CACHE)] {
        let _ = crear_carpeta(&carpeta);
        let _ = fs::set_permissions(&carpeta, fs::Permissions::from_mode(0o700));
    }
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
        crear_carpeta(carpeta)?;
    }
    let temporal = ruta.with_extension("nuevo");
    let mut archivo = crear(&temporal)?;
    archivo.write_all(datos)?;
    archivo.sync_all()?;
    drop(archivo);
    fs::rename(&temporal, ruta)
}

/// Verdadero si las dos rutas llevan al mismo archivo.
pub fn misma(a: &Path, b: &Path) -> bool {
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Deja una línea en el registro. Nunca lleva permisos, claves ni lo que se escucha.
pub fn anotar(texto: &str) {
    let ruta = ruta(REGISTRO);
    let lleno = fs::metadata(&ruta).is_ok_and(|m| m.len() > REGISTRO_MAXIMO);
    let segundos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = crear_carpeta(base());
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

/// La carpeta con el otro nombre de la app, que pudo quedar de antes con un permiso y una clave. Este arranque no
/// la usa, pero un borrado también la incluye.
#[cfg(windows)]
fn la_otra() -> Option<PathBuf> {
    // En las pruebas los datos están en `SONUS_DATOS`, y lo que haya en el perfil de verdad no se toca.
    #[cfg(feature = "simulacion")]
    if std::env::var_os("SONUS_DATOS").is_some() {
        return None;
    }
    Some(otra(base()))
}

/// En Linux la app siempre tuvo el mismo nombre.
#[cfg(target_os = "linux")]
fn la_otra() -> Option<PathBuf> {
    None
}

#[cfg(any(windows, test))]
fn otra(elegida: &Path) -> PathBuf {
    elegida.with_file_name(if elegida.ends_with(ANTERIOR) { crate::nucleo::app::NOMBRE } else { ANTERIOR })
}

/// Borra todo lo que identifica a la persona. El motor instalado se conserva, sin su clave. Devuelve las
/// carpetas donde quedó algo.
pub fn borrar_datos() -> Vec<PathBuf> {
    borrar_con_cache(&personales(base()), Duration::from_secs(2))
}

/// Borra la carpeta completa, con el motor y los ajustes. Solo al desinstalar. Devuelve las que quedaron.
pub fn borrar_todo() -> Vec<PathBuf> {
    borrar_con_cache(&[base().to_path_buf()], Duration::from_secs(5))
}

fn borrar_con_cache(rutas: &[PathBuf], plazo: Duration) -> Vec<PathBuf> {
    let quedan = vaciar(base(), rutas, la_otra().as_deref(), plazo);
    #[cfg(target_os = "linux")]
    let quedan = {
        super::cripto::olvidar();
        let cache = ruta(CACHE);
        [quedan, vaciar(&cache, std::slice::from_ref(&cache), None, plazo)].concat()
    };
    quedan
}

fn personales(carpeta: &Path) -> Vec<PathBuf> {
    let motor = carpeta.join(MOTOR);
    let sesion = carpeta.join(SESION);
    vec![
        sesion.with_extension("nuevo"),
        sesion,
        carpeta.join(REGISTRO),
        carpeta.join(CACHE),
        motor.join("datos"),
        motor.join("cache"),
        motor.join("motor.log"),
    ]
}

/// Borra `rutas`, que son de la carpeta `elegida`, y todo lo de la app en la `otra`. De esa se quita solo lo que
/// lleva nuestros nombres, por si otro programa usa una carpeta llamada igual.
fn vaciar(elegida: &Path, rutas: &[PathBuf], otra: Option<&Path>, plazo: Duration) -> Vec<PathBuf> {
    let ajenas = otra.map_or(vec![], |o| {
        let mut r = personales(o);
        r.extend([o.join(MOTOR), o.join(AJUSTES).with_extension("nuevo"), o.join(AJUSTES)]);
        r
    });
    borrar(&[rutas, &ajenas].concat(), plazo);
    let mut quedan = Vec::new();
    if rutas.iter().any(|r| r.exists()) {
        quedan.push(elegida.to_path_buf());
    }
    if let Some(otra) = otra {
        // Falla si queda algo dentro, que es lo que se quiere.
        let _ = fs::remove_dir(otra);
        if ajenas.iter().any(|r| r.exists()) {
            quedan.push(otra.to_path_buf());
        }
    }
    quedan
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

    #[cfg(target_os = "linux")]
    #[test]
    fn lo_guardado_es_solo_para_esta_cuenta() {
        use std::os::unix::fs::PermissionsExt;
        let carpeta = std::env::temp_dir().join(format!("sonus-privado-{}", std::process::id()));
        let ruta = carpeta.join("dentro").join(SESION);
        guardar(&ruta, b"x").unwrap();
        let modo = |r: &Path| fs::metadata(r).unwrap().permissions().mode() & 0o777;
        assert_eq!((modo(&ruta), modo(ruta.parent().unwrap()), modo(&carpeta)), (0o600, 0o700, 0o700));
        fs::remove_dir_all(carpeta).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn borra_carpetas_y_archivos_y_avisa_si_no_puede() {
        let base = std::env::temp_dir().join(format!("sonus-borrar-{}", std::process::id()));
        let (carpeta, suelto) = (base.join("datos"), base.join("sesion.bin"));
        guardar(&carpeta.join("credentials").join("api_key"), b"x").unwrap();
        guardar(&suelto, b"x").unwrap();
        // De ahí no se puede borrar nada, ni siendo administrador.
        let intocable = PathBuf::from("/proc/version");
        let mut todo = vec![carpeta, suelto, intocable, base.join("no-existe")];
        assert!(!borrar(&todo, Duration::ZERO));
        assert_eq!(fs::read_dir(&base).unwrap().count(), 0, "lo demás sí se borró");
        todo.remove(2);
        assert!(borrar(&todo, Duration::ZERO));
        fs::remove_dir_all(base).unwrap();
    }

    #[cfg(windows)]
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

    /// Lo que deja la app en una carpeta después de usarla.
    fn usar(carpeta: &Path) {
        for r in [
            AJUSTES,
            SESION,
            "sesion.nuevo",
            REGISTRO,
            "cache/listas.json",
            "soloist/actual/soloist.exe",
            "soloist/datos/credentials/api_key",
            "soloist/cache/x",
            "soloist/motor.log",
        ] {
            guardar(&carpeta.join(r), b"x").unwrap();
        }
    }

    fn hay(carpeta: &Path) -> Vec<String> {
        let Ok(lista) = fs::read_dir(carpeta) else { return vec![] };
        let mut v: Vec<_> = lista.map(|a| a.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    #[test]
    fn borrar_alcanza_a_la_carpeta_del_otro_nombre() {
        let perfil = std::env::temp_dir().join(format!("sonus-dos-{}", std::process::id()));
        for (elegida, resto) in [("Sonus", "Chincol"), ("Chincol", "Sonus")] {
            let (elegida, resto) = (perfil.join(elegida), perfil.join(resto));
            assert_eq!(otra(&elegida), resto);

            // Al desconectar quedan los ajustes y el motor de la que se usa; de la otra, nada.
            usar(&elegida);
            usar(&resto);
            let datos = || vaciar(&elegida, &personales(&elegida), Some(&resto), Duration::ZERO);
            assert!(datos().is_empty());
            assert_eq!(hay(&elegida), [AJUSTES, MOTOR]);
            assert_eq!(hay(&elegida.join(MOTOR)), ["actual"]);
            assert!(!resto.exists());
            assert!(datos().is_empty(), "sin la otra carpeta también está bien");

            // Al desinstalar no queda ninguna.
            usar(&resto);
            let todo = std::slice::from_ref(&elegida);
            assert!(vaciar(&elegida, todo, Some(&resto), Duration::ZERO).is_empty());
            assert!(!elegida.exists() && !resto.exists());
        }
        fs::remove_dir_all(perfil).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn de_la_otra_carpeta_solo_se_borra_lo_nuestro_y_se_avisa_si_no_se_puede() {
        use std::os::windows::fs::OpenOptionsExt;
        let perfil = std::env::temp_dir().join(format!("sonus-ajeno-{}", std::process::id()));
        let (elegida, resto) = (perfil.join("Chincol"), perfil.join("Sonus"));
        usar(&elegida);
        usar(&resto);
        guardar(&resto.join("de-otro-programa.txt"), b"x").unwrap();
        let datos = || vaciar(&elegida, &personales(&elegida), Some(&resto), Duration::ZERO);

        let tomado = OpenOptions::new().read(true).share_mode(0).open(resto.join(SESION)).unwrap();
        assert_eq!(datos(), std::slice::from_ref(&resto), "dice cuál carpeta quedó con algo");
        drop(tomado);
        assert!(datos().is_empty());
        assert_eq!(hay(&resto), ["de-otro-programa.txt"]);
        fs::remove_dir_all(perfil).unwrap();
    }
}
