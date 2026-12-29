//! Lo que se cambia en la cuenta desde el menú de una canción: sus playlists y «Canciones que te gustan».

use super::*;
use crate::nucleo::api::{Cambio, Datos, EnLista, Respuesta};
use crate::nucleo::rutas::{self, POR_CONSULTA_GUARDADAS};
use crate::nucleo::uri::Clase;

/// De cuántas canciones se recuerda si están guardadas. Pasadas estas se empieza de nuevo.
const GUSTAN_MAXIMO: usize = 2000;

impl App {
    // ---- Playlists --------------------------------------------------------------------------

    /// Playlists donde esta persona puede agregar canciones.
    pub(super) fn listas_propias(&self) -> impl Iterator<Item = &crate::nucleo::modelo::Ficha> {
        let listas = &self.biblioteca.estante(Seccion::Listas).fichas;
        listas.iter().filter(|f| f.se_puede_cambiar(&self.ajustes.usuario))
    }

    pub(super) fn cambiar_lista(&mut self, cambio: Cambio, reloj: Reloj) {
        if !self.ajustes.cambia_listas {
            // Dio permiso cuando Sonus no pedía este. Mientras lo da, lo demás sigue funcionando con el que hay.
            self.cambio_pendiente = Some(cambio);
            self.efecto(Efecto::IniciarSesion(self.ajustes.id_cliente.clone()));
            self.anunciar(
                "Falta tu permiso para cambiar playlists. Acéptalo en el navegador y Sonus sigue solo.",
                reloj,
            );
            return;
        }
        let peticion = match &cambio.que {
            EnLista::Crear => rutas::crear_lista(&cambio.titulo),
            EnLista::Agregar { lista, .. } => rutas::agregar_a_lista(lista, &cambio.pista),
            EnLista::Quitar { lista, .. } => rutas::quitar_de_lista(lista, &cambio.pista),
        };
        self.pedir(Asunto::Cambio(Box::new(cambio)), peticion);
    }

    /// Terminó la vuelta por el navegador que se abrió solo para cambiar una playlist.
    pub(super) fn seguir_con_el_cambio(&mut self, aviso: &AvisoSesion, reloj: Reloj) {
        let Some(cambio) = self.cambio_pendiente.take() else { return };
        match aviso {
            AvisoSesion::Lista => self.cambiar_lista(Cambio { con_permiso: true, ..cambio }, reloj),
            AvisoSesion::Cancelada => {
                self.anunciar("La playlist quedó igual: no se dio el permiso en Spotify.", reloj)
            }
            AvisoSesion::Fallo(motivo) => self.anunciar(format!("La playlist quedó igual. {motivo}"), reloj),
        }
    }

    pub(super) fn respuesta_de_cambio(&mut self, cambio: Cambio, respuesta: Respuesta, reloj: Reloj) {
        let titulo = &cambio.titulo;
        match (respuesta, &cambio.que) {
            (Ok(Datos::Ficha(f)), EnLista::Crear) => {
                let (lista, nombre) = (f.uri, f.nombre.to_string());
                let que = EnLista::Agregar { lista, nombre, recien_creada: true };
                self.cambiar_lista(Cambio { que, ..cambio }, reloj);
            }
            (Ok(_), EnLista::Crear) => {}
            (Ok(_), EnLista::Agregar { lista, nombre, recien_creada }) => {
                let texto = if *recien_creada {
                    format!("Se creó la playlist «{nombre}» con la canción.")
                } else {
                    format!("«{titulo}» quedó en «{nombre}».")
                };
                self.anunciar(texto, reloj);
                self.lista_cambio(*lista, reloj);
            }
            (Ok(_), EnLista::Quitar { lista, nombre }) => {
                self.anunciar(format!("«{titulo}» ya no está en «{nombre}»."), reloj);
                self.lista_cambio(*lista, reloj);
            }
            (Err(falla), _) if falla.falta_autorizar() && !cambio.con_permiso => {
                self.ajustes.cambia_listas = false;
                self.cambiar_lista(cambio, reloj);
            }
            (Err(falla), _) => {
                if falla.falta_autorizar() {
                    self.ajustes.cambia_listas = false;
                }
                if let EnLista::Agregar { lista, nombre, recien_creada: true } = &cambio.que {
                    let motivo = falla.mensaje();
                    self.anunciar(format!("Se creó «{nombre}», pero quedó vacía. {motivo}"), reloj);
                    return self.lista_cambio(*lista, reloj);
                }
                self.anunciar(falla.mensaje(), reloj);
            }
        }
    }

    /// Vuelve a leer una playlist que cambió, sin mover lo que se está mirando.
    fn lista_cambio(&mut self, lista: Uri, reloj: Reloj) {
        self.vencer_pistas(Destino::Ficha(lista));
        self.biblioteca.vencer(Seccion::Listas);
        if self.medidas.is_some() {
            self.poner_al_dia(Seccion::Listas, false, reloj);
        }
    }

    pub(super) fn vencer_pistas(&mut self, destino: Destino) {
        for p in std::iter::once(&mut self.panel).chain(&mut self.historial) {
            if p.destino == destino
                && let Contenido::Pistas(l) = &mut p.contenido
            {
                l.vencer();
            }
        }
        if self.panel.destino == destino {
            self.cargar_visible();
        }
    }

    // ---- Canciones que te gustan --------------------------------------------------------------

    /// Si una canción está guardada. `None` mientras no se sabe.
    pub(super) fn gusta(&self, uri: Uri) -> Option<bool> {
        match self.guardada {
            Some((actual, valor)) if actual == uri => Some(valor),
            _ => self.gustan.get(&uri).copied().flatten(),
        }
    }

    /// Pregunta por las canciones que están a la vista, para que el menú diga la verdad al abrirlo.
    pub(super) fn preguntar_guardadas(&mut self, desde: usize, hasta: usize) {
        if self.gustan.len() > GUSTAN_MAXIMO {
            self.gustan.clear();
        }
        // Las de «Canciones que te gustan» están guardadas, salvo las que se quiten desde aquí.
        if self.panel.destino == Destino::MeGusta {
            return;
        }
        let mut faltan: Vec<Uri> = Vec::new();
        let mut a_la_vista = false;
        for i in desde..desde + POR_CONSULTA_GUARDADAS + 2 {
            let Some(pista) = self.panel.fila(i).and_then(|f| self.panel.pista(f)) else { continue };
            let nueva = pista
                .uri
                .filter(|u| u.clase == Clase::Pista && !self.gustan.contains_key(u) && !faltan.contains(u));
            if let Some(uri) = nueva.filter(|_| faltan.len() < POR_CONSULTA_GUARDADAS) {
                a_la_vista |= i <= hasta;
                faltan.push(uri);
            }
        }
        // Las que siguen más abajo aprovechan el viaje, pero no lo justifican.
        if a_la_vista {
            self.gustan.extend(faltan.iter().map(|u| (*u, None)));
            let peticion = rutas::estan_guardadas(&faltan);
            self.pedir(Asunto::Guardadas(faltan), peticion);
        }
    }

    pub(super) fn llegaron_guardadas(&mut self, uris: &[Uri], respuesta: Respuesta) {
        let valores = if let Ok(Datos::Guardadas(v)) = respuesta { v } else { Vec::new() };
        for (i, uri) in uris.iter().enumerate() {
            // Lo que se guardó o se quitó mientras tanto es más nuevo que esta respuesta.
            if self.gustan.get(uri) == Some(&None) {
                match valores.get(i) {
                    Some(v) => self.gustan.insert(*uri, Some(*v)),
                    None => self.gustan.remove(uri),
                };
            }
        }
    }
}
