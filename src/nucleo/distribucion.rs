//! Dónde va cada cosa en la ventana, según su tamaño.
//!
//! ```text
//! ┌────────────────────────────────────────────┐
//! │ carátula  título, autor      guardar, cola │  franja del dial
//! │           controles               volumen  │
//! │ 1:24  ╷╷╷╷│╷╷╷╷│╷╷╷╷▼╷╷╷╷│╷╷╷╷│╷╷╷   3:42  │
//! ├─────────────┬──────────────────────────────┤
//! │ buscador    │ encabezado de la lista       │
//! │ pestañas    │ canciones                    │
//! │ biblioteca  │                              │
//! │ memoria     │                              │
//! └─────────────┴──────────────────────────────┘
//! ```
//!
//! Con menos de 720 puntos de ancho se muestra una sola columna.

use super::geometria::Rect;

pub const ANCHO_INICIAL: i32 = 980;
pub const ALTO_INICIAL: i32 = 700;
pub const ANCHO_MINIMO: i32 = 420;
pub const ALTO_MINIMO: i32 = 480;
const DOS_COLUMNAS: i32 = 720;

/// Tamaño de la ventana en píxeles y cuántos píxeles mide un punto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Medidas {
    pub an: i32,
    pub al: i32,
    pub escala: f32,
}

impl Medidas {
    pub fn p(&self, puntos: i32) -> i32 {
        (puntos as f32 * self.escala).round() as i32
    }

    fn r(&self, x: i32, y: i32, an: i32, al: i32) -> Rect {
        let (x0, y0) = (self.p(x), self.p(y));
        Rect::nuevo(x0, y0, self.p(x + an) - x0, self.p(y + al) - y0)
    }
}

/// Qué columna se ve cuando solo cabe una.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Columna {
    #[default]
    Biblioteca,
    Panel,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distribucion {
    pub m: Medidas,
    pub ancha: bool,
    pub banda: Rect,
    pub caratula: Rect,
    pub titulo: Rect,
    pub autores: Rect,
    /// De qué lista viene. Vacío en la vista angosta.
    pub contexto: Rect,
    pub anterior: Rect,
    pub alternar: Rect,
    pub siguiente: Rect,
    pub aleatorio: Rect,
    pub repetir: Rect,
    pub guardar: Rect,
    pub cola: Rect,
    pub spotify: Rect,
    pub altavoz: Rect,
    pub volumen: Rect,
    /// Zona que responde al ratón para mover la aguja.
    pub dial: Rect,
    pub transcurrido: Rect,
    pub total: Rect,
    pub buscador: Option<Rect>,
    pub biblioteca: Option<Rect>,
    pub pestanas: [Rect; 3],
    pub estante: Rect,
    pub pie: Rect,
    pub panel: Option<Rect>,
}

impl Distribucion {
    /// `sola` pide el panel a todo el ancho, como en el asistente. `buscando` mantiene el buscador
    /// a la vista en una sola columna.
    pub fn nueva(m: Medidas, columna: Columna, sola: bool, buscando: bool) -> Self {
        // Se calcula en puntos y se convierte al final, para que todo calce en cualquier escala.
        let an = (m.an as f32 / m.escala) as i32;
        let al = (m.al as f32 / m.escala).ceil() as i32;
        let ancha = an >= DOS_COLUMNAS;
        let mut d = if ancha { Self::banda_ancha(m, an) } else { Self::banda_angosta(m, an) };
        d.ancha = ancha;

        let y = if ancha { 198 } else { 180 };
        d.banda = Rect::nuevo(0, 0, m.an, m.p(y));
        let alto = (al - y).max(0);
        let hasta_abajo = |r: Rect| Rect { al: (m.al - r.y).max(0), ..r };
        let hasta_el_borde = |r: Rect| Rect { an: (m.an - r.x).max(0), ..r };
        if sola {
            d.panel = Some(hasta_el_borde(hasta_abajo(m.r(0, y, an, alto))));
            return d;
        }
        let con_panel = ancha || columna == Columna::Panel;
        let lateral = if ancha { (an * 3 / 10).clamp(264, 340) } else { an };
        if ancha || columna == Columna::Biblioteca {
            d.buscador = Some(m.r(14, y + 14, lateral - 28, 36));
            let tercio = (lateral - 20) / 3;
            d.pestanas = [0, 1, 2].map(|i| m.r(10 + i * tercio, y + 58, tercio, 36));
            d.estante = m.r(0, y + 100, lateral, (alto - 100 - 40).max(0));
            d.pie = hasta_abajo(m.r(0, y + alto - 40, lateral, 40));
            let mut b = hasta_abajo(m.r(0, y, lateral, alto));
            if !ancha {
                b = hasta_el_borde(b);
                d.estante = hasta_el_borde(d.estante);
                d.pie = hasta_el_borde(d.pie);
            }
            d.biblioteca = Some(b);
        }
        if con_panel {
            let x = if ancha { lateral } else { 0 };
            let mut arriba = y;
            if !ancha && buscando {
                d.buscador = Some(m.r(14, y + 12, an - 28, 36));
                arriba += 56;
            }
            let mut p = hasta_el_borde(hasta_abajo(m.r(x, arriba, an - x, al - arriba)));
            p.al = p.al.max(0);
            d.panel = Some(p);
        } else {
            d.panel = None;
        }
        d
    }

