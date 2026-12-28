//! El menú contextual. En Windows lo pone el sistema; aquí se dibuja dentro de la ventana.

use super::letras::Letras;
use super::teclado::Simbolo;
use crate::nucleo::distribucion::Medidas;
use crate::nucleo::escena::{Fuente, Lado, Medidor};
use crate::nucleo::geometria::{Rect, mezclar};
use crate::nucleo::lienzo::Lienzo;
use crate::nucleo::tema::Tema;

const FUENTE: Fuente = Fuente::Cuerpo;

#[derive(Debug, Clone, PartialEq)]
pub enum Renglon<T> {
    Opcion { valor: T, texto: String, activa: bool },
    Separador,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Respuesta<T> {
    Nada,
    /// Hay que volver a dibujarlo.
    Cambio,
    Cierra,
    Elige(T),
}

pub struct Menu<T> {
    renglones: Vec<(Renglon<T>, Rect)>,
    pub caja: Rect,
    m: Medidas,
    elegida: Option<usize>,
}

impl<T: Copy> Menu<T> {
    /// Lo abre junto a un punto, sin salirse de `limite`.
    pub fn abrir(
        renglones: Vec<Renglon<T>>,
        (x, y): (i32, i32),
        limite: Rect,
        m: Medidas,
        medidor: &dyn Medidor,
    ) -> Self {
        let borde = m.p(5);
        let alto = |r: &Renglon<T>| m.p(if matches!(r, Renglon::Separador) { 9 } else { 32 });
        let letras = renglones.iter().map(|r| match r {
            Renglon::Opcion { texto, .. } => medidor.ancho(texto, FUENTE),
            Renglon::Separador => 0,
        });
        let an = (letras.max().unwrap_or(0) + 2 * m.p(12)).max(m.p(160)) + 2 * borde;
        let al = renglones.iter().map(alto).sum::<i32>() + 2 * borde;
        // Si no cabe hacia un lado se abre hacia el otro.
        let x = if x + an > limite.derecha() { x - an } else { x };
        let y = if y + al > limite.abajo() { y - al } else { y };
        let caja = Rect::nuevo(
            x.min(limite.derecha() - an).max(limite.x),
            y.min(limite.abajo() - al).max(limite.y),
            an,
            al,
        );
        let mut y = caja.y + borde;
        let renglones = renglones
            .into_iter()
            .map(|r| {
                let lugar = Rect::nuevo(caja.x + borde, y, an - 2 * borde, alto(&r));
                y += lugar.al;
                (r, lugar)
            })
            .collect();
        Self { renglones, caja, m, elegida: None }
    }

    /// Empieza en la primera opción, como cuando se abre con el teclado.
    pub fn con_teclado(mut self) -> Self {
        let primera = self.activas().next();
        self.elegida = primera;
        self
    }

    fn activas(&self) -> impl DoubleEndedIterator<Item = usize> {
        self.renglones
            .iter()
            .enumerate()
            .filter(|(_, (r, _))| matches!(r, Renglon::Opcion { activa: true, .. }))
            .map(|(i, _)| i)
    }

    fn en(&self, x: i32, y: i32) -> Option<usize> {
        self.activas().find(|i| self.renglones[*i].1.contiene(x, y))
    }

    fn elegir(&mut self, cual: Option<usize>) -> Respuesta<T> {
        if std::mem::replace(&mut self.elegida, cual) == cual { Respuesta::Nada } else { Respuesta::Cambio }
    }

    fn aceptar(&self, cual: Option<usize>) -> Respuesta<T> {
        match cual.map(|i| &self.renglones[i].0) {
            Some(Renglon::Opcion { valor, .. }) => Respuesta::Elige(*valor),
            _ => Respuesta::Nada,
        }
    }

    pub fn mover(&mut self, x: i32, y: i32) -> Respuesta<T> {
        self.elegir(self.en(x, y))
    }

    /// Se soltó el botón en ese punto.
    pub fn soltar(&self, x: i32, y: i32) -> Respuesta<T> {
        self.aceptar(self.en(x, y))
    }

