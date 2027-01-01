//! Moverse por la biblioteca, las listas y el buscador.

use super::*;
use crate::nucleo::api::{Datos, Respuesta};
use crate::nucleo::biblioteca::Paso;
use crate::nucleo::lienzo::Imagen;
use crate::nucleo::modelo::Ficha;
use crate::nucleo::panel::{Busqueda, Encabezado, Fila};
use crate::nucleo::rutas;
use crate::nucleo::tiempo;
use crate::nucleo::uri::Clase;

/// Pantallas anteriores que se conservan para volver al instante.
const HISTORIAL_MAXIMO: usize = 6;
pub(super) const PROPIAS_MAXIMO: usize = 5;
const TIPOS: &str = "track,artist,album,playlist";

pub(super) fn encabezado_de(f: &Ficha) -> Encabezado {
    Encabezado {
        titulo: f.nombre.to_string(),
        detalle: f.detalle.to_string(),
        imagen: f.imagenes.grande.to_string(),
    }
}

impl App {
    /// Abre una pantalla nueva y deja la actual en el historial.
    pub(super) fn abrir(&mut self, destino: Destino, encabezado: Option<Encabezado>, reloj: Reloj) {
        self.columna = Columna::Panel;
        self.foco = Foco::Panel;
        self.ensuciar(Sucio::TODO);
        if self.panel.destino == destino {
            return;
        }
        let mut nuevo = Panel::nuevo(destino, 0);
        let sin_datos = encabezado.is_none();
        if let Some(e) = encabezado {
            nuevo.encabezado = e;
        }
        let anterior = std::mem::replace(&mut self.panel, Panel::nuevo(Destino::Consumo, 0));
        if anterior.destino == Destino::Busqueda {
            // Al volver atrás se escribe de nuevo.
            self.busqueda_en = None;
            self.efecto(Efecto::EscribirCampo(String::new()));
        }
        if anterior.destino != Destino::Asistente {
            self.historial.push(anterior);
            if self.historial.len() > HISTORIAL_MAXIMO {
                self.historial.remove(0);
            }
        }
        self.mostrar(nuevo, reloj);
        if let (Destino::Ficha(uri), true) = (destino, sin_datos) {
            self.pedir_encabezado(uri);
        }
    }

    pub(super) fn mostrar(&mut self, mut panel: Panel, reloj: Reloj) {
        if panel.destino == Destino::Asistente {
            // Ocupa la ventana entera y tiene sus propios campos.
            self.cerrar_cuadro();
        }
        self.vuelta += 1;
        panel.vuelta = self.vuelta;
        if let Destino::Ficha(uri) = panel.destino
            && panel.encabezado.titulo.is_empty()
            && let Some(f) = self.ficha_conocida(&uri)
        {
            panel.encabezado = encabezado_de(&f);
        }
        let sin_nombre = matches!(panel.destino, Destino::Ficha(_)) && panel.encabezado.titulo.is_empty();
        self.panel = panel;
        self.columna = Columna::Panel;
        self.arrastre = None;
        if let Some(texto) = self.panel.destino.a_texto() {
            self.ajustes.destino = texto;
        }
        if let (Destino::Ficha(uri), true) = (self.panel.destino, sin_nombre && self.historial.is_empty()) {
            self.pedir_encabezado(uri);
        }
        self.cargar_visible();
        if self.panel.destino == Destino::Cola {
            self.pedir_cola();
        }
        self.adelgazar(10_000, false, reloj);
        self.ensuciar(Sucio::TODO);
    }

    fn pedir_encabezado(&mut self, uri: Uri) {
        if self.sesion == Sesion::Lista
            && self.medidas.is_some()
            && let Some(peticion) = rutas::encabezado(&uri)
        {
            self.pedir(Asunto::Encabezado { vuelta: self.panel.vuelta }, peticion);
        }
    }

    fn ficha_conocida(&self, uri: &Uri) -> Option<Ficha> {
        Seccion::TODAS
            .iter()
            .flat_map(|s| &self.biblioteca.estante(*s).fichas)
            .find(|f| f.uri == *uri)
            .cloned()
    }

    pub(super) fn abrir_ficha(&mut self, ficha: &Ficha, reloj: Reloj) {
        self.abrir(Destino::Ficha(ficha.uri), Some(encabezado_de(ficha)), reloj);
    }

