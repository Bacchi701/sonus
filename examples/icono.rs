//! Dibuja el icono de la app en un tamaño y lo entrega como píxeles RGBA por la salida estándar.
//! Lo usa `herramientas/icono.py` para armar `recursos/sonus.ico`.

use std::io::Write;

use sonus::nucleo::iconos::placa;

fn main() {
    let lado = std::env::args().nth(1).and_then(|n| n.parse().ok()).expect("falta el tamaño");
    let salida: Vec<u8> = placa(lado).into_iter().flat_map(|p| p.rotate_left(8).to_be_bytes()).collect();
    std::io::stdout().write_all(&salida).unwrap();
}
