//! La barra de título que dibuja la app donde el escritorio no pone una, como en GNOME.
//!
//! Aquí las coordenadas parten en la esquina de la barra.

use super::letras::Letras;
use super::superficie::Borde;
use crate::nucleo::distribucion::Medidas;
use crate::nucleo::escena::{Fuente, Lado};
use crate::nucleo::geometria::{Rect, mezclar};
use crate::nucleo::iconos::Icono;
use crate::nucleo::lienzo::{Lienzo, Trazo};
use crate::nucleo::tema::Tema;

/// Alto de la barra, en puntos.
pub const ALTO: i32 = 36;
/// Grosor de las líneas de los iconos, en una cuadrícula de 24 por 24.
const GROSOR: f32 = 1.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotonDelMarco {
    Minimizar,
    Maximizar,
    Cerrar,
}

impl BotonDelMarco {
    const TODOS: [Self; 3] = [Self::Minimizar, Self::Maximizar, Self::Cerrar];

    fn lugar(self, m: &Medidas) -> Rect {
        let an = m.p(38);
        Rect::nuevo(m.an - an * (3 - self as i32), 0, an, m.p(ALTO))
    }

    fn trazo(self, maximizada: bool) -> Trazo {
        let t = Trazo::nuevo();
        let caja =
            |x: f32, y: f32, lado: f32| [(x, y), (x + lado, y), (x + lado, y + lado), (x, y + lado), (x, y)];
        match self {
            Self::Minimizar => t.linea(&[(6.5, 12.0), (17.5, 12.0)], GROSOR),
            Self::Maximizar if maximizada => {
                t.linea(&caja(6.5, 9.0, 8.5), GROSOR).linea(&[(9.0, 6.5), (17.5, 6.5), (17.5, 15.0)], GROSOR)
            }
            Self::Maximizar => t.linea(&caja(7.0, 7.0, 10.0), GROSOR),
            Self::Cerrar => Icono::Cerrar.trazo(),
        }
    }
}

/// Qué parte de la ventana hay en un punto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parte {
    Borde(Borde),
    Barra,
    Boton(BotonDelMarco),
    Dentro,
}

/// `m` es el tamaño de la ventana con la barra incluida.
pub fn parte(m: &Medidas, maximizada: bool, x: i32, y: i32) -> Parte {
    let (borde, esquina) = (m.p(5), m.p(14));
    let cerca = |v: i32, largo: i32, limite: i32| i8::from(v >= largo - limite) - i8::from(v < limite);
    if !maximizada && (cerca(x, m.an, borde), cerca(y, m.al, borde)) != (0, 0) {
        return Parte::Borde(Borde {
            horizontal: cerca(x, m.an, esquina),
            vertical: cerca(y, m.al, esquina),
        });
    }
    if y >= m.p(ALTO) {
        return Parte::Dentro;
    }
    let boton = BotonDelMarco::TODOS.into_iter().find(|b| b.lugar(m).contiene(x, y));
    boton.map_or(Parte::Barra, Parte::Boton)
}

pub struct Aspecto<'a> {
    pub titulo: &'a str,
    pub activa: bool,
    pub maximizada: bool,
    pub encima: Option<BotonDelMarco>,
}