    /// Vuelve a la pantalla anterior, tal como estaba.
    pub(super) fn atras(&mut self, reloj: Reloj) {
        if self.panel.destino == Destino::Busqueda {
            self.efecto(Efecto::EscribirCampo(String::new()));
            self.busqueda_en = None;
        }
        let angosta = self.distribucion().is_some_and(|d| !d.ancha);
        if angosta && self.columna == Columna::Panel && self.historial.is_empty() {
            self.columna = Columna::Biblioteca;
            self.foco = Foco::Biblioteca;
        } else if let Some(anterior) = self.historial.pop() {
            // Conserva su número de vuelta: lo que venía en camino para ella todavía sirve.
            let volver_a_buscar = anterior.destino == Destino::Busqueda;
            self.panel = anterior;
            self.panel.falla = None;
            if let Some(texto) = self.panel.destino.a_texto() {
                self.ajustes.destino = texto;
            }
            if let (true, Contenido::Busqueda(b)) = (volver_a_buscar, &self.panel.contenido) {
                let texto = b.texto.clone();
                self.efecto(Efecto::EscribirCampo(texto));
            }
            self.acomodar();
            self.cargar_visible();
        } else if self.en_asistente() || self.panel.destino.a_texto().is_none() {
            self.mostrar(Panel::nuevo(Destino::leer(&self.ajustes.destino), 0), reloj);
        }
        self.ensuciar(Sucio::TODO);
    }

    pub fn puede_volver(&self) -> bool {
        !self.historial.is_empty()
            || self.panel.destino.a_texto().is_none() && !self.en_asistente()
            || self.distribucion().is_some_and(|d| !d.ancha)
    }

    // ---- Datos ------------------------------------------------------------------------------

    pub(super) fn poner_al_dia(&mut self, seccion: Seccion, forzar: bool, reloj: Reloj) {
        if self.sesion != Sesion::Lista {
            return;
        }
        self.preguntar_usuario();
        if let Some(peticion) = self.biblioteca.actualizar(seccion, reloj.mono, forzar) {
            self.pedir(Asunto::Estante { seccion, desde: 0, cuenta: self.cuenta }, peticion);
            self.ensuciar(Sucio::BIBLIOTECA);
        }
    }

    /// Sin esto no se sabe cuáles playlists son suyas.
    pub(super) fn preguntar_usuario(&mut self) {
        if self.ajustes.usuario.is_empty() && !std::mem::replace(&mut self.usuario_en_camino, true) {
            self.pedir(Asunto::Usuario { cuenta: self.cuenta }, rutas::usuario());
        }
    }

    pub fn estante_leido(&mut self, seccion: Seccion, datos: &[u8]) {
        self.biblioteca.cargar_copia(seccion, datos);
        if let Destino::Ficha(uri) = self.panel.destino
            && self.panel.encabezado.titulo.is_empty()
            && let Some(f) = self.ficha_conocida(&uri)
        {
            self.panel.encabezado = encabezado_de(&f);
        }
        self.quizas_se_pueda_agregar();
        self.ensuciar(Sucio::TODO);
    }

    /// Pide lo que falte para llenar la parte visible del panel.
    pub(super) fn cargar_visible(&mut self) {
        if self.sesion != Sesion::Lista || self.panel.falla.is_some() {
            return;
        }
        let Some(d) = self.distribucion() else { return };
        // En una sola columna el panel puede estar oculto, pero conviene tener listo el comienzo.
        let alto = d.panel.map_or(d.m.al, |r| r.al);
        let desde = self.panel.en(self.panel.desplazamiento, &d.m).saturating_sub(1);
        let hasta = self.panel.en(self.panel.desplazamiento + alto, &d.m);
        let vuelta = self.panel.vuelta;
        let destino = self.panel.destino;
        let mut pedidos = Vec::new();
        match &mut self.panel.contenido {
            Contenido::Pistas(lista) => {
                for desde in lista.faltan(desde, hasta) {
                    pedidos.push(match destino {
                        Destino::Ficha(uri) if uri.clase == Clase::Album => {
                            (Asunto::PistasDeAlbum { vuelta, desde }, rutas::pistas_de_album(uri.id, desde))
                        }
                        Destino::Ficha(uri) => {
                            (Asunto::Pistas { vuelta, desde }, rutas::pistas_de_lista(uri.id, desde))
                        }
                        _ => (Asunto::Pistas { vuelta, desde }, rutas::me_gusta(desde)),
                    });
                }
            }
            Contenido::Catalogo(lista) => {
                if let (Destino::Ficha(uri), Some(desde)) = (destino, lista.falta(hasta)) {
                    pedidos.push((Asunto::Catalogo { vuelta }, rutas::albumes_de_artista(uri.id, desde)));
                }
            }
            _ => {}
        }
        for (asunto, peticion) in pedidos {
            self.pedir(asunto, peticion);
        }
        self.preguntar_guardadas(desde, hasta);
        self.sugerir();
    }