    fn vacia(m: Medidas) -> Self {
        let r = Rect::default();
        Self {
            m,
            ancha: false,
            banda: r,
            caratula: r,
            titulo: r,
            autores: r,
            contexto: r,
            anterior: r,
            alternar: r,
            siguiente: r,
            aleatorio: r,
            repetir: r,
            guardar: r,
            cola: r,
            spotify: r,
            altavoz: r,
            volumen: r,
            dial: r,
            transcurrido: r,
            total: r,
            buscador: None,
            biblioteca: None,
            pestanas: [r; 3],
            estante: r,
            pie: r,
            panel: None,
        }
    }

    fn banda_ancha(m: Medidas, an: i32) -> Self {
        let borde = 20;
        let caratula = 112;
        let x = borde + caratula + 18;
        let lateral = 190;
        let derecha = an - borde;
        let textos = derecha - lateral - 16 - x;
        let y = 90;
        Self {
            caratula: m.r(borde, 16, caratula, caratula),
            titulo: m.r(x, 11, textos, 32),
            autores: m.r(x, 43, textos, 21),
            contexto: m.r(x, 64, textos, 18),
            anterior: m.r(x - 7, y, 36, 36),
            alternar: m.r(x + 33, y - 2, 40, 40),
            siguiente: m.r(x + 77, y, 36, 36),
            aleatorio: m.r(x + 125, y, 36, 36),
            repetir: m.r(x + 161, y, 36, 36),
            guardar: m.r(derecha - 36 * 3 + 6, 14, 36, 36),
            cola: m.r(derecha - 36 * 2 + 6, 14, 36, 36),
            spotify: m.r(derecha - 36 + 6, 14, 36, 36),
            altavoz: m.r(derecha - 176, y, 36, 36),
            volumen: m.r(derecha - 136, y, 136, 36),
            dial: m.r(borde + 58, 138, an - 2 * (borde + 58), 54),
            transcurrido: m.r(borde, 163, 50, 22),
            total: m.r(derecha - 50, 163, 50, 22),
            ..Self::vacia(m)
        }
    }

    fn banda_angosta(m: Medidas, an: i32) -> Self {
        let borde = 14;
        let caratula = 64;
        let x = borde + caratula + 14;
        let derecha = an - borde;
        let textos = derecha - 72 - 8 - x;
        let y = 82;
        Self {
            caratula: m.r(borde, 12, caratula, caratula),
            titulo: m.r(x, 14, textos, 32),
            autores: m.r(x, 46, textos, 21),
            anterior: m.r(borde - 8, y, 36, 36),
            alternar: m.r(borde + 32, y - 2, 40, 40),
            siguiente: m.r(borde + 76, y, 36, 36),
            aleatorio: m.r(borde + 118, y, 36, 36),
            repetir: m.r(borde + 154, y, 36, 36),
            guardar: m.r(derecha - 72 + 6, 14, 36, 36),
            spotify: m.r(derecha - 36 + 6, 14, 36, 36),
            cola: m.r(derecha - 190, y, 36, 36),
            altavoz: m.r(derecha - 152, y, 36, 36),
            volumen: m.r(derecha - 112, y, 112, 36),
            dial: m.r(borde + 50, 122, an - 2 * (borde + 50), 54),
            transcurrido: m.r(borde, 147, 46, 22),
            total: m.r(derecha - 46, 147, 46, 22),
            ..Self::vacia(m)
        }
    }

