//! Lo que la ventana necesita del escritorio, igual para Wayland y para X11.
//!
//! Las coordenadas van en píxeles desde la esquina de todo lo que dibuja la app, incluida la barra de título
//! cuando le toca ponerla.

use std::io;
use std::os::fd::RawFd;

use super::teclado::{Modos, Pulsacion};
use super::wayland::Wayland;
use super::x11::X11;
use crate::nucleo::ajustes::Marco;
use crate::nucleo::distribucion::{ALTO_INICIAL, ALTO_MINIMO, ANCHO_INICIAL, ANCHO_MINIMO, Medidas};
use crate::nucleo::geometria::{Color, Rect};

/// En un marco, el lugar que no se sabe. La ventana queda al medio.
pub const DONDE_SEA: i32 = i32::MAX;

/// Cómo se abre la primera vez.
pub const MARCO_INICIAL: Marco =
    Marco { x: DONDE_SEA, y: DONDE_SEA, an: ANCHO_INICIAL, al: ALTO_INICIAL, maximizada: false };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boton {
    Izquierdo,
    Medio,
    Derecho,
    Atras,
}

/// Por dónde se estira la ventana. Cada lado vale -1, 0 o 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Borde {
    pub horizontal: i8,
    pub vertical: i8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Flecha,
    Mano,
    Texto,
    Estirar(Borde),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Estado {
    /// Es la ventana donde se está trabajando.
    pub activa: bool,
    pub maximizada: bool,
    /// El escritorio no pone barra de título: la dibuja la app.
    pub marco_propio: bool,
    /// Está minimizada o tapada: no vale la pena dibujar.
    pub oculta: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Suceso {
    Tamano(Medidas),
    Estado(Estado),
    Puntero(i32, i32),
    Salio,
    /// `cuando` son milisegundos de un reloj del escritorio: solo sirve para comparar.
    Boton {
        boton: Boton,
        abajo: bool,
        cuando: u32,
    },
    /// Positivo es hacia arriba y 1 es un punto de la rueda.
    Rueda(f32, Modos),
    Tecla(Pulsacion),
    Pegado(String),
    /// El escritorio perdió lo que había en esta parte.
    Repintar(Rect),
    /// La persona pidió cerrar la ventana.
    Cerrar,
}

/// Cómo hay que abrirla.
#[derive(Debug, Clone, Copy)]
pub struct Pedido<'a> {
    /// Como quedó la última vez.
    pub marco: Option<Marco>,
    /// Lo más chica que puede ser, en puntos.
    pub minimo: (i32, i32),
    /// Lo entrega quien pidió abrirla, para que salga adelante de las demás.
    pub permiso: Option<&'a str>,
}

impl Default for Pedido<'_> {
    fn default() -> Self {
        Self { marco: None, minimo: (ANCHO_MINIMO, ALTO_MINIMO), permiso: None }
    }
}

/// Con qué título parte, mientras no suena nada.
pub const TITULO: &str = "Sonus";

/// Dibuja en los píxeles de una zona las partes que se piden.
pub type Pintor<'a> = dyn FnMut(&mut [Color], Rect, &[Rect]) + 'a;

pub trait Superficie {
    fn medidas(&self) -> Medidas;
    fn estado(&self) -> Estado;

    /// Lo que hay que vigilar para llamar a `atender`.
    fn oidos(&self) -> Vec<libc::pollfd>;

    /// Cuándo hay que llamar a `atender` aunque no llegue nada, en el reloj de `mono`.
    fn plazo(&self) -> Option<u64>;

    /// Lee lo que llegó. Un error significa que la ventana se perdió.
    fn atender(&mut self, sucesos: &mut Vec<Suceso>) -> io::Result<()>;

    /// Manda lo que quedó pendiente.
    fn enviar(&mut self);

    /// Verdadero si ya se puede dibujar.
    fn lista(&self) -> bool;

    /// Muestra las partes que cambiaron.
    fn presentar(&mut self, sucias: &[Rect], pintar: &mut Pintor);

    fn titulo(&mut self, texto: &str);
    /// Tamaño mínimo, en puntos.
    fn minimo(&mut self, an: i32, al: i32);
    fn cursor(&mut self, cursor: Cursor);
    /// Para que la barra de título que pone el escritorio combine con la app: si está oscura y, donde lo
    /// entiendan, el archivo con sus colores.
    fn vestir(&mut self, oscura: bool, paleta: Option<&str>);