    /// Vuelve a pedir lo que se está mirando.
    pub(super) fn recargar_panel(&mut self, reloj: Reloj) {
        self.gustan.clear();
        if self.panel.destino == Destino::Busqueda {
            self.panel.falla = None;
            self.buscar_en_spotify();
            self.ensuciar(Sucio::PANEL);
            return;
        }
        let mut nuevo = Panel::nuevo(self.panel.destino, 0);
        nuevo.encabezado = std::mem::take(&mut self.panel.encabezado);
        let columna = self.columna;
        self.mostrar(nuevo, reloj);
        self.columna = columna;
    }

    pub(super) fn pedir_cola(&mut self) {
        if self.sesion == Sesion::Lista && self.medidas.is_some() {
            self.pedir(Asunto::Cola { vuelta: self.panel.vuelta }, rutas::cola());
        }
    }

    pub fn respuesta(&mut self, asunto: Asunto, respuesta: Respuesta, reloj: Reloj) {
        // Venía en camino cuando se borró todo o se dejó esa cuenta: devolvería al disco lo que ya no debe estar,
        // o mezclaría las dos.
        if let Asunto::Estante { cuenta, .. }
        | Asunto::Usuario { cuenta }
        | Asunto::Guardada { cuenta, .. }
        | Asunto::Guardadas { cuenta, .. }
        | Asunto::Guardar { cuenta, .. }
        | Asunto::Cambio { cuenta, .. } = asunto
            && cuenta != self.cuenta
        {
            return;
        }
        if let Err(falla) = &respuesta {
            self.anotar_falla(falla);
        }
        match asunto {
            Asunto::Dispositivos => return self.dispositivos(respuesta, reloj),
            Asunto::Reproducir => return self.respuesta_reproducir(respuesta, reloj),
            Asunto::Estante { seccion, desde, .. } => {
                return self.llego_estante(seccion, desde, respuesta, reloj);
            }
            Asunto::Guardar { uri, valor, .. } => {
                if respuesta.is_ok() {
                    self.vencer_pistas(Destino::MeGusta);
                } else if let Err(falla) = respuesta {
                    if self.gustan.get(&uri) == Some(&Some(valor)) {
                        self.gustan.insert(uri, Some(!valor));
                    }
                    // No se pudo: el botón vuelve a mostrar la verdad.
                    if self.guardada == Some((uri, valor)) {
                        self.guardada = Some((uri, !valor));
                    }
                    self.anunciar(falla.mensaje(), reloj);
                }
                return;
            }
            Asunto::Guardadas { uris, .. } => return self.llegaron_guardadas(&uris, respuesta),
            Asunto::Cambio { cambio, .. } => return self.respuesta_de_cambio(*cambio, respuesta, reloj),
            Asunto::Usuario { .. } => {
                self.usuario_en_camino = false;
                if let Ok(Datos::Usuario(id)) = respuesta {
                    self.ajustes.usuario = id;
                    self.efecto(Efecto::GuardarAjustes);
                    self.quizas_se_pueda_agregar();
                }
                return;
            }
            Asunto::Sugeridas { vuelta, artista, desde } => {
                return self.llegaron_sugeridas(vuelta, artista, desde, respuesta);
            }
            Asunto::Guardada { uri, .. } => {
                if let Ok(Datos::Guardada(valor)) = respuesta
                    && self.rep.pista.uri == uri.to_string()
                {
                    self.guardada = Some((uri, valor));
                    self.ensuciar(Sucio::BANDA);
                }
                return;
            }
            _ => {}
        }
        self.llego_al_panel(asunto, respuesta);
    }