    /// Escala del dial dentro de su zona.
    pub fn escala_dial(&self, duracion_ms: u32) -> super::dial::Dial {
        super::dial::Dial { x: self.dial.x, ancho: self.dial.an, duracion_ms }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn todas() -> Vec<Distribucion> {
        let mut salida = Vec::new();
        for escala in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            for (an, al) in
                [(420, 480), (560, 700), (719, 600), (720, 480), (980, 700), (1920, 1080), (3840, 2160)]
            {
                let m = Medidas { an: (an as f32 * escala) as i32, al: (al as f32 * escala) as i32, escala };
                for columna in [Columna::Biblioteca, Columna::Panel] {
                    for (sola, buscando) in [(false, false), (true, false), (false, true)] {
                        salida.push(Distribucion::nueva(m, columna, sola, buscando));
                    }
                }
            }
        }
        salida
    }

    #[test]
    fn nada_se_sale_ni_se_encima_en_la_franja() {
        for d in todas() {
            let piezas = [
                d.caratula,
                d.titulo,
                d.autores,
                d.contexto,
                d.anterior,
                d.alternar,
                d.siguiente,
                d.aleatorio,
                d.repetir,
                d.guardar,
                d.cola,
                d.spotify,
                d.altavoz,
                d.volumen,
                d.dial,
                d.transcurrido,
                d.total,
            ];
            let piezas: Vec<Rect> = piezas.into_iter().filter(|r| !r.vacio()).collect();
            for (i, a) in piezas.iter().enumerate() {
                assert_eq!(a.cruce(&d.banda), *a, "se sale {a:?} en {:?}", d.m);
                for (j, b) in piezas.iter().enumerate().skip(i + 1) {
                    assert!(!a.toca(b), "{i} y {j} se tocan en {:?}: {a:?} {b:?}", d.m);
                }
            }
            assert!(d.titulo.an >= d.m.p(200), "queda poco lugar para el título en {:?}", d.m);
        }
    }

    #[test]
    fn las_columnas_llenan_la_ventana() {
        for d in todas() {
            let mut fondo = 0;
            for r in [d.biblioteca, d.panel].into_iter().flatten() {
                assert_eq!(r.abajo(), d.m.al, "{:?}", d.m);
                fondo += r.an;
            }
            assert_eq!(fondo, d.m.an, "{:?}", d.m);
            if d.biblioteca.is_some() {
                // Dos filas y media: la que asoma avisa que hay más.
                assert!(d.estante.al >= d.m.p(140), "{:?} {:?}", d.m, d.estante);
                assert!(d.estante.abajo() <= d.pie.y + 1);
            }
        }
    }

    #[test]
    fn angosta_muestra_una_columna() {
        let m = Medidas { an: 500, al: 700, escala: 1.0 };
        let d = Distribucion::nueva(m, Columna::Biblioteca, false, false);
        assert!(d.biblioteca.is_some() && d.panel.is_none() && d.buscador.is_some());
        let d = Distribucion::nueva(m, Columna::Panel, false, false);
        assert!(d.biblioteca.is_none() && d.panel.is_some() && d.buscador.is_none());
        let d = Distribucion::nueva(m, Columna::Panel, false, true);
        assert!(d.buscador.unwrap().abajo() <= d.panel.unwrap().y);
        let d = Distribucion::nueva(Medidas { an: 980, ..m }, Columna::Panel, true, false);
        assert!(d.biblioteca.is_none() && d.panel.unwrap().an == 980);
    }
}
