//! Piezas sueltas de Linux: carpetas, reloj, navegador e inicio con la sesión.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use super::proceso;
use crate::nucleo::reproduccion::Reloj;

/// Con este nombre conoce el escritorio a la app: el de su ficha, su icono y su ventana.
pub const ID: &str = "sonus";

/// Una de las carpetas personales que define el estándar XDG. Una ruta relativa no vale.
pub fn carpeta_xdg(variable: &str, en_casa: &str) -> PathBuf {
    let elegida = std::env::var_os(variable).map(PathBuf::from).filter(|r| r.is_absolute());
    elegida.unwrap_or_else(|| casa().join(en_casa))
}

pub fn casa() -> PathBuf {
    std::env::home_dir().filter(|c| c.is_absolute()).unwrap_or_else(std::env::temp_dir)
}

pub fn carpeta_propia(variable: &str, en_casa: &str) -> PathBuf {
    carpeta_xdg(variable, en_casa).join(ID)
}

pub fn reloj() -> Reloj {
    let epoca = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    // Este reloj sigue avanzando mientras el equipo está suspendido.
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) };
    Reloj { mono: t.tv_sec as u64 * 1000 + t.tv_nsec as u64 / 1_000_000, epoca }
}

/// Lo que el escritorio entrega para que otro programa pueda pasar adelante. Sirve una vez.
static PERMISO: Mutex<Option<String>> = Mutex::new(None);

/// Deja el permiso para la próxima página que se abra.
pub fn dejar_pasar_al_navegador(permiso: Option<String>) {
    *PERMISO.lock().unwrap() = permiso;
}

/// Abre una página en el navegador.
pub fn navegar(url: &str) {
    if !es_segura(url) {
        return;
    }
    let mut c = Command::new("xdg-open");
    c.arg(url).current_dir(casa());
    let permiso = PERMISO.lock().unwrap().take();
    // La primera es la de Wayland y la otra la de X11. Todos los escritorios ponen las dos.
    for variable in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        match &permiso {
            Some(p) => c.env(variable, p),
            None => c.env_remove(variable),
        };
    }
    if let Err(e) = proceso::soltar(&mut c) {
        super::archivos::anotar(&format!("no se pudo abrir el navegador: {e}"));
    }
}

/// Las direcciones se arman en la app, pero esta es la última puerta antes de otro programa.
fn es_segura(url: &str) -> bool {
    url.starts_with("https://")
        && url.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\'' | b'\\'))
}

/// Lo que entregó quien abrió la app para que su ventana salga adelante. No lo heredan los demás programas.
pub fn permiso_de_inicio() -> Option<String> {
    let mut permiso = None;
    for variable in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        permiso = permiso.or(std::env::var(variable).ok().filter(|p| !p.is_empty()));
        // Todavía no hay otros hilos que puedan estar leyendo las variables.
        unsafe { std::env::remove_var(variable) };
    }
    permiso
}

// ---- Fichas de escritorio ------------------------------------------------------------------------

/// Escribe una ruta como la pide `Exec` en una ficha de escritorio: entre comillas y con sus escapes.
pub fn para_exec(ruta: &Path) -> String {
    let mut salida = String::from("\"");
    for c in ruta.to_string_lossy().chars() {
        match c {
            // Dentro de las comillas llevan una barra, y como además es un texto de la ficha, la barra va doble.
            '"' | '`' | '$' => salida.push_str("\\\\"),
            '\\' => salida.push_str("\\\\\\"),
            // El signo de porcentaje anuncia un campo.
            '%' => salida.push('%'),
            _ => {}
        }
        salida.push(c);
    }
    salida.push('"');
    salida
}

pub fn ficha_de_inicio() -> PathBuf {
    carpeta_xdg("XDG_CONFIG_HOME", ".config").join("autostart").join(format!("{ID}.desktop"))
}

fn texto_de_inicio(programa: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Sonus\nExec={} --bandeja\nIcon={ID}\nX-GNOME-Autostart-enabled=true\n",
        para_exec(programa)
    )
}

/// Verdadero solo si lo que se inicia es esta misma copia del programa y nadie lo apagó desde los ajustes del
/// escritorio, que anotan `Hidden=true`.
fn esta_encendida(ficha: &str, programa: &Path) -> bool {
    let exec = format!("Exec={} --bandeja", para_exec(programa));
    let apagada = ["Hidden=true", "X-GNOME-Autostart-enabled=false"];
    let mut lineas = ficha.lines().map(str::trim);
    ficha.lines().any(|l| l.trim() == exec) && !lineas.any(|l| apagada.contains(&l))
}

pub fn inicia_con_la_sesion() -> bool {
    let (Ok(ficha), Ok(programa)) = (fs::read_to_string(ficha_de_inicio()), std::env::current_exe()) else {
        return false;
    };
    esta_encendida(&ficha, &programa)
}

pub fn iniciar_con_la_sesion(si: bool) {
    let hecho = match std::env::current_exe() {
        Ok(programa) if si => escribir_inicio(&programa),
        _ => fs::remove_file(ficha_de_inicio()),
    };
    if let Err(e) = hecho
        && e.kind() != io::ErrorKind::NotFound
    {
        super::archivos::anotar(&format!("inicio con la sesión: {e}"));
    }
}

fn escribir_inicio(programa: &Path) -> io::Result<()> {
    let ficha = ficha_de_inicio();
    fs::create_dir_all(ficha.parent().unwrap_or(&ficha))?;
    fs::write(ficha, texto_de_inicio(programa))
}

/// Si la app partía con la sesión desde otra carpeta, ahora parte la instalada.
pub fn mudar_inicio(instalada: &Path) {
    if let Ok(ficha) = fs::read_to_string(ficha_de_inicio())
        && !ficha.lines().any(|l| l.trim() == "Hidden=true")
    {
        let _ = escribir_inicio(instalada);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_abre_paginas_cifradas_y_bien_escritas() {
        assert!(es_segura("https://accounts.spotify.com/authorize?client_id=a&scope=b%20c"));
        for mala in [
            "http://a.b",
            "file:///etc/passwd",
            "https://a.b/c d",
            "https://a.b/\"x",
            "https://a.b/ñ",
            "-x",
            "",
        ] {
            assert!(!es_segura(mala), "{mala}");
        }
    }

    #[test]
    fn el_reloj_avanza() {
        let a = reloj();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let b = reloj();
        assert!((25..2000).contains(&(b.mono - a.mono)), "{} {}", a.mono, b.mono);
        assert!(b.epoca > 1_700_000_000_000);
    }

    #[test]
    fn las_rutas_raras_llegan_enteras_a_la_ficha() {
        assert_eq!(para_exec(Path::new("/home/a/.local/bin/sonus")), "\"/home/a/.local/bin/sonus\"");
        assert_eq!(para_exec(Path::new("/home/Ana María/100%/s")), "\"/home/Ana María/100%%/s\"");
        assert_eq!(para_exec(Path::new("/a$b\"c`d")), r#""/a\\$b\\"c\\`d""#);
        assert_eq!(para_exec(Path::new("/a\\b")), r#""/a\\\\b""#);
    }

    #[test]
    fn reconoce_su_propia_ficha() {
        let yo = Path::new("/home/a/.local/bin/sonus");
        let ficha = texto_de_inicio(yo);
        assert!(esta_encendida(&ficha, yo));
        assert!(!esta_encendida(&ficha, Path::new("/otra/sonus")));
        assert!(!esta_encendida(&format!("{ficha}Hidden=true\n"), yo), "la apagaron desde los ajustes");
        assert!(!esta_encendida("", yo));
    }
}
