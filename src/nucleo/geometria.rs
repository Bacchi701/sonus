//! Rectángulos y colores.

/// Color `0x00RRGGBB`, el mismo orden que usan las imágenes de Windows y de los escritorios de Linux.
pub type Color = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub an: i32,
    pub al: i32,
}

impl Rect {
    pub const fn nuevo(x: i32, y: i32, an: i32, al: i32) -> Self {
        Self { x, y, an, al }
    }

    pub fn derecha(&self) -> i32 {
        self.x + self.an
    }

    pub fn abajo(&self) -> i32 {
        self.y + self.al
    }

    pub fn vacio(&self) -> bool {
        self.an <= 0 || self.al <= 0
    }

    pub fn contiene(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.derecha() && y >= self.y && y < self.abajo()
    }

    pub fn cruce(&self, otro: &Self) -> Self {
        let x = self.x.max(otro.x);
        let y = self.y.max(otro.y);
        Self {
            x,
            y,
            an: (self.derecha().min(otro.derecha()) - x).max(0),
            al: (self.abajo().min(otro.abajo()) - y).max(0),
        }
    }

    pub fn toca(&self, otro: &Self) -> bool {
        !self.cruce(otro).vacio()
    }

    /// Achica (o agranda, con números negativos) por los cuatro lados.
    pub fn margen(&self, dx: i32, dy: i32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, an: (self.an - 2 * dx).max(0), al: (self.al - 2 * dy).max(0) }
    }

    /// Cuadrado de este lado con centro en un punto.
    pub const fn alrededor(x: i32, y: i32, lado: i32) -> Self {
        Self { x: x - lado / 2, y: y - lado / 2, an: lado, al: lado }
    }

    /// Rectángulo de este tamaño centrado dentro del actual.
    pub fn centrado(&self, an: i32, al: i32) -> Self {
        Self { x: self.x + (self.an - an) / 2, y: self.y + (self.al - al) / 2, an, al }
    }
}

/// Mezcla `encima` sobre `debajo`. `alfa` va de 0 a 255.
pub fn mezclar(debajo: Color, encima: Color, alfa: u32) -> Color {
    // Se opera con rojo y azul juntos y verde aparte.
    let alfa = alfa + (alfa >> 7);
    let inverso = 256 - alfa;
    let rb = ((debajo & 0xFF00FF) * inverso + (encima & 0xFF00FF) * alfa) >> 8 & 0xFF00FF;
    let g = ((debajo & 0x00FF00) * inverso + (encima & 0x00FF00) * alfa) >> 8 & 0x00FF00;
    rb | g
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn cruces() {
        let a = Rect::nuevo(0, 0, 10, 10);
        assert_eq!(a.cruce(&Rect::nuevo(5, 5, 10, 10)), Rect::nuevo(5, 5, 5, 5));
        assert!(!a.toca(&Rect::nuevo(10, 0, 5, 5)));
        assert!(a.contiene(9, 9) && !a.contiene(10, 9));
        assert_eq!(a.centrado(4, 2), Rect::nuevo(3, 4, 4, 2));
    }

    #[test]
    fn mezcla_exacta_en_los_extremos() {
        for (a, b) in [(0x000000, 0xFFFFFF), (0x1D2F5E, 0xF2C879)] {
            assert_eq!(mezclar(a, b, 0), a);
            assert_eq!(mezclar(a, b, 255), b);
        }
        assert_eq!(mezclar(0x000000, 0xFFFFFF, 128), 0x808080);
    }
}
