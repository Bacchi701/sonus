//! Dibujo por software con bordes suaves.
//!
//! Se dibuja sobre una franja de la ventana, no sobre la ventana entera: así el búfer mide siempre
//! lo mismo aunque la pantalla sea 4K. Las coordenadas son las de la ventana; el lienzo recorta.

use super::geometria::{Color, Rect, mezclar};

/// Carátula ya escalada al tamaño en que se muestra.
#[derive(Debug, Clone, PartialEq)]
pub struct Imagen {
    pub ancho: u32,
    pub alto: u32,
    pub pixeles: Vec<Color>,
}

/// Figura formada por contornos cerrados.
#[derive(Debug, Clone, Default)]
pub struct Trazo {
    contornos: Vec<Vec<(f32, f32)>>,
}

impl Trazo {
    pub fn nuevo() -> Self {
        Self::default()
    }

    /// Agrega un contorno orientándolo siempre igual, para que las piezas se sumen y no se resten.
    fn pieza(&mut self, mut puntos: Vec<(f32, f32)>) {
        let area: f32 = (0..puntos.len())
            .map(|i| {
                let (a, b) = (puntos[i], puntos[(i + 1) % puntos.len()]);
                a.0 * b.1 - b.0 * a.1
            })
            .sum();
        if area < 0.0 {
            puntos.reverse();
        }
        self.contornos.push(puntos);
    }

    pub fn poligono(mut self, puntos: &[(f32, f32)]) -> Self {
        self.pieza(puntos.to_vec());
        self
    }

    pub fn circulo(mut self, x: f32, y: f32, radio: f32) -> Self {
        self.pieza(circunferencia(x, y, radio));
        self
    }

    /// Línea quebrada con puntas y uniones redondas.
    pub fn linea(mut self, puntos: &[(f32, f32)], grosor: f32) -> Self {
        let mitad = grosor / 2.0;
        for par in puntos.windows(2) {
            let ((x0, y0), (x1, y1)) = (par[0], par[1]);
            let largo = (x1 - x0).hypot(y1 - y0);
            if largo > 0.0 {
                let (nx, ny) = (-(y1 - y0) / largo * mitad, (x1 - x0) / largo * mitad);
                self.pieza(vec![
                    (x0 + nx, y0 + ny),
                    (x1 + nx, y1 + ny),
                    (x1 - nx, y1 - ny),
                    (x0 - nx, y0 - ny),
                ]);
            }
        }
        for &(x, y) in puntos {
            self.pieza(circunferencia(x, y, mitad));
        }
        self
    }

    /// Línea quebrada con puntas rectas y esquinas vivas.
    pub fn angulos(mut self, puntos: &[(f32, f32)], grosor: f32) -> Self {
        let lado = |signo: f32| {
            let direccion = |i: usize| {
                let (a, b) = (puntos[i], puntos[i + 1]);
                let largo = (b.0 - a.0).hypot(b.1 - a.1);
                ((b.0 - a.0) / largo, (b.1 - a.1) / largo)
            };
            let ultimo = puntos.len() - 1;
            (0..=ultimo).map(move |i| {
                let (a, b) = (direccion(i.max(1) - 1), direccion(i.min(ultimo - 1)));
                // En una esquina, el borde queda donde se juntan los de los dos tramos.
                let medio = signo * grosor / 2.0 / (1.0 + a.0 * b.0 + a.1 * b.1);
                (puntos[i].0 - (a.1 + b.1) * medio, puntos[i].1 + (a.0 + b.0) * medio)
            })
        };
        let borde: Vec<_> = lado(1.0).chain(lado(-1.0).collect::<Vec<_>>().into_iter().rev()).collect();
        self.pieza(borde);
        self
    }

    /// Arco de circunferencia con grosor, en grados, en el sentido de las agujas del reloj.
    pub fn arco(self, x: f32, y: f32, radio: f32, desde: f32, hasta: f32, grosor: f32) -> Self {
        let pasos = ((hasta - desde).abs() / 12.0).ceil().max(2.0) as usize;
        let puntos: Vec<_> = (0..=pasos)
            .map(|i| {
                let a = (desde + (hasta - desde) * i as f32 / pasos as f32).to_radians();
                (x + radio * a.cos(), y + radio * a.sin())
            })
            .collect();
        self.linea(&puntos, grosor)
    }

