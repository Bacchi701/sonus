//! Una pregunta corta en una ventana chica, para cuando la app no está abierta. En Windows la hace el sistema; aquí
//! cada escritorio trae un programa distinto para eso, o ninguno.

use super::dibujo::Taller;
use super::superficie::{self, Boton, Cursor, Pedido, Suceso, Superficie, esperar};
use super::teclado::Simbolo;
use super::{escritorio, sistema};
use crate::nucleo::ajustes::Marco;
use crate::nucleo::distribucion::Medidas;
use crate::nucleo::escena::{Fuente, Lado, Medidor, Trazada, renglones};
use crate::nucleo::geometria::{Rect, mezclar};
use crate::nucleo::tema::{CLARO, OSCURO, Tema};

const ANCHO: i32 = 440;
const MARGEN: i32 = 24;

/// Muestra un texto, que parte con su título, y espera a que la persona elija un botón. Dice cuál. Cerrar la ventana es
/// elegir el primero, así que ese no debe hacer daño. `None` si no hay un escritorio donde mostrarla.
pub fn preguntar(texto: &str, botones: &[&str]) -> Option<usize> {
    let tema = if escritorio::oscuro().unwrap_or(false) { OSCURO } else { CLARO };
    let m = Medidas { an: ANCHO, al: 0, escala: 1.0 };
    let alto = componer(&Taller::nuevo(m.escala)?, &m, &tema, texto, botones, 0, None).alto;
    let permiso = sistema::permiso_de_inicio();
    // Como no estuvo antes en ninguna parte, sale al centro.
    let marco = Marco { x: i32::MAX, y: i32::MAX, an: ANCHO, al: alto, maximizada: false };
    let pedido = Pedido { marco: Some(marco), minimo: (ANCHO, alto), permiso: permiso.as_deref() };
    Some(Pregunta::nueva(superficie::abrir(&pedido)?, texto, botones, tema)?.esperar())
}

struct Pregunta<'a> {
    superficie: Box<dyn Superficie>,
    taller: Taller,
    escala: f32,
    tema: Tema,
    texto: &'a str,
    botones: &'a [&'a str],
    /// Dónde quedó cada botón.
    lugares: Vec<Rect>,
    /// El que responde a Intro.
    marcado: usize,
    encima: Option<usize>,
    apretado: Option<usize>,
    sucia: bool,
}

