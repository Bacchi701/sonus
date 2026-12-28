//! Lo que el escritorio ya sabe de los gustos de la persona: su tipografía y si prefiere lo oscuro.

use std::fs;
use std::path::{Path, PathBuf};

use super::fuentes;
use super::sistema::carpeta_xdg;
use crate::nucleo::geometria::Color;
use crate::nucleo::tema::Tema;
use crate::plataforma::archivos;

/// Verdadero en Plasma, que guarda sus ajustes en archivos propios.
pub fn es_kde() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|e| nombra_a_kde(&e))
}

fn nombra_a_kde(escritorio: &str) -> bool {
    escritorio.split(':').any(|e| e == "KDE")
}

/// Familias en que se escribe, de la preferida a la de respaldo, como las pide fontconfig.
pub fn familias() -> String {
    if !es_kde() {
        return "system-ui,sans-serif".into();
    }
    // Si nadie la cambió no está escrita en ninguna parte: la de Plasma es Noto Sans.
    let elegida = kdeglobals().iter().find_map(|t| familia_de(t));
    format!("{},sans-serif", fuentes::escapar(elegida.as_deref().unwrap_or("Noto Sans")))
}

fn familia_de(kdeglobals: &str) -> Option<String> {
    let familia = valor(kdeglobals, "General", "font")?.split(',').next()?.trim_matches(['"', ' ']);
    (!familia.is_empty()).then(|| familia.into())
}

/// Si las ventanas del escritorio son oscuras, según sus archivos. Es la primera respuesta, porque está a mano:
/// la buena llega después por el portal.
pub fn oscuro() -> Option<bool> {
    if es_kde() {
        return kdeglobals().iter().find_map(|t| oscuro_en_kde(t));
    }
    ["gtk-4.0", "gtk-3.0"].iter().find_map(|v| {
        let ajustes = carpeta_xdg("XDG_CONFIG_HOME", ".config").join(v).join("settings.ini");
        oscuro_en_gtk(&fs::read_to_string(ajustes).ok()?)
    })
}

fn oscuro_en_kde(kdeglobals: &str) -> Option<bool> {
    if let Some(fondo) = valor(kdeglobals, "Colors:Window", "BackgroundNormal") {
        return es_oscuro(fondo);
    }
    valor(kdeglobals, "General", "ColorScheme").map(|e| e.to_lowercase().contains("dark"))
}

fn oscuro_en_gtk(ajustes: &str) -> Option<bool> {
    if let Some(v) = valor(ajustes, "Settings", "gtk-application-prefer-dark-theme") {
        return Some(matches!(v, "1" | "true"));
    }
    let tema = valor(ajustes, "Settings", "gtk-theme-name")?;
    tema.to_lowercase().contains("dark").then_some(true)
}

/// Deja en un archivo los colores de la barra de título, que es como Plasma los recibe, y dice cuál es. Los demás
/// escritorios no los piden.
pub fn paleta(tema: &Tema) -> Option<String> {
    es_kde().then(|| guardar_paleta(archivos::base(), tema)).flatten()
}

fn guardar_paleta(carpeta: &Path, tema: &Tema) -> Option<String> {
    let ruta = carpeta.join(if tema.oscuro { "oscuro.colors" } else { "claro.colors" });
    let colores = colores(tema);
    if !fs::read(&ruta).is_ok_and(|c| c == colores.as_bytes()) {
        archivos::guardar(&ruta, colores.as_bytes()).ok()?;
    }
    ruta.into_os_string().into_string().ok()
}

/// La barra de título sigue los colores de la biblioteca, que queda justo debajo, esté la ventana adelante o no.
fn colores(tema: &Tema) -> String {
    let rgb = |c: Color| format!("{},{},{}", c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF);
    let seccion = |nombre: &str, fondo: Color, letras: Color| {
        format!("[{nombre}]\nBackgroundNormal={}\nForegroundNormal={}\n\n", rgb(fondo), rgb(letras))
    };
    [
        seccion("Colors:Header", tema.fondo, tema.suave),
        seccion("Colors:Header][Inactive", tema.fondo, tema.suave),
        seccion("Colors:Window", tema.fondo, tema.texto),
        seccion("Colors:View", tema.hoja, tema.texto),
        "[General]\nName=Sonus\n".into(),
    ]
    .concat()
}

/// Entiende `42,46,50` y `#2a2e32`.
fn es_oscuro(color: &str) -> Option<bool> {
    let partes: Vec<u32> = match color.strip_prefix('#') {
        Some(h) if h.len() >= 6 && h.is_ascii() => {
            let h = &h[h.len() - 6..];
            (0..3).filter_map(|i| u32::from_str_radix(&h[2 * i..2 * i + 2], 16).ok()).collect()
        }
        _ => color.split(',').filter_map(|p| p.trim().parse().ok()).collect(),
    };
    let [r, g, b, ..] = partes[..] else { return None };
    Some(r * 299 + g * 587 + b * 114 < 128_000)
}

/// Los ajustes generales de Plasma, del más propio al más general.
fn kdeglobals() -> Vec<String> {
    let personal = carpeta_xdg("XDG_CONFIG_HOME", ".config");
    [personal.clone(), personal.join("kdedefaults"), PathBuf::from("/etc/xdg")]
        .iter()
        .filter_map(|c| fs::read_to_string(c.join("kdeglobals")).ok())
        .collect()
}