    /// Los contornos como la ruta de un SVG, agrandados y corridos hasta (x, y).
    pub fn como_svg(&self, x: f32, y: f32, escala: f32) -> String {
        let punto = |i: usize, p: &(f32, f32)| {
            let orden = if i == 0 { 'M' } else { 'L' };
            format!("{orden}{:.2} {:.2}", x + p.0 * escala, y + p.1 * escala)
        };
        let contorno =
            |c: &Vec<(f32, f32)>| c.iter().enumerate().map(|(i, p)| punto(i, p)).collect::<String>();
        self.contornos.iter().map(|c| contorno(c) + "Z").collect()
    }

    /// Lee la ruta de un SVG. Solo entiende las órdenes que usan los iconos incluidos.
    pub fn svg(mut self, ruta: &str) -> Self {
        let mut n = Numeros { resto: ruta };
        let mut orden = b'M';
        let (mut x, mut y) = (0.0, 0.0);
        let mut inicio = (0.0, 0.0);
        let mut control = (0.0, 0.0);
        let mut actual: Vec<(f32, f32)> = Vec::new();
        while let Some(nueva) = n.orden_o_sigue(orden) {
            orden = nueva;
            let relativa = orden.is_ascii_lowercase();
            let (bx, by) = if relativa { (x, y) } else { (0.0, 0.0) };
            let mut sin_control = true;
            match orden.to_ascii_uppercase() {
                b'M' => {
                    if actual.len() > 2 {
                        self.contornos.push(std::mem::take(&mut actual));
                    }
                    actual.clear();
                    (x, y) = (bx + n.valor(), by + n.valor());
                    inicio = (x, y);
                    actual.push((x, y));
                    // Los pares que siguen a un M son líneas.
                    orden = if relativa { b'l' } else { b'L' };
                }
                b'L' => {
                    (x, y) = (bx + n.valor(), by + n.valor());
                    actual.push((x, y));
                }
                b'H' => {
                    x = bx + n.valor();
                    actual.push((x, y));
                }
                b'V' => {
                    y = by + n.valor();
                    actual.push((x, y));
                }
                letra @ (b'C' | b'S') => {
                    let c1 = if letra == b'C' {
                        (bx + n.valor(), by + n.valor())
                    } else {
                        (2.0 * x - control.0, 2.0 * y - control.1)
                    };
                    let c2 = (bx + n.valor(), by + n.valor());
                    let fin = (bx + n.valor(), by + n.valor());
                    curva(&mut actual, (x, y), c1, c2, fin);
                    (x, y) = fin;
                    control = c2;
                    sin_control = false;
                }
                b'Z' => {
                    if actual.len() > 2 {
                        self.contornos.push(std::mem::take(&mut actual));
                    }
                    actual.clear();
                    (x, y) = inicio;
                    actual.push((x, y));
                }
                _ => break,
            }
            if sin_control {
                control = (x, y);
            }
        }
        if actual.len() > 2 {
            self.contornos.push(actual);
        }
        self
    }
}

struct Numeros<'a> {
    resto: &'a str,
}

impl Numeros<'_> {
    fn limpiar(&mut self) {
        self.resto = self.resto.trim_start_matches([' ', ',', '\n', '\t']);
    }

    fn orden_o_sigue(&mut self, anterior: u8) -> Option<u8> {
        self.limpiar();
        let c = *self.resto.as_bytes().first()?;
        if c.is_ascii_alphabetic() {
            self.resto = &self.resto[1..];
            return Some(c);
        }
        // Después de cerrar tiene que venir otra orden: repetirla no consumiría nada.
        (!matches!(anterior, b'z' | b'Z')).then_some(anterior)
    }

    fn valor(&mut self) -> f32 {
        self.limpiar();
        let b = self.resto.as_bytes();
        let mut i = usize::from(matches!(b.first(), Some(b'-' | b'+')));
        let mut punto = false;
        while let Some(c) = b.get(i) {
            match c {
                b'0'..=b'9' => {}
                b'.' if !punto => punto = true,
                _ => break,
            }
            i += 1;
        }
        let (numero, resto) = self.resto.split_at(i);
        self.resto = resto;
        numero.parse().unwrap_or(0.0)
    }
}

fn curva(salida: &mut Vec<(f32, f32)>, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) {
    const PASOS: usize = 12;
    for i in 1..=PASOS {
        let t = i as f32 / PASOS as f32;
        let u = 1.0 - t;
        let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        salida.push((a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0, a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1));
    }
}

fn circunferencia(x: f32, y: f32, radio: f32) -> Vec<(f32, f32)> {
    let lados = (radio.sqrt() * 14.0).clamp(12.0, 96.0) as usize;
    (0..lados)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / lados as f32;
            (x + radio * a.cos(), y + radio * a.sin())
        })
        .collect()
}