    pub fn tecla(&mut self, simbolo: Simbolo) -> Respuesta<T> {
        let (primera, ultima) = (self.activas().next(), self.activas().next_back());
        let cual = match simbolo {
            Simbolo::Abajo | Simbolo::Tabulador => {
                self.activas().find(|i| self.elegida.is_none_or(|e| *i > e)).or(primera)
            }
            Simbolo::Arriba => self.activas().rfind(|i| self.elegida.is_none_or(|e| *i < e)).or(ultima),
            Simbolo::Inicio | Simbolo::PaginaArriba => primera,
            Simbolo::Fin | Simbolo::PaginaAbajo => ultima,
            Simbolo::Intro | Simbolo::Espacio => return self.aceptar(self.elegida),
            Simbolo::Escape | Simbolo::Menu => return Respuesta::Cierra,
            _ => return Respuesta::Nada,
        };
        self.elegir(cual)
    }

    pub fn pintar(&self, lienzo: &mut Lienzo, letras: &Letras, tema: &Tema, visible: Rect) {
        let p = |n| self.m.p(n);
        let visible = visible.cruce(&self.caja);
        if visible.vacio() {
            return;
        }
        lienzo.recortar(visible);
        let linea = p(1).max(1);
        lienzo.redondeado(self.caja, p(8), tema.linea);
        lienzo.redondeado(self.caja.margen(linea, linea), p(7), tema.hoja);
        for (i, (renglon, r)) in self.renglones.iter().enumerate() {
            lienzo.recortar(visible);
            match renglon {
                Renglon::Separador => {
                    let r = Rect { y: r.y + r.al / 2, al: linea, ..*r };
                    lienzo.rellenar(r.margen(p(7), 0), tema.linea);
                }
                Renglon::Opcion { texto, activa, .. } => {
                    if self.elegida == Some(i) {
                        lienzo.redondeado(*r, p(5), tema.elegida);
                    }
                    let r = r.margen(p(12), 0);
                    lienzo.recortar(visible.cruce(&r));
                    let color = if *activa { tema.texto } else { mezclar(tema.hoja, tema.suave, 150) };
                    letras.escribir(lienzo, r, texto, FUENTE, color, Lado::Izquierda);
                }
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::nucleo::escena::MedidorSimple;
    use crate::nucleo::tema::{CLARO, OSCURO};

    const M: Medidas = Medidas { an: 600, al: 400, escala: 1.0 };
    const LIMITE: Rect = Rect::nuevo(0, 0, 600, 400);

    fn opcion(valor: u8, activa: bool) -> Renglon<u8> {
        Renglon::Opcion { valor, texto: format!("Opción número {valor}"), activa }
    }

    fn menu(x: i32, y: i32) -> Menu<u8> {
        let renglones = vec![opcion(1, true), opcion(2, false), Renglon::Separador, opcion(3, true)];
        Menu::abrir(renglones, (x, y), LIMITE, M, &MedidorSimple(1.0))
    }

    fn centro(m: &Menu<u8>, i: usize) -> (i32, i32) {
        let r = m.renglones[i].1;
        (r.x + r.an / 2, r.y + r.al / 2)
    }

    #[test]
    fn se_abre_junto_al_puntero_sin_salirse() {
        assert_eq!((menu(100, 50).caja.x, menu(100, 50).caja.y), (100, 50));
        for (x, y) in [(595, 395), (0, 399), (599, 0), (300, 300)] {
            let m = menu(x, y);
            assert_eq!(m.caja.cruce(&LIMITE), m.caja, "se sale en ({x}, {y})");
            assert!(m.renglones.iter().all(|(_, r)| r.cruce(&m.caja) == *r));
        }
        // Si no cabe hacia abajo se abre hacia arriba, para que el puntero quede en la esquina.
        assert_eq!(menu(100, 390).caja.abajo(), 390);
        // En una ventana más chica que el menú se ve al menos el comienzo.
        let chica = Rect::nuevo(0, 30, 80, 60);
        let m = Menu::abrir(vec![opcion(1, true), opcion(2, true)], (70, 80), chica, M, &MedidorSimple(1.0));
        assert_eq!((m.caja.x, m.caja.y), (0, 30));
    }

    #[test]
    fn se_elige_con_el_raton() {
        let mut m = menu(100, 50);
        // Recién abierto, soltar el botón con que se abrió no elige nada.
        assert_eq!(m.soltar(100, 50), Respuesta::Nada);
        let (x, y) = centro(&m, 3);
        assert_eq!(m.mover(x, y), Respuesta::Cambio);
        assert_eq!(m.mover(x + 1, y), Respuesta::Nada);
        assert_eq!(m.soltar(x, y), Respuesta::Elige(3));
        // Una opción apagada y el separador no responden.
        for i in [1, 2] {
            let (x, y) = centro(&m, i);
            m.mover(x, y);
            assert_eq!((m.elegida, m.soltar(x, y)), (None, Respuesta::Nada));
        }
        assert_eq!(m.soltar(5, 5), Respuesta::Nada);
    }

    #[test]
    fn se_elige_con_el_teclado() {
        let mut m = menu(100, 50).con_teclado();
        assert_eq!(m.tecla(Simbolo::Intro), Respuesta::Elige(1));
        // Salta lo que no se puede elegir y da la vuelta.
        assert_eq!(m.tecla(Simbolo::Abajo), Respuesta::Cambio);
        assert_eq!(m.tecla(Simbolo::Espacio), Respuesta::Elige(3));
        m.tecla(Simbolo::Abajo);
        assert_eq!(m.tecla(Simbolo::Intro), Respuesta::Elige(1));
        m.tecla(Simbolo::Arriba);
        assert_eq!(m.tecla(Simbolo::Intro), Respuesta::Elige(3));
        m.tecla(Simbolo::Inicio);
        assert_eq!(m.tecla(Simbolo::Intro), Respuesta::Elige(1));
        m.tecla(Simbolo::Fin);
        assert_eq!(m.tecla(Simbolo::Intro), Respuesta::Elige(3));
        assert_eq!(m.tecla(Simbolo::Escape), Respuesta::Cierra);
        assert_eq!(m.tecla(Simbolo::Letra('a')), Respuesta::Nada);

        let mut apagado = Menu::abrir(vec![opcion(1, false)], (0, 0), LIMITE, M, &MedidorSimple(1.0));
        assert_eq!(apagado.tecla(Simbolo::Abajo), Respuesta::Nada);
        assert_eq!(apagado.tecla(Simbolo::Intro), Respuesta::Nada);
        // Sin nada marcado, la primera flecha va a la primera opción o a la última.
        let mut m = menu(100, 50);
        m.tecla(Simbolo::Arriba);
        assert_eq!(m.tecla(Simbolo::Intro), Respuesta::Elige(3));
    }

    #[test]
    fn se_dibuja_dentro_de_su_caja() {
        let letras = Letras::nuevas(1.0).expect("hace falta fontconfig y una letra instalada");
        for tema in [CLARO, OSCURO] {
            let mut m = menu(100, 50);
            let (x, y) = centro(&m, 0);
            m.mover(x, y);
            let mut p = vec![0xFF00FF; (600 * 400) as usize];
            let mut l = Lienzo::nuevo(&mut p, LIMITE);
            m.pintar(&mut l, &letras, &tema, LIMITE);
            let en = |x: i32, y: i32| p[(y * 600 + x) as usize];
            for y in 0..400 {
                for x in 0..600 {
                    assert!(m.caja.contiene(x, y) || en(x, y) == 0xFF00FF, "pinta en ({x}, {y})");
                }
            }
            // La marcada se distingue de las demás.
            let borde = |i: usize| (m.renglones[i].1.x + 20, m.renglones[i].1.y + 2);
            assert_ne!(en(borde(0).0, borde(0).1), en(borde(3).0, borde(3).1));
        }
    }
}
