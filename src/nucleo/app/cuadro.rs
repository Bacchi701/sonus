//! Lo que se pregunta dentro de la misma ventana: cómo se llama una playlist, y si de verdad se elimina.
//!
//! Con una pregunta a la vista lo de atrás no responde. Las teclas multimedia y la bandeja sí, porque no son de la
//! ventana.

use super::entrada::Tecla;
use super::*;
use crate::nucleo::api::{Cancion, EnLista};
use crate::nucleo::rutas;

#[derive(Debug, Clone, PartialEq)]
pub enum Cuadro {
    /// El nombre de una playlist nueva, donde va a quedar esta canción.
    Crear(Cancion),
    Renombrar {
        lista: Uri,
        antes: String,
    },
    Eliminar {
        lista: Uri,
        nombre: String,
        /// La creó esta persona. Las demás solo salen de su biblioteca.
        propia: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotonCuadro {
    Aceptar,
    Cancelar,
    /// Todo lo que no es un botón, dentro y fuera del cuadro.
    Nada,
}

impl App {
    pub(super) fn preguntar(&mut self, cuadro: Cuadro) {
        self.texto_nombre = match &cuadro {
            Cuadro::Crear(cancion) => rutas::nombre_de_lista(&cancion.titulo),
            Cuadro::Renombrar { antes, .. } => antes.clone(),
            Cuadro::Eliminar { .. } => String::new(),
        };
        // Sin nada que escribir, Intro y Escape le llegan a la ventana.
        let con_nombre = !matches!(cuadro, Cuadro::Eliminar { .. });
        self.efecto(if con_nombre { Efecto::EnfocarCampo } else { Efecto::SoltarCampo });
        self.cuadro = Some(cuadro);
        self.ensuciar(Sucio::TODO);
    }

    pub(super) fn cerrar_cuadro(&mut self) {
        if self.cuadro.take().is_some() {
            self.texto_nombre = String::new();
            self.recien_cerrado = true;
            self.efecto(Efecto::SoltarCampo);
            self.ensuciar(Sucio::TODO);
        }
    }

    /// Una playlist no puede quedar sin nombre.
    pub fn se_puede_aceptar(&self) -> bool {
        matches!(self.cuadro, Some(Cuadro::Eliminar { .. }))
            || !rutas::nombre_de_lista(&self.texto_nombre).is_empty()
    }

    pub(super) fn escribio_nombre(&mut self, texto: &str) {
        let antes = self.se_puede_aceptar();
        self.texto_nombre = texto.into();
        if self.se_puede_aceptar() != antes {
            self.ensuciar(Sucio::TODO);
        }
    }

    pub(super) fn tecla_en_cuadro(&mut self, tecla: Tecla, reloj: Reloj) {
        match tecla {
            Tecla::Intro => self.aceptar(reloj),
            Tecla::Escape | Tecla::Atras => self.cerrar_cuadro(),
            _ => {}
        }
    }

    pub(super) fn boton_de_cuadro(&mut self, boton: BotonCuadro, reloj: Reloj) {
        match boton {
            BotonCuadro::Aceptar => self.aceptar(reloj),
            BotonCuadro::Cancelar => self.cerrar_cuadro(),
            BotonCuadro::Nada => {}
        }
    }

    pub(super) fn aceptar(&mut self, reloj: Reloj) {
        if !self.se_puede_aceptar() {
            return;
        }
        let nombre = rutas::nombre_de_lista(&self.texto_nombre);
        let Some(cuadro) = self.cuadro.clone() else { return };
        self.cerrar_cuadro();
        let que = match cuadro {
            Cuadro::Crear(cancion) => EnLista::Crear { nombre, cancion },
            Cuadro::Renombrar { antes, .. } if antes == nombre => return,
            Cuadro::Renombrar { lista, antes } => EnLista::Renombrar { lista, nombre, antes },
            Cuadro::Eliminar { lista, .. } => {
                // Si ya no está, la quitaron desde otro equipo mientras se preguntaba.
                let Some((lugar, ficha)) = self.biblioteca.lista(lista) else { return };
                EnLista::Eliminar { ficha: Box::new(ficha.clone()), lugar }
            }
        };
        self.cambiar_lista(Cambio { que, con_permiso: false }, reloj);
    }
}
