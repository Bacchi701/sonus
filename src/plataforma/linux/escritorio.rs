//! Lo que el escritorio ya sabe de los gustos de la persona: su tipografía y si prefiere lo oscuro.

use std::fs;
use std::path::PathBuf;

use super::fuentes;
use super::sistema::carpeta_xdg;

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
    fn tambien_entiende_los_ajustes_de_gtk() {
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-application-prefer-dark-theme=1\n"), Some(true));
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-application-prefer-dark-theme=true\n"), Some(true));
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-application-prefer-dark-theme=false\n"), Some(false));
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-theme-name=Adwaita-dark\n"), Some(true));
        assert_eq!(oscuro_en_gtk("[Settings]\ngtk-theme-name=Yaru\n"), None);
    }
}
