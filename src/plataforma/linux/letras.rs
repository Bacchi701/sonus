//! Convierte texto en letras puestas en su lugar y las dibuja.
//!
//! Cada renglón se parte en tramos de una misma letra, escritura y sentido. Las medidas van en 64 avos de
//! píxel, como en los archivos de letra; las letras se dibujan una vez y se guardan.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use harfrust::{Buffer, Direction, Language, Script, ShapeOptions, ShapePlan, ShaperFont, unicode};
use skrifa::font::glyph::bitmap::Pixels;
use skrifa::{DrawMemory, Font, GlyphId, HintOptions, PathSink, RasterTarget, ScalerFont};
use unicode_bidi::{BidiClass, Level, ParagraphBidiInfo, bidi_class};
use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;
use zune_core::result::DecodingResult;
use zune_png::PngDecoder;

use super::fuentes::{Fuentes, Peso, Signo, idioma};
use crate::nucleo::escena::{Fuente, Lado, Medidor};
use crate::nucleo::geometria::{Color, Rect};
use crate::nucleo::lienzo::{Estampa, Lienzo, Mancha, Pluma};

fn peso(f: Fuente) -> Peso {
    match f {
        Fuente::Titulo | Fuente::TituloChico => Peso::Negrita,
        Fuente::Subtitulo | Fuente::CuerpoFuerte => Peso::Fuerte,
        Fuente::Cuerpo | Fuente::Menuda => Peso::Normal,
    }
}

/// Una letra en su lugar del renglón.
#[derive(Debug, Clone, Copy)]
struct Puesto {
    cara: usize,
    id: u32,
    /// Byte del texto donde empieza el grupo de signos que representa.
    letra: u32,
    x: i32,
    avance: i32,
    /// Lo que se aparta de su lugar, como un acento sobre su letra.
    corrida: (i32, i32),
    al_reves: bool,
}

/// Un renglón armado, en el orden en que se ve.
#[derive(Debug, Clone)]
pub struct Linea {
    puestos: Vec<Puesto>,
    fuente: Fuente,
    pub ancho: i32,
}

impl Linea {
    /// Lugares donde puede ir el cursor de texto: el byte y su distancia al comienzo.
    pub fn paradas(&self, texto: &str) -> Vec<(usize, i32)> {
        let mut grupos: Vec<(usize, i32, i32, bool)> = Vec::new();
        for p in &self.puestos {
            match grupos.last_mut() {
                Some(g) if g.0 == p.letra as usize => g.2 += p.avance,
                _ => grupos.push((p.letra as usize, p.x, p.avance, p.al_reves)),
            }
        }
        grupos.sort_by_key(|g| g.0);
        let mut salida = Vec::with_capacity(grupos.len() + 1);
        for (i, &(desde, x, an, al_reves)) in grupos.iter().enumerate() {
            let hasta = grupos.get(i + 1).map_or(texto.len(), |g| g.0);
            // Dos letras unidas en un dibujo se reparten su ancho.
            let mut union = Union::default();
            let mut comienzos: Vec<usize> = texto[desde..hasta]
                .char_indices()
                .filter_map(|(j, c)| (!union.pega(c)).then_some(desde + j))
                .collect();
            if comienzos.first() != Some(&desde) {
                comienzos.insert(0, desde);
            }
            let n = comienzos.len() as i32;
            salida.extend(comienzos.iter().enumerate().map(|(j, byte)| {
                let avance = an * j as i32 / n;
                (*byte, if al_reves { x + an - avance } else { x + avance })
            }));
        }
        salida.push((texto.len(), self.ancho));
        salida
    }
}

/// Reconoce los signos que no se separan del anterior.
#[derive(Default)]
struct Union {
    tras_unidor: bool,
    /// Letras de bandera seguidas: van de a dos.
    banderas: u32,
}

impl Union {
    fn pega(&mut self, c: char) -> bool {
        self.banderas = if matches!(c, '\u{1F1E6}'..='\u{1F1FF}') { self.banderas + 1 } else { 0 };
        let pegada = std::mem::replace(&mut self.tras_unidor, c == '\u{200D}');
        pegada || self.banderas.is_multiple_of(2) && self.banderas > 0 || es_agregado(c)
    }
}

