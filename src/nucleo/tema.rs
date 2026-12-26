//! Colores. La franja del dial es igual de día y de noche; lo demás cambia con el tema.

use super::geometria::Color;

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
            Self::Sistema => "Como Windows",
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

/// Franja del dial: azul de cordillera al anochecer.
pub const BANDA: Color = 0x1D2F5E;
pub const BANDA_ENCIMA: Color = 0x2C4177;
pub const BANDA_TEXTO: Color = 0xF4F6FB;
pub const BANDA_SUAVE: Color = 0xB4C0DC;
/// Marcas del dial que la aguja todavía no alcanza.
pub const MARCA: Color = 0x7085B8;
/// Trigo: números y marcas encendidas.
pub const TRIGO: Color = 0xF2C879;
/// Copihue: la aguja.
pub const AGUJA: Color = 0xFF4F7B;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tema {
    pub oscuro: bool,
    /// Columna de la biblioteca.
    pub fondo: Color,
    pub fondo_encima: Color,
    /// Panel principal.
    pub hoja: Color,
    pub hoja_encima: Color,
    pub elegida: Color,
    pub campo: Color,
    pub texto: Color,
    pub suave: Color,
    pub linea: Color,
    pub acento: Color,
    /// Texto sobre un botón pintado con el acento.
    pub sobre_acento: Color,
    pub acento_encima: Color,
    /// Fondo de una carátula que todavía no llega.
    pub hueco: Color,
}

pub const CLARO: Tema = Tema {
    oscuro: false,
    fondo: 0xE6EAF1,
    fondo_encima: 0xDAE1EC,
    hoja: 0xF7F9FC,
    hoja_encima: 0xEBEFF6,
    elegida: 0xCBD6E8,
    campo: 0xFBFCFE,
    texto: 0x17213A,
    suave: 0x55617D,
    linea: 0xCBD3E1,
    acento: 0xC92450,
    sobre_acento: 0xFFFFFF,
    acento_encima: 0xB01C44,
    hueco: 0xD3DBE8,
};

pub const OSCURO: Tema = Tema {
    oscuro: true,
    fondo: 0x121A2C,
    fondo_encima: 0x1D2740,
    hoja: 0x182137,
    hoja_encima: 0x222D48,
    elegida: 0x2D3C61,
    campo: 0x1E2842,
    texto: 0xE7EBF5,
    suave: 0x9FABC7,
    linea: 0x2B3757,
    acento: 0xFF6A8F,
    sobre_acento: 0x2A0713,
    acento_encima: 0xFF86A4,
    hueco: 0x26314E,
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
            assert!(contraste(t.suave, t.elegida) >= 4.0, "{}", contraste(t.suave, t.elegida));
            assert!(contraste(t.texto, t.elegida) >= 7.0);
            assert!(contraste(t.acento, t.hoja) >= 4.5, "{}", contraste(t.acento, t.hoja));
            assert!(contraste(t.acento, t.fondo) >= 4.5, "{}", contraste(t.acento, t.fondo));
            assert!(contraste(t.sobre_acento, t.acento) >= 4.5);
            assert!(contraste(t.sobre_acento, t.acento_encima) >= 4.5);
        }
        assert!(contraste(BANDA_TEXTO, BANDA) >= 7.0);
        assert!(contraste(BANDA_SUAVE, BANDA) >= 4.5);
        assert!(contraste(BANDA_SUAVE, BANDA_ENCIMA) >= 4.5);
        assert!(contraste(TRIGO, BANDA) >= 4.5);
        assert!(contraste(MARCA, BANDA) >= 3.0, "{}", contraste(MARCA, BANDA));
        assert!(contraste(AGUJA, BANDA) >= 3.0, "{}", contraste(AGUJA, BANDA));
    }
}
