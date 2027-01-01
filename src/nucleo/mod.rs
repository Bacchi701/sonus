//! Lógica pura: nada de aquí toca el sistema operativo ni la red, y se prueba en cualquiera.

pub mod ajustes;
pub mod api;
pub mod app;
pub mod avance;
pub mod biblioteca;
pub mod caratulas;
pub mod codificar;
pub mod consumo;

pub mod distribucion;
pub mod escena;
pub mod geometria;
pub mod iconos;
pub mod instalacion;
pub mod json;
pub mod lienzo;
pub mod listas;
pub mod modelo;
pub mod panel;
pub mod pantalla;
pub mod pedido;
pub mod reproduccion;
pub mod rutas;
pub mod soloist;
pub mod sugeridas;
pub mod tema;
pub mod tiempo;
pub mod uri;
pub mod websocket;

/// Un texto que cambia con el sistema para el que se compila.
pub const fn segun(windows: &'static str, linux: &'static str) -> &'static str {
    if cfg!(windows) { windows } else { linux }
}
