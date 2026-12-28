//! Lo que la ventana necesita del escritorio, igual para Wayland y para X11.
//!
//! Las coordenadas van en píxeles desde la esquina de todo lo que dibuja la app, incluida la barra de título
//! cuando le toca ponerla.

use std::io;
use std::os::fd::RawFd;

use super::teclado::{Modos, Pulsacion};
use crate::nucleo::ajustes::Marco;
use crate::nucleo::distribucion::Medidas;
use crate::nucleo::geometria::{Color, Rect};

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
    /// El escritorio perdió lo dibujado.
    Repintar,
    /// La persona pidió cerrar la ventana.
    Cerrar,
}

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
    /// Le cuenta al escritorio si la app está oscura, para que su barra de título combine.
    fn vestir(&mut self, oscura: bool);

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

/// Descriptor para esperar lecturas, y escrituras si quedó algo por mandar.
pub fn oido(fd: RawFd, escribir: bool) -> libc::pollfd {
    libc::pollfd { fd, events: libc::POLLIN | if escribir { libc::POLLOUT } else { 0 }, revents: 0 }
}