/// Acumula el área que cada borde cubre en cada píxel. Al recorrer una fila de izquierda a derecha,
/// la suma da la cobertura exacta, sin repetir el dibujo varias veces para suavizar.
struct Cobertura {
    ancho: usize,
    alto: usize,
    area: Vec<f32>,
}

impl Cobertura {
    fn nueva(ancho: usize, alto: usize) -> Self {
        Self { ancho, alto, area: vec![0.0; (ancho + 2) * alto] }
    }

    fn borde(&mut self, a: (f32, f32), b: (f32, f32)) {
        if a.1 == b.1 {
            return;
        }
        let (signo, a, b) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
        let pendiente = (b.0 - a.0) / (b.1 - a.1);
        let tope = self.ancho as f32;
        let desde = a.1.max(0.0) as usize;
        let hasta = (b.1.ceil().max(0.0) as usize).min(self.alto);
        for fila in desde..hasta {
            let y0 = (fila as f32).max(a.1);
            let y1 = ((fila + 1) as f32).min(b.1);
            let dy = y1 - y0;
            if dy <= 0.0 {
                continue;
            }
            let x0 = (a.0 + (y0 - a.1) * pendiente).clamp(0.0, tope);
            let x1 = (a.0 + (y1 - a.1) * pendiente).clamp(0.0, tope);
            let (izq, der) = if x0 < x1 { (x0, x1) } else { (x1, x0) };
            let base = fila * (self.ancho + 2);
            let altura = dy * signo;
            let primera = izq as usize;
            let ultima = der as usize;
            if primera == ultima {
                // Todo el tramo cae en la misma columna.
                let medio = (izq + der) / 2.0 - primera as f32;
                self.area[base + primera] += altura * (1.0 - medio);
                self.area[base + primera + 1] += altura * medio;
            } else {
                // El tramo cruza columnas: se reparte según cuánto recorre en cada una.
                let por_columna = altura / (der - izq);
                let mut x = izq;
                for columna in primera..=ultima {
                    let fin = der.min((columna + 1) as f32);
                    let trozo = (fin - x) * por_columna;
                    let medio = (x + fin) / 2.0 - columna as f32;
                    self.area[base + columna] += trozo * (1.0 - medio);
                    self.area[base + columna + 1] += trozo * medio;
                    x = fin;
                }
            }
        }
    }
}

/// Letra ya convertida en opacidades. `x` e `y` dicen cuánto se corre respecto de su origen.
#[derive(Debug, Clone, PartialEq)]
pub struct Mancha {
    pub x: i32,
    pub y: i32,
    pub ancho: u32,
    pub alto: u32,
    pub alfa: Box<[u8]>,
}

/// Dibujo a color con transparencia, como un emoji: `0xAARRGGBB` ya multiplicado por su opacidad.
#[derive(Debug, Clone, PartialEq)]
pub struct Estampa {
    pub x: i32,
    pub y: i32,
    pub ancho: u32,
    pub alto: u32,
    pub pixeles: Box<[u32]>,
}

/// Recorre el contorno de una letra, en píxeles y con la vertical hacia abajo, y lo convierte en mancha.
#[derive(Default)]
pub struct Pluma {
    tramos: Vec<[(f32, f32); 2]>,
    inicio: (f32, f32),
    punto: (f32, f32),
}

impl Pluma {
    /// Lo más que una curva puede apartarse de las rectas que la reemplazan, en píxeles.
    const ERROR: f32 = 0.05;
    /// Ninguna letra de la app se acerca a este tamaño: más grande es un archivo dañado.
    const TOPE: f32 = 1024.0;

    pub fn mover(&mut self, x: f32, y: f32) {
        self.cerrar();
        self.inicio = (x, y);
        self.punto = (x, y);
    }

    pub fn linea(&mut self, x: f32, y: f32) {
        self.tramos.push([self.punto, (x, y)]);
        self.punto = (x, y);
    }