/// Valor de una clave en un archivo con secciones. Plasma puede ponerle marcas al nombre: `font[$i]`.
fn valor<'a>(texto: &'a str, seccion: &str, clave: &str) -> Option<&'a str> {
    let mut dentro = false;
    for linea in texto.lines().map(str::trim) {
        if let Some(nombre) = linea.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            dentro = nombre == seccion;
        } else if dentro && let Some((k, v)) = linea.split_once('=') {
            let k = k.split('[').next().unwrap_or(k).trim();
            if k == clave {
                return Some(v.trim());
            }
        }
    }
    None
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::nucleo::tema::{CLARO, OSCURO};

    const KDEGLOBALS: &str = "\
[$Version]
update_info=x

[Colors:Window]
BackgroundNormal=42,46,50
ForegroundNormal=252,252,252

[General]
ColorScheme=BreezeDark
fixed=Hack,10,-1,5,50,0,0,0,0,0
font[$i]=Noto Sans,10,-1,5,50,0,0,0,0,0

[KDE]
LookAndFeelPackage=org.kde.breezedark.desktop
";

    #[test]
    fn lee_solo_la_seccion_pedida() {
        assert_eq!(valor(KDEGLOBALS, "General", "ColorScheme"), Some("BreezeDark"));
        assert_eq!(valor(KDEGLOBALS, "General", "font"), Some("Noto Sans,10,-1,5,50,0,0,0,0,0"));
        assert_eq!(valor(KDEGLOBALS, "KDE", "ColorScheme"), None);
        assert_eq!(valor(KDEGLOBALS, "General", "fon"), None);
        assert_eq!(valor("[A]\nclave = con espacios \n#clave=no\n", "A", "clave"), Some("con espacios"));
        assert_eq!(valor("clave=suelta\n", "A", "clave"), None);
    }

    #[test]
    fn reconoce_a_plasma() {
        assert!(nombra_a_kde("KDE") && nombra_a_kde("plasma:KDE"));
        for otro in ["GNOME", "ubuntu:GNOME", "XFCE", "", "NOKDE"] {
            assert!(!nombra_a_kde(otro), "{otro}");
        }
    }

    #[test]
    fn la_familia_sale_de_los_ajustes_de_plasma() {
        assert_eq!(familia_de(KDEGLOBALS).as_deref(), Some("Noto Sans"));
        assert_eq!(familia_de("[General]\nfont=\"Fira Sans\",11,-1\n").as_deref(), Some("Fira Sans"));
        assert_eq!(familia_de("[General]\nfont=,10\n"), None);
        assert_eq!(familia_de("[General]\n"), None);
    }

    #[test]
    fn el_fondo_de_las_ventanas_dice_si_es_oscuro() {
        assert_eq!(oscuro_en_kde(KDEGLOBALS), Some(true));
        assert_eq!(oscuro_en_kde("[Colors:Window]\nBackgroundNormal=239,240,241\n"), Some(false));
        assert_eq!(oscuro_en_kde("[Colors:Window]\nBackgroundNormal=239,240\n"), None);
        assert_eq!(oscuro_en_kde("[Colors:Window]\nBackgroundNormal=#2a2e32\n"), Some(true));
        assert_eq!(oscuro_en_kde(""), None);
    }

    #[test]
    fn la_barra_de_titulo_lleva_los_colores_de_la_biblioteca() {
        for (tema, fondo, letras) in [(CLARO, "244,244,244", "92,92,96"), (OSCURO, "0,0,0", "166,166,171")] {
            let c = colores(&tema);
            // Con la ventana atrás se ve igual que adelante, como en Windows.
            for seccion in ["Colors:Header", "Colors:Header][Inactive"] {
                assert_eq!(valor(&c, seccion, "BackgroundNormal"), Some(fondo), "{seccion}");
                assert_eq!(valor(&c, seccion, "ForegroundNormal"), Some(letras), "{seccion}");
            }
            // Con estos, el escritorio sabe si lo demás que dibuja en la barra va claro u oscuro.
            for seccion in ["Colors:Window", "Colors:View"] {
                assert_eq!(oscuro_en(&c, seccion), Some(tema.oscuro), "{seccion}");
            }
            assert!(c.lines().all(|l| l.is_empty() || l.starts_with('[') || l.contains('=')), "{c}");
        }
    }

    fn oscuro_en(colores: &str, seccion: &str) -> Option<bool> {
        es_oscuro(valor(colores, seccion, "BackgroundNormal")?)
    }

    #[test]
    fn guarda_un_archivo_de_colores_por_tema_y_solo_si_cambia() {
        let carpeta = std::env::temp_dir().join(format!("sonus-paleta-{}", std::process::id()));
        let claro = guardar_paleta(&carpeta, &CLARO).unwrap();
        let oscuro = guardar_paleta(&carpeta, &OSCURO).unwrap();
        assert_ne!(claro, oscuro);
        assert_eq!(fs::read_to_string(&claro).unwrap(), colores(&CLARO));
        assert_eq!(fs::read_to_string(&oscuro).unwrap(), colores(&OSCURO));
        // El de una versión anterior se pone al día, y el que ya sirve no se toca.
        fs::write(&claro, "otra cosa").unwrap();
        assert_eq!(guardar_paleta(&carpeta, &CLARO).as_ref(), Some(&claro));
        assert_eq!(fs::read_to_string(&claro).unwrap(), colores(&CLARO));
        let antes = std::os::unix::fs::MetadataExt::ino(&fs::metadata(&claro).unwrap());
        guardar_paleta(&carpeta, &CLARO).unwrap();
        assert_eq!(std::os::unix::fs::MetadataExt::ino(&fs::metadata(&claro).unwrap()), antes);
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn tambien_entiende_los_ajustes_de_gtk() {
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-application-prefer-dark-theme=1\n"), Some(true));
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-application-prefer-dark-theme=true\n"), Some(true));
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-application-prefer-dark-theme=false\n"), Some(false));
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-theme-name=Adwaita-dark\n"), Some(true));
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-theme-name=Yaru\n"), None);
    }
}
