//! Lista de cosas por dibujar y de zonas que responden al ratón.
//!
//! Cada pantalla se arma como una escena. La ventana la pinta por franjas y consulta las zonas para
//! saber qué hay bajo el puntero.

use std::cmp::Ordering;
use std::rc::Rc;

use super::geometria::{Color, Rect};
use super::iconos::Icono;
use super::lienzo::{Imagen, Lienzo};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fuente {
    /// Nombre de la lista abierta.
    Titulo,
    /// Lo mismo cuando hay poco ancho, y los pasos del comienzo.
    TituloChico,
    /// Títulos de sección, pestañas y la canción que suena.
    Subtitulo,
    Cuerpo,
    /// Canciones, botones y tiempos.
    CuerpoFuerte,
    Menuda,
}

impl Fuente {
    pub const TODAS: [Self; 6] =
        [Self::Titulo, Self::TituloChico, Self::Subtitulo, Self::Cuerpo, Self::CuerpoFuerte, Self::Menuda];

    /// Alto de letra en puntos de pantalla a escala 1.
    pub fn alto(self) -> i32 {
        match self {
            Self::Titulo => 31,
            Self::TituloChico => 22,
            Self::Subtitulo => 15,
            Self::Cuerpo | Self::CuerpoFuerte => 14,
            Self::Menuda => 13,
        }
    }

    pub fn renglon(self) -> i32 {
        match self {
            Self::Titulo => 40,
            Self::TituloChico => 30,
            Self::Subtitulo => 22,
            Self::Cuerpo | Self::CuerpoFuerte => 20,
            Self::Menuda => 18,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lado {
    #[default]
    Izquierda,
    Centro,
    Derecha,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trazada {
    Rect(Rect, Color),
    Redondo(Rect, i32, Color),
    /// Un icono que llena la caja.
    Figura(Icono, Rect, Color),
    Imagen(Rc<Imagen>, i32, i32, i32),
    /// Una línea de texto centrada en vertical. Lo que no cabe termina en puntos suspensivos.
    Texto {
        r: Rect,
        texto: Box<str>,
        fuente: Fuente,
        color: Color,
        lado: Lado,
    },
    /// Oscurece lo que ya está dibujado: 0 lo deja igual y 255 lo tapa.
    Velo(Rect, u32),
    /// Todo lo que sigue se dibuja solo dentro de esta zona.
    Recorte(Rect),
}

impl Trazada {
    /// Lugar que ocupa. `None` si no se puede descartar por posición.
    pub fn caja(&self) -> Option<Rect> {
        match self {
            Self::Rect(r, _)
            | Self::Redondo(r, ..)
            | Self::Figura(_, r, _)
            | Self::Texto { r, .. }
            | Self::Velo(r, _) => Some(*r),
            Self::Imagen(i, x, y, _) => Some(Rect::nuevo(*x, *y, i.ancho as i32, i.alto as i32)),
            Self::Recorte(_) => None,
        }
    }

    /// Dibuja lo que no es texto.
    pub fn pintar(&self, lienzo: &mut Lienzo) {
        match self {
            Self::Rect(r, c) => lienzo.rellenar(*r, *c),
            Self::Redondo(r, radio, c) => lienzo.redondeado(*r, *radio, *c),
            Self::Figura(icono, r, c) => {
                lienzo.figura(&icono.trazo(), r.x as f32, r.y as f32, r.an as f32 / 24.0, *c)
            }
            Self::Imagen(imagen, x, y, radio) => lienzo.imagen(imagen, *x, *y, *radio),
            Self::Velo(r, alfa) => lienzo.oscurecer(*r, *alfa),
            Self::Recorte(r) => lienzo.recortar(*r),
            Self::Texto { .. } => {}
        }
    }
}

/// Una trazada y lo que se alcanza a ver de ella.
struct Vista<'a> {
    /// Cuántos recortes hubo antes: cada uno comienza otra parte de la ventana.
    tramo: usize,
    r: Rect,
    t: &'a Trazada,
}

impl Vista<'_> {
    /// Lo que cambia de una a otra, si dibujan lo mismo salvo que una llega más a la derecha.
    fn diferencia(&self, otra: &Self) -> Option<Rect> {
        let (a, b) = (self.r, otra.r);
        if (a.x, a.y, a.al) != (b.x, b.y, b.al) {
            return None;
        }
        let iguales = match (self.t, otra.t) {
            // Un relleno liso es igual en toda su extensión.
            (Trazada::Rect(_, a), Trazada::Rect(_, b)) => a == b,
            // Comparar los píxeles costaría más que dibujarla.
            (Trazada::Imagen(a, ax, ay, ar), Trazada::Imagen(b, bx, by, br)) => {
                Rc::ptr_eq(a, b) && (ax, ay, ar) == (bx, by, br)
            }
            (a, b) => a == b,
        };
        iguales.then(|| Rect { x: a.derecha().min(b.derecha()), an: (a.an - b.an).abs(), ..a })
    }
}

fn vistas(trazadas: &[Trazada]) -> Vec<Vista<'_>> {
    let mut salida = Vec::with_capacity(trazadas.len());
    let (mut tramo, mut recorte) = (0, None);
    for t in trazadas {
        if let Trazada::Recorte(r) = t {
            (tramo, recorte) = (tramo + 1, Some(r));
        } else if let Some(caja) = t.caja() {
            let r = recorte.map_or(caja, |recorte| caja.cruce(recorte));
            if !r.vacio() {
                salida.push(Vista { tramo, r, t });
            }
        }
    }
    salida
}

/// Cuántas trazadas nuevas o que ya no están se buscan antes de darlas por cambiadas una por una.
const SALTO: usize = 8;

/// Cuántas dejar atrás en cada escena para llegar a una que esté en las dos.
fn saltar(a: &[Vista], b: &[Vista]) -> (usize, usize) {
    let calzan =
        |(i, j): &(usize, usize)| a.get(*i).zip(b.get(*j)).is_some_and(|(x, y)| x.diferencia(y).is_some());
    let mut saltos = (1..=SALTO).flat_map(|n| (0..=n).map(move |i| (i, n - i)));
    saltos.find(calzan).unwrap_or((1, 1))
}

/// Qué hay que volver a dibujar para pasar de una escena a la otra.
///
/// Empareja lo que está en las dos y en el mismo orden. Fuera de lo que quedó sin pareja, las dos dibujan lo mismo:
/// da igual cómo se emparejen, y hacerlo mejor solo achica lo que se repinta.
pub fn cambios(antes: &[Trazada], ahora: &[Trazada]) -> Vec<Rect> {
    let (antes, ahora) = (vistas(antes), vistas(ahora));
    let (mut a, mut b) = (&antes[..], &ahora[..]);
    let mut partes = Vec::new();
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        if let Some(franja) = x.diferencia(y) {
            if !franja.vacio() {
                partes.push(franja);
            }
            (a, b) = (&a[1..], &b[1..]);
            continue;
        }
        let (i, j) = match x.tramo.cmp(&y.tramo) {
            Ordering::Less => (1, 0),
            Ordering::Equal => saltar(a, b),
            Ordering::Greater => (0, 1),
        };
        partes.extend(a[..i].iter().chain(&b[..j]).map(|v| v.r));
        (a, b) = (&a[i..], &b[j..]);
    }
    partes.extend(a.iter().chain(b).map(|v| v.r));
    partes
}

