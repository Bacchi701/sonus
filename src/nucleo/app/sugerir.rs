//! Canciones para agregar al final de la playlist abierta.

use super::*;
use crate::nucleo::api::{Cancion, Datos, EnLista, Respuesta};
use crate::nucleo::modelo::{Autor, Pista};
use crate::nucleo::panel::Fila;
use crate::nucleo::rutas;
use crate::nucleo::uri::{Clase, Id};

/// Espera antes de preguntar otra vez por la cola, cuando el motor todavía no sabe cómo se llaman las canciones.
const NOMBRES_MS: u64 = 1_500;

/// Una canción de la cola del motor, como las de la Web API.
fn de_la_cola(e: Entidad) -> Option<Pista> {
    let uri = Uri::leer(&e.uri).filter(|_| !e.nombre.is_empty())?;
    let id = |direccion: &str, clase| Uri::leer(direccion).filter(|u| u.clase == clase).map(|u| u.id);
    let artistas = e.autores_en_linea().into();
    let autores: Vec<Autor> = e
        .autores
        .iter()
        .filter_map(|a| Some(Autor { id: id(&a.uri, Clase::Artista)?, nombre: a.nombre.as_str().into() }))
        .collect();
    Some(Pista {
        uri: Some(uri),
        titulo: e.nombre.into(),
        artistas,
        album_id: id(&e.origen.uri, Clase::Album),
        album: e.origen.nombre.into(),
        artista_id: autores.first().map(|a| a.id),
        autores: if autores.len() > 1 { autores.into() } else { Box::default() },
        duracion_ms: e.duracion_ms,
        explicita: e.explicita,
        disponible: true,
        imagen: e.caratula.into(),
    })
}

impl App {
    /// Solo se ofrecen donde se pueden agregar. Devuelve si recién ahora se supo que aquí se puede.
    fn revisar_sugeridas(&mut self) -> bool {
        let Destino::Ficha(uri) = self.panel.destino else { return false };
        let falta = self.panel.sugeridas.is_none() && self.sesion == Sesion::Lista;
        if !falta || !self.listas_propias().any(|f| f.uri == uri) {
            return false;
        }
        self.panel.sugeridas = Some(Box::default());
        self.ensuciar(Sucio::PANEL);
        true
    }

    /// Se supo algo nuevo de las playlists, o de quién es la cuenta.
    pub(super) fn quizas_se_pueda_agregar(&mut self) {
        if self.revisar_sugeridas() {
            self.cargar_visible();
        }
    }

    pub(super) fn se_ven_sugeridas(&self) -> bool {
        let Some((d, titulo)) = self.distribucion().zip(self.panel.donde_sugiere()) else { return false };
        d.panel.is_some_and(|r| self.panel.en(self.panel.desplazamiento + r.al - 1, &d.m) >= titulo)
    }

    /// Busca las que falten. No se pide nada hasta que el final de la playlist está a la vista.
    pub(super) fn sugerir(&mut self) {
        self.revisar_sugeridas();
        if !self.se_ven_sugeridas() {
            return;
        }
        let vuelta = self.panel.vuelta;
        let (Contenido::Pistas(lista), Some(s)) = (&self.panel.contenido, &mut self.panel.sugeridas) else {
            return;
        };
        if !lista.con_final() {
            return;
        }
        for c in s.buscar(lista, &mut self.azar) {
            let asunto = Asunto::Sugeridas { vuelta, artista: c.artista, desde: c.desde };
            self.efectos.push(Efecto::Api(asunto, rutas::canciones_de(&c.nombre, c.desde)));
        }
        self.mirar_cola();
    }

    pub(super) fn llegaron_sugeridas(&mut self, vuelta: u32, artista: Id, desde: u32, respuesta: Respuesta) {
        let respuesta = respuesta.and_then(|datos| match datos {
            Datos::Resultados(r) => Ok(r.pistas),
            _ => Err(FallaApi::Ilegible),
        });
        for p in std::iter::once(&mut self.panel).chain(&mut self.historial).filter(|p| p.vuelta == vuelta) {
            if let (Contenido::Pistas(lista), Some(s)) = (&p.contenido, &mut p.sugeridas) {
                s.llegaron(artista, desde, respuesta.clone(), lista);
            }
        }
        if self.panel.vuelta == vuelta {
            self.cambiaron_sugeridas();
        }
    }

    /// Cambió lo que va al final, y con eso lo que se ve.
    fn cambiaron_sugeridas(&mut self) {
        self.acomodar();
        self.cargar_visible();
        self.ensuciar(Sucio::PANEL);
    }

    pub(super) fn otras_sugeridas(&mut self) {
        if let Some(s) = &mut self.panel.sugeridas {
            s.otras();
            self.panel.elegida = None;
            self.cambiaron_sugeridas();
        }
    }

