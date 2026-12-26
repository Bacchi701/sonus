//! Dónde va cada cosa en la ventana, según su tamaño.
//!
//! ```text
//! ┌─────────────┬──────────────────────────────┐
//! │ buscador    │ carátula  nombre de la lista │
//! │ pestañas    │           botones            │
//! │ biblioteca  │ canciones                    │
//! │ memoria     │                              │
//! ├────┬────────┴──────────────────────────────┤
//! │ca- │ título     controles      cola        │  la barra: lo que ya sonó
//! │rát.│ autor                     volumen     │  va pintado de otro tono
//! └────┴───────────────────────────────────────┘
//! ```
//!
//! Con menos de 720 puntos de ancho se muestra una sola columna, y con menos de 904 la barra usa dos
//! renglones.

use super::avance::Avance;
use super::geometria::Rect;

pub const ANCHO_INICIAL: i32 = 980;
pub const ALTO_INICIAL: i32 = 700;
pub const ANCHO_MINIMO: i32 = 420;
pub const ALTO_MINIMO: i32 = 480;
const DOS_COLUMNAS: i32 = 720;
const BARRA_DE_UN_RENGLON: i32 = 904;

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

    /// Ancho en puntos enteros.
    fn puntos(&self) -> i32 {
        (self.an as f32 / self.escala) as i32
    }

    /// Si el encabezado de una lista tiene lugar para la carátula grande.
    pub fn encabezado_grande(&self) -> bool {
        let an = self.puntos();
        an - if an >= DOS_COLUMNAS { lateral(an) } else { 0 } >= 520
    }
}

/// Ancho de la columna de la biblioteca.
fn lateral(an: i32) -> i32 {
    (an * 268 / 980).clamp(256, 340)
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
    /// La barra de lo que suena, a todo el ancho y pegada abajo.
    pub banda: Rect,
    pub caratula: Rect,
    pub titulo: Rect,
    pub autores: Rect,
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
    /// La parte de la barra que se va llenando. Pulsarla mueve la canción.
    pub avance: Rect,
    pub transcurrido: Rect,
    pub total: Rect,
    pub buscador: Option<Rect>,
    pub biblioteca: Option<Rect>,
    /// Renglón de las pestañas. El ancho de cada una depende de su nombre.
    pub pestanas: Rect,
    pub estante: Rect,
    pub pie: Rect,
    pub panel: Option<Rect>,
}

impl Distribucion {
    /// `sola` pide el panel a todo el ancho, como en el asistente. `buscando` mantiene el buscador
    /// a la vista en una sola columna.
    pub fn nueva(m: Medidas, columna: Columna, sola: bool, buscando: bool) -> Self {
        // Se calcula en puntos y se convierte al final, para que todo calce en cualquier escala.
        let an = m.puntos();
        let ancha = an >= DOS_COLUMNAS;
        let mut d =
            if an >= BARRA_DE_UN_RENGLON { Self::barra_de_uno(m, an) } else { Self::barra_de_dos(m, an) };
        d.ancha = ancha;
        d.bajar(m.al - d.banda.al);

        let alto = d.banda.y.max(0);
        let hasta_la_barra = |r: Rect| Rect { al: (alto - r.y).max(0), ..r };
        let hasta_el_borde = |r: Rect| Rect { an: (m.an - r.x).max(0), ..r };
        if sola {
            d.panel = Some(Rect::nuevo(0, 0, m.an, alto));
            return d;
        }
        let lateral = if ancha { lateral(an) } else { an };
        if ancha || columna == Columna::Biblioteca {
            let pie = m.p(40);
            d.buscador = Some(m.r(16, 12, lateral - 32, 36));
            d.pestanas = m.r(20, 60, lateral - 40, 34);
            d.estante = m.r(0, 102, lateral, 0);
            d.estante.al = (alto - pie - d.estante.y).max(0);
            d.pie = Rect::nuevo(0, alto - pie, m.p(lateral), pie);
            let mut b = hasta_la_barra(m.r(0, 0, lateral, 0));
            if !ancha {
                b = hasta_el_borde(b);
                d.estante = hasta_el_borde(d.estante);
                d.pie = hasta_el_borde(d.pie);
            }
            d.biblioteca = Some(b);
        }
        if ancha || columna == Columna::Panel {
            let x = if ancha { lateral } else { 0 };
            let mut arriba = 0;
            if !ancha && buscando {
                d.buscador = Some(m.r(16, 12, an - 32, 36));
                arriba = 56;
            }
            d.panel = Some(hasta_el_borde(hasta_la_barra(m.r(x, arriba, 0, 0))));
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
            avance: r,
            transcurrido: r,
            total: r,
            buscador: None,
            biblioteca: None,
            pestanas: r,
            estante: r,
            pie: r,
            panel: None,
        }
    }