/// El corte que sigue a otro. Un acento suelto o un emoji compuesto no se separan.
pub fn corte_siguiente(texto: &str, desde: usize) -> usize {
    let mut union = Union::default();
    let mut letras = texto[desde..].char_indices().map(|(i, c)| (i, union.pega(c)));
    letras.next();
    letras.find(|(_, pega)| !pega).map_or(texto.len(), |(i, _)| desde + i)
}

/// El corte anterior a otro.
pub fn corte_anterior(texto: &str, hasta: usize) -> usize {
    let mut corte = 0;
    while corte < hasta {
        let otro = corte_siguiente(texto, corte);
        if otro >= hasta {
            break;
        }
        corte = otro;
    }
    corte
}

/// Acentos sueltos, tonos de piel y signos que no se ven.
fn es_agregado(c: char) -> bool {
    match c {
        '\0'..='\u{A0}' => false,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' => true,
        '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' => true,
        '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFA0}' => true,
        '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0000}'..='\u{E0FFF}' => true,
        _ => bidi_class(c) == BidiClass::NSM,
    }
}

/// Signos que se dibujan a color aunque nadie lo pida.
fn es_dibujo(c: char) -> bool {
    matches!(c, '\u{1F000}'..='\u{1FAFF}')
}

/// `None` para lo que se usa en cualquier escritura, como los números.
fn escritura(c: char) -> Option<Script> {
    let e = unicode::script(c as u32);
    (![Script::COMMON, Script::INHERITED, Script::UNKNOWN].contains(&e)).then_some(e)
}

/// Letras que se leen de derecha a izquierda y marcas que cambian el sentido.
fn puede_ir_al_reves(c: char) -> bool {
    matches!(
        c,
        '\u{590}'..='\u{8FF}'
            | '\u{200F}'
            | '\u{202B}'
            | '\u{202E}'
            | '\u{2067}'
            | '\u{FB1D}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFE}'
            | '\u{10800}'..='\u{10FFF}'
            | '\u{1E800}'..='\u{1EFFF}'
    )
}

#[derive(Debug)]
struct Tramo {
    rango: Range<usize>,
    cara: usize,
    escritura: Option<Script>,
}

#[derive(PartialEq, Eq, Hash, Clone, Copy)]
struct Clave {
    cara: usize,
    id: u32,
    cuerpo: u32,
    cuarto: u8,
}

enum Dibujo {
    Mancha(Mancha),
    Estampa(Estampa),
}