    pub fn curva2(&mut self, c: (f32, f32), fin: (f32, f32)) {
        let p = self.punto;
        let n = Self::pasos(0.25, p, c, fin);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, d) = (u * u, 2.0 * u * t, t * t);
            self.linea(a * p.0 + b * c.0 + d * fin.0, a * p.1 + b * c.1 + d * fin.1);
        }
    }

    pub fn curva3(&mut self, c1: (f32, f32), c2: (f32, f32), fin: (f32, f32)) {
        let p = self.punto;
        let n = Self::pasos(0.75, p, c1, c2).max(Self::pasos(0.75, c1, c2, fin));
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.linea(a * p.0 + b * c1.0 + c * c2.0 + d * fin.0, a * p.1 + b * c1.1 + c * c2.1 + d * fin.1);
        }
    }

    pub fn cerrar(&mut self) {
        if self.punto != self.inicio {
            self.linea(self.inicio.0, self.inicio.1);
        }
    }

    /// Rectas que hacen falta según cuánto se dobla la curva.
    fn pasos(factor: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> usize {
        let doblez = (a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1);
        ((factor * doblez / Self::ERROR).sqrt().ceil() as usize).clamp(1, 32)
    }

    /// `None` si no encierra nada, como un espacio.
    pub fn manchar(mut self) -> Option<Mancha> {
        self.cerrar();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in self.tramos.iter().flatten() {
            if x.abs().max(y.abs()) > Self::TOPE || x.is_nan() || y.is_nan() {
                return None;
            }
            (x0, y0) = (x0.min(x), y0.min(y));
            (x1, y1) = (x1.max(x), y1.max(y));
        }
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let (x, y) = (x0.floor(), y0.floor());
        let mut c = Cobertura::nueva((x1.ceil() - x) as usize, (y1.ceil() - y) as usize);
        for [a, b] in &self.tramos {
            c.borde((a.0 - x, a.1 - y), (b.0 - x, b.1 - y));
        }
        let mut alfa = Vec::with_capacity(c.ancho * c.alto);
        for fila in c.area.chunks_exact(c.ancho + 2) {
            let mut suma = 0.0;
            alfa.extend(fila[..c.ancho].iter().map(|area| {
                suma += area;
                (suma.abs().min(1.0) * 255.0 + 0.5) as u8
            }));
        }
        Some(Mancha {
            x: x as i32,
            y: y as i32,
            ancho: c.ancho as u32,
            alto: c.alto as u32,
            alfa: alfa.into(),
        })
    }
}

pub struct Lienzo<'a> {
    pixeles: &'a mut [Color],
    /// Zona de la ventana que representa este búfer.
    zona: Rect,
    recorte: Rect,
}

impl<'a> Lienzo<'a> {
    pub fn nuevo(pixeles: &'a mut [Color], zona: Rect) -> Self {
        assert!(pixeles.len() >= (zona.an.max(0) as usize) * (zona.al.max(0) as usize));
        Self { pixeles, zona, recorte: zona }
    }

    pub fn recortar(&mut self, r: Rect) {
        self.recorte = self.zona.cruce(&r);
    }

    fn fila(&mut self, y: i32, x: i32, an: i32) -> &mut [Color] {
        let inicio = ((y - self.zona.y) * self.zona.an + (x - self.zona.x)) as usize;
        &mut self.pixeles[inicio..inicio + an as usize]
    }

    pub fn rellenar(&mut self, r: Rect, color: Color) {
        let r = r.cruce(&self.recorte);
        if r.vacio() {
            return;
        }
        for y in r.y..r.abajo() {
            self.fila(y, r.x, r.an).fill(color);
        }
    }

    pub fn oscurecer(&mut self, r: Rect, alfa: u32) {
        let r = r.cruce(&self.recorte);
        if r.vacio() {
            return;
        }
        for y in r.y..r.abajo() {
            for p in self.fila(y, r.x, r.an) {
                *p = mezclar(*p, 0, alfa);
            }
        }
    }

    pub fn redondeado(&mut self, r: Rect, radio: i32, color: Color) {
        let radio = radio.min(r.an / 2).min(r.al / 2).max(0);
        self.rellenar(Rect::nuevo(r.x, r.y + radio, r.an, r.al - 2 * radio), color);
        for dy in 0..radio {
            for (y, _) in [(r.y + dy, 0), (r.abajo() - 1 - dy, 1)] {
                if y < self.recorte.y || y >= self.recorte.abajo() {
                    continue;
                }
                for x in r.x.max(self.recorte.x)..r.derecha().min(self.recorte.derecha()) {
                    let alfa = cobertura_esquina(x - r.x, dy, r.an, radio);
                    if alfa > 0 {
                        let p = &mut self.fila(y, x, 1)[0];
                        *p = mezclar(*p, color, alfa);
                    }
                }
            }
        }
    }