    /// Lleva la barra, armada desde arriba, a su lugar al pie de la ventana.
    fn bajar(&mut self, dy: i32) {
        for r in [
            &mut self.banda,
            &mut self.caratula,
            &mut self.titulo,
            &mut self.autores,
            &mut self.anterior,
            &mut self.alternar,
            &mut self.siguiente,
            &mut self.aleatorio,
            &mut self.repetir,
            &mut self.guardar,
            &mut self.cola,
            &mut self.spotify,
            &mut self.altavoz,
            &mut self.volumen,
            &mut self.avance,
            &mut self.transcurrido,
            &mut self.total,
        ] {
            r.y += dy;
        }
    }

    fn barra_de_uno(m: Medidas, an: i32) -> Self {
        const ALTO: i32 = 88;
        const CONTROLES: i32 = 334;
        let derecha = an - 12;
        let volumen = if an >= 1200 { 120 } else { 88 };
        let cola = derecha - volumen - 5 - 34 - 8 - 3 * 34;
        // Al centro de la ventana, salvo que al título le quede poco.
        let x = ((an - CONTROLES) / 2).max(312);
        let x0 = 104;
        let textos = x - 8 - x0;
        let caratula = m.r(0, 0, ALTO, ALTO);
        Self {
            banda: Rect::nuevo(0, 0, m.an, m.p(ALTO)),
            avance: Rect::nuevo(caratula.derecha(), 0, m.an - caratula.derecha(), m.p(ALTO)),
            caratula,
            titulo: m.r(x0, 21, textos, 23),
            autores: m.r(x0, 45, textos, 19),
            transcurrido: m.r(x, 33, 42, 22),
            aleatorio: m.r(x + 49, 25, 38, 38),
            anterior: m.r(x + 94, 24, 40, 40),
            alternar: m.r(x + 141, 18, 52, 52),
            siguiente: m.r(x + 200, 24, 40, 40),
            repetir: m.r(x + 247, 25, 38, 38),
            total: m.r(x + 292, 33, 42, 22),
            guardar: m.r(cola, 27, 34, 34),
            cola: m.r(cola + 34, 27, 34, 34),
            spotify: m.r(cola + 68, 27, 34, 34),
            altavoz: m.r(cola + 110, 27, 34, 34),
            volumen: m.r(derecha - volumen, 27, volumen, 34),
            ..Self::vacia(m)
        }
    }

    fn barra_de_dos(m: Medidas, an: i32) -> Self {
        const ALTO: i32 = 126;
        const CONTROLES: i32 = 188;
        let derecha = an - 12;
        let x0 = 84;
        let textos = derecha - 88 - 8 - x0;
        let y = 76;
        let cola = derecha - 100 - 4 - 72;
        let centro = (an - CONTROLES) / 2;
        let x = if centro + CONTROLES + 8 <= cola { centro } else { 8 };
        let banda = Rect::nuevo(0, 0, m.an, m.p(ALTO));
        Self {
            banda,
            avance: banda,
            caratula: m.r(0, 0, 72, 72),
            titulo: m.r(x0, 13, textos, 23),
            autores: m.r(x0, 37, textos, 19),
            guardar: m.r(derecha - 68, 6, 34, 34),
            spotify: m.r(derecha - 34, 6, 34, 34),
            transcurrido: m.r(derecha - 88, 44, 42, 20),
            total: m.r(derecha - 44, 44, 40, 20),
            aleatorio: m.r(x, y + 3, 36, 36),
            anterior: m.r(x + 36, y + 3, 36, 36),
            alternar: m.r(x + 72, y - 1, 44, 44),
            siguiente: m.r(x + 116, y + 3, 36, 36),
            repetir: m.r(x + 152, y + 3, 36, 36),
            cola: m.r(cola, y + 3, 36, 36),
            altavoz: m.r(cola + 36, y + 3, 36, 36),
            volumen: m.r(derecha - 100, y + 3, 100, 36),
            ..Self::vacia(m)
        }
    }

    pub fn escala_avance(&self, duracion_ms: u32) -> Avance {
        Avance { x: self.avance.x, ancho: self.avance.an, duracion_ms }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn todas() -> Vec<Distribucion> {
        let mut salida = Vec::new();
        for escala in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            for (an, al) in [
                (420, 480),
                (560, 700),
                (719, 600),
                (720, 480),
                (903, 600),
                (904, 600),
                (980, 700),
                (1920, 1080),
                (3840, 2160),
            ] {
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
    fn nada_se_sale_ni_se_encima_en_la_barra() {
        for d in todas() {
            let piezas = [
                d.caratula,
                d.titulo,
                d.autores,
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
            assert_eq!(d.banda.abajo(), d.m.al, "la barra va pegada abajo en {:?}", d.m);
            assert_eq!((d.caratula.an, d.caratula.derecha() <= d.titulo.x), (d.caratula.al, true));
            assert_eq!(d.avance.derecha(), d.m.an);
            assert!(d.titulo.an >= d.m.p(200), "queda poco lugar para el título en {:?}", d.m);
        }
    }

    #[test]
    fn las_columnas_llenan_la_ventana() {
        for d in todas() {
            let mut fondo = 0;
            for r in [d.biblioteca, d.panel].into_iter().flatten() {
                assert_eq!(r.abajo(), d.banda.y, "{:?}", d.m);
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
