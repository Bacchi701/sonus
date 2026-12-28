//! Lo que tienen en común instalar y desinstalar en cada sistema: con qué argumentos se abre el programa, qué se le
//! cuenta a la persona y qué versión es más nueva.

use std::path::PathBuf;

pub const DESINSTALAR: &str = "--desinstalar";
pub const SIN_PREGUNTAR: &str = "--sin-preguntar";
pub const INSTALADA: &str = "--instalada";
pub const ACTUALIZADA: &str = "--actualizada";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const PREGUNTA: &str = "¿Desinstalar Sonus?\n\nTambién se borran de este equipo tu permiso de Spotify, la clave del motor y tus ajustes.";

/// Lo que se le cuenta a la persona cuando la copia recién instalada se abre por primera vez.
pub fn novedad(argumento: &str) -> Option<&'static str> {
    match argumento {
        INSTALADA => Some("Sonus quedó instalado. Ya puedes borrar el archivo que descargaste."),
        ACTUALIZADA => Some("Sonus quedó actualizado. Ya puedes borrar el archivo que descargaste."),
        _ => None,
    }
}

/// `1.10.0` es más nueva que `1.9.3`.
pub fn numeros(version: &str) -> [u32; 3] {
    let mut partes = version.split('.').map(|p| p.parse().unwrap_or(0));
    std::array::from_fn(|_| partes.next().unwrap_or(0))
}

/// Para cuando algo no se pudo borrar.
pub fn aviso_de_restos(quedan: &[PathBuf]) -> String {
    let lista: Vec<_> = quedan.iter().map(|r| r.display().to_string()).collect();
    format!("Sonus se desinstaló, pero quedó algo sin borrar. Puedes borrar:\n\n{}", lista.join("\n"))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn compara_versiones_por_numero() {
        assert!(numeros("1.10.0") > numeros("1.9.3"));
        assert!(numeros("2.0.0") > numeros("1.99.99"));
        assert_eq!(numeros(""), [0, 0, 0]);
        assert!(numeros(VERSION) > [0, 0, 0]);
    }

    #[test]
    fn dice_que_quedo_sin_borrar() {
        let aviso = aviso_de_restos(&["/a/b".into(), "/c".into()]);
        assert!(aviso.ends_with("Puedes borrar:\n\n/a/b\n/c"), "{aviso}");
    }
}