pub fn pintar(lienzo: &mut Lienzo, letras: &Letras, tema: &Tema, m: &Medidas, a: &Aspecto, visible: Rect) {
    let barra = Rect::nuevo(0, 0, m.an, m.p(ALTO));
    if visible.toca(&barra) {
        lienzo.recortar(visible.cruce(&barra));
        lienzo.rellenar(barra, tema.fondo);
        for b in BotonDelMarco::TODOS {
            let r = b.lugar(m);
            let encima = a.encima == Some(b);
            if encima {
                lienzo.rellenar(r, tema.elegida);
            }
            let icono = r.centrado(m.p(18), m.p(18));
            let color = if encima { tema.texto } else { tema.suave };
            let escala = icono.an as f32 / 24.0;
            lienzo.figura(&b.trazo(a.maximizada), icono.x as f32, icono.y as f32, escala, color);
        }
        // Al centro de la ventana, así que deja a los dos lados el mismo lugar que ocupan los botones.
        let titulo = barra.margen(3 * m.p(38) + m.p(8), 0);
        let color = if a.activa { tema.suave } else { mezclar(tema.fondo, tema.suave, 150) };
        lienzo.recortar(visible.cruce(&titulo));
        letras.escribir(lienzo, titulo, a.titulo, Fuente::Menuda, color, Lado::Centro);
    }
    if !a.maximizada {
        let g = m.p(1).max(1);
        lienzo.recortar(visible);
        for r in [
            Rect::nuevo(0, 0, m.an, g),
            Rect::nuevo(0, m.al - g, m.an, g),
            Rect::nuevo(0, 0, g, m.al),
            Rect::nuevo(m.an - g, 0, g, m.al),
        ] {
            lienzo.rellenar(r, tema.linea);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::nucleo::tema::OSCURO;

    const M: Medidas = Medidas { an: 600, al: 500, escala: 1.0 };

    #[test]
    fn cada_parte_responde_donde_se_ve() {
        let borde = |horizontal, vertical| Parte::Borde(Borde { horizontal, vertical });
        for (punto, esperada) in [
            ((0, 250), borde(-1, 0)),
            ((599, 250), borde(1, 0)),
            ((300, 0), borde(0, -1)),
            ((300, 499), borde(0, 1)),
            ((3, 3), borde(-1, -1)),
            ((598, 490), borde(1, 1)),
            ((12, 499), borde(-1, 1)),
            ((300, 18), Parte::Barra),
            ((300, 36), Parte::Dentro),
            ((20, 480), Parte::Dentro),
        ] {
            assert_eq!(parte(&M, false, punto.0, punto.1), esperada, "{punto:?}");
        }
        // Maximizada no se estira, y los botones llegan hasta la esquina.
        assert_eq!(parte(&M, true, 599, 0), Parte::Boton(BotonDelMarco::Cerrar));
        assert_eq!(parte(&M, true, 0, 250), Parte::Dentro);
        for b in BotonDelMarco::TODOS {
            let r = b.lugar(&M);
            assert_eq!(parte(&M, false, r.x + r.an / 2, r.y + r.al / 2), Parte::Boton(b));
            assert_eq!(r.cruce(&Rect::nuevo(0, 0, M.an, ALTO)), r);
        }
    }

    #[test]
    fn se_dibuja_la_barra_y_un_borde_alrededor() {
        let letras = Letras::nuevas(1.0).expect("hace falta fontconfig y una letra instalada");
        let todo = Rect::nuevo(0, 0, M.an, M.al);
        let pintada = |a: &Aspecto| {
            let mut p = vec![0xFF00FF; (M.an * M.al) as usize];
            pintar(&mut Lienzo::nuevo(&mut p, todo), &letras, &OSCURO, &M, a, todo);
            p
        };
        let a = Aspecto { titulo: "Una canción – Alguien", activa: true, maximizada: false, encima: None };
        let suelta = pintada(&a);
        let en = |p: &[u32], x: i32, y: i32| p[(y * M.an + x) as usize];
        for y in 0..M.al {
            for x in 0..M.an {
                let borde = x == 0 || y == 0 || x == M.an - 1 || y == M.al - 1;
                match en(&suelta, x, y) {
                    c if borde => assert_eq!(c, OSCURO.linea, "({x}, {y})"),
                    c if y >= ALTO => assert_eq!(c, 0xFF00FF, "({x}, {y})"),
                    c => assert_ne!(c, 0xFF00FF, "({x}, {y})"),
                }
            }
        }
        // El título va al centro y no toca los botones.
        let filas_con_letras = |x: i32| (8..28).any(|y| en(&suelta, x, y) != OSCURO.fondo);
        assert!((230..370).any(filas_con_letras) && !(20..200).any(filas_con_letras));
        let maximizada = pintada(&Aspecto { maximizada: true, ..a });
        assert_eq!(en(&maximizada, 0, 250), 0xFF00FF);
        let a = Aspecto { titulo: "", activa: true, maximizada: false, encima: Some(BotonDelMarco::Cerrar) };
        let r = BotonDelMarco::Cerrar.lugar(&M);
        assert_ne!(en(&pintada(&a), r.x + 3, r.y + 3), en(&suelta, r.x + 3, r.y + 3));
        // Un título larguísimo se corta antes de los botones.
        let largo = "larguísimo ".repeat(30);
        let larga = pintada(&Aspecto { titulo: &largo, activa: false, maximizada: false, encima: None });
        let x = BotonDelMarco::Minimizar.lugar(&M).x - 2;
        assert!((8..28).all(|y| en(&larga, x, y) == OSCURO.fondo));
    }
}
