//! Colores: Obsidiana, blanco y negro. La barra de abajo va siempre al revés que la ventana.

use super::geometria::Color;
use super::segun;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModoTema {
    #[default]
    Sistema,
    Claro,
    Oscuro,
}

impl ModoTema {
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::Sistema => "sistema",
            Self::Claro => "claro",
            Self::Oscuro => "oscuro",
        }
    }

    pub fn leer(texto: &str) -> Self {
        match texto {
            "claro" => Self::Claro,
            "oscuro" => Self::Oscuro,
            _ => Self::Sistema,
        }
    }

    pub fn nombre(self) -> &'static str {
        match self {
            Self::Sistema => segun("Como Windows", "Como el sistema"),
            Self::Claro => "Claro",
            Self::Oscuro => "Oscuro",
        }
    }

    pub fn siguiente(self) -> Self {
        match self {
            Self::Sistema => Self::Claro,
            Self::Claro => Self::Oscuro,
            Self::Oscuro => Self::Sistema,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tema {
    pub oscuro: bool,
    /// Columna de la biblioteca y barra de título.
    pub fondo: Color,
    pub fondo_encima: Color,
    /// Panel principal.
    pub hoja: Color,
    pub hoja_encima: Color,
    /// Fila elegida, fila que suena y botones secundarios.
    pub elegida: Color,
    pub campo: Color,
    pub texto: Color,
    pub suave: Color,
    pub linea: Color,
    pub acento: Color,
    /// Texto sobre algo pintado con el acento.
    pub sobre_acento: Color,
    /// Fondo de una carátula que todavía no llega.
    pub hueco: Color,
    /// La barra de abajo y el botón principal.
    pub barra: Color,
    /// La parte de la barra que ya sonó.
    pub avance: Color,
    /// Un botón de la barra con el puntero encima. Se distingue de los dos anteriores.
    pub barra_encima: Color,
    /// Letras e iconos sobre la barra.
    pub tinta: Color,
    pub tinta_suave: Color,
}

pub const CLARO: Tema = Tema {
    oscuro: false,
    fondo: 0xF4F4F4,
    fondo_encima: 0xEDEDEE,
    hoja: 0xFFFFFF,
    hoja_encima: 0xF4F4F5,
    elegida: 0xE7E7E8,
    campo: 0xFFFFFF,
    texto: 0x111112,
    suave: 0x5C5C60,
    linea: 0xDADADB,
    acento: 0x111112,
    sobre_acento: 0xFFFFFF,
    hueco: 0xDEDEE0,
    barra: 0x161617,
    avance: 0x3D3D40,
    barra_encima: 0x58585C,
    tinta: 0xFFFFFF,
    tinta_suave: 0xD6D6D8,
};

pub const OSCURO: Tema = Tema {
    oscuro: true,
    fondo: 0x000000,
    fondo_encima: 0x161618,
    hoja: 0x0B0B0C,
    hoja_encima: 0x171719,
    elegida: 0x202022,
    campo: 0x0B0B0C,
    texto: 0xF5F5F5,
    suave: 0xA6A6AB,
    linea: 0x2D2D30,
    acento: 0xFFFFFF,
    sobre_acento: 0x111112,
    hueco: 0x2A2A2E,
    barra: 0xF1F1F2,
    avance: 0xC9C9CC,
    barra_encima: 0xB0B0B5,
    tinta: 0x111112,
    tinta_suave: 0x333336,
};

#[cfg(test)]
mod pruebas {
    use super::*;

    fn luminancia(c: Color) -> f64 {
        let canal = |v: u32| {
            let v = (v & 0xFF) as f64 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * canal(c >> 16) + 0.7152 * canal(c >> 8) + 0.0722 * canal(c)
    }

    fn contraste(a: Color, b: Color) -> f64 {
        let (a, b) = (luminancia(a), luminancia(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// 4,5 a 1 para texto y 3 a 1 para figuras, como pide WCAG AA.
    #[test]
    fn todo_se_lee_bien() {
        for t in [CLARO, OSCURO] {
            for fondo in [t.fondo, t.fondo_encima, t.hoja, t.hoja_encima, t.campo] {
                assert!(contraste(t.texto, fondo) >= 7.0, "texto {fondo:06X} {}", contraste(t.texto, fondo));
                assert!(contraste(t.suave, fondo) >= 4.5, "suave {fondo:06X} {}", contraste(t.suave, fondo));
            }
            assert!(contraste(t.suave, t.elegida) >= 4.5, "{}", contraste(t.suave, t.elegida));
            assert!(contraste(t.texto, t.elegida) >= 7.0);
            assert!(contraste(t.sobre_acento, t.acento) >= 7.0);
            // Sobre la barra se escribe tanto en lo que ya sonó como en lo que falta.
            for fondo in [t.barra, t.avance, t.barra_encima] {
                assert!(contraste(t.tinta, fondo) >= 4.5, "tinta {fondo:06X} {}", contraste(t.tinta, fondo));
            }
            for fondo in [t.barra, t.avance] {
                let c = contraste(t.tinta_suave, fondo);
                assert!(c >= 4.5, "tinta suave {fondo:06X} {c}");
                assert!(contraste(t.barra_encima, fondo) >= 1.25, "{}", contraste(t.barra_encima, fondo));
            }
            assert!(contraste(t.barra, t.avance) >= 1.4, "{}", contraste(t.barra, t.avance));
        }
    }
}
