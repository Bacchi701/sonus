//! Cursores del tema de la persona, para los escritorios que dejan esa tarea a cada programa.

use xcursor::CursorTheme;
use xcursor::parser::{Image, parse_xcursor};

use super::superficie::Cursor;
use crate::nucleo::geometria::Color;

/// Un cursor listo para mostrar. Los píxeles van con su transparencia ya aplicada.
pub struct Dibujo {
    pub an: i32,
    pub al: i32,
    /// El punto que señala.
    pub punta: (i32, i32),
    pub pixeles: Vec<Color>,
}

/// Lado de un cursor, en puntos, si la persona no eligió otro.
const LADO: f32 = 24.0;

pub fn del_tema(cursor: Cursor, escala: f32) -> Option<Dibujo> {
    let elegido = |variable| std::env::var(variable).ok().filter(|v| !v.is_empty());
    let tema = CursorTheme::load(elegido("XCURSOR_THEME").as_deref().unwrap_or("default"));
    let lado = elegido("XCURSOR_SIZE").and_then(|v| v.parse().ok()).filter(|l| *l > 0.0).unwrap_or(LADO);
    let archivo = nombres(cursor).0.iter().find_map(|nombre| tema.load_icon(nombre))?;
    let imagen = mas_parecida(parse_xcursor(&std::fs::read(archivo).ok()?)?, lado * escala)?;
    let (bytes, _) = imagen.pixels_rgba.as_chunks::<4>();
    Some(Dibujo {
        an: imagen.width as i32,
        al: imagen.height as i32,
        punta: (imagen.xhot as i32, imagen.yhot as i32),
        // El archivo los guarda en este mismo orden, con el byte bajo primero.
        pixeles: bytes.iter().map(|b| u32::from_le_bytes(*b)).collect(),
    })
}

/// La primera del tamaño más cercano. Las que siguen son para los cursores que se mueven.
fn mas_parecida(imagenes: Vec<Image>, lado: f32) -> Option<Image> {
    imagenes.into_iter().min_by_key(|i| (i.size as f32 - lado).abs() as i32)
}

/// Primero el nombre de hoy y después el antiguo. El número es su figura en los que trae X11, para cuando no hay
/// ningún tema instalado.
pub fn nombres(cursor: Cursor) -> ([&'static str; 2], u16) {
    match cursor {
        Cursor::Flecha => (["default", "left_ptr"], 68),
        Cursor::Mano => (["pointer", "hand2"], 60),
        Cursor::Texto => (["text", "xterm"], 152),
        Cursor::Estirar(b) => match (b.horizontal, b.vertical) {
            (-1, -1) => (["nw-resize", "top_left_corner"], 134),
            (0, -1) => (["n-resize", "top_side"], 138),
            (1, -1) => (["ne-resize", "top_right_corner"], 136),
            (-1, 0) => (["w-resize", "left_side"], 70),
            (1, 0) => (["e-resize", "right_side"], 96),
            (-1, 1) => (["sw-resize", "bottom_left_corner"], 12),
            (0, 1) => (["s-resize", "bottom_side"], 16),
            (1, 1) => (["se-resize", "bottom_right_corner"], 14),
            _ => (["default", "left_ptr"], 68),
        },
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn elige_el_tamano_mas_cercano_y_su_primera_imagen() {
        let imagen = |size, delay| Image {
            size,
            width: size,
            height: size,
            xhot: 0,
            yhot: 0,
            delay,
            pixels_rgba: Vec::new(),
            pixels_argb: Vec::new(),
        };
        let todas = || vec![imagen(24, 1), imagen(24, 2), imagen(36, 3), imagen(48, 4)];
        let elegida = |lado| mas_parecida(todas(), lado).map(|i| i.delay);
        assert_eq!((elegida(24.0), elegida(33.0), elegida(96.0)), (Some(1), Some(3), Some(4)));
        assert!(mas_parecida(Vec::new(), 24.0).is_none());
    }
}