/// Mide texto. Lo hace quien lo dibuja, que en Windows es GDI; en las pruebas, una aproximación.
pub trait Medidor {
    fn ancho(&self, texto: &str, fuente: Fuente) -> i32;
}

/// Parte un texto en renglones que quepan en `ancho`.
pub fn renglones(medidor: &dyn Medidor, texto: &str, fuente: Fuente, ancho: i32) -> Vec<String> {
    let mut salida = Vec::new();
    for parrafo in texto.split('\n') {
        let mut actual = String::new();
        for palabra in parrafo.split_whitespace() {
            let mut prueba = actual.clone();
            if !prueba.is_empty() {
                prueba.push(' ');
            }
            prueba.push_str(palabra);
            if !actual.is_empty() && medidor.ancho(&prueba, fuente) > ancho {
                salida.push(std::mem::replace(&mut actual, palabra.into()));
            } else {
                actual = prueba;
            }
        }
        salida.push(actual);
    }
    salida
}

#[cfg(test)]
pub struct MedidorSimple(pub f32);

#[cfg(test)]
impl Medidor for MedidorSimple {
    fn ancho(&self, texto: &str, fuente: Fuente) -> i32 {
        (texto.chars().count() as f32 * fuente.alto() as f32 * 0.52 * self.0) as i32
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_renglones_caben_y_no_pierden_palabras() {
        let texto = "Abre Spotify en tu celular, conectado a la misma red.\nToca el icono de dispositivos.";
        let m = MedidorSimple(1.0);
        let partes = renglones(&m, texto, Fuente::Cuerpo, 200);
        assert!(partes.len() > 3);
        assert!(partes.iter().all(|r| m.ancho(r, Fuente::Cuerpo) <= 200));
        assert_eq!(partes.join(" "), texto.replace('\n', " "));
    }

    const VENTANA: Rect = Rect::nuevo(0, 0, 120, 90);

    /// Igual que las ventanas: dibuja solo la parte pedida.
    fn pintar(pixeles: &mut [Color], trazadas: &[Trazada], sucia: Rect) {
        let mut lienzo = Lienzo::nuevo(pixeles, VENTANA);
        let mut recorte = VENTANA;
        for t in trazadas {
            if let Trazada::Recorte(r) = t {
                recorte = *r;
                continue;
            }
            let visible = recorte.cruce(&sucia);
            if t.caja().is_some_and(|c| c.toca(&visible)) {
                lienzo.recortar(visible);
                t.pintar(&mut lienzo);
            }
        }
    }

    /// Números que parecen al azar y son siempre los mismos.
    struct Dado(u64);

    impl Dado {
        fn hasta(&mut self, tope: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 20) as usize % tope
        }

        fn rect(&mut self) -> Rect {
            let mut n = |tope| self.hasta(tope) as i32;
            Rect::nuevo(n(130) - 10, n(100) - 10, n(50), n(40))
        }

        fn trazada(&mut self, imagenes: &[Rc<Imagen>]) -> Trazada {
            let (r, color) = (self.rect(), self.hasta(1 << 24) as Color);
            match self.hasta(8) {
                0..=2 => Trazada::Rect(r, color),
                3 => Trazada::Redondo(r, self.hasta(12) as i32, color),
                4 => Trazada::Figura(Icono::Altavoz, Rect { al: r.an, ..r }, color),
                5 => Trazada::Imagen(imagenes[self.hasta(imagenes.len())].clone(), r.x, r.y, 3),
                6 => Trazada::Velo(r, 90),
                _ => Trazada::Recorte(r),
            }
        }
    }