impl<'a> Pregunta<'a> {
    fn nueva(
        mut superficie: Box<dyn Superficie>,
        texto: &'a str,
        botones: &'a [&'a str],
        tema: Tema,
    ) -> Option<Self> {
        let escala = superficie.medidas().escala;
        superficie.vestir(tema.oscuro, None);
        Some(Self {
            taller: Taller::nuevo(escala)?,
            superficie,
            escala,
            tema,
            texto,
            botones,
            lugares: Vec::new(),
            marcado: 0,
            encima: None,
            apretado: None,
            sucia: true,
        })
    }

    fn esperar(mut self) -> usize {
        let mut sucesos = Vec::new();
        loop {
            self.pintar();
            self.superficie.enviar();
            let ahora = sistema::reloj().mono;
            esperar(&mut self.superficie.oidos(), self.superficie.plazo().map(|p| p.saturating_sub(ahora)));
            let viva = self.superficie.atender(&mut sucesos).is_ok();
            if let Some(cual) = sucesos.drain(..).find_map(|s| self.recibir(s)) {
                return cual;
            }
            if !viva {
                return 0;
            }
        }
    }

    /// Dice qué botón eligió la persona, si este suceso es elegir.
    fn recibir(&mut self, suceso: Suceso) -> Option<usize> {
        match suceso {
            Suceso::Cerrar => return Some(0),
            Suceso::Tecla(t) if !t.repetida => match t.simbolo {
                Simbolo::Intro | Simbolo::Espacio => return Some(self.marcado),
                Simbolo::Escape => return Some(0),
                Simbolo::Tabulador | Simbolo::Izquierda | Simbolo::Derecha => {
                    self.marcado = (self.marcado + 1) % self.botones.len();
                    self.sucia = true;
                }
                _ => {}
            },
            Suceso::Puntero(x, y) => self.apuntar(self.lugares.iter().position(|r| r.contiene(x, y))),
            Suceso::Salio => self.apuntar(None),
            Suceso::Boton { boton: Boton::Izquierdo, abajo: true, .. } => {
                self.apretado = self.encima;
                if self.encima.is_none() && self.superficie.estado().marco_propio {
                    self.superficie.mover();
                }
            }
            Suceso::Boton { boton: Boton::Izquierdo, abajo: false, .. } => {
                return self.apretado.take().filter(|a| self.encima == Some(*a));
            }
            Suceso::Tamano(m) => {
                if m.escala != self.escala
                    && let Some(taller) = Taller::nuevo(m.escala)
                {
                    (self.taller, self.escala) = (taller, m.escala);
                }
                self.sucia = true;
            }
            Suceso::Estado(_) | Suceso::Repintar(_) => self.sucia = true,
            _ => {}
        }
        None
    }

    fn apuntar(&mut self, encima: Option<usize>) {
        if std::mem::replace(&mut self.encima, encima) != encima {
            self.superficie.cursor(if encima.is_some() { Cursor::Mano } else { Cursor::Flecha });
            self.sucia = true;
        }
    }

    fn pintar(&mut self) {
        if !self.sucia || !self.superficie.lista() {
            return;
        }
        self.sucia = false;
        let Self { superficie, taller, tema, texto, botones, marcado, encima, .. } = self;
        let m = superficie.medidas();
        let mut d = componer(taller, &m, tema, texto, botones, *marcado, *encima);
        if superficie.estado().marco_propio {
            d.trazadas.extend(borde(&m).map(|r| Trazada::Rect(r, tema.linea)));
        }
        superficie.presentar(&[Rect::nuevo(0, 0, m.an, m.al)], &mut |pixeles, zona, partes| {
            partes.iter().for_each(|p| taller.pintar(pixeles, zona, &d.trazadas, *p));
        });
        self.lugares = d.botones;
    }
}

/// Una línea alrededor, para que no se confunda con lo que hay detrás.
fn borde(m: &Medidas) -> [Rect; 4] {
    let g = m.p(1).max(1);
    [
        Rect::nuevo(0, 0, m.an, g),
        Rect::nuevo(0, m.al - g, m.an, g),
        Rect::nuevo(0, 0, g, m.al),
        Rect::nuevo(m.an - g, 0, g, m.al),
    ]
}

struct Dibujo {
    trazadas: Vec<Trazada>,
    botones: Vec<Rect>,
    /// Lo que ocupa todo, en píxeles.
    alto: i32,
}

fn componer(
    medidor: &dyn Medidor,
    m: &Medidas,
    t: &Tema,
    texto: &str,
    botones: &[&str],
    marcado: usize,
    encima: Option<usize>,
) -> Dibujo {
    let margen = m.p(MARGEN);
    let ancho = m.an - 2 * margen;
    let mut trazadas = Vec::new();
    let mut y = margen;
    let (titulo, cuerpo) = texto.split_once("\n\n").unwrap_or((texto, ""));
    for (parte, fuente) in [(titulo, Fuente::TituloChico), (cuerpo, Fuente::Cuerpo)] {
        let al = m.p(fuente.renglon());
        for renglon in renglones(medidor, parte, fuente, ancho) {
            let r = Rect::nuevo(margen, y, ancho, al);
            let (texto, color, lado) = (renglon.into(), t.texto, Lado::Izquierda);
            trazadas.push(Trazada::Texto { r, texto, fuente, color, lado });
            y += al;
        }
        y += m.p(8);
    }

    // Los botones van abajo a la derecha, como en los avisos de cualquier programa.
    let (fuente, al) = (Fuente::CuerpoFuerte, m.p(36));
    let alto = y + m.p(16) + al + margen;
    let y = m.al.max(alto) - margen - al;
    let mut x = m.an - margen;
    let mut lugares: Vec<Rect> = (botones.iter().rev())
        .map(|b| {
            let an = medidor.ancho(b, fuente) + m.p(36);
            let r = Rect::nuevo(x - an, y, an, al);
            x = r.x - m.p(8);
            r
        })
        .collect();
    lugares.reverse();
    for (i, (r, texto)) in lugares.iter().zip(botones).enumerate() {
        let (fondo, color) = match (i == marcado, encima == Some(i)) {
            (true, false) => (t.barra, t.tinta),
            (true, true) => (t.avance, t.tinta),
            (false, false) => (t.elegida, t.texto),
            (false, true) => (mezclar(t.elegida, t.suave, 50), t.texto),
        };
        trazadas.push(Trazada::Redondo(*r, m.p(18), fondo));
        trazadas.push(Trazada::Texto { r: *r, texto: (*texto).into(), fuente, color, lado: Lado::Centro });
    }
    trazadas.insert(0, Trazada::Rect(Rect::nuevo(0, 0, m.an, m.al.max(alto)), t.hoja));
    Dibujo { trazadas, botones: lugares, alto }
}