type ClaveDePlan = (usize, Script, bool, Option<&'static str>);

pub struct Letras {
    escala: f32,
    taller: RefCell<Taller>,
}

struct Taller {
    fuentes: Fuentes,
    planes: Vec<(ClaveDePlan, ShapePlan)>,
    trazadores: Vec<(usize, u32, ScalerFont)>,
    dibujos: HashMap<Clave, Option<Rc<Dibujo>>>,
    bufer: Buffer,
    /// Ajusta el alto de las letras a los píxeles. En pantallas finas no hace falta y las deforma.
    ajustar: bool,
}

impl Letras {
    /// Letras dibujadas que se guardan antes de empezar de nuevo.
    pub const TOPE: usize = 2048;

    /// `None` si en el equipo no hay ninguna letra que sirva.
    pub fn nuevas(escala: f32) -> Option<Self> {
        let taller = Taller {
            fuentes: Fuentes::nuevas()?,
            planes: Vec::new(),
            trazadores: Vec::new(),
            dibujos: HashMap::new(),
            bufer: Buffer::new(),
            ajustar: escala < 1.5,
        };
        Some(Self { escala, taller: RefCell::new(taller) })
    }

    /// Alto de la letra en píxeles.
    fn cuerpo(&self, f: Fuente) -> u32 {
        (f.alto() as f32 * self.escala).round().max(1.0) as u32
    }

    pub fn linea(&self, texto: &str, fuente: Fuente) -> Linea {
        self.taller.borrow_mut().armar(texto, fuente, self.cuerpo(fuente))
    }

    /// El renglón entero si cabe en `limite`; si no, hasta donde quepa con puntos suspensivos.
    fn ajustada(&self, texto: &str, fuente: Fuente, limite: i32) -> Linea {
        let entera = self.linea(texto, fuente);
        if entera.ancho <= limite {
            return entera;
        }
        let mut quedan = limite - self.linea("…", fuente).ancho;
        let mut avances: Vec<(u32, i32)> = entera.puestos.iter().map(|p| (p.letra, p.avance)).collect();
        avances.sort_by_key(|a| a.0);
        let mut corte = 0;
        for grupo in avances.chunk_by(|a, b| a.0 == b.0) {
            corte = grupo[0].0 as usize;
            quedan -= grupo.iter().map(|a| a.1).sum::<i32>();
            if quedan < 0 {
                break;
            }
        }
        loop {
            let comienzo = texto[..corte].trim_end();
            let cortada = self.linea(&format!("{comienzo}…"), fuente);
            if cortada.ancho <= limite || comienzo.is_empty() {
                return cortada;
            }
            // Al juntarse con los puntos puede quedar un poco más ancha: se quita un grupo más.
            corte = avances.iter().rev().map(|a| a.0 as usize).find(|a| *a < comienzo.len()).unwrap_or(0);
        }
    }

    /// Línea donde se apoyan las letras de un texto centrado en vertical.
    pub fn apoyo(&self, r: Rect, fuente: Fuente) -> i32 {
        let taller = self.taller.borrow();
        let cara = &taller.fuentes.cara(taller.fuentes.principal(peso(fuente))).fuente;
        let cuerpo = self.cuerpo(fuente) as f32 / cara.units_per_em() as f32;
        let (sube, baja) =
            cara.metrics().h_line().map_or((0.8, -0.2), |l| (l.ascender.to_f32(), l.descender.to_f32()));
        r.y + ((r.al as f32 + (sube + baja) * cuerpo) / 2.0).round() as i32
    }

    /// Una línea de texto dentro de `r`. Quien llama limita el lienzo.
    pub fn escribir(
        &self,
        lienzo: &mut Lienzo,
        r: Rect,
        texto: &str,
        fuente: Fuente,
        color: Color,
        lado: Lado,
    ) {
        if texto.is_empty() || r.vacio() {
            return;
        }
        let linea = self.ajustada(texto, fuente, r.an * 64);
        let sobra = (r.an * 64 - linea.ancho).max(0) / 64;
        let corrida = match lado {
            Lado::Izquierda => 0,
            Lado::Centro => sobra / 2,
            Lado::Derecha => sobra,
        };
        self.poner(lienzo, &linea, (r.x + corrida) * 64, self.apoyo(r, fuente), color);
    }

    /// Dibuja un renglón con su comienzo en `x`, en 64 avos, y apoyado en la fila `y`.
    pub fn poner(&self, lienzo: &mut Lienzo, linea: &Linea, x: i32, y: i32, color: Color) {
        let mut taller = self.taller.borrow_mut();
        let cuerpo = self.cuerpo(linea.fuente);
        for p in &linea.puestos {
            // Al cuarto de píxel más cercano, para que las letras no se junten ni se separen de más.
            let lugar = (x + p.x + p.corrida.0 + 8) >> 4;
            let clave = Clave { cara: p.cara, id: p.id, cuerpo, cuarto: (lugar & 3) as u8 };
            let alto = y - ((p.corrida.1 + 32) >> 6);
            match taller.dibujo(clave).as_deref() {
                Some(Dibujo::Mancha(m)) => lienzo.mancha(m, lugar >> 2, alto, color),
                Some(Dibujo::Estampa(e)) => lienzo.estampa(e, lugar >> 2, alto),
                None => {}
            }
        }
    }

    #[cfg(test)]
    fn dibujos(&self) -> usize {
        self.taller.borrow().dibujos.len()
    }
}

impl Medidor for Letras {
    fn ancho(&self, texto: &str, fuente: Fuente) -> i32 {
        // Hacia arriba: en una caja de este ancho el texto cabe entero.
        (self.linea(texto, fuente).ancho + 63) >> 6
    }
}

impl Taller {
    fn armar(&mut self, texto: &str, fuente: Fuente, cuerpo: u32) -> Linea {
        let mut linea = Linea { puestos: Vec::with_capacity(texto.len()), fuente, ancho: 0 };
        if texto.is_empty() {
            return linea;
        }
        let idioma = if texto.is_ascii() { None } else { idioma(texto) };
        let tramos = self.tramos(texto, peso(fuente), idioma);
        if !texto.chars().any(puede_ir_al_reves) {
            for t in &tramos {
                self.formar(texto, t, t.rango.clone(), false, idioma, cuerpo, &mut linea);
            }
            return linea;
        }
        let sentidos = ParagraphBidiInfo::new(texto, Some(Level::ltr()));
        let (niveles, orden) = sentidos.visual_runs(0..texto.len());
        for visto in orden {
            let al_reves = niveles[visto.start].is_rtl();
            let mut dentro: Vec<(&Tramo, Range<usize>)> = tramos
                .iter()
                .map(|t| (t, t.rango.start.max(visto.start)..t.rango.end.min(visto.end)))
                .filter(|(_, r)| !r.is_empty())
                .collect();
            if al_reves {
                dentro.reverse();
            }
            for (t, rango) in dentro {
                self.formar(texto, t, rango, al_reves, idioma, cuerpo, &mut linea);
            }
        }
        linea
    }

    /// Parte el texto donde cambia la letra que hace falta o la escritura.
    fn tramos(&mut self, texto: &str, peso: Peso, idioma: Option<&'static str>) -> Vec<Tramo> {
        let principal = self.fuentes.principal(peso);
        let mut salida: Vec<Tramo> = Vec::new();
        let mut union = Union::default();
        let mut signos = texto.char_indices().peekable();
        while let Some((i, c)) = signos.next() {
            let fin = i + c.len_utf8();
            let pegada = union.pega(c);
            if pegada && let Some(t) = salida.last_mut() {
                t.rango.end = fin;
                continue;
            }
            let sigue = signos.peek().map(|s| s.1);
            let dibujo = sigue == Some('\u{FE0F}') || es_dibujo(c) && sigue != Some('\u{FE0E}');
            let cara = if dibujo {
                self.fuentes.para(peso, Signo { letra: c, dibujo, idioma }).unwrap_or(principal)
            } else if c.is_ascii() || c.is_control() {
                principal
            } else {
                self.fuentes.para(peso, Signo { letra: c, dibujo, idioma }).unwrap_or(principal)
            };
            let escritura = escritura(c);
            match salida.last_mut() {
                Some(t)
                    if t.cara == cara
                        && (t.escritura == escritura || escritura.is_none() || t.escritura.is_none()) =>
                {
                    t.rango.end = fin;
                    t.escritura = t.escritura.or(escritura);
                }
                _ => salida.push(Tramo { rango: i..fin, cara, escritura }),
            }
        }
        salida
    }

    fn formar(
        &mut self,
        texto: &str,
        tramo: &Tramo,
        rango: Range<usize>,
        al_reves: bool,
        idioma: Option<&'static str>,
        cuerpo: u32,
        linea: &mut Linea,
    ) {
        let escritura = tramo.escritura.unwrap_or(Script::LATIN);
        let sentido = if al_reves { Direction::RightToLeft } else { Direction::LeftToRight };
        let lengua = idioma.and_then(Language::new);
        let fuente = &self.fuentes.cara(tramo.cara).fuente;
        let clave = (tramo.cara, escritura, al_reves, idioma);
        let plan = match self.planes.iter().position(|(c, _)| *c == clave) {
            Some(i) => &self.planes[i].1,
            None => {
                let plan = ShapePlan::new(fuente, sentido, Some(escritura), lengua.as_ref(), &[]);
                self.planes.push((clave, plan));
                &self.planes[self.planes.len() - 1].1
            }
        };
        let b = &mut self.bufer;
        b.clear();
        for (i, c) in texto[rango.clone()].char_indices() {
            let c = if c.is_control() { ' ' } else { c };
            b.push(c as u32, (rango.start + i) as u32);
        }
        b.set_direction(sentido);
        b.set_script(Some(escritura));
        b.set_language(lengua);
        let letra = ShaperFont::new(fuente).with_scale(cuerpo as i32 * 64);
        if harfrust::shape(&letra, b, ShapeOptions::new().plan(Some(plan))).is_err() {
            return;
        }
        for (signo, lugar) in b.glyph_infos().iter().zip(b.glyph_positions()) {
            linea.puestos.push(Puesto {
                cara: tramo.cara,
                id: signo.glyph_id,
                letra: signo.cluster,
                x: linea.ancho,
                avance: lugar.x_advance,
                corrida: (lugar.x_offset, lugar.y_offset),
                al_reves,
            });
            linea.ancho += lugar.x_advance;
        }
    }

    fn dibujo(&mut self, clave: Clave) -> Option<Rc<Dibujo>> {
        if let Some(d) = self.dibujos.get(&clave) {
            return d.clone();
        }
        if self.dibujos.len() >= Letras::TOPE {
            self.dibujos.clear();
        }
        let dibujo = self.dibujar(clave).map(Rc::new);
        self.dibujos.insert(clave, dibujo.clone());
        dibujo
    }

    fn dibujar(&mut self, clave: Clave) -> Option<Dibujo> {
        let id = GlyphId::new(clave.id);
        let cara = self.fuentes.cara(clave.cara);
        if cara.color {
            return estampar(&cara.fuente, id, clave.cuerpo as f32).map(Dibujo::Estampa);
        }
        let conocido = self.trazadores.iter().position(|t| (t.0, t.1) == (clave.cara, clave.cuerpo));
        let i = conocido.unwrap_or_else(|| {
            let (fuente, cuerpo) = (cara.fuente.clone(), clave.cuerpo as f32);
            let trazador = match self.ajustar {
                true => {
                    ScalerFont::hinted(fuente, cuerpo, HintOptions::auto().with_target(RasterTarget::Light))
                }
                false => ScalerFont::unhinted(fuente, Some(cuerpo)),
            };
            self.trazadores.push((clave.cara, clave.cuerpo, trazador));
            self.trazadores.len() - 1
        });
        let mut trazo = Trazo { pluma: Pluma::default(), corrida: clave.cuarto as f32 / 4.0 };
        self.trazadores[i].2.outline(id)?.draw(DrawMemory::Scratch, &mut trazo).ok()?;
        trazo.pluma.manchar().map(Dibujo::Mancha)
    }
}

/// Recibe el contorno de una letra, que viene con la vertical hacia arriba.
struct Trazo {
    pluma: Pluma,
    corrida: f32,
}

impl PathSink for Trazo {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pluma.mover(x + self.corrida, -y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.pluma.linea(x + self.corrida, -y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let d = self.corrida;
        self.pluma.curva2((cx + d, -cy), (x + d, -y));
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let d = self.corrida;
        self.pluma.curva3((ax + d, -ay), (bx + d, -by), (x + d, -y));
    }

    fn close(&mut self) {
        self.pluma.cerrar();
    }
}

// ---- Emojis --------------------------------------------------------------------------------------

/// Las letras de emojis traen cada uno como una imagen grande: se reduce al tamaño del texto.
fn estampar(fuente: &Font, id: GlyphId, cuerpo: f32) -> Option<Estampa> {
    let signo = fuente.bitmap_strikes().select_bitmap(id, Some(cuerpo))?;
    let Pixels::Png(png) = signo.pixels() else { return None };
    let opciones = DecoderOptions::default()
        .set_max_width(1024)
        .set_max_height(1024)
        .png_set_strip_to_8bit(true)
        .png_set_add_alpha_channel(true);
    let mut lector = PngDecoder::new_with_options(ZCursor::new(png), opciones);
    let DecodingResult::U8(rgba) = lector.decode().ok()? else { return None };
    let (an, al) = lector.dimensions()?;
    if rgba.len() != an * al * 4 {
        return None;
    }
    let factor = cuerpo / signo.ppem_y() as f32;
    let medir = |n: usize| (n as f32 * factor).round().max(1.0) as usize;
    let caja = signo.extents();
    let a_pixeles = cuerpo / fuente.units_per_em() as f32;
    Some(Estampa {
        x: (caja.x_bearing * a_pixeles).round() as i32,
        y: -(caja.y_bearing * a_pixeles).round() as i32,
        ancho: medir(an) as u32,
        alto: medir(al) as u32,
        pixeles: reducir(&rgba, (an, al), (medir(an), medir(al))),
    })
}

/// Cada punto promedia el área de la imagen que le toca. Entrega los colores multiplicados por su opacidad.
fn reducir(rgba: &[u8], (an, al): (usize, usize), (an2, al2): (usize, usize)) -> Box<[u32]> {
    // Qué píxeles toca el punto `i` y cuánto de cada uno.
    let parte = |i: usize, n: usize, origen: usize| {
        let paso = origen as f32 / n as f32;
        let (desde, hasta) = (i as f32 * paso, (i + 1) as f32 * paso);
        (desde as usize..(hasta.ceil() as usize).min(origen))
            .map(move |p| (p, (hasta.min((p + 1) as f32) - desde.max(p as f32)).max(0.0)))
    };
    let mut salida = Vec::with_capacity(an2 * al2);
    for y in 0..al2 {
        for x in 0..an2 {
            let (mut suma, mut total) = ([0.0_f32; 4], 0.0);
            for (py, alto) in parte(y, al2, al) {
                for (px, ancho) in parte(x, an2, an) {
                    let p = &rgba[(py * an + px) * 4..][..4];
                    let (peso, alfa) = (alto * ancho, p[3] as f32 / 255.0);
                    for i in 0..3 {
                        suma[i] += p[i] as f32 * alfa * peso;
                    }
                    suma[3] += p[3] as f32 * peso;
                    total += peso;
                }
            }
            let [r, g, b, a] = suma.map(|s| (s / total + 0.5) as u32);
            salida.push(a << 24 | r.min(a) << 16 | g.min(a) << 8 | b.min(a));
        }
    }
    salida.into()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const NEGRO: Color = 0;
    const BLANCO: Color = 0xFFFFFF;

    fn letras(escala: f32) -> Letras {
        Letras::nuevas(escala).expect("hace falta fontconfig y una letra instalada")
    }

    /// Escribe en negro sobre blanco y devuelve los píxeles.
    fn escrito(l: &Letras, an: i32, al: i32, r: Rect, texto: &str, f: Fuente, lado: Lado) -> Vec<Color> {
        let mut p = vec![BLANCO; (an * al) as usize];
        let mut lienzo = Lienzo::nuevo(&mut p, Rect::nuevo(0, 0, an, al));
        lienzo.recortar(r);
        l.escribir(&mut lienzo, r, texto, f, NEGRO, lado);
        p
    }

    /// Caja que ocupa la tinta.
    fn tinta(p: &[Color], an: i32) -> Rect {
        let puntos = p.iter().enumerate().filter(|(_, c)| (**c & 0xFF) < 0x80);
        let puntos = puntos.map(|(i, _)| (i as i32 % an, i as i32 / an));
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, 0, 0);
        for (x, y) in puntos {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
        if x1 == 0 { Rect::default() } else { Rect::nuevo(x0, y0, x1 - x0, y1 - y0) }
    }

    #[test]
    fn mide_y_crece_con_la_escala() {
        let (uno, dos) = (letras(1.0), letras(2.0));
        for f in Fuente::TODAS {
            let (a, b) = (uno.ancho("Gracias a la vida", f), dos.ancho("Gracias a la vida", f));
            assert!(a > 40 && (2 * a - 2..=2 * a + 2).contains(&b), "{f:?} {a} {b}");
            assert_eq!(uno.ancho("", f), 0);
        }
        // Lo que no está en la letra principal igual se mide.
        assert!(uno.ancho("さくら", Fuente::Titulo) > 60);
        assert!(uno.ancho("🔥", Fuente::Titulo) > 20);
    }

    #[test]
    fn los_acentos_sueltos_no_ocupan_lugar() {
        let l = letras(1.0);
        let f = Fuente::Titulo;
        assert_eq!(l.ancho("e\u{301}", f), l.ancho("é", f));
        // Lo que no se ve tampoco.
        assert_eq!(l.ancho("a\u{200B}\u{2060}b\u{FEFF}", f), l.ancho("ab", f));
        // Un salto o un tabulador es un espacio: es una sola línea.
        assert_eq!(l.ancho("a\nb", f), l.ancho("a b", f));
    }

    #[test]
    fn el_texto_queda_centrado_en_vertical() {
        for escala in [1.0, 1.25, 1.5, 2.0] {
            let l = letras(escala);
            for f in Fuente::TODAS {
                let al = (f.renglon() as f32 * escala) as i32;
                let r = Rect::nuevo(10, 5, 200, al);
                let t = tinta(&escrito(&l, 220, al + 10, r, "HxH", f, Lado::Izquierda), 220);
                let (arriba, abajo) = (t.y - r.y, r.abajo() - t.abajo());
                assert!(
                    (arriba - abajo).abs() as f32 <= 0.16 * f.alto() as f32 * escala + 1.0,
                    "{f:?} {escala} {t:?}"
                );
            }
        }
    }

    #[test]
    fn se_alinea_a_cada_lado() {
        let l = letras(1.0);
        let r = Rect::nuevo(20, 0, 160, 40);
        let caja = |lado| tinta(&escrito(&l, 200, 40, r, "HolaH", Fuente::Titulo, lado), 200);
        let (izq, centro, der) = (caja(Lado::Izquierda), caja(Lado::Centro), caja(Lado::Derecha));
        assert!((20..=24).contains(&izq.x), "{izq:?}");
        assert!((176..=180).contains(&der.derecha()), "{der:?}");
        let (antes, despues) = (centro.x - r.x, r.derecha() - centro.derecha());
        assert!((antes - despues).abs() <= 2, "{centro:?}");
    }

    #[test]
    fn lo_que_no_cabe_termina_en_puntos() {
        let l = letras(1.0);
        let f = Fuente::CuerpoFuerte;
        let texto = "El derecho de vivir en paz";
        let justo = l.ancho(texto, f);
        let entero = l.ajustada(texto, f, justo * 64);
        assert_eq!(entero.ancho, l.linea(texto, f).ancho, "si cabe justo no se corta");
        for an in [justo - 1, justo / 2, justo / 3, 20] {
            let cortada = l.ajustada(texto, f, an * 64);
            assert!(cortada.ancho <= an * 64 && cortada.ancho > (an - 16) * 64, "{an} {}", cortada.ancho);
            assert_eq!(cortada.puestos.last().unwrap().id, l.linea("…", f).puestos[0].id);
        }
        // Ni un acento suelto ni una familia de emojis se parten por la mitad.
        for texto in ["ae\u{301}e\u{301}e\u{301}", "a👨‍👩‍👧‍👦👨‍👩‍👧‍👦"] {
            let entera = l.linea(texto, f).ancho;
            for an in 1..entera / 64 {
                let cortada = l.ajustada(texto, f, an * 64);
                let raros = cortada.puestos.iter().filter(|p| p.id == 0).count();
                assert_eq!(raros, 0, "{texto} {an}");
            }
        }
        // Donde no cabe nada, nada se sale.
        let r = Rect::nuevo(10, 0, 3, 20);
        let p = escrito(&l, 60, 20, r, texto, f, Lado::Izquierda);
        assert!(p.iter().enumerate().all(|(i, c)| *c == BLANCO || (10..13).contains(&(i % 60))));
    }

    #[test]
    fn el_hebreo_va_de_derecha_a_izquierda() {
        let l = letras(1.0);
        let linea = l.linea("a שלום b", Fuente::Cuerpo);
        let x = |byte: u32| linea.puestos.iter().find(|p| p.letra == byte).unwrap().x;
        // La primera letra hebrea (byte 2) queda a la derecha de la última (byte 8).
        assert!(x(0) < x(8) && x(8) < x(2) && x(2) < x(11), "{:?}", linea.puestos);
        // El cursor entra a la palabra por la derecha y avanza hacia la izquierda.
        let paradas = linea.paradas("a שלום b");
        assert_eq!(paradas.iter().map(|p| p.0).collect::<Vec<_>>(), [0, 1, 2, 4, 6, 8, 10, 11, 12]);
        assert!(paradas[2].1 > paradas[3].1 && paradas[3].1 > paradas[5].1, "{paradas:?}");
    }

    #[test]
    fn el_arabe_se_une() {
        let l = letras(1.0);
        // La misma letra sola y en medio de una palabra no es el mismo dibujo.
        let suelta = l.linea("ه", Fuente::Cuerpo).puestos[0].id;
        let unidas = l.linea("ههه", Fuente::Cuerpo);
        assert_eq!(unidas.puestos.len(), 3);
        assert!(unidas.puestos.iter().all(|p| p.id != suelta && p.id != 0), "{:?}", unidas.puestos);
    }

    #[test]
    fn el_cursor_para_antes_de_cada_letra() {
        let l = letras(1.5);
        let paradas = |texto: &str| l.linea(texto, Fuente::Cuerpo).paradas(texto);
        for texto in ["Violeta Parra", "oficina ﬁ", "さくら 🔥 fin"] {
            let p = paradas(texto);
            assert_eq!(p[0], (0, 0));
            assert_eq!(*p.last().unwrap(), (texto.len(), l.linea(texto, Fuente::Cuerpo).ancho));
            let bytes: Vec<usize> = texto.char_indices().map(|(i, _)| i).chain([texto.len()]).collect();
            assert_eq!(p.iter().map(|p| p.0).collect::<Vec<_>>(), bytes, "{texto}");
            assert!(p.windows(2).all(|p| p[0].1 < p[1].1), "{texto} {p:?}");
        }
        // Dentro de una letra con acento suelto, de un emoji compuesto o de una bandera no hay parada.
        for (texto, bytes) in [("e\u{301}x", vec![0, 3, 4]), ("👨‍👩‍👧x", vec![0, 18, 19]), ("🇨🇱x", vec![0, 8, 9])]
        {
            assert_eq!(paradas(texto).iter().map(|p| p.0).collect::<Vec<_>>(), bytes, "{texto}");
        }
        assert_eq!(paradas(""), [(0, 0)]);
    }

    #[test]
    fn los_emojis_salen_a_color() {
        let l = letras(1.0);
        let r = Rect::nuevo(0, 0, 60, 40);
        let p = escrito(&l, 60, 40, r, "🔥", Fuente::Titulo, Lado::Izquierda);
        let color = p.iter().filter(|c| {
            let (r, g, b) = ((**c >> 16) as i32, (**c >> 8 & 0xFF) as i32, (**c & 0xFF) as i32);
            (r - b).abs() > 60 || (r - g).abs() > 60
        });
        assert!(color.count() > 100);
        let caja = tinta(&p, 60);
        assert!(caja.y >= 2 && caja.abajo() <= 38, "{caja:?}");
    }

    #[test]
    fn la_memoria_de_dibujos_tiene_tope() {
        let l = letras(1.0);
        let mut p = vec![0; 64 * 40];
        let mut lienzo = Lienzo::nuevo(&mut p, Rect::nuevo(0, 0, 64, 40));
        for c in ('\u{4E00}'..'\u{9FFF}').take(5000) {
            l.escribir(
                &mut lienzo,
                Rect::nuevo(0, 0, 64, 40),
                &c.to_string(),
                Fuente::Menuda,
                BLANCO,
                Lado::Izquierda,
            );
        }
        assert!((1..=Letras::TOPE).contains(&l.dibujos()), "{}", l.dibujos());
    }
}