    pub(super) fn agregar_sugerida(&mut self, fila: usize, reloj: Reloj) {
        let pista = self.panel.fila(fila).filter(|f| matches!(f, Fila::Sugerida(_)));
        let Some(p) = pista.and_then(|f| self.panel.pista(f)) else { return };
        let Some(uri) = p.uri else { return };
        self.agregar_a_la_abierta(Cancion { uri, titulo: p.titulo.to_string() }, reloj);
    }

    pub(super) fn agregar_a_la_abierta(&mut self, cancion: Cancion, reloj: Reloj) {
        let Destino::Ficha(lista) = self.panel.destino else { return };
        let nombre = self.listas_propias().find(|f| f.uri == lista).map(|f| f.nombre.to_string());
        let (Some(nombre), Some(s)) = (nombre, &mut self.panel.sugeridas) else { return };
        if s.se_agrega(cancion.uri) {
            return;
        }
        s.se_pidio_agregar(cancion.uri);
        let que = EnLista::Agregar { lista, nombre, cancion, recien_creada: false };
        self.cambiar_lista(Cambio { que, con_permiso: false }, reloj);
        self.ensuciar(Sucio::PANEL);
    }

    /// Se agregó o no. La canción pudo elegirse desde aquí o desde el menú de cualquier otra pantalla.
    pub(super) fn termino_de_agregar(&mut self, que: &EnLista, bien: bool) {
        let EnLista::Agregar { lista, cancion, .. } = que else { return };
        for p in std::iter::once(&mut self.panel).chain(&mut self.historial) {
            if p.destino == Destino::Ficha(*lista)
                && let Some(s) = &mut p.sugeridas
            {
                if bien { s.se_agrego(cancion.uri) } else { s.no_se_agrego(cancion.uri) }
            }
        }
        self.ensuciar(Sucio::PANEL);
    }

    // ---- Las que elige Spotify -----------------------------------------------------------------

    /// De qué lista viene lo que suena. Cuando se acaba y Spotify sigue solo, todavía es esa.
    pub(super) fn anotar_lista_que_suena(&mut self) {
        let contexto = &self.rep.contexto.uri;
        match Uri::leer(contexto) {
            Some(uri) => self.ultima_lista = Some(uri),
            None if contexto.contains(":collection") => self.ultima_lista = None,
            None => {}
        }
    }

    /// Le pregunta al motor con qué va a seguir, una vez por canción.
    pub(super) fn mirar_cola(&mut self) {
        let suya = self.ultima_lista.is_some_and(|uri| self.panel.destino == Destino::Ficha(uri));
        let aqui = self.motor == EstadoMotor::Listo && self.rep.activo && !self.rep.pista.vacia();
        if suya && aqui && self.cola_de != self.rep.pista.uri && self.se_ven_sugeridas() {
            self.cola_de.clone_from(&self.rep.pista.uri);
            self.cola_en = None;
            self.efecto(Efecto::Motor(PedidoMotor::Enviar(Orden::VerCola)));
        }
    }

    pub(super) fn mirar_cola_otra_vez(&mut self) {
        if self.motor == EstadoMotor::Listo && self.rep.activo && self.cola_de == self.rep.pista.uri {
            self.efecto(Efecto::Motor(PedidoMotor::Enviar(Orden::VerCola)));
        }
    }

    /// El motor contó qué puso Autoplay después de la lista.
    pub(super) fn llegaron_parecidas(&mut self, parecidas: Vec<Entidad>, reloj: Reloj) {
        let Some(lista) = self.ultima_lista.filter(|_| self.medidas.is_some() && self.pedido.is_none())
        else {
            return;
        };
        let suya = Destino::Ficha(lista);
        let con_nombre = parecidas.iter().filter(|e| !e.nombre.is_empty()).count();
        let mut pistas: Vec<Pista> = Vec::new();
        // La primera que puso Spotify ya está sonando, y en la cola no viene.
        if self.rep.contexto.uri != lista.to_string() && self.rep.en_marcha() {
            pistas.extend(de_la_cola(self.rep.pista.clone()));
        }
        pistas.extend(parecidas.into_iter().filter_map(de_la_cola));
        if con_nombre == 0 {
            // Recién elegidas pueden venir sin nombre. Se pregunta de nuevo una sola vez por canción.
            if self.cola_de == self.rep.pista.uri && self.repreguntada != self.cola_de {
                self.repreguntada.clone_from(&self.cola_de);
                self.cola_en = Some(reloj.mono + NOMBRES_MS);
            }
            return;
        }
        let mut cambio = false;
        for p in std::iter::once(&mut self.panel).chain(&mut self.historial).filter(|p| p.destino == suya) {
            if let (Contenido::Pistas(lista), Some(s)) = (&p.contenido, &mut p.sugeridas) {
                cambio |= s.sigue_spotify(pistas.clone(), lista);
            }
        }
        if cambio && self.panel.destino == suya {
            self.cambiaron_sugeridas();
        }
    }
}