    /// La pone adelante. `permiso` es el que entregó quien lo pidió.
    fn traer(&mut self, permiso: Option<&str>);
    /// Permiso para que otra aplicación, como el navegador, pase adelante.
    fn permiso(&mut self) -> Option<String>;

    fn copiar(&mut self, texto: &str);
    /// Pide lo copiado. Llega después como `Pegado`.
    fn pegar(&mut self);

    fn mover(&mut self);
    fn estirar(&mut self, borde: Borde);
    fn maximizar(&mut self, si: bool);
    fn minimizar(&mut self);
    /// El menú con que el escritorio maneja la ventana.
    fn menu_del_marco(&mut self, x: i32, y: i32);

    /// Dónde está, para volver a abrirla igual: esquina en píxeles y tamaño en puntos.
    fn lugar(&self) -> Marco;
}

/// Lo que un dedo o una rueda fina tienen que recorrer, en puntos, para contar como un punto de la rueda.
pub const PUNTOS_POR_PASO: f32 = 112.0;

/// Más partes sucias que estas se juntan en una sola.
const PARTES: usize = 8;

/// Agrega una parte por dibujar, sin repetir lo que otra ya cubre.
pub fn juntar(partes: &mut Vec<Rect>, r: Rect) {
    let dentro = |a: &Rect, b: &Rect| a.cruce(b) == *a;
    if r.vacio() || partes.iter().any(|p| dentro(&r, p)) {
        return;
    }
    partes.retain(|p| !dentro(p, &r));
    partes.push(r);
    if partes.len() > PARTES {
        let unir = |a: Rect, b: &Rect| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect::nuevo(x, y, a.derecha().max(b.derecha()) - x, a.abajo().max(b.abajo()) - y)
        };
        *partes = vec![partes.iter().fold(r, unir)];
    }
}

/// Descriptor para esperar lecturas, y escrituras si quedó algo por mandar.
pub fn oido(fd: RawFd, escribir: bool) -> libc::pollfd {
    libc::pollfd { fd, events: libc::POLLIN | if escribir { libc::POLLOUT } else { 0 }, revents: 0 }
}

/// Primero Wayland. En una sesión de X11, o si falla, la ventana de siempre.
pub fn abrir(pedido: &Pedido) -> Option<Box<dyn Superficie>> {
    if let Some(w) = Wayland::abrir(pedido) {
        return Some(Box::new(w));
    }
    Some(Box::new(X11::abrir(pedido)?))
}

/// Duerme hasta que uno de los oídos tenga algo o se cumpla el plazo, en milisegundos.
pub fn esperar(oidos: &mut [libc::pollfd], plazo: Option<u64>) {
    let ms = plazo.map_or(-1, |p| p.min(86_400_000) as i32);
    // En los plazos largos Linux puede juntar este aviso con otros y ahorrar batería. Cero es lo de siempre.
    let holgura = |ns: libc::c_ulong| unsafe { libc::prctl(libc::PR_SET_TIMERSLACK, ns, 0, 0, 0) };
    let flexible = ms >= 500;
    if flexible {
        holgura((ms as libc::c_ulong * 50_000).min(1_000_000_000));
    }
    let n = unsafe { libc::poll(oidos.as_mut_ptr(), oidos.len() as libc::nfds_t, ms) };
    if flexible {
        holgura(0);
    }
    if n < 0 {
        // Una señal la interrumpió: lo que tenga que decir llega por su propio oído.
        oidos.iter_mut().for_each(|o| o.revents = 0);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn junta_las_partes_sin_repetirlas() {
        let r = |x, an| Rect::nuevo(x, 0, an, 10);
        let mut v = Vec::new();
        juntar(&mut v, r(0, 0));
        juntar(&mut v, r(10, 10));
        juntar(&mut v, r(12, 3));
        assert_eq!(v, [r(10, 10)]);
        juntar(&mut v, r(30, 5));
        juntar(&mut v, r(5, 20));
        assert_eq!(v, [r(30, 5), r(5, 20)], "la grande reemplaza a la que cubre");
        (0..7).for_each(|i| juntar(&mut v, r(100 + 20 * i, 10)));
        assert_eq!(v, [Rect::nuevo(5, 0, 225, 10)], "demasiadas: una sola que las cubre");
    }
}