    fn llego_estante(&mut self, seccion: Seccion, desde: u32, respuesta: Respuesta, reloj: Reloj) {
        if self.medidas.is_none() {
            return;
        }
        match respuesta {
            Ok(Datos::Fichas(pagina)) => match self.biblioteca.recibir(seccion, desde, pagina, reloj.mono) {
                Paso::Pedir(desde, peticion) => {
                    self.pedir(Asunto::Estante { seccion, desde, cuenta: self.cuenta }, peticion)
                }
                Paso::Guardar => {
                    let copia = self.biblioteca.estante(seccion).a_json();
                    self.efecto(Efecto::GuardarEstante(seccion, copia));
                    // Puede traer otra cantidad de canciones para la playlist que está abierta.
                    if let Destino::Ficha(uri) = self.panel.destino
                        && let Some(f) = self.ficha_conocida(&uri)
                    {
                        self.panel.encabezado = encabezado_de(&f);
                        self.ensuciar(Sucio::PANEL);
                    }
                    // Si mientras llegaba se cambió otra playlist, esto ya quedó viejo.
                    self.poner_al_dia(seccion, false, reloj);
                }
                Paso::Nada => {}
            },
            Err(falla) => {
                self.biblioteca.fallo(seccion);
                if falla != FallaApi::SinPermiso {
                    self.anunciar(falla.mensaje(), reloj);
                }
            }
            Ok(_) => self.biblioteca.fallo(seccion),
        }
        self.quizas_se_pueda_agregar();
        self.acomodar();
        self.ensuciar(Sucio::BIBLIOTECA);
    }

    fn llego_al_panel(&mut self, asunto: Asunto, respuesta: Respuesta) {
        let vuelta = match asunto {
            Asunto::Encabezado { vuelta }
            | Asunto::Pistas { vuelta, .. }
            | Asunto::PistasDeAlbum { vuelta, .. }
            | Asunto::Catalogo { vuelta }
            | Asunto::Busqueda { vuelta, .. }
            | Asunto::Cola { vuelta } => vuelta,
            _ => return,
        };
        // Puede ser para la pantalla actual o para una que quedó en el historial.
        let actual = self.panel.vuelta == vuelta;
        let final_a_la_vista = self.panel.donde_sugiere().filter(|_| actual && self.se_ven_sugeridas());
        let panel = if actual {
            &mut self.panel
        } else {
            let Some(p) = self.historial.iter_mut().find(|p| p.vuelta == vuelta) else { return };
            p
        };
        match respuesta {
            Ok(datos) => {
                match (&asunto, datos, &mut panel.contenido) {
                    (Asunto::Encabezado { .. }, Datos::Ficha(f), _) => panel.encabezado = encabezado_de(&f),
                    (
                        Asunto::Pistas { desde, .. } | Asunto::PistasDeAlbum { desde, .. },
                        Datos::Pistas(p),
                        Contenido::Pistas(lista),
                    ) => lista.recibir(*desde, p),
                    (Asunto::Catalogo { .. }, Datos::Fichas(p), Contenido::Catalogo(lista)) => {
                        lista.recibir(p)
                    }
                    (Asunto::Busqueda { grupo, .. }, Datos::Resultados(r), Contenido::Busqueda(b)) => {
                        b.recibir(*grupo, *r)
                    }
                    (Asunto::Cola { .. }, Datos::Cola(c), Contenido::Cola(cola)) => *cola = Some(c),
                    _ => {}
                }
                if !matches!(asunto, Asunto::Encabezado { .. }) {
                    panel.falla = None;
                }
            }
            Err(falla) => {
                match (&asunto, &mut panel.contenido) {
                    (
                        Asunto::Pistas { desde, .. } | Asunto::PistasDeAlbum { desde, .. },
                        Contenido::Pistas(l),
                    ) => l.fallo(*desde),
                    (_, Contenido::Catalogo(l)) => l.fallo(),
                    (_, Contenido::Busqueda(b)) => b.cargando = false,
                    _ => {}
                }
                if !matches!(asunto, Asunto::Encabezado { .. }) {
                    panel.falla = Some(falla);
                }
            }
        }
        if actual {
            self.completar_encabezado();
            if let Some(antes) = final_a_la_vista {
                self.sujetar_el_final(antes);
            }
            self.acomodar();
            self.cargar_visible();
            self.ensuciar(Sucio::PANEL);
        }
    }

