//! Lo que se cambia en la cuenta desde el menú de una canción: sus playlists y «Canciones que te gustan».

use super::entrada::corto;
use super::navegar::PROPIAS_MAXIMO;
use super::*;
use crate::nucleo::api::{Cambio, Datos, EnLista, Respuesta};
use crate::nucleo::modelo::Ficha;
use crate::nucleo::rutas::{self, POR_CONSULTA_GUARDADAS};
use crate::nucleo::uri::Clase;

/// De cuántas canciones se recuerda si están guardadas. Pasadas estas se empieza de nuevo.
const GUSTAN_MAXIMO: usize = 2000;

impl App {
    // ---- Playlists --------------------------------------------------------------------------

    /// Playlists donde esta persona puede agregar canciones.
    pub(super) fn listas_propias(&self) -> impl Iterator<Item = &Ficha> {
        let listas = &self.biblioteca.estante(Seccion::Listas).fichas;
        listas.iter().filter(|f| f.se_puede_cambiar(&self.ajustes.usuario))
    }

    pub(super) fn cambiar_lista(&mut self, cambio: Cambio, reloj: Reloj) {
        if !self.ajustes.cambia_listas {
            // Dio permiso cuando Sonus no pedía este. Mientras lo da, lo demás sigue funcionando con el que hay.
            if let Some(otro) = self.cambio_pendiente.replace(cambio) {
                self.termino_de_agregar(&otro.que, false);
            }
            self.efecto(Efecto::IniciarSesion(self.ajustes.id_cliente.clone()));
            self.anunciar(
                "Falta tu permiso para cambiar playlists. Acéptalo en el navegador y Sonus sigue solo.",
                reloj,
            );
            return;
        }
        let peticion = match &cambio.que {
            EnLista::Crear { nombre, .. } => rutas::crear_lista(nombre),
            EnLista::Agregar { lista, cancion, .. } => rutas::agregar_a_lista(lista, &cancion.uri),
            EnLista::Quitar { lista, cancion, .. } => rutas::quitar_de_lista(lista, &cancion.uri),
            // Estos dos se ven hechos de inmediato. Si Spotify no los acepta, se deshacen.
            EnLista::Renombrar { lista, nombre, .. } => {
                self.poner_nombre(*lista, nombre, reloj);
                rutas::renombrar_lista(lista, nombre)
            }
            EnLista::Eliminar { ficha, .. } => {
                self.sacar_lista(ficha.uri, reloj);
                rutas::guardar(&ficha.uri, false)
            }
        };
        self.pedir(Asunto::Cambio { cambio: Box::new(cambio), cuenta: self.cuenta }, peticion);
    }

    /// Terminó la vuelta por el navegador que se abrió solo para cambiar una playlist.
    pub(super) fn seguir_con_el_cambio(&mut self, aviso: &AvisoSesion, reloj: Reloj) {
        let Some(cambio) = self.cambio_pendiente.take() else { return };
        if *aviso != AvisoSesion::Lista {
            self.termino_de_agregar(&cambio.que, false);
        }
        match aviso {
            AvisoSesion::Lista => self.cambiar_lista(Cambio { con_permiso: true, ..cambio }, reloj),
            AvisoSesion::Cancelada => {
                self.anunciar("La playlist quedó igual: no se dio el permiso en Spotify.", reloj)
            }
            AvisoSesion::Fallo(motivo) => self.anunciar(format!("La playlist quedó igual. {motivo}"), reloj),
        }
    }

    pub(super) fn respuesta_de_cambio(&mut self, cambio: Cambio, respuesta: Respuesta, reloj: Reloj) {
        let falla = match respuesta {
            Ok(datos) => return self.se_hizo(cambio, datos, reloj),
            Err(falla) => falla,
        };
        self.deshacer(&cambio.que, reloj);
        if falla.falta_autorizar() {
            self.ajustes.cambia_listas = false;
            if !cambio.con_permiso {
                return self.cambiar_lista(cambio, reloj);
            }
        }
        self.termino_de_agregar(&cambio.que, false);
        let motivo = falla.mensaje();
        let texto = match &cambio.que {
            EnLista::Agregar { nombre, recien_creada: true, .. } => {
                format!("Se creó «{nombre}», pero quedó vacía. {motivo}")
            }
            EnLista::Renombrar { antes, .. } => format!("«{}» no cambió de nombre. {motivo}", corto(antes)),
            EnLista::Eliminar { ficha, .. } => {
                format!("«{}» sigue en tu biblioteca. {motivo}", corto(&ficha.nombre))
            }
            _ => motivo,
        };
        self.anunciar(texto, reloj);
        if let EnLista::Agregar { lista, recien_creada: true, .. } = cambio.que {
            self.lista_cambio(lista, reloj);
        }
    }