    /// Sea cual sea la diferencia, repintar solo eso tiene que dejar lo mismo que dibujar todo de nuevo.
    #[test]
    fn repintar_solo_lo_que_cambio_deja_lo_mismo() {
        let mut dado = Dado(0x5EED);
        let imagen =
            |an: u32, color| Rc::new(Imagen { ancho: an, alto: 20, pixeles: vec![color; an as usize * 20] });
        let imagenes = [imagen(20, 0x336699), imagen(20, 0x996633), imagen(31, 0x112233)];
        let (mut iguales, mut area) = (0, 0);
        for vuelta in 0..4000 {
            let mut antes = vec![Trazada::Rect(VENTANA, 0xFFFFFF)];
            antes.extend((0..dado.hasta(40)).map(|_| dado.trazada(&imagenes)));
            let mut ahora = antes.clone();
            for _ in 0..dado.hasta(5) {
                // El fondo queda siempre primero: sin él habría lugares sin dibujar.
                let i = 1 + dado.hasta(ahora.len());
                match dado.hasta(5) {
                    0 => ahora.insert(i, dado.trazada(&imagenes)),
                    1 if i < ahora.len() => drop(ahora.remove(i)),
                    2 if i + 1 < ahora.len() => ahora.swap(i, i + 1),
                    3 if i < ahora.len() => ahora[i] = dado.trazada(&imagenes),
                    _ => match ahora.get_mut(i) {
                        Some(Trazada::Rect(r, _) | Trazada::Redondo(r, ..)) => {
                            r.an += dado.hasta(20) as i32 - 9
                        }
                        Some(Trazada::Recorte(r)) => r.y += 3,
                        _ => {}
                    },
                }
            }
            let mut pantalla = vec![0; (VENTANA.an * VENTANA.al) as usize];
            let mut entera = pantalla.clone();
            pintar(&mut pantalla, &antes, VENTANA);
            pintar(&mut entera, &ahora, VENTANA);
            let partes = cambios(&antes, &ahora);
            iguales += (partes.is_empty()) as usize;
            area += partes.iter().map(|r| r.cruce(&VENTANA)).map(|r| r.an * r.al).sum::<i32>() as usize;
            partes.iter().for_each(|r| pintar(&mut pantalla, &ahora, *r));
            assert!(pantalla == entera, "vuelta {vuelta}: {partes:?}\n{antes:?}\n{ahora:?}");
        }
        assert!(iguales > 500, "sin diferencias no hay nada que repintar: {iguales}");
        let media = area / 4000 * 100 / (VENTANA.an * VENTANA.al) as usize;
        assert!(media < 25, "se repinta de más: {media} %");
    }