    /// La playlist creció mientras se miraba su final. Se corre lo mismo, para que lo que está bajo el puntero siga ahí.
    fn sujetar_el_final(&mut self, antes: usize) {
        let (Some(ahora), Some(m)) = (self.panel.donde_sugiere(), self.medidas) else { return };
        if ahora > antes {
            self.panel.desplazamiento += self.panel.arriba(ahora, &m) - self.panel.arriba(antes, &m);
            self.panel.elegida = self.panel.elegida.map(|i| if i >= antes { i + ahora - antes } else { i });
        }
    }

    fn completar_encabezado(&mut self) {
        if self.panel.destino == Destino::MeGusta
            && let Contenido::Pistas(l) = &self.panel.contenido
            && let Some(total) = l.total
        {
            self.panel.encabezado.detalle = tiempo::canciones(total as u32);
        }
    }

    pub fn llego_caratula(&mut self, clave: u64, imagen: Option<Imagen>) {
        self.caratulas.recibir(clave, imagen);
        self.ensuciar(Sucio::TODO);
    }

    // ---- Buscador ---------------------------------------------------------------------------

    pub fn escribio(&mut self, cual: Cual, texto: &str, reloj: Reloj) {
        match cual {
            Cual::IdCliente => self.texto_id = texto.into(),
            Cual::Clave => self.texto_clave = texto.into(),
            Cual::Nombre => self.escribio_nombre(texto),
            Cual::Buscador => self.escribio_busqueda(texto.trim(), reloj),
        }
    }

    fn escribio_busqueda(&mut self, texto: &str, reloj: Reloj) {
        if texto.is_empty() {
            self.busqueda_en = None;
            if self.panel.destino == Destino::Busqueda {
                self.historial.retain(|p| p.destino != Destino::Busqueda);
                self.atras(reloj);
            }
            return;
        }
        if let Contenido::Busqueda(b) = &self.panel.contenido
            && b.texto == texto
        {
            return;
        }
        if self.panel.destino != Destino::Busqueda {
            let foco = self.foco;
            self.abrir(Destino::Busqueda, None, reloj);
            self.foco = foco;
        }
        let propias = self.biblioteca.buscar(texto, PROPIAS_MAXIMO);
        // Los resultados de la búsqueda anterior se quedan hasta que lleguen los nuevos, para que la
        // pantalla no parpadee con cada letra.
        self.vuelta += 1;
        self.panel.vuelta = self.vuelta;
        self.panel.falla = None;
        self.panel.desplazamiento = 0;
        self.panel.elegida = None;
        if let Contenido::Busqueda(b) = &mut self.panel.contenido {
            if b.texto.is_empty() {
                **b = Busqueda::nueva(texto, propias);
            } else {
                b.texto = texto.into();
                b.propias = propias;
            }
            b.cargando = true;
        }
        self.busqueda_en = Some(reloj.mono + ESPERA_BUSQUEDA_MS);
        self.ensuciar(Sucio::PANEL);
    }

    pub(super) fn buscar_en_spotify(&mut self) {
        self.busqueda_en = None;
        let vuelta = self.panel.vuelta;
        let lista = self.sesion == Sesion::Lista;
        let Contenido::Busqueda(b) = &mut self.panel.contenido else { return };
        if !lista {
            b.cargando = false;
            self.panel.falla = Some(FallaApi::SinPermiso);
            self.ensuciar(Sucio::PANEL);
            return;
        }
        // Conserva lo escrito pero vuelve a mostrar pocos resultados por grupo.
        let texto = b.texto.clone();
        let hallados = std::mem::take(&mut b.hallados);
        let respondida = b.respondida;
        **b = Busqueda::nueva(&texto, std::mem::take(&mut b.propias));
        b.hallados = hallados;
        b.respondida = respondida;
        b.cargando = true;
        self.pedir(Asunto::Busqueda { vuelta, grupo: None }, rutas::buscar(&texto, TIPOS, 0));
    }

    // ---- Desplazamiento -----------------------------------------------------------------------

    /// Mantiene los desplazamientos dentro de lo que hay.
    pub(super) fn acomodar(&mut self) {
        let Some(d) = self.distribucion() else { return };
        if let Some(r) = d.panel {
            let tope = (self.alto_panel(&d) - r.al).max(0);
            self.panel.desplazamiento = self.panel.desplazamiento.clamp(0, tope);
        }
        if d.biblioteca.is_some() {
            let tope = (self.alto_estante(&d) - d.estante.al).max(0);
            let posicion = &mut self.biblioteca.desplazamiento[self.biblioteca.seccion as usize];
            *posicion = (*posicion).clamp(0, tope);
        }
    }