    fn se_hizo(&mut self, cambio: Cambio, datos: Datos, reloj: Reloj) {
        self.termino_de_agregar(&cambio.que, true);
        let (lista, texto) = match cambio.que {
            EnLista::Crear { cancion, .. } => {
                let Datos::Ficha(f) = datos else { return };
                let (lista, nombre) = (f.uri, f.nombre.to_string());
                // Spotify pone las nuevas arriba.
                self.biblioteca.poner(0, *f);
                self.mostrar_las_que_hay();
                let que = EnLista::Agregar { lista, nombre, cancion, recien_creada: true };
                return self.cambiar_lista(Cambio { que, con_permiso: cambio.con_permiso }, reloj);
            }
            EnLista::Agregar { lista, nombre, recien_creada: true, .. } => {
                (lista, format!("Se creó la playlist «{nombre}» con la canción."))
            }
            EnLista::Agregar { lista, nombre, cancion, .. } => {
                (lista, format!("«{}» quedó en «{nombre}».", cancion.titulo))
            }
            EnLista::Quitar { lista, nombre, cancion } => {
                (lista, format!("«{}» ya no está en «{nombre}».", cancion.titulo))
            }
            // El nombre nuevo ya está a la vista.
            EnLista::Renombrar { .. } => return,
            EnLista::Eliminar { ficha, .. } => {
                let nombre = corto(&ficha.nombre);
                let texto = if ficha.es_de(&self.ajustes.usuario) {
                    format!("Se eliminó «{nombre}».")
                } else {
                    format!("«{nombre}» ya no está en tu biblioteca.")
                };
                return self.anunciar(texto, reloj);
            }
        };
        self.anunciar(texto, reloj);
        self.lista_cambio(lista, reloj);
    }

    // ---- Lo que se ve cambiado antes de que conteste Spotify ------------------------------------

    fn poner_nombre(&mut self, lista: Uri, nombre: &str, reloj: Reloj) {
        self.biblioteca.renombrar(lista, nombre, reloj.mono);
        for p in std::iter::once(&mut self.panel).chain(&mut self.historial) {
            if p.destino == Destino::Ficha(lista) {
                p.encabezado.titulo = nombre.into();
            }
            if let Contenido::Busqueda(b) = &mut p.contenido {
                let fichas = b.propias.iter_mut().chain(&mut b.hallados.listas.elementos);
                fichas.filter(|f| f.uri == lista).for_each(|f| f.nombre = nombre.into());
            }
        }
        self.mostrar_las_que_hay();
    }

    fn sacar_lista(&mut self, lista: Uri, reloj: Reloj) {
        self.biblioteca.sacar(lista, reloj.mono);
        let suya = Destino::Ficha(lista);
        self.historial.retain(|p| p.destino != suya);
        if self.panel.destino == suya {
            let columna = self.columna;
            if self.historial.is_empty() {
                self.mostrar(Panel::nuevo(Destino::MeGusta, 0), reloj);
            } else {
                self.atras(reloj);
            }
            self.columna = columna;
        }
        // Que al abrir la ventana otro día no se vuelva a ella.
        if Destino::leer(&self.ajustes.destino) == suya {
            self.ajustes.destino = Destino::MeGusta.a_texto().unwrap_or_default();
        }
        if !self.con_teclado {
            // La había marcado el clic derecho, y la que ocupa su lugar es otra.
            self.biblioteca.elegida = None;
        }
        self.buscar_propias();
        self.mostrar_las_que_hay();
    }

    fn deshacer(&mut self, que: &EnLista, reloj: Reloj) {
        match que {
            EnLista::Renombrar { lista, antes, .. } => self.poner_nombre(*lista, antes, reloj),
            EnLista::Eliminar { ficha, lugar } => {
                self.biblioteca.poner(*lugar, Ficha::clone(ficha));
                self.buscar_propias();
                self.mostrar_las_que_hay();
            }
            _ => {}
        }
    }

    /// El buscador también muestra playlists de la biblioteca.
    fn buscar_propias(&mut self) {
        for p in std::iter::once(&mut self.panel).chain(&mut self.historial) {
            if let Contenido::Busqueda(b) = &mut p.contenido {
                b.propias = self.biblioteca.buscar(&b.texto, PROPIAS_MAXIMO);
                p.elegida = None;
            }
        }
    }

    /// Dibuja la columna de nuevo y deja igual la copia del disco, que es lo primero que se ve al abrir la ventana.
    fn mostrar_las_que_hay(&mut self) {
        if self.medidas.is_some() {
            let copia = self.biblioteca.estante(Seccion::Listas).a_json();
            self.efecto(Efecto::GuardarEstante(Seccion::Listas, copia));
        }
        self.acomodar();
        self.ensuciar(Sucio::TODO);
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
            self.pedir(Asunto::Guardadas { uris: faltan, cuenta: self.cuenta }, peticion);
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
