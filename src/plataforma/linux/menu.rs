//! El menú contextual. En Windows lo pone el sistema; aquí se dibuja dentro de la ventana.

use super::letras::Letras;
use super::teclado::Simbolo;
use crate::nucleo::distribucion::Medidas;
use crate::nucleo::escena::{Fuente, Lado, Medidor};
use crate::nucleo::geometria::{Rect, mezclar};
use crate::nucleo::lienzo::{Lienzo, Trazo};
use crate::nucleo::tema::Tema;

const FUENTE: Fuente = Fuente::Cuerpo;
const ALTO: i32 = 32;
const BORDE: i32 = 5;
/// Lugar para la flecha de lo que abre otro menú.
const FLECHA: i32 = 22;
/// Renglones que avanza cada paso de la rueda.
const POR_RUEDA: f32 = 3.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Renglon<T> {
    Opcion {
        valor: T,
        texto: String,
        activa: bool,
    },
    /// Abre otro menú al lado.
    Submenu {
        texto: String,
        renglones: Vec<Renglon<T>>,
        activa: bool,
    },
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

enum Fila<T> {
    Opcion { valor: T, texto: String, activa: bool },
    Submenu { texto: String, hoja: Hoja<T>, activa: bool },
    Separador,
}

impl<T> Fila<T> {
    fn activa(&self) -> bool {
        matches!(self, Self::Opcion { activa: true, .. } | Self::Submenu { activa: true, .. })
    }
}

/// Uno de los menús que están abiertos.
struct Hoja<T> {
    /// Cada fila con su lugar, contado desde la esquina del contenido.
    filas: Vec<(Fila<T>, Rect)>,
    caja: Rect,
    elegida: Option<usize>,
    /// El submenú que tiene abierto.
    abierta: Option<usize>,
    /// Alto de todas las filas. Si no caben en la caja, se corren.
    alto: i32,
    corrida: i32,
}

pub struct Menu<T> {
    hoja: Hoja<T>,
    limite: Rect,
    m: Medidas,
    puntero: (i32, i32),
}

impl<T: Copy> Hoja<T> {
    fn nueva(renglones: Vec<Renglon<T>>, limite: Rect, m: Medidas, medidor: &dyn Medidor) -> Self {
        let borde = m.p(BORDE);
        let mut an = m.p(160);
        let mut alto = 0;
        let mut filas: Vec<_> = renglones
            .into_iter()
            .map(|r| {
                let mut letras = |texto: &str, flecha| {
                    an = an.max(medidor.ancho(texto, FUENTE) + 2 * m.p(12) + flecha);
                };
                let (fila, al) = match r {
                    Renglon::Opcion { valor, texto, activa } => {
                        letras(&texto, 0);
                        (Fila::Opcion { valor, texto, activa }, ALTO)
                    }
                    Renglon::Submenu { texto, renglones, activa } => {
                        letras(&texto, m.p(FLECHA));
                        let hoja = Self::nueva(renglones, limite, m, medidor);
                        (Fila::Submenu { texto, hoja, activa }, ALTO)
                    }
                    Renglon::Separador => (Fila::Separador, 9),
                };
                let lugar = Rect::nuevo(0, alto, 0, m.p(al));
                alto += lugar.al;
                (fila, lugar)
            })
            .collect();
        filas.iter_mut().for_each(|(_, r)| r.an = an);
        let caja = Rect::nuevo(0, 0, an + 2 * borde, (alto + 2 * borde).min(limite.al));
        Self { filas, caja, elegida: None, abierta: None, alto, corrida: 0 }
    }

    fn poner(&mut self, x: i32, y: i32, limite: Rect) {
        self.caja.x = x.min(limite.derecha() - self.caja.an).max(limite.x);
        self.caja.y = y.min(limite.abajo() - self.caja.al).max(limite.y);
        self.elegida = None;
        self.abierta = None;
        self.corrida = 0;
    }

    fn hija(&self) -> Option<&Self> {
        match &self.filas[self.abierta?].0 {
            Fila::Submenu { hoja, .. } => Some(hoja),
            _ => None,
        }
    }

    fn hija_mut(&mut self) -> Option<&mut Self> {
        match &mut self.filas[self.abierta?].0 {
            Fila::Submenu { hoja, .. } => Some(hoja),
            _ => None,
        }
    }

    /// La última que se abrió.
    fn ultima(&mut self) -> &mut Self {
        if self.hija().is_some() { self.hija_mut().unwrap().ultima() } else { self }
    }

    /// La que está debajo de ese punto. Las que se abren después van encima.
    fn bajo(&mut self, x: i32, y: i32) -> Option<&mut Self> {
        if self.hija_mut().is_some_and(|h| h.bajo(x, y).is_some()) {
            return self.hija_mut()?.bajo(x, y);
        }
        self.caja.contiene(x, y).then_some(self)
    }

    /// Lo que se ve de las filas.
    fn dentro(&self, m: &Medidas) -> Rect {
        self.caja.margen(m.p(BORDE), m.p(BORDE))
    }

    /// Dónde está una fila en la pantalla.
    fn lugar(&self, i: usize, m: &Medidas) -> Rect {
        let (r, d) = (self.filas[i].1, self.dentro(m));
        Rect { x: d.x, y: d.y + r.y - self.corrida, ..r }
    }

    fn activas(&self) -> impl DoubleEndedIterator<Item = usize> {
        self.filas.iter().enumerate().filter(|(_, (f, _))| f.activa()).map(|(i, _)| i)
    }

    fn elegir_primera(&mut self) {
        let primera = self.activas().next();
        self.elegida = primera;
    }

    fn en(&self, x: i32, y: i32, m: &Medidas) -> Option<usize> {
        self.activas().find(|i| self.lugar(*i, m).cruce(&self.dentro(m)).contiene(x, y))
    }

    fn correr(&mut self, hasta: i32, m: &Medidas) {
        self.corrida = hasta.clamp(0, (self.alto - self.dentro(m).al).max(0));
    }

    /// Abre un submenú junto a su fila, hacia la derecha si cabe.
    fn abrir(&mut self, i: usize, limite: Rect, m: &Medidas) {
        let (fila, caja, encima) = (self.lugar(i, m), self.caja, m.p(3));
        if let Fila::Submenu { hoja, .. } = &mut self.filas[i].0 {
            let derecha = caja.derecha() - encima;
            let izquierda = caja.x + encima - hoja.caja.an;
            let cabe = derecha + hoja.caja.an <= limite.derecha() || izquierda < limite.x;
            hoja.poner(if cabe { derecha } else { izquierda }, fila.y - m.p(BORDE), limite);
            self.elegida = Some(i);
            self.abierta = Some(i);
        }
    }

    fn es_submenu(&self, i: usize) -> bool {
        matches!(self.filas[i].0, Fila::Submenu { .. })
    }

    /// El puntero va derecho hacia el submenú abierto, aunque pase por encima de otras filas.
    fn va_hacia_la_hija(&self, antes: (i32, i32), ahora: (i32, i32)) -> bool {
        let Some(h) = self.hija() else { return false };
        let borde = if h.caja.x > self.caja.x { h.caja.x } else { h.caja.derecha() };
        let (faltaba, falta) = ((borde - antes.0).abs(), (borde - ahora.0).abs());
        if falta >= faltaba {
            return false;
        }
        // Entre las rectas que van desde donde estaba hasta las dos esquinas de ese lado.
        let hasta = |esquina: i32| antes.1 + (esquina - antes.1) * (faltaba - falta) / faltaba;
        (hasta(h.caja.y)..=hasta(h.caja.abajo())).contains(&ahora.1)
    }

    fn mover(&mut self, x: i32, y: i32, antes: (i32, i32), limite: Rect, m: &Medidas) -> bool {
        let aqui = self.en(x, y, m);
        if self.abierta.is_some() && (aqui.is_none() || self.va_hacia_la_hija(antes, (x, y))) {
            return false;
        }
        if aqui == self.elegida && self.abierta == self.elegida {
            return self.hija_mut().is_some_and(|h| h.elegida.take().is_some());
        }
        let cambio = aqui != self.elegida || self.abierta.is_some();
        self.elegida = aqui;
        self.abierta = None;
        match aqui.filter(|i| self.es_submenu(*i)) {
            Some(i) => {
                self.abrir(i, limite, m);
                true
            }
            None => cambio,
        }
    }

    /// Marca una fila con el teclado y la trae a la vista.
    fn marcar(&mut self, cual: Option<usize>, m: &Medidas) -> bool {
        if let Some(i) = cual {
            let (r, visible) = (self.filas[i].1, self.dentro(m).al);
            self.correr(self.corrida.min(r.y).max(r.abajo() - visible), m);
        }
        std::mem::replace(&mut self.elegida, cual) != cual
    }

    fn pintar(&self, lienzo: &mut Lienzo, letras: &Letras, tema: &Tema, visible: Rect, m: &Medidas) {
        let p = |n| m.p(n);
        let hoja = visible.cruce(&self.caja);
        let linea = p(1).max(1);
        if !hoja.vacio() {
            lienzo.recortar(hoja);
            lienzo.redondeado(self.caja, p(8), tema.linea);
            lienzo.redondeado(self.caja.margen(linea, linea), p(7), tema.hoja);
        }
        let dentro = self.dentro(m);
        let hoja = hoja.cruce(&dentro);
        for (i, (fila, _)) in self.filas.iter().enumerate() {
            let r = self.lugar(i, m);
            if hoja.cruce(&r).vacio() {
                continue;
            }
            lienzo.recortar(hoja);
            if self.elegida == Some(i) {
                lienzo.redondeado(r, p(5), tema.elegida);
            }
            let (texto, activa, flecha) = match fila {
                Fila::Separador => {
                    let r = Rect { y: r.y + r.al / 2, al: linea, ..r };
                    lienzo.rellenar(r.margen(p(7), 0), tema.linea);
                    continue;
                }
                Fila::Opcion { texto, activa, .. } => (texto, *activa, 0),
                Fila::Submenu { texto, activa, .. } => (texto, *activa, p(FLECHA)),
            };
            let color = if activa { tema.texto } else { mezclar(tema.hoja, tema.suave, 150) };
            let mut r = r.margen(p(12), 0);
            if flecha > 0 {
                let lado = p(14);
                let punta = Trazo::nuevo().angulos(&[(9.0, 5.5), (15.5, 12.0), (9.0, 18.5)], 1.9);
                let (x, y) = (r.derecha() - lado + p(4), r.y + (r.al - lado) / 2);
                lienzo.figura(&punta, x as f32, y as f32, lado as f32 / 24.0, color);
                r.an -= flecha;
            }
            lienzo.recortar(hoja.cruce(&r));
            letras.escribir(lienzo, r, texto, FUENTE, color, Lado::Izquierda);
        }
        if self.alto > dentro.al && !hoja.vacio() {
            // Cuánto queda por ver.
            let al = (dentro.al * dentro.al / self.alto).max(p(24)).min(dentro.al);
            let y = dentro.y + (dentro.al - al) * self.corrida / (self.alto - dentro.al);
            lienzo.recortar(hoja);
            let barra = Rect::nuevo(dentro.derecha() - p(3), y, p(3), al);
            lienzo.redondeado(barra, p(1), mezclar(tema.hoja, tema.suave, 150));
        }
        if let Some(h) = self.hija() {
            h.pintar(lienzo, letras, tema, visible, m);
        }
    }

    fn zona(&self) -> Rect {
        let (a, Some(b)) = (self.caja, self.hija().map(Self::zona)) else { return self.caja };
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Rect::nuevo(x, y, a.derecha().max(b.derecha()) - x, a.abajo().max(b.abajo()) - y)
    }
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
        let mut hoja = Hoja::nueva(renglones, limite, m, medidor);
        let Rect { an, al, .. } = hoja.caja;
        // Si no cabe hacia un lado se abre hacia el otro.
        let hx = if x + an > limite.derecha() { x - an } else { x };
        let hy = if y + al > limite.abajo() { y - al } else { y };
        hoja.poner(hx, hy, limite);
        Self { hoja, limite, m, puntero: (x, y) }
    }

    /// Empieza en la primera opción, como cuando se abre con el teclado.
    pub fn con_teclado(mut self) -> Self {
        self.hoja.elegir_primera();
        self
    }

    /// Todo lo que ocupa, con los submenús abiertos.
    pub fn zona(&self) -> Rect {
        self.hoja.zona()
    }

    pub fn contiene(&mut self, x: i32, y: i32) -> bool {
        self.hoja.bajo(x, y).is_some()
    }

    fn cambio(si: bool) -> Respuesta<T> {
        if si { Respuesta::Cambio } else { Respuesta::Nada }
    }

    pub fn mover(&mut self, x: i32, y: i32) -> Respuesta<T> {
        let antes = std::mem::replace(&mut self.puntero, (x, y));
        let si = match self.hoja.bajo(x, y) {
            Some(h) => h.mover(x, y, antes, self.limite, &self.m),
            // Afuera no hay nada marcado, pero el camino abierto se queda.
            None => self.hoja.ultima().elegida.take().is_some(),
        };
        Self::cambio(si)
    }

    /// Gira la rueda sobre un menú que no cabe entero.
    pub fn rueda(&mut self, pasos: f32) -> Respuesta<T> {
        let ((x, y), m) = (self.puntero, self.m);
        let Some(h) = self.hoja.bajo(x, y) else { return Respuesta::Nada };
        let antes = h.corrida;
        h.correr(antes - (pasos * POR_RUEDA * m.p(ALTO) as f32) as i32, &m);
        if h.corrida == antes {
            return Respuesta::Nada;
        }
        h.mover(x, y, (x, y), self.limite, &m);
        Respuesta::Cambio
    }

    /// Se soltó el botón en ese punto.
    pub fn soltar(&mut self, x: i32, y: i32) -> Respuesta<T> {
        let (limite, m) = (self.limite, self.m);
        let Some(h) = self.hoja.bajo(x, y) else { return Respuesta::Nada };
        match h.en(x, y, &m) {
            Some(i) if h.es_submenu(i) && h.abierta != Some(i) => {
                h.abrir(i, limite, &m);
                Respuesta::Cambio
            }
            Some(i) => Self::valor(h, i),
            None => Respuesta::Nada,
        }
    }

    fn valor(h: &Hoja<T>, i: usize) -> Respuesta<T> {
        match &h.filas[i].0 {
            Fila::Opcion { valor, .. } => Respuesta::Elige(*valor),
            _ => Respuesta::Nada,
        }
    }

    /// Cierra el último submenú. Falso si no había.
    fn volver(&mut self) -> bool {
        let mut h = &mut self.hoja;
        while h.hija().is_some_and(|hija| hija.hija().is_some()) {
            h = h.hija_mut().unwrap();
        }
        h.abierta.take().is_some()
    }

    pub fn tecla(&mut self, simbolo: Simbolo) -> Respuesta<T> {
        let (limite, m) = (self.limite, self.m);
        let h = self.hoja.ultima();
        let (primera, ultima) = (h.activas().next(), h.activas().next_back());
        let cual = match simbolo {
            Simbolo::Abajo | Simbolo::Tabulador => {
                h.activas().find(|i| h.elegida.is_none_or(|e| *i > e)).or(primera)
            }
            Simbolo::Arriba => h.activas().rfind(|i| h.elegida.is_none_or(|e| *i < e)).or(ultima),
            Simbolo::Inicio | Simbolo::PaginaArriba => primera,
            Simbolo::Fin | Simbolo::PaginaAbajo => ultima,
            Simbolo::Intro | Simbolo::Espacio | Simbolo::Derecha => {
                return match h.elegida {
                    Some(i) if h.es_submenu(i) => {
                        h.abrir(i, limite, &m);
                        h.ultima().elegir_primera();
                        Respuesta::Cambio
                    }
                    Some(i) if simbolo != Simbolo::Derecha => Self::valor(h, i),
                    _ => Respuesta::Nada,
                };
            }
            Simbolo::Izquierda => return Self::cambio(self.volver()),
            Simbolo::Escape => return if self.volver() { Respuesta::Cambio } else { Respuesta::Cierra },
            Simbolo::Menu => return Respuesta::Cierra,
            _ => return Respuesta::Nada,
        };
        Self::cambio(h.marcar(cual, &m))
    }

    pub fn pintar(&self, lienzo: &mut Lienzo, letras: &Letras, tema: &Tema, visible: Rect) {
        self.hoja.pintar(lienzo, letras, tema, visible, &self.m);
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
        let r = m.hoja.lugar(i, &M);
        (r.x + r.an / 2, r.y + r.al / 2)
    }

    #[test]
    fn se_abre_junto_al_puntero_sin_salirse() {
        assert_eq!((menu(100, 50).zona().x, menu(100, 50).zona().y), (100, 50));
        for (x, y) in [(595, 395), (0, 399), (599, 0), (300, 300)] {
            let m = menu(x, y);
            assert_eq!(m.zona().cruce(&LIMITE), m.zona(), "se sale en ({x}, {y})");
            assert!((0..4).map(|i| m.hoja.lugar(i, &M)).all(|r| r.cruce(&m.zona()) == r));
        }
        // Si no cabe hacia abajo se abre hacia arriba, para que el puntero quede en la esquina.
        assert_eq!(menu(100, 390).zona().abajo(), 390);
        // En una ventana más chica que el menú se ve al menos el comienzo.
        let chica = Rect::nuevo(0, 30, 80, 60);
        let m = Menu::abrir(vec![opcion(1, true), opcion(2, true)], (70, 80), chica, M, &MedidorSimple(1.0));
        assert_eq!((m.zona().x, m.zona().y), (0, 30));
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
            assert_eq!((m.hoja.elegida, m.soltar(x, y)), (None, Respuesta::Nada));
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

    /// «Uno», un submenú con `n` opciones desde la 10 y «Tres».
    fn con_submenu(x: i32, y: i32, n: u8) -> Menu<u8> {
        let renglones = (10..10 + n).map(|v| opcion(v, true)).collect();
        let otro = Renglon::Submenu { texto: "Más".into(), renglones, activa: true };
        let renglones = vec![opcion(1, true), otro, opcion(3, true), opcion(4, true)];
        Menu::abrir(renglones, (x, y), LIMITE, M, &MedidorSimple(1.0))
    }

    fn centro_hija(m: &Menu<u8>, i: usize) -> (i32, i32) {
        let r = m.hoja.hija().unwrap().lugar(i, &M);
        (r.x + r.an / 2, r.y + r.al / 2)
    }

    #[test]
    fn el_submenu_se_abre_al_pasar_y_se_elige() {
        let mut m = con_submenu(10, 10, 3);
        let sola = m.zona();
        let (x, y) = centro(&m, 1);
        assert_eq!(m.mover(x, y), Respuesta::Cambio);
        assert!(m.hoja.hija().is_some());
        assert_eq!(m.mover(x + 1, y), Respuesta::Nada);
        assert_eq!(m.soltar(x, y), Respuesta::Nada, "un clic en la fila no lo cierra");
        let hija = m.hoja.hija().unwrap().caja;
        assert!(hija.x > x && hija.derecha() > sola.derecha());
        assert_eq!(m.zona().derecha(), hija.derecha());
        let (hx, hy) = centro_hija(&m, 2);
        assert!(m.contiene(hx, hy) && !m.contiene(hx, 390));
        assert_eq!(m.mover(hx, hy), Respuesta::Cambio);
        assert_eq!(m.hoja.elegida, Some(1), "se ve de dónde salió");
        assert_eq!(m.soltar(hx, hy), Respuesta::Elige(12));
        // Sobre otra fila, se cierra.
        let (x, y) = centro(&m, 0);
        assert_eq!(m.mover(x, y), Respuesta::Cambio);
        assert!(m.hoja.hija().is_none() && m.zona() == sola);
        assert_eq!(m.soltar(x, y), Respuesta::Elige(1));
    }

    #[test]
    fn se_puede_llegar_al_submenu_en_diagonal() {
        let mut m = con_submenu(10, 10, 8);
        let (x, y) = centro(&m, 1);
        m.mover(x, y);
        // Baja hacia la última opción y pasa por encima de la fila de abajo.
        let (hx, hy) = centro_hija(&m, 4);
        for paso in 1..=10 {
            m.mover(x + (hx - x) * paso / 10, y + (hy - y) * paso / 10);
        }
        assert_eq!(m.soltar(hx, hy), Respuesta::Elige(14));
        // Bajar derecho sí es irse a la otra fila.
        m.mover(x, y);
        let (x, y) = centro(&m, 2);
        m.mover(x, y);
        assert!(m.hoja.hija().is_none());
        assert_eq!(m.hoja.elegida, Some(2));
    }

    #[test]
    fn el_submenu_nunca_se_sale_de_la_ventana() {
        for (x, y) in [(0, 0), (590, 10), (300, 390), (599, 399)] {
            for n in [2, 60] {
                let mut m = con_submenu(x, y, n);
                let (cx, cy) = centro(&m, 1);
                m.mover(cx, cy);
                let hija = m.hoja.hija().unwrap().caja;
                assert_eq!(hija.cruce(&LIMITE), hija, "se sale en ({x}, {y})");
                assert!(hija.cruce(&m.hoja.lugar(1, &M).margen(12, 0)).vacio(), "tapa su fila");
            }
        }
    }

    #[test]
    fn el_submenu_largo_se_corre() {
        let mut m = con_submenu(10, 10, 60);
        let (x, y) = centro(&m, 1);
        m.mover(x, y);
        assert_eq!(m.rueda(-1.0), Respuesta::Nada, "el de la izquierda cabe entero");
        let (hx, _) = centro_hija(&m, 0);
        m.mover(hx, 200);
        let Respuesta::Elige(antes) = m.soltar(hx, 200) else { panic!() };
        assert_eq!(m.rueda(-1.0), Respuesta::Cambio);
        assert_eq!(m.soltar(hx, 200), Respuesta::Elige(antes + 3));
        m.rueda(-100.0);
        assert_eq!(m.rueda(-1.0), Respuesta::Nada);
        let fin = m.hoja.hija().unwrap().dentro(&M).abajo() - 4;
        assert_eq!(m.soltar(hx, fin), Respuesta::Elige(69));
        // Con el teclado también se llega al final, y se ve lo marcado.
        let mut m = con_submenu(10, 10, 60).con_teclado();
        for s in [Simbolo::Abajo, Simbolo::Derecha, Simbolo::Arriba] {
            assert_eq!(m.tecla(s), Respuesta::Cambio);
        }
        let hija = m.hoja.hija().unwrap();
        let r = hija.lugar(59, &M);
        assert_eq!(r.cruce(&hija.dentro(&M)), r);
        assert_eq!(m.tecla(Simbolo::Intro), Respuesta::Elige(69));
    }

    #[test]
    fn el_submenu_con_el_teclado() {
        let mut m = con_submenu(10, 10, 3).con_teclado();
        assert_eq!(m.tecla(Simbolo::Derecha), Respuesta::Nada);
        m.tecla(Simbolo::Abajo);
        assert!(m.hoja.hija().is_none(), "pasar por la fila no lo abre");
        assert_eq!(m.tecla(Simbolo::Intro), Respuesta::Cambio);
        assert_eq!(m.tecla(Simbolo::Intro), Respuesta::Elige(10));
        assert_eq!(m.tecla(Simbolo::Izquierda), Respuesta::Cambio);
        assert_eq!((m.hoja.elegida, m.tecla(Simbolo::Izquierda)), (Some(1), Respuesta::Nada));
        m.tecla(Simbolo::Derecha);
        assert_eq!(m.tecla(Simbolo::Escape), Respuesta::Cambio, "primero cierra el de encima");
        assert_eq!(m.tecla(Simbolo::Escape), Respuesta::Cierra);
        // Uno apagado no se abre de ninguna manera.
        let apagado =
            Renglon::Submenu { texto: "Más".into(), renglones: vec![opcion(9, true)], activa: false };
        let mut m = Menu::abrir(vec![apagado], (10, 10), LIMITE, M, &MedidorSimple(1.0));
        let (x, y) = centro(&m, 0);
        assert_eq!((m.mover(x, y), m.soltar(x, y)), (Respuesta::Nada, Respuesta::Nada));
        assert_eq!((m.tecla(Simbolo::Abajo), m.tecla(Simbolo::Derecha)), (Respuesta::Nada, Respuesta::Nada));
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
                    assert!(m.zona().contiene(x, y) || en(x, y) == 0xFF00FF, "pinta en ({x}, {y})");
                }
            }
            // La marcada se distingue de las demás.
            let borde = |i: usize| (m.hoja.lugar(i, &M).x + 20, m.hoja.lugar(i, &M).y + 2);
            assert_ne!(en(borde(0).0, borde(0).1), en(borde(3).0, borde(3).1));
        }
    }
}