    pub fn alto_panel(&self, d: &Distribucion) -> i32 {
        if self.en_asistente() { self.alto_asistente.get() } else { self.panel.alto_total(&d.m) }
    }

    pub fn alto_estante(&self, d: &Distribucion) -> i32 {
        self.biblioteca.filas() as i32 * d.m.p(ALTO_FILA_BIBLIOTECA)
    }

    pub(super) fn desplazar_panel(&mut self, hasta: i32, reloj: Reloj) {
        let antes = self.panel.desplazamiento;
        self.panel.desplazamiento = hasta;
        self.acomodar();
        if self.panel.desplazamiento != antes {
            // Se pide cuando el movimiento se calma: así, recorrer una lista larga de un tirón no
            // descarga todo lo que pasa por delante.
            self.cargar_en = Some(reloj.mono + ESPERA_CARGA_MS);
            self.ensuciar(Sucio::PANEL);
        }
    }

    pub(super) fn desplazar_biblioteca(&mut self, hasta: i32) {
        let i = self.biblioteca.seccion as usize;
        let antes = self.biblioteca.desplazamiento[i];
        self.biblioteca.desplazamiento[i] = hasta;
        self.acomodar();
        if self.biblioteca.desplazamiento[i] != antes {
            self.ensuciar(Sucio::BIBLIOTECA);
        }
    }

    /// Mueve lo justo para que la fila elegida quede a la vista.
    pub(super) fn mostrar_elegida(&mut self, reloj: Reloj) {
        let Some(d) = self.distribucion() else { return };
        match self.foco {
            Foco::Panel => {
                let (Some(i), Some(r)) = (self.panel.elegida, d.panel) else { return };
                let arriba = self.panel.arriba(i, &d.m);
                let abajo = self.panel.arriba(i + 1, &d.m);
                // Al subir a la primera fila se muestra también el encabezado.
                let arriba = if i == 1 { 0 } else { arriba };
                let actual = self.panel.desplazamiento;
                self.desplazar_panel(actual.min(arriba).max(abajo + d.m.p(8) - r.al), reloj);
            }
            Foco::Biblioteca => {
                let Some(i) = self.biblioteca.elegida else { return };
                let alto = d.m.p(ALTO_FILA_BIBLIOTECA);
                let actual = self.biblioteca.desplazamiento[self.biblioteca.seccion as usize];
                let arriba = i as i32 * alto;
                self.desplazar_biblioteca(actual.min(arriba).max(arriba + alto - d.estante.al));
            }
        }
    }

    pub(super) fn cambiar_seccion(&mut self, seccion: Seccion, reloj: Reloj) {
        if self.biblioteca.seccion != seccion {
            self.biblioteca.seccion = seccion;
            self.biblioteca.elegida = None;
        }
        self.poner_al_dia(seccion, false, reloj);
        self.acomodar();
        self.ensuciar(Sucio::BIBLIOTECA);
    }

    pub(super) fn abrir_fila_biblioteca(&mut self, fila: usize, reloj: Reloj) {
        self.biblioteca.elegida = Some(fila);
        match self.biblioteca.ficha(fila).cloned() {
            Some(ficha) => self.abrir_ficha(&ficha, reloj),
            None if self.biblioteca.seccion == Seccion::Listas && fila == 0 => {
                self.abrir(Destino::MeGusta, None, reloj)
            }
            None => {}
        }
        self.foco = Foco::Biblioteca;
    }

    /// Doble clic o Intro sobre una fila del panel.
    pub(super) fn activar_fila(&mut self, i: usize, reloj: Reloj) {
        let Some(fila) = self.panel.fila(i) else { return };
        match fila {
            Fila::VerMas(grupo) => self.ver_mas(grupo),
            Fila::Ajuste(ajuste) => self.ajustar(ajuste, reloj),
            _ if self.panel.pista(fila).is_some() => self.reproducir_pista(fila, reloj),
            _ => {
                if let Some(ficha) = self.panel.ficha(fila).cloned() {
                    self.abrir_ficha(&ficha, reloj);
                }
            }
        }
    }
}

/// Alto de una fila de la biblioteca, en puntos.
pub const ALTO_FILA_BIBLIOTECA: i32 = 57;