    /// Rellena una figura escalada por `escala` y movida a `(x, y)`.
    pub fn figura(&mut self, trazo: &Trazo, x: f32, y: f32, escala: f32, color: Color) {
        let puntos = trazo.contornos.iter().flatten();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(px, py) in puntos {
            (x0, y0) = (x0.min(px), y0.min(py));
            (x1, y1) = (x1.max(px), y1.max(py));
        }
        if x0 > x1 {
            return;
        }
        let izq = (x + x0 * escala).floor() as i32;
        let der = (x + x1 * escala).ceil() as i32;
        let arr = (y + y0 * escala).floor() as i32;
        let aba = (y + y1 * escala).ceil() as i32;
        let caja = Rect::nuevo(izq, arr, der - izq, aba - arr);
        // En vertical basta con lo visible; en horizontal hace falta la fila completa para sumar.
        let visible = caja.cruce(&self.recorte);
        if visible.vacio() || caja.an > 8192 {
            return;
        }
        let mut c = Cobertura::nueva(caja.an as usize, visible.al as usize);
        let (ox, oy) = (x - caja.x as f32, y - visible.y as f32);
        for contorno in &trazo.contornos {
            for i in 0..contorno.len() {
                let (a, b) = (contorno[i], contorno[(i + 1) % contorno.len()]);
                c.borde((ox + a.0 * escala, oy + a.1 * escala), (ox + b.0 * escala, oy + b.1 * escala));
            }
        }
        for fila in 0..visible.al {
            let inicio = fila as usize * (c.ancho + 2);
            let mut suma = 0.0;
            let areas = &c.area[inicio..inicio + c.ancho];
            let salto = (visible.x - caja.x) as usize;
            suma += areas[..salto].iter().sum::<f32>();
            let destino = self.fila(visible.y + fila, visible.x, visible.an);
            for (p, area) in destino.iter_mut().zip(&areas[salto..]) {
                suma += area;
                let alfa = (suma.abs().min(1.0) * 255.0 + 0.5) as u32;
                if alfa > 0 {
                    *p = mezclar(*p, color, alfa);
                }
            }
        }
    }

    /// Pone una letra de un color, con su origen en `(x, y)`.
    pub fn mancha(&mut self, m: &Mancha, x: i32, y: i32, color: Color) {
        let r = Rect::nuevo(x + m.x, y + m.y, m.ancho as i32, m.alto as i32);
        self.calcar(r, &m.alfa, |p, alfa| match alfa {
            0 => {}
            255 => *p = color,
            _ => *p = mezclar(*p, color, alfa as u32),
        });
    }

    /// Pone un dibujo a color, con su origen en `(x, y)`.
    pub fn estampa(&mut self, e: &Estampa, x: i32, y: i32) {
        let r = Rect::nuevo(x + e.x, y + e.y, e.ancho as i32, e.alto as i32);
        self.calcar(r, &e.pixeles, |p, encima| {
            let alfa = encima >> 24;
            let inverso = 256 - (alfa + (alfa >> 7));
            let rb = ((*p & 0xFF00FF) * inverso) >> 8 & 0xFF00FF;
            let g = ((*p & 0x00FF00) * inverso) >> 8 & 0x00FF00;
            *p = (rb | g) + (encima & 0xFFFFFF);
        });
    }

    /// Aplica cada punto de `origen`, que llena `r`, sobre el píxel que le toca.
    fn calcar<T: Copy>(&mut self, r: Rect, origen: &[T], poner: impl Fn(&mut Color, T)) {
        let v = r.cruce(&self.recorte);
        if v.vacio() || origen.len() < (r.an * r.al) as usize {
            return;
        }
        for py in v.y..v.abajo() {
            let inicio = ((py - r.y) * r.an + (v.x - r.x)) as usize;
            let destino = self.fila(py, v.x, v.an);
            destino.iter_mut().zip(&origen[inicio..]).for_each(|(p, o)| poner(p, *o));
        }
    }

    /// Dibuja una carátula entera, sin recortarla ni taparla, con las esquinas suavizadas.
    pub fn imagen(&mut self, imagen: &Imagen, x: i32, y: i32, radio: i32) {
        let r = Rect::nuevo(x, y, imagen.ancho as i32, imagen.alto as i32);
        let v = r.cruce(&self.recorte);
        if v.vacio() || imagen.pixeles.len() < (imagen.ancho * imagen.alto) as usize {
            return;
        }
        for py in v.y..v.abajo() {
            let inicio = ((py - y) * r.an + (v.x - x)) as usize;
            let origen = &imagen.pixeles[inicio..inicio + v.an as usize];
            let borde = (py - y).min(r.abajo() - 1 - py);
            let destino = self.fila(py, v.x, v.an);
            if borde >= radio {
                destino.copy_from_slice(origen);
            } else {
                for (i, (p, o)) in destino.iter_mut().zip(origen).enumerate() {
                    *p = mezclar(*p, *o, cobertura_esquina(v.x - x + i as i32, borde, r.an, radio));
                }
            }
        }
    }
}

