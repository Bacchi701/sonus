//! Lista de cosas por dibujar y de zonas que responden al ratón.
//!
//! Cada pantalla se arma como una escena. La ventana la pinta por franjas y consulta las zonas para
//! saber qué hay bajo el puntero.

use std::rc::Rc;

use super::geometria::{Color, Rect};
use super::iconos::Icono;
use super::lienzo::{Imagen, Lienzo};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fuente {
    /// Nombre de la lista abierta.
    Titulo,
    /// Lo mismo cuando hay poco ancho, y los pasos del comienzo.
    TituloChico,
    /// Títulos de sección, pestañas y la canción que suena.
    Subtitulo,
    Cuerpo,
    /// Canciones, botones y tiempos.
    CuerpoFuerte,
    Menuda,
}

impl Fuente {
    pub const TODAS: [Self; 6] =
        [Self::Titulo, Self::TituloChico, Self::Subtitulo, Self::Cuerpo, Self::CuerpoFuerte, Self::Menuda];

    /// Alto de letra en puntos de pantalla a escala 1.
    pub fn alto(self) -> i32 {
        match self {
            Self::Titulo => 31,
            Self::TituloChico => 22,
            Self::Subtitulo => 15,
            Self::Cuerpo | Self::CuerpoFuerte => 14,
            Self::Menuda => 13,
        }
    }

    pub fn renglon(self) -> i32 {
        match self {
            Self::Titulo => 40,
            Self::TituloChico => 30,
            Self::Subtitulo => 22,
            Self::Cuerpo | Self::CuerpoFuerte => 20,
            Self::Menuda => 18,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lado {
    #[default]
    Izquierda,
    Centro,
    Derecha,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trazada {
    Rect(Rect, Color),
    Redondo(Rect, i32, Color),
    /// Un icono que llena la caja.
    Figura(Icono, Rect, Color),
    Imagen(Rc<Imagen>, i32, i32, i32),
    /// Una línea de texto centrada en vertical. Lo que no cabe termina en puntos suspensivos.
    Texto {
        r: Rect,
        texto: Box<str>,
        fuente: Fuente,
        color: Color,
        lado: Lado,
    },
    /// Oscurece lo que ya está dibujado: 0 lo deja igual y 255 lo tapa.
    Velo(Rect, u32),
    /// Todo lo que sigue se dibuja solo dentro de esta zona.
    Recorte(Rect),
}

impl Trazada {
    /// Lugar que ocupa. `None` si no se puede descartar por posición.
    pub fn caja(&self) -> Option<Rect> {
        match self {
            Self::Rect(r, _)
            | Self::Redondo(r, ..)
            | Self::Figura(_, r, _)
            | Self::Texto { r, .. }
            | Self::Velo(r, _) => Some(*r),
            Self::Imagen(i, x, y, _) => Some(Rect::nuevo(*x, *y, i.ancho as i32, i.alto as i32)),
            Self::Recorte(_) => None,
        }
    }

    /// Dibuja lo que no es texto.
    pub fn pintar(&self, lienzo: &mut Lienzo) {
        match self {
            Self::Rect(r, c) => lienzo.rellenar(*r, *c),
            Self::Redondo(r, radio, c) => lienzo.redondeado(*r, *radio, *c),
            Self::Figura(icono, r, c) => {
                lienzo.figura(&icono.trazo(), r.x as f32, r.y as f32, r.an as f32 / 24.0, *c)
            }
            Self::Imagen(imagen, x, y, radio) => lienzo.imagen(imagen, *x, *y, *radio),
            Self::Velo(r, alfa) => lienzo.oscurecer(*r, *alfa),
            Self::Recorte(r) => lienzo.recortar(*r),
            Self::Texto { .. } => {}
        }
    }
}

/// Mide texto. Lo hace quien lo dibuja, que en Windows es GDI; en las pruebas, una aproximación.
pub trait Medidor {
    fn ancho(&self, texto: &str, fuente: Fuente) -> i32;
}

/// Parte un texto en renglones que quepan en `ancho`.
pub fn renglones(medidor: &dyn Medidor, texto: &str, fuente: Fuente, ancho: i32) -> Vec<String> {
    let mut salida = Vec::new();
    for parrafo in texto.split('\n') {
        let mut actual = String::new();
        for palabra in parrafo.split_whitespace() {
            let mut prueba = actual.clone();
            if !prueba.is_empty() {
                prueba.push(' ');
            }
            prueba.push_str(palabra);
            if !actual.is_empty() && medidor.ancho(&prueba, fuente) > ancho {
                salida.push(std::mem::replace(&mut actual, palabra.into()));
            } else {
                actual = prueba;
            }
        }
        salida.push(actual);
    }
    salida
}

#[cfg(test)]
pub struct MedidorSimple(pub f32);

#[cfg(test)]
impl Medidor for MedidorSimple {
    fn ancho(&self, texto: &str, fuente: Fuente) -> i32 {
        (texto.chars().count() as f32 * fuente.alto() as f32 * 0.52 * self.0) as i32
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_renglones_caben_y_no_pierden_palabras() {
        let texto = "Abre Spotify en tu celular, conectado a la misma red.\nToca el icono de dispositivos.";
        let m = MedidorSimple(1.0);
        let partes = renglones(&m, texto, Fuente::Cuerpo, 200);
        assert!(partes.len() > 3);
        assert!(partes.iter().all(|r| m.ancho(r, Fuente::Cuerpo) <= 200));
        assert_eq!(partes.join(" "), texto.replace('\n', " "));
    }

    #[test]
    fn una_palabra_enorme_no_cuelga() {
        let larga = "x".repeat(300);
        assert_eq!(renglones(&MedidorSimple(1.0), &larga, Fuente::Cuerpo, 50), [larga]);
    }
}