#[cfg(test)]
mod pruebas {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::nucleo::instalacion::PREGUNTA;
    use crate::plataforma::superficie::Estado;
    use crate::plataforma::teclado::{Modos, Pulsacion};
    use crate::plataforma::ventana::pruebas::{Escritorio, Falsa, SIN_PINTAR};

    const DOS: [&str; 2] = ["Cancelar", "Desinstalar"];

    fn medidas(escala: f32) -> Medidas {
        let m = Medidas { an: (ANCHO as f32 * escala) as i32, al: 0, escala };
        let alto = componer(&Taller::nuevo(escala).unwrap(), &m, &CLARO, PREGUNTA, &DOS, 0, None).alto;
        Medidas { al: alto, ..m }
    }

    fn abrir(estado: Estado) -> (Rc<RefCell<Escritorio>>, Pregunta<'static>) {
        let e = Rc::new(RefCell::new(Escritorio { estado, ..Escritorio::default() }));
        let falsa = Box::new(Falsa(e.clone(), medidas(1.0)));
        let mut p = Pregunta::nueva(falsa, PREGUNTA, &DOS, OSCURO).unwrap();
        p.pintar();
        (e, p)
    }

    fn tecla(simbolo: Simbolo, repetida: bool) -> Suceso {
        Suceso::Tecla(Pulsacion { simbolo, texto: String::new(), modos: Modos::default(), repetida })
    }

    fn boton(abajo: bool) -> Suceso {
        Suceso::Boton { boton: Boton::Izquierdo, abajo, cuando: 0 }
    }

    /// Centro de un botón.
    fn centro(p: &Pregunta, cual: usize) -> Suceso {
        let r = p.lugares[cual];
        Suceso::Puntero(r.x + r.an / 2, r.y + r.al / 2)
    }

    #[test]
    fn todo_cabe_y_nada_se_pisa() {
        for escala in [1.0, 1.25, 2.0] {
            let m = medidas(escala);
            let taller = Taller::nuevo(escala).unwrap();
            let d = componer(&taller, &m, &CLARO, PREGUNTA, &DOS, 0, None);
            let todo = Rect::nuevo(0, 0, m.an, m.al);
            assert_eq!(d.trazadas[0], Trazada::Rect(todo, CLARO.hoja), "el fondo");
            assert!(d.botones.iter().all(|b| b.cruce(&todo) == *b), "{:?}", d.botones);
            assert!(!d.botones[0].toca(&d.botones[1]));
            let mut leido = String::new();
            for t in &d.trazadas {
                if let Trazada::Texto { r, texto, fuente, .. } = t {
                    assert!(r.cruce(&todo) == *r, "{texto} {r:?}");
                    assert!(taller.ancho(texto, *fuente) <= r.an, "{texto} se corta a {escala}");
                    leido.push_str(texto);
                    leido.push(' ');
                }
            }
            assert_eq!(leido.trim_end(), format!("{} {}", PREGUNTA.replace("\n\n", " "), DOS.join(" ")));
        }
    }

    #[test]
    fn crece_con_lo_que_tiene_que_decir() {
        let m = medidas(1.0);
        let taller = Taller::nuevo(1.0).unwrap();
        let alto = |texto: &str| componer(&taller, &m, &CLARO, texto, &["Cerrar"], 0, None).alto;
        assert!(alto("Uno\n\nDos\nTres\nCuatro") > alto("Uno\n\nDos"));
    }

