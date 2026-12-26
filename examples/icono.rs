//! Dibuja el icono de la app en un tamaño y lo entrega como píxeles RGBA por la salida estándar.
//! Lo usa `herramientas/icono.py` para armar `recursos/chincol.ico`.

use std::io::Write;

use chincol::nucleo::geometria::{Color, Rect};
use chincol::nucleo::iconos::Icono;
use chincol::nucleo::lienzo::Lienzo;
use chincol::nucleo::tema::{BANDA, BANDA_TEXTO, TRIGO};

fn dibujar(lado: i32, fondo: Color) -> Vec<Color> {
    let mut pixeles = vec![fondo; (lado * lado) as usize];
    let todo = Rect::nuevo(0, 0, lado, lado);
    let mut lienzo = Lienzo::nuevo(&mut pixeles, todo);
    lienzo.redondeado(todo, lado * 11 / 50, BANDA);
    // En los tamaños de la bandeja cada píxel cuenta, así que el pájaro ocupa casi todo.
    let escala = lado as f32 / 24.0 * if lado <= 24 { 0.98 } else { 0.88 };
    let borde = (lado as f32 - escala * 24.0) / 2.0;
    let (x, y) = (borde - escala * 0.1, borde + escala * 0.75);
    for (parte, color) in [
        (Icono::PajaroCuerpo, BANDA_TEXTO),
        (Icono::PajaroCollar, TRIGO),
        (Icono::PajaroPico, TRIGO),
        (Icono::PajaroOjo, BANDA),
    ] {
        lienzo.figura(&parte.trazo(), x, y, escala, color);
    }
    pixeles
}

fn main() {
    let lado = std::env::args().nth(1).and_then(|n| n.parse().ok()).expect("falta el tamaño");
    // Sobre negro y sobre blanco: la diferencia dice cuánto deja ver cada píxel.
    let (negro, blanco) = (dibujar(lado, 0x000000), dibujar(lado, 0xFFFFFF));
    let mut salida = Vec::new();
    for (n, b) in negro.into_iter().zip(blanco) {
        let canal = |c: Color, i: u32| (c >> (16 - 8 * i) & 0xFF) as i32;
        let opaco = 255 - (canal(b, 1) - canal(n, 1)).clamp(0, 255);
        for i in 0..3 {
            salida.push((canal(n, i) * 255 / opaco.max(1)).min(255) as u8);
        }
        salida.push(opaco as u8);
    }
    std::io::stdout().write_all(&salida).unwrap();
}