/// Opacidad de un píxel de la franja superior de un rectángulo redondeado.
fn cobertura_esquina(x: i32, y: i32, ancho: i32, radio: i32) -> u32 {
    let x = x.min(ancho - 1 - x);
    if x >= radio || y >= radio {
        return 255;
    }
    let (dx, dy) = (radio as f32 - x as f32 - 0.5, radio as f32 - y as f32 - 0.5);
    let distancia = radio as f32 - (dx * dx + dy * dy).sqrt();
    ((distancia + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u32
}

/// Reduce una imagen RGB promediando los píxeles que caen en cada punto. Conserva la proporción.
pub fn escalar(rgb: &[u8], ancho: usize, alto: usize, lado: u32) -> Option<Imagen> {
    if ancho == 0 || alto == 0 || lado == 0 || rgb.len() < ancho * alto * 3 {
        return None;
    }
    let mayor = ancho.max(alto) as u64;
    let medir = |n: usize| ((n as u64 * lado as u64 + mayor / 2) / mayor).max(1) as usize;
    let (an, al) = (medir(ancho), medir(alto));
    let mut pixeles = Vec::with_capacity(an * al);
    for y in 0..al {
        let (y0, y1) = tramo(y, al, alto);
        for x in 0..an {
            let (x0, x1) = tramo(x, an, ancho);
            let (mut r, mut g, mut b) = (0_u32, 0_u32, 0_u32);
            for fila in y0..y1 {
                for p in rgb[(fila * ancho + x0) * 3..(fila * ancho + x1) * 3].as_chunks::<3>().0 {
                    r += p[0] as u32;
                    g += p[1] as u32;
                    b += p[2] as u32;
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            let medio = n / 2;
            pixeles.push(((r + medio) / n) << 16 | ((g + medio) / n) << 8 | ((b + medio) / n));
        }
    }
    Some(Imagen { ancho: an as u32, alto: al as u32, pixeles })
}

/// Píxeles de origen que corresponden al punto `i` de `n`. Siempre al menos uno.
fn tramo(i: usize, n: usize, origen: usize) -> (usize, usize) {
    let desde = i * origen / n;
    let hasta = ((i + 1) * origen).div_ceil(n);
    (desde, hasta.clamp(desde + 1, origen))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const BLANCO: Color = 0xFFFFFF;

    fn pintar(an: i32, al: i32, f: impl FnOnce(&mut Lienzo)) -> Vec<Color> {
        let mut p = vec![0; (an * al) as usize];
        f(&mut Lienzo::nuevo(&mut p, Rect::nuevo(0, 0, an, al)));
        p
    }

    /// Área cubierta, sumando la opacidad de cada píxel.
    fn area(pixeles: &[Color]) -> f32 {
        pixeles.iter().map(|p| (p & 0xFF) as f32 / 255.0).sum()
    }

    #[test]
    fn las_figuras_cubren_su_area_real() {
        let circulo =
            pintar(40, 40, |l| l.figura(&Trazo::nuevo().circulo(20.3, 19.6, 15.0), 0.0, 0.0, 1.0, BLANCO));
        let esperada = std::f32::consts::PI * 225.0;
        assert!((area(&circulo) - esperada).abs() < 8.0, "{} y no {esperada}", area(&circulo));

        let triangulo = Trazo::nuevo().poligono(&[(2.0, 1.0), (30.0, 15.5), (2.0, 30.0)]);
        let p = pintar(32, 32, |l| l.figura(&triangulo, 0.0, 0.0, 1.0, BLANCO));
        assert!((area(&p) - 406.0).abs() < 2.0, "{}", area(&p));

        let linea = Trazo::nuevo().linea(&[(5.0, 10.0), (25.0, 10.0)], 4.0);
        let p = pintar(30, 20, |l| l.figura(&linea, 0.0, 0.0, 1.0, BLANCO));
        assert!((area(&p) - (80.0 + std::f32::consts::PI * 4.0)).abs() < 2.0, "{}", area(&p));
    }

    #[test]
    fn el_sentido_del_contorno_no_importa() {
        let ida = Trazo::nuevo().poligono(&[(1.0, 1.0), (9.0, 1.0), (9.0, 9.0), (1.0, 9.0)]);
        let vuelta = Trazo::nuevo().poligono(&[(1.0, 9.0), (9.0, 9.0), (9.0, 1.0), (1.0, 1.0)]);
        let a = pintar(10, 10, |l| l.figura(&ida, 0.0, 0.0, 1.0, BLANCO));
        assert_eq!(a, pintar(10, 10, |l| l.figura(&vuelta, 0.0, 0.0, 1.0, BLANCO)));
        assert_eq!(area(&a), 64.0);
    }

    #[test]
    fn el_svg_respeta_los_huecos() {
        // Un cuadro de 20 con un hueco de 10 dibujado al revés.
        let marco = Trazo::nuevo().svg("M0 0h20v20H0zM5 5v10h10V5z");
        let p = pintar(20, 20, |l| l.figura(&marco, 0.0, 0.0, 1.0, BLANCO));
        assert_eq!(area(&p), 300.0);
        assert_eq!(p[10 * 20 + 10], 0);
        // Curvas encadenadas y números pegados, como los escriben los exportadores.
        let disco = Trazo::nuevo().svg("M12 0C5.4 0 0 5.4 0 12s5.4 12 12 12 12-5.4 12-12S18.66 0 12 0z");
        let p = pintar(24, 24, |l| l.figura(&disco, 0.0, 0.0, 1.0, BLANCO));
        assert!((area(&p) - 452.0).abs() < 4.0, "{}", area(&p));
    }

    /// Dibujar por franjas tiene que dar exactamente lo mismo que dibujar de una vez.
    #[test]
    fn las_franjas_calzan() {
        let imagen = Imagen { ancho: 20, alto: 20, pixeles: (0..400).map(|i| i * 641).collect() };
        let dibujar = |l: &mut Lienzo| {
            l.rellenar(Rect::nuevo(3, 3, 60, 50), 0x203040);
            l.redondeado(Rect::nuevo(10, 5, 41, 37), 9, 0xE0315C);
            l.figura(&Trazo::nuevo().circulo(12.0, 12.0, 9.5), 20.4, 18.3, 1.7, 0xF2C879);
            l.imagen(&imagen, 40, 33, 4);
        };
        let entera = pintar(64, 64, dibujar);
        let mut partes = Vec::new();
        for y in (0..64).step_by(7) {
            let al = 7.min(64 - y);
            let mut franja = vec![0; (64 * al) as usize];
            dibujar(&mut Lienzo::nuevo(&mut franja, Rect::nuevo(0, y, 64, al)));
            partes.extend(franja);
        }
        assert!(entera == partes);
    }

    #[test]
    fn no_dibuja_fuera_del_recorte() {
        let p = pintar(20, 20, |l| {
            l.recortar(Rect::nuevo(5, 5, 5, 5));
            l.rellenar(Rect::nuevo(-10, -10, 100, 100), BLANCO);
            l.redondeado(Rect::nuevo(0, 0, 30, 30), 8, BLANCO);
            l.figura(&Trazo::nuevo().circulo(0.0, 0.0, 40.0), 0.0, 0.0, 1.0, BLANCO);
        });
        assert_eq!(p.iter().filter(|c| **c != 0).count(), 25);
    }

    #[test]
    fn la_pluma_mancha_lo_que_encierra() {
        // Un cuadro de 10 con un hueco de 4 trazado al revés, corrido un cuarto de punto.
        let mut pluma = Pluma::default();
        for (lado, desde, vuelta) in [(10.0, 0.25, false), (4.0, 3.25, true)] {
            let mut esquinas =
                [(desde, desde), (desde + lado, desde), (desde + lado, desde + lado), (desde, desde + lado)];
            if vuelta {
                esquinas.reverse();
            }
            pluma.mover(esquinas[0].0, esquinas[0].1);
            for e in &esquinas[1..] {
                pluma.linea(e.0, e.1);
            }
            pluma.cerrar();
        }
        let m = pluma.manchar().unwrap();
        assert_eq!((m.x, m.y, m.ancho, m.alto), (0, 0, 11, 11));
        let total: f32 = m.alfa.iter().map(|a| *a as f32 / 255.0).sum();
        assert!((total - 84.0).abs() < 0.3, "{total}");
        assert_eq!(m.alfa[5 * 11 + 5], 0, "el centro está hueco");
        assert_eq!(m.alfa[2 * 11 + 5], 255);
        assert_eq!(m.alfa[2 * 11], 191, "tres cuartos de punto");
    }

    #[test]
    fn la_pluma_sigue_las_curvas() {
        // Un disco de radio 10 hecho con cuatro curvas de cada tipo, con el centro en negativo.
        let k = 0.552_284_8 * 10.0;
        let mut cubica = Pluma::default();
        cubica.mover(0.0, -20.0);
        cubica.curva3((k, -20.0), (10.0, -10.0 - k), (10.0, -10.0));
        cubica.curva3((10.0, -10.0 + k), (k, 0.0), (0.0, 0.0));
        cubica.curva3((-k, 0.0), (-10.0, -10.0 + k), (-10.0, -10.0));
        cubica.curva3((-10.0, -10.0 - k), (-k, -20.0), (0.0, -20.0));
        cubica.cerrar();
        let m = cubica.manchar().unwrap();
        assert_eq!((m.x, m.y, m.ancho, m.alto), (-10, -20, 20, 20));
        let total: f32 = m.alfa.iter().map(|a| *a as f32 / 255.0).sum();
        assert!((total - 314.2).abs() < 2.0, "{total}");

        // Una parábola de base 12 y altura 6 encierra dos tercios de su caja.
        let mut cuadrada = Pluma::default();
        cuadrada.mover(0.0, 6.0);
        cuadrada.curva2((6.0, -6.0), (12.0, 6.0));
        cuadrada.cerrar();
        let m = cuadrada.manchar().unwrap();
        assert_eq!((m.x, m.y, m.ancho, m.alto), (0, 0, 12, 6));
        let total: f32 = m.alfa.iter().map(|a| *a as f32 / 255.0).sum();
        assert!((total - 48.0).abs() < 0.5, "{total}");
    }

    #[test]
    fn la_pluma_no_mancha_lo_que_no_tiene_area() {
        assert!(Pluma::default().manchar().is_none());
        let mut raya = Pluma::default();
        raya.mover(1.0, 1.0);
        raya.linea(9.0, 1.0);
        raya.cerrar();
        assert!(raya.manchar().is_none());
        // Una letra dañada no puede pedir memoria sin límite.
        for lejos in [1.0e9, f32::NAN, f32::INFINITY] {
            let mut enorme = Pluma::default();
            enorme.mover(0.0, 0.0);
            enorme.linea(lejos, 0.0);
            enorme.linea(lejos, lejos);
            enorme.cerrar();
            assert!(enorme.manchar().is_none(), "{lejos}");
        }
    }

    #[test]
    fn las_manchas_se_ponen_con_su_color_y_respetan_el_recorte() {
        let m = Mancha { x: -1, y: 2, ancho: 3, alto: 2, alfa: Box::new([255, 0, 128, 255, 255, 255]) };
        let p = pintar(8, 8, |l| l.mancha(&m, 3, 1, 0xF2C879));
        assert_eq!((p[3 * 8 + 2], p[3 * 8 + 3]), (0xF2C879, 0));
        assert_eq!(p[3 * 8 + 4], mezclar(0, 0xF2C879, 128));
        assert_eq!(p.iter().filter(|c| **c != 0).count(), 5);
        let p = pintar(8, 8, |l| {
            l.recortar(Rect::nuevo(3, 4, 1, 4));
            l.mancha(&m, 3, 1, BLANCO);
        });
        assert_eq!(p.iter().filter(|c| **c != 0).count(), 1);
        assert_eq!(p[4 * 8 + 3], BLANCO);
        // Asomada por cada borde de la ventana, o entera fuera.
        for (x, y) in [(0, -3), (7, 5), (100, 0), (0, -100)] {
            pintar(8, 8, |l| l.mancha(&m, x, y, BLANCO));
        }
    }

    #[test]
    fn las_estampas_llevan_su_propia_transparencia() {
        // Opaco, medio transparente (ya multiplicado) y transparente.
        let e = Estampa { x: 0, y: 0, ancho: 3, alto: 1, pixeles: Box::new([0xFF102030, 0x80400000, 0]) };
        let p = pintar(4, 2, |l| {
            l.rellenar(Rect::nuevo(0, 0, 4, 2), 0x808080);
            l.estampa(&e, 0, 1);
        });
        assert_eq!(p[..4], [0x808080; 4]);
        assert_eq!(p[4], 0x102030);
        assert_eq!(p[5], 0x7F3F3F, "la mitad del fondo más el rojo");
        assert_eq!(p[6..], [0x808080; 2]);
    }

    #[test]
    fn escala_conservando_color_y_proporcion() {
        let rgb: Vec<u8> = (0..64 * 32).flat_map(|_| [10, 200, 90]).collect();
        let i = escalar(&rgb, 64, 32, 40).unwrap();
        assert_eq!((i.ancho, i.alto), (40, 20));
        assert!(i.pixeles.iter().all(|p| *p == 0x0AC85A));
        let ampliada = escalar(&rgb, 64, 32, 200).unwrap();
        assert_eq!((ampliada.ancho, ampliada.alto), (200, 100));
        assert!(escalar(&rgb, 64, 33, 40).is_none(), "faltan datos");
        assert!(escalar(&[], 0, 0, 40).is_none());
    }
}