    fn texto(x: i32, y: i32, texto: &str) -> Trazada {
        let r = Rect::nuevo(x, y, 30, 10);
        Trazada::Texto { r, texto: texto.into(), fuente: Fuente::Cuerpo, color: 0, lado: Lado::Izquierda }
    }

    /// El orden en que salen no importa.
    fn ordenados(mut partes: Vec<Rect>) -> Vec<Rect> {
        partes.sort_by_key(|r| (r.y, r.x));
        partes
    }

    /// Es lo que pasa cada segundo mientras suena una canción.
    #[test]
    fn lo_que_crece_solo_repinta_la_franja_nueva() {
        let avance = |x: i32, tiempo| {
            let marca = Rect::nuevo(x - 2, 60, 4, 13);
            [
                Trazada::Rect(Rect::nuevo(0, 60, 120, 30), 1),
                Trazada::Rect(Rect::nuevo(0, 60, x, 30), 2),
                Trazada::Rect(marca, 3),
                texto(80, 70, tiempo),
                texto(80, 80, "3:42"),
            ]
        };
        let (franja, tiempo) = (Rect::nuevo(40, 60, 5, 30), Rect::nuevo(80, 70, 30, 10));
        let marcas = [Rect::nuevo(38, 60, 4, 13), Rect::nuevo(43, 60, 4, 13)];
        let (antes, ahora) = (avance(40, "1:07"), avance(45, "1:08"));
        let esperado = [marcas[0], franja, marcas[1], tiempo, tiempo];
        assert_eq!(ordenados(cambios(&antes, &ahora)), esperado);
        assert_eq!(ordenados(cambios(&ahora, &antes)), esperado, "al volver atrás");
        assert!(cambios(&ahora, &ahora).is_empty());
    }

    /// Al pasar el puntero por una lista, el fondo aparece en una fila y desaparece de otra.
    #[test]
    fn lo_que_aparece_no_repinta_lo_que_sigue() {
        let filas = |encima: usize| {
            let mut salida = vec![Trazada::Recorte(Rect::nuevo(5, 0, 100, 60))];
            for i in 0..20 {
                if i == encima {
                    let fondo = Rect::nuevo(0, 10 * i as i32, 120, 10);
                    salida.extend([Trazada::Redondo(fondo, 3, 9), Trazada::Figura(Icono::Altavoz, fondo, 1)]);
                }
                salida.push(texto(10, 10 * i as i32, "fila"));
            }
            salida
        };
        let fila = |i| Rect::nuevo(5, 10 * i, 100, 10);
        assert_eq!(cambios(&filas(1), &filas(4)), [fila(1), fila(1), fila(4), fila(4)]);
        assert!(cambios(&filas(1), &filas(99)) == [fila(1), fila(1)]);
        assert!(cambios(&filas(9), &filas(99)).is_empty(), "lo que el recorte tapa no se ve");
    }

    /// Comparar los píxeles de una carátula costaría más que dibujarla.
    #[test]
    fn una_imagen_es_la_misma_si_es_la_guardada() {
        let imagen = Rc::new(Imagen { ancho: 2, alto: 2, pixeles: vec![7; 4] });
        let otra = Rc::new((*imagen).clone());
        let con = |i: &Rc<Imagen>, x| [Trazada::Imagen(i.clone(), x, 0, 0)];
        assert!(cambios(&con(&imagen, 0), &con(&imagen, 0)).is_empty());
        assert_eq!(cambios(&con(&imagen, 0), &con(&otra, 0)), [Rect::nuevo(0, 0, 2, 2); 2]);
        assert_eq!(cambios(&con(&imagen, 0), &con(&imagen, 9)), [0, 9].map(|x| Rect::nuevo(x, 0, 2, 2)));
    }

    #[test]
    fn una_palabra_enorme_no_cuelga() {
        let larga = "x".repeat(300);
        assert_eq!(renglones(&MedidorSimple(1.0), &larga, Fuente::Cuerpo, 50), [larga]);
    }
}