    #[test]
    fn se_responde_con_el_raton() {
        let (e, mut p) = abrir(Estado::default());
        for cual in [0, 1] {
            let en_el_boton = centro(&p, cual);
            assert_eq!(p.recibir(en_el_boton), None);
            assert_eq!(e.borrow().cursor, Cursor::Mano);
            assert_eq!(p.recibir(boton(true)), None);
            assert_eq!(p.recibir(boton(false)), Some(cual));
        }
        // Arrepentirse antes de soltar.
        let (si, no) = (centro(&p, 1), centro(&p, 0));
        p.recibir(si.clone());
        p.recibir(boton(true));
        assert_eq!(p.recibir(no), None);
        assert_eq!(p.recibir(boton(false)), None);
        // Soltar aquí un botón que se apretó en otra parte tampoco es responder.
        p.recibir(si);
        assert_eq!(p.recibir(boton(false)), None);
        p.recibir(Suceso::Puntero(5, 5));
        assert_eq!(e.borrow().cursor, Cursor::Flecha);
    }

    #[test]
    fn con_el_teclado_parte_marcado_lo_que_no_hace_dano() {
        let (_, mut p) = abrir(Estado::default());
        assert_eq!(p.recibir(tecla(Simbolo::Intro, true)), None, "la tecla venía apretada de antes");
        assert_eq!(p.recibir(tecla(Simbolo::Intro, false)), Some(0));
        for ir in [Simbolo::Tabulador, Simbolo::Derecha, Simbolo::Izquierda] {
            assert_eq!(p.recibir(tecla(ir, false)), None);
            assert_eq!(p.recibir(tecla(Simbolo::Intro, false)), Some(1));
            assert_eq!(p.recibir(tecla(Simbolo::Escape, false)), Some(0));
            p.recibir(tecla(ir, false));
            assert_eq!(p.recibir(tecla(Simbolo::Espacio, false)), Some(0));
        }
        assert_eq!(p.recibir(tecla(Simbolo::Letra('s'), false)), None);
    }

    #[test]
    fn cerrarla_o_perderla_es_cancelar() {
        let (e, p) = abrir(Estado::default());
        e.borrow_mut().llegan = vec![Suceso::Puntero(1, 1), Suceso::Cerrar];
        assert_eq!(p.esperar(), 0);
        let (e, p) = abrir(Estado::default());
        e.borrow_mut().roto = true;
        assert_eq!(p.esperar(), 0);
    }

    #[test]
    fn se_dibuja_entera_y_solo_cuando_cambia() {
        let (e, mut p) = abrir(Estado::default());
        let quieta = e.borrow().pixeles.clone();
        assert!(!quieta.is_empty() && !quieta.contains(&SIN_PINTAR));
        let veces = |p: &mut Pregunta| {
            e.borrow_mut().sucias.clear();
            p.pintar();
            !e.borrow().sucias.is_empty()
        };
        assert!(!veces(&mut p), "no cambió nada");
        // Marcar el otro botón se nota.
        p.recibir(tecla(Simbolo::Tabulador, false));
        assert!(veces(&mut p));
        assert_ne!(e.borrow().pixeles, quieta);
        // Mientras el escritorio no pide otro cuadro, el cambio queda anotado.
        p.recibir(tecla(Simbolo::Tabulador, false));
        e.borrow_mut().ocupada = true;
        assert!(!veces(&mut p));
        e.borrow_mut().ocupada = false;
        assert!(veces(&mut p));
        assert_eq!(e.borrow().pixeles, quieta);
        assert_eq!(e.borrow().oscura, Some(true));
    }

    #[test]
    fn donde_no_hay_barra_de_titulo_se_mueve_tomandola_del_fondo() {
        let (e, mut p) = abrir(Estado { marco_propio: true, ..Estado::default() });
        p.recibir(Suceso::Puntero(5, 5));
        p.recibir(boton(true));
        assert_eq!(e.borrow().pedidos, ["mover"]);
        // Con barra, eso le toca al escritorio.
        let (e, mut p) = abrir(Estado::default());
        p.recibir(Suceso::Puntero(5, 5));
        p.recibir(boton(true));
        assert!(e.borrow().pedidos.is_empty());
    }
}
