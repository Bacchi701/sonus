//! Ratón, teclado y menús.

use super::*;
use crate::nucleo::api::{Cancion, EnLista};
use crate::nucleo::panel::Fila;
use crate::nucleo::uri::Clase;

/// Teclas que maneja la ventana. Las letras del buscador no pasan por aquí.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tecla {
    Arriba,
    Abajo,
    PaginaArriba,
    PaginaAbajo,
    Inicio,
    Fin,
    Intro,
    Espacio,
    /// Cambia entre biblioteca y panel.
    OtraColumna,
    Escape,
    Atras,
    Recargar,
    Buscar,
    Menu,
    SubirVolumen,
    BajarVolumen,
    Siguiente,
    Anterior,
    Seccion(Seccion),
}

/// Barra de desplazamiento: dónde va el mango y cómo se arrastra.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Barra {
    pub pista: crate::nucleo::geometria::Rect,
    pub contenido: i32,
    pub posicion: i32,
    pub minimo: i32,
}

impl Barra {
    pub fn necesaria(&self) -> bool {
        self.contenido > self.pista.al && self.pista.al > 0
    }

    pub fn mango(&self) -> crate::nucleo::geometria::Rect {
        let alto = (self.pista.al as i64 * self.pista.al as i64 / self.contenido.max(1) as i64) as i32;
        let alto = alto.clamp(self.minimo.min(self.pista.al), self.pista.al);
        let recorrido = (self.pista.al - alto) as i64;
        let tope = (self.contenido - self.pista.al).max(1) as i64;
        let y = self.pista.y + (recorrido * self.posicion as i64 / tope) as i32;
        crate::nucleo::geometria::Rect { y, al: alto, ..self.pista }
    }

    /// Desplazamiento que corresponde a tener el borde superior del mango en `y`.
    pub fn posicion_para(&self, y: i32) -> i32 {
        let mango = self.mango();
        let recorrido = (self.pista.al - mango.al).max(1) as i64;
        let tope = (self.contenido - self.pista.al).max(0) as i64;
        ((y - self.pista.y).clamp(0, recorrido as i32) as i64 * tope / recorrido) as i32
    }
}

impl App {
    pub fn barra_panel(&self, d: &Distribucion) -> Option<Barra> {
        let r = d.panel?;
        let pista = crate::nucleo::geometria::Rect::nuevo(r.derecha() - d.m.p(12), r.y, d.m.p(12), r.al);
        let b = Barra {
            pista,
            contenido: self.alto_panel(d),
            posicion: self.panel.desplazamiento,
            minimo: d.m.p(36),
        };
        b.necesaria().then_some(b)
    }

    pub fn barra_biblioteca(&self, d: &Distribucion) -> Option<Barra> {
        d.biblioteca?;
        let r = d.estante;
        let pista = crate::nucleo::geometria::Rect::nuevo(r.derecha() - d.m.p(12), r.y, d.m.p(12), r.al);
        let b = Barra {
            pista,
            contenido: self.alto_estante(d),
            posicion: self.biblioteca.desplazamiento[self.biblioteca.seccion as usize],
            minimo: d.m.p(36),
        };
        b.necesaria().then_some(b)
    }

    // ---- Ratón ------------------------------------------------------------------------------

    /// El puntero se movió. `encima` es lo que hay debajo, según la última escena dibujada.
    pub fn mover(&mut self, x: i32, y: i32, encima: Option<Accion>, reloj: Reloj) {
        self.puntero = (x, y);
        let Some(d) = self.distribucion() else { return };
        match self.arrastre {
            Some(Arrastre::Avance(_)) => {
                let ms = d.escala_avance(self.rep.pista.duracion_ms).ms_de(x);
                self.arrastre = Some(Arrastre::Avance(ms));
                self.ensuciar(Sucio::BANDA);
            }
            Some(Arrastre::Volumen) => self.volumen_en(x, &d, reloj),
            Some(Arrastre::BarraPanel(agarre)) => {
                if let Some(b) = self.barra_panel(&d) {
                    self.desplazar_panel(b.posicion_para(y - agarre), reloj);
                }
            }
            Some(Arrastre::BarraBiblioteca(agarre)) => {
                if let Some(b) = self.barra_biblioteca(&d) {
                    self.desplazar_biblioteca(b.posicion_para(y - agarre));
                }
            }
            None => {
                // Sobre la barra, el tiempo que se muestra sigue al puntero.
                if encima != self.encima || encima == Some(Accion::Avance) {
                    let (antes, ahora) = (parte_de(self.encima), parte_de(encima));
                    if encima != self.encima {
                        let espera = if self.rotulo { 100 } else { ESPERA_ROTULO_MS };
                        self.quitar_rotulo();
                        self.rotulo_en = encima.filter(|a| es_icono(*a)).map(|_| reloj.mono + espera);
                    }
                    self.encima = encima;
                    self.ensuciar(antes);
                    self.ensuciar(ahora);
                }
            }
        }
    }

    fn quitar_rotulo(&mut self) {
        self.rotulo_en = None;
        if std::mem::take(&mut self.rotulo) {
            self.ensuciar(Sucio::TODO);
        }
    }

    pub fn salio_puntero(&mut self) {
        self.quitar_rotulo();
        if self.arrastre.is_none() && self.encima.is_some() {
            self.ensuciar(parte_de(self.encima));
            self.encima = None;
        }
    }

    pub fn pulsar(&mut self, accion: Option<Accion>, x: i32, y: i32, reloj: Reloj) {
        self.con_teclado = false;
        self.recien_cerrado = false;
        self.puntero = (x, y);
        self.quitar_rotulo();
        let Some(d) = self.distribucion() else { return };
        let Some(accion) = accion else { return };
        match accion {
            Accion::Avance => {
                if self.rep.pista.duracion_ms > 0 && !self.esperando() && !self.rep.en_otra_parte() {
                    let ms = d.escala_avance(self.rep.pista.duracion_ms).ms_de(x);
                    self.arrastre = Some(Arrastre::Avance(ms));
                    self.ensuciar(Sucio::BANDA);
                }
            }
            Accion::Volumen => {
                self.arrastre = Some(Arrastre::Volumen);
                self.volumen_en(x, &d, reloj);
            }
            Accion::BarraPanel => {
                if let Some(b) = self.barra_panel(&d) {
                    let agarre = agarrar(&b, y);
                    self.arrastre = Some(Arrastre::BarraPanel(agarre));
                    self.desplazar_panel(b.posicion_para(y - agarre), reloj);
                    self.ensuciar(Sucio::PANEL);
                }
            }
            Accion::BarraBiblioteca => {
                if let Some(b) = self.barra_biblioteca(&d) {
                    let agarre = agarrar(&b, y);
                    self.arrastre = Some(Arrastre::BarraBiblioteca(agarre));
                    self.desplazar_biblioteca(b.posicion_para(y - agarre));
                    self.ensuciar(Sucio::BIBLIOTECA);
                }
            }
            Accion::Fila(i) => {
                self.foco = Foco::Panel;
                self.elegir_en_panel(i);
                // Lo que no se reproduce se abre con un solo clic.
                if self.panel.fila(i).is_some_and(|f| self.panel.pista(f).is_none()) {
                    self.activar_fila(i, reloj);
                }
            }
            otra => self.accionar(otra, reloj),
        }
    }

    pub fn soltar(&mut self, reloj: Reloj) {
        if let Some(Arrastre::Avance(ms)) = self.arrastre {
            self.ir_a(ms, reloj);
        }
        if self.arrastre.take().is_some() {
            self.ensuciar(Sucio::TODO);
        }
    }

    pub fn doble_clic(&mut self, accion: Option<Accion>, reloj: Reloj) {
        // El primero cerró un cuadro: el segundo cayó en lo que había detrás.
        if self.recien_cerrado {
            return;
        }
        match accion {
            Some(Accion::Fila(i)) if self.panel.fila(i).is_some_and(|f| self.panel.pista(f).is_some()) => {
                self.activar_fila(i, reloj)
            }
            Some(Accion::FilaBiblioteca(i)) => self.reproducir_fila_biblioteca(i, reloj),
            // Otra pudo ocupar el lugar de la que se agregó con el primero.
            Some(Accion::AgregarSugerida(_)) => {}
            // Dos clics seguidos en un botón son dos pulsaciones.
            Some(otra) if !matches!(otra, Accion::Fila(_)) => {
                let (x, y) = self.puntero;
                self.pulsar(Some(otra), x, y, reloj)
            }
            _ => {}
        }
    }

    fn reproducir_fila_biblioteca(&mut self, fila: usize, reloj: Reloj) {
        match self.biblioteca.ficha(fila).cloned() {
            Some(ficha) => self.reproducir_ficha(&ficha, reloj),
            None if self.biblioteca.seccion == Seccion::Listas && fila == 0 => {
                if let Some(uri) = Uri::leer(crate::nucleo::uri::ME_GUSTA) {
                    self.reproducir_lista(uri, None, false, reloj);
                }
            }
            None => {}
        }
    }

    /// La rueda mueve la columna que está bajo el puntero, o el volumen. `pasos` positivo es hacia
    /// arriba y 1 es un punto de la rueda.
    pub fn rueda(&mut self, x: i32, y: i32, pasos: f32, reloj: Reloj) {
        let Some(d) = self.distribucion().filter(|_| self.cuadro.is_none()) else { return };
        if d.banda.contiene(x, y) {
            let resto = self.rueda_volumen + pasos;
            self.rueda_volumen = resto.fract();
            if resto.trunc() != 0.0 {
                self.mover_volumen(resto.trunc() as i32, reloj);
            }
            return;
        }
        let puntos = -(pasos * d.m.p(112) as f32) as i32;
        if d.biblioteca.is_some_and(|b| b.contiene(x, y)) {
            let actual = self.biblioteca.desplazamiento[self.biblioteca.seccion as usize];
            self.desplazar_biblioteca(actual + puntos);
        } else {
            self.desplazar_panel(self.panel.desplazamiento + puntos, reloj);
        }
    }

    fn volumen_en(&mut self, x: i32, d: &Distribucion, reloj: Reloj) {
        let r = d.volumen;
        let paso = ((x - r.x) * sonido::PASOS_VOLUMEN + r.an / 2) / r.an.max(1);
        self.fijar_volumen(sonido::volumen_de_paso(paso), reloj);
    }

    pub fn accionar(&mut self, accion: Accion, reloj: Reloj) {
        match accion {
            Accion::Alternar => self.alternar(reloj),
            Accion::Siguiente => self.saltar(Orden::Siguiente, reloj),
            Accion::Anterior => self.saltar(Orden::Anterior, reloj),
            Accion::Aleatorio => self.fijar_aleatorio(!self.rep.opciones.aleatorio, reloj),
            Accion::Repetir => self.fijar_repetir(self.rep.opciones.repetir.siguiente(), reloj),
            Accion::GuardarActual => self.guardar_actual(reloj),
            Accion::VerCola => {
                if self.panel.destino == Destino::Cola {
                    self.atras(reloj);
                } else {
                    self.abrir(Destino::Cola, None, reloj);
                }
            }
            Accion::EnSpotify => {
                if let Some(uri) = Uri::leer(&self.a_la_vista().uri) {
                    self.efecto(Efecto::Navegar(uri.enlace()));
                }
            }
            Accion::Silencio => self.silenciar(reloj),
            Accion::VerAlbum => self.abrir_referencia(Uri::leer(&self.a_la_vista().origen.uri), reloj),
            Accion::VerArtista => {
                let artista = self.a_la_vista().autores.first().and_then(|a| Uri::leer(&a.uri));
                self.abrir_referencia(artista, reloj);
            }
            Accion::VerContexto => {
                let uri = self.rep.contexto.uri.clone();
                if uri.contains(":collection") || uri == crate::nucleo::uri::ME_GUSTA {
                    self.abrir(Destino::MeGusta, None, reloj);
                } else {
                    self.abrir_referencia(Uri::leer(&uri), reloj);
                }
            }
            Accion::Pestana(seccion) => self.cambiar_seccion(seccion, reloj),
            Accion::FilaBiblioteca(i) => self.abrir_fila_biblioteca(i, reloj),
            Accion::Consumo => self.abrir(Destino::Consumo, None, reloj),
            Accion::Ajustes => self.abrir(Destino::Ajustes, None, reloj),
            Accion::VolverAEntrar => self.volver_a_entrar(reloj),
            Accion::ReproducirFila(i) => {
                if let Some(fila) = self.panel.fila(i) {
                    self.elegir_en_panel(i);
                    self.reproducir_pista(fila, reloj);
                }
            }
            Accion::AgregarSugerida(i) => self.agregar_sugerida(i, reloj),
            Accion::OtrasSugeridas => self.otras_sugeridas(),
            Accion::ReproducirTodo => self.reproducir_panel(false, reloj),
            Accion::TodoAleatorio => self.reproducir_panel(true, reloj),
            Accion::PanelEnSpotify => match self.panel.destino {
                Destino::MeGusta => {
                    self.efecto(Efecto::Navegar("https://open.spotify.com/collection/tracks".into()))
                }
                _ => {
                    if let Some(uri) = self.panel.uri() {
                        self.efecto(Efecto::Navegar(uri.enlace()));
                    }
                }
            },
            Accion::Atras => self.atras(reloj),
            Accion::LimpiarBusqueda => {
                self.efecto(Efecto::EscribirCampo(String::new()));
                self.escribio(Cual::Buscador, "", reloj);
            }
            Accion::Reintentar => {
                self.panel.falla = None;
                if self.sesion == Sesion::Vencida {
                    self.volver_a_entrar(reloj);
                } else {
                    self.recargar_panel(reloj);
                }
            }
            Accion::Asistente(boton) => self.asistente(boton, reloj),
            Accion::Cuadro(boton) => self.boton_de_cuadro(boton, reloj),
            Accion::Cabecera
            | Accion::Fila(_)
            | Accion::Avance
            | Accion::Volumen
            | Accion::BarraPanel
            | Accion::BarraBiblioteca => {}
        }
    }

    fn volver_a_entrar(&mut self, reloj: Reloj) {
        if self.ajustes.id_cliente.is_empty() {
            self.ajustes.con_biblioteca = true;
            self.dejar_cuenta(Sesion::SinEntrar);
            self.abrir(Destino::Asistente, None, reloj);
        } else {
            self.entrar(reloj);
        }
    }

    fn abrir_referencia(&mut self, uri: Option<Uri>, reloj: Reloj) {
        if let Some(uri) = uri.filter(|u| matches!(u.clase, Clase::Album | Clase::Artista | Clase::Lista)) {
            self.abrir(Destino::Ficha(uri), None, reloj);
        }
    }

    fn elegir_en_panel(&mut self, i: usize) {
        if self.panel.elegible(i) {
            self.panel.elegida = Some(i);
            self.ensuciar(Sucio::PANEL);
        }
    }

    // ---- Teclado ----------------------------------------------------------------------------

    pub fn tecla(&mut self, tecla: Tecla, reloj: Reloj) {
        if self.medidas.is_none() {
            return;
        }
        if self.cuadro.is_some() {
            return self.tecla_en_cuadro(tecla, reloj);
        }
        match tecla {
            Tecla::Espacio => return self.alternar(reloj),
            Tecla::Siguiente => return self.saltar(Orden::Siguiente, reloj),
            Tecla::Anterior => return self.saltar(Orden::Anterior, reloj),
            Tecla::SubirVolumen => return self.mover_volumen(1, reloj),
            Tecla::BajarVolumen => return self.mover_volumen(-1, reloj),
            Tecla::Recargar => {
                self.poner_al_dia(self.biblioteca.seccion, true, reloj);
                if !self.en_asistente() {
                    self.recargar_panel(reloj);
                }
                return;
            }
            Tecla::Buscar => {
                if !self.en_asistente() {
                    if self.distribucion().is_some_and(|d| d.buscador.is_none()) {
                        self.columna = Columna::Biblioteca;
                        self.ensuciar(Sucio::TODO);
                    }
                    self.efecto(Efecto::EnfocarCampo);
                }
                return;
            }
            Tecla::Escape | Tecla::Atras => {
                self.efecto(Efecto::SoltarCampo);
                if self.puede_volver() {
                    self.atras(reloj);
                }
                return;
            }
            Tecla::Seccion(s) => {
                if !self.en_asistente() {
                    self.columna = Columna::Biblioteca;
                    self.foco = Foco::Biblioteca;
                    self.cambiar_seccion(s, reloj);
                    self.ensuciar(Sucio::TODO);
                }
                return;
            }
            _ => {}
        }
        if self.en_asistente() {
            return;
        }
        self.con_teclado = true;
        self.ensuciar(Sucio(Sucio::PANEL.0 | Sucio::BIBLIOTECA.0));
        match tecla {
            Tecla::OtraColumna => {
                self.foco = match self.foco {
                    Foco::Biblioteca => Foco::Panel,
                    Foco::Panel => Foco::Biblioteca,
                };
                if self.distribucion().is_some_and(|d| !d.ancha) {
                    self.columna =
                        if self.foco == Foco::Panel { Columna::Panel } else { Columna::Biblioteca };
                    self.ensuciar(Sucio::TODO);
                }
                self.mover_eleccion(0, reloj);
            }
            Tecla::Arriba => self.mover_eleccion(-1, reloj),
            Tecla::Abajo => self.mover_eleccion(1, reloj),
            Tecla::PaginaArriba => self.mover_eleccion(-8, reloj),
            Tecla::PaginaAbajo => self.mover_eleccion(8, reloj),
            Tecla::Inicio => self.mover_eleccion(i32::MIN, reloj),
            Tecla::Fin => self.mover_eleccion(i32::MAX, reloj),
            Tecla::Intro => match self.foco {
                Foco::Panel => {
                    if let Some(i) = self.panel.elegida {
                        self.activar_fila(i, reloj);
                    }
                }
                Foco::Biblioteca => {
                    if let Some(i) = self.biblioteca.elegida {
                        self.abrir_fila_biblioteca(i, reloj);
                        self.con_teclado = true;
                    }
                }
            },
            Tecla::Menu => {
                let accion = match self.foco {
                    Foco::Panel => self.panel.elegida.map(Accion::Fila),
                    Foco::Biblioteca => self.biblioteca.elegida.map(Accion::FilaBiblioteca),
                };
                self.menu(accion);
            }
            _ => {}
        }
    }

    /// Intro en un campo de texto.
    pub fn intro_en_campo(&mut self, cual: Cual, reloj: Reloj) {
        match cual {
            Cual::Buscador => {
                if self.busqueda_en.is_some() {
                    self.buscar_en_spotify();
                }
                self.efecto(Efecto::SoltarCampo);
                self.con_teclado = true;
                self.foco = Foco::Panel;
                self.mover_eleccion(0, reloj);
            }
            Cual::IdCliente => self.entrar(reloj),
            Cual::Clave => self.instalar(reloj),
            Cual::Nombre => self.aceptar(reloj),
        }
    }

    fn mover_eleccion(&mut self, pasos: i32, reloj: Reloj) {
        match self.foco {
            Foco::Biblioteca => {
                let n = self.biblioteca.filas();
                self.biblioteca.elegida = mover_en(self.biblioteca.elegida, n, pasos, |_| true);
            }
            Foco::Panel => {
                let n = self.panel.cuenta();
                self.panel.elegida = mover_en(self.panel.elegida, n, pasos, |i| self.panel.elegible(i));
            }
        }
        self.mostrar_elegida(reloj);
        self.ensuciar(Sucio(Sucio::PANEL.0 | Sucio::BIBLIOTECA.0));
    }

    // ---- Menús ------------------------------------------------------------------------------

    /// Clic derecho.
    pub fn menu(&mut self, accion: Option<Accion>) {
        let opcion = |comando, texto: &str, activa| Opcion::Comando {
            comando,
            texto: texto.into(),
            activa,
            marcada: false,
        };
        let mut opciones = Vec::new();
        // El botón es parte de su fila.
        let accion = accion.map(|a| if let Accion::AgregarSugerida(i) = a { Accion::Fila(i) } else { a });
        self.objetivo = match accion {
            Some(a @ (Accion::Fila(i) | Accion::ReproducirFila(i))) => {
                self.foco = Foco::Panel;
                self.elegir_en_panel(i);
                self.objetivo_de_fila(i, a)
            }
            Some(a @ Accion::FilaBiblioteca(i)) => {
                self.biblioteca.elegida = Some(i);
                self.ensuciar(Sucio::BIBLIOTECA);
                self.biblioteca.ficha(i).map(|f| Objetivo::entero(f.uri, &f.nombre, a))
            }
            Some(a @ Accion::Cabecera) => match self.panel.destino {
                Destino::Ficha(uri) => Some(Objetivo::entero(uri, &self.panel.encabezado.titulo, a)),
                _ => None,
            },
            Some(a @ (Accion::VerAlbum | Accion::VerArtista | Accion::EnSpotify)) => {
                let pista = self.a_la_vista();
                Uri::leer(&pista.uri).map(|uri| Objetivo {
                    uri,
                    titulo: pista.nombre.clone(),
                    album: Uri::leer(&pista.origen.uri),
                    artistas: pista
                        .autores
                        .iter()
                        .filter_map(|r| Some((r.nombre.clone(), Uri::leer(&r.uri)?)))
                        .collect(),
                    lista: None,
                    accion: a,
                })
            }
            _ => None,
        };
        let Some(o) = &self.objetivo else { return };
        let es_pista = matches!(o.uri.clase, Clase::Pista | Clase::Episodio);
        let es_la_actual = self.a_la_vista().uri == o.uri.to_string();
        if !es_la_actual || !matches!(o.accion, Accion::VerAlbum | Accion::VerArtista | Accion::EnSpotify) {
            opciones.push(opcion(Comando::ReproducirObjetivo, "Reproducir", true));
        }
        if o.uri.clase == Clase::Pista {
            opciones.push(opcion(Comando::Descubrir, "Descubrir parecidas", true));
        }
        if es_pista {
            let con_cuenta = self.sesion == Sesion::Lista;
            let conectado = self.motor == EstadoMotor::Listo && self.rep.activo;
            opciones.push(opcion(Comando::Encolar, "Agregar a la cola", conectado));
            opciones.push(Opcion::Separador);
            if o.uri.clase == Clase::Pista {
                let en_me_gusta = self.panel.destino == Destino::MeGusta
                    && matches!(o.accion, Accion::Fila(_) | Accion::ReproducirFila(_));
                let guardada = self.gusta(o.uri).unwrap_or(en_me_gusta);
                let texto = if guardada {
                    "Quitar de Canciones que te gustan"
                } else {
                    "Guardar en Canciones que te gustan"
                };
                opciones.push(opcion(Comando::Guardar(!guardada), texto, con_cuenta));
            }
            let mut listas = vec![opcion(Comando::AgregarAListaNueva, "Nueva playlist", true)];
            for (i, f) in self.listas_propias().enumerate() {
                if i == 0 {
                    listas.push(Opcion::Separador);
                }
                listas.push(opcion(Comando::AgregarALista(f.uri), &corto(&f.nombre), true));
            }
            let texto = "Agregar a una playlist".into();
            opciones.push(Opcion::Submenu { texto, opciones: listas, activa: con_cuenta });
            if matches!(o.accion, Accion::Fila(i) | Accion::ReproducirFila(i) if self.es_sugerida(i)) {
                opciones.push(opcion(Comando::AgregarAEsta, "Agregar a esta playlist", con_cuenta));
            } else if o.lista.is_some() {
                opciones.push(opcion(Comando::QuitarDeLista, "Quitar de esta playlist", con_cuenta));
            }
            opciones.push(Opcion::Separador);
            if o.album.is_some() {
                opciones.push(opcion(Comando::IrAlbum, "Ir al álbum", true));
            }
            let artista =
                |(nombre, uri): &(String, Uri)| opcion(Comando::IrArtista(*uri), &corto(nombre), true);
            match &o.artistas[..] {
                [] => {}
                [(_, uri)] => opciones.push(opcion(Comando::IrArtista(*uri), "Ir al artista", true)),
                varios => opciones.push(Opcion::Submenu {
                    texto: "Ir al artista".into(),
                    opciones: varios.iter().map(artista).collect(),
                    activa: true,
                }),
            }
            // El motor puede seguir con el nombre que tenía la playlist cuando empezó a sonar.
            let contexto = &self.rep.contexto;
            let conocida = Uri::leer(&contexto.uri).and_then(|uri| self.biblioteca.lista(uri));
            let nombre = conocida.map_or(&*contexto.nombre, |(_, f)| &f.nombre);
            if es_la_actual && !nombre.is_empty() && self.contexto_visible() {
                opciones.push(opcion(Comando::IrContexto, &format!("Ir a {}", corto(nombre)), true));
            }
            if opciones.last() != Some(&Opcion::Separador) {
                opciones.push(Opcion::Separador);
            }
        } else {
            if o.accion != Accion::Cabecera {
                opciones.push(opcion(Comando::AbrirObjetivo, "Abrir", true));
            }
            opciones.push(Opcion::Separador);
            // Sin saber quién es no se sabe cuáles creó.
            let conocida = self.biblioteca.lista(o.uri).filter(|_| !self.ajustes.usuario.is_empty());
            if let Some((_, ficha)) = conocida {
                let con_cuenta = self.sesion == Sesion::Lista;
                let propia = ficha.es_de(&self.ajustes.usuario);
                if propia {
                    opciones.push(opcion(Comando::Renombrar, "Cambiar nombre", con_cuenta));
                }
                let texto = if propia { "Eliminar playlist" } else { "Quitar de tu biblioteca" };
                opciones.push(opcion(Comando::Eliminar, texto, con_cuenta));
                opciones.push(Opcion::Separador);
            }
        }
        opciones.push(opcion(Comando::AbrirEnSpotify, "Abrir en Spotify", true));
        opciones.push(opcion(Comando::CopiarEnlace, "Copiar enlace", true));
        self.efecto(Efecto::Menu(opciones));
    }

    /// La lista de la que viene lo que suena se puede abrir. La que arma Spotify para seguir solo, no.
    fn contexto_visible(&self) -> bool {
        let uri = &self.rep.contexto.uri;
        uri.contains(":collection")
            || Uri::leer(uri).is_some_and(|u| matches!(u.clase, Clase::Album | Clase::Artista | Clase::Lista))
    }

    fn es_sugerida(&self, i: usize) -> bool {
        matches!(self.panel.fila(i), Some(Fila::Sugerida(_)))
    }

    fn objetivo_de_fila(&self, i: usize, accion: Accion) -> Option<Objetivo> {
        let fila = self.panel.fila(i)?;
        if let Some(p) = self.panel.pista(fila) {
            let artista = |id| Uri::nueva(Clase::Artista, id);
            let mut artistas: Vec<_> =
                p.autores.iter().map(|a| (a.nombre.to_string(), artista(a.id))).collect();
            if artistas.is_empty() {
                artistas.extend(p.artista_id.map(|id| (p.artistas.to_string(), artista(id))));
            }
            let abierta = self.listas_propias().find(|f| self.panel.destino == Destino::Ficha(f.uri));
            return Some(Objetivo {
                uri: p.uri?,
                titulo: p.titulo.to_string(),
                album: p.album_id.map(|id| Uri::nueva(Clase::Album, id)),
                artistas,
                lista: abierta.map(|f| (f.uri, f.nombre.to_string())),
                accion,
            });
        }
        self.panel.ficha(fila).map(|f| Objetivo::entero(f.uri, &f.nombre, accion))
    }

    pub fn menu_bandeja(&self) -> Vec<Opcion> {
        let opcion = |comando, texto: &str, activa, marcada| Opcion::Comando {
            comando,
            texto: texto.into(),
            activa,
            marcada,
        };
        let hay_pista = !self.a_la_vista().vacia();
        let alternar = if self.rep.en_marcha() || self.esperando() {
            "Pausar"
        } else if self.rep.en_otra_parte() {
            "Reproducir aquí"
        } else {
            "Reproducir"
        };
        vec![
            opcion(Comando::AbrirVentana, "Abrir Sonus", true, false),
            Opcion::Separador,
            opcion(Comando::Alternar, alternar, hay_pista, false),
            opcion(Comando::Siguiente, "Siguiente", hay_pista, false),
            opcion(Comando::Anterior, "Anterior", hay_pista, false),
            Opcion::Separador,
            opcion(Comando::InicioConWindows, INICIAR_SOLA, true, self.inicio_con_windows),
            opcion(Comando::Salir, "Salir", true, false),
        ]
    }

    pub fn comando(&mut self, comando: Comando, reloj: Reloj) {
        match comando {
            Comando::Alternar => self.alternar(reloj),
            Comando::Seguir => {
                if !self.esperando() && !self.rep.en_marcha() {
                    self.alternar(reloj);
                }
            }
            Comando::Detener => self.detener(reloj),
            Comando::Siguiente => self.saltar(Orden::Siguiente, reloj),
            Comando::Anterior => self.saltar(Orden::Anterior, reloj),
            Comando::Ir(ms) => self.ir_a(ms, reloj),
            Comando::Volumen(v) => self.fijar_volumen(v, reloj),
            Comando::Aleatorio(si) => self.fijar_aleatorio(si, reloj),
            Comando::Repetir(que) => self.fijar_repetir(que, reloj),
            Comando::InicioConWindows => {
                self.inicio_con_windows = !self.inicio_con_windows;
                self.efecto(Efecto::InicioConWindows(self.inicio_con_windows));
                self.ensuciar(Sucio::PANEL);
            }
            Comando::Salir => {
                self.despedida(reloj);
                self.efecto(Efecto::Salir);
            }
            // La plataforma crea la ventana y después avisa con `abrir_ventana`.
            Comando::AbrirVentana => {}
            _ => self.comando_de_objetivo(comando, reloj),
        }
    }

    fn comando_de_objetivo(&mut self, comando: Comando, reloj: Reloj) {
        let Some(o) = self.objetivo.clone() else { return };
        match comando {
            Comando::ReproducirObjetivo => match o.accion {
                Accion::Fila(i) | Accion::ReproducirFila(i)
                    if self.panel.fila(i).is_some_and(|f| self.panel.pista(f).is_some()) =>
                {
                    if let Some(fila) = self.panel.fila(i) {
                        self.reproducir_pista(fila, reloj);
                    }
                }
                _ => self.reproducir_lista(o.uri, None, false, reloj),
            },
            Comando::Descubrir => self.descubrir(o.uri, reloj),
            Comando::AbrirObjetivo => match o.accion {
                Accion::FilaBiblioteca(i) => self.abrir_fila_biblioteca(i, reloj),
                Accion::Fila(i) => self.activar_fila(i, reloj),
                _ => self.abrir_referencia(Some(o.uri), reloj),
            },
            Comando::Encolar => {
                self.ordenar(Orden::Encolar(o.uri.to_string()), reloj);
                self.anunciar(format!("«{}» quedó en la cola.", o.titulo), reloj);
            }
            Comando::Guardar(valor) => self.guardar(o.uri, valor, reloj),
            Comando::AgregarAListaNueva => self.preguntar(Cuadro::Crear(o.cancion())),
            Comando::AgregarALista(lista) => {
                let nombre = self.listas_propias().find(|f| f.uri == lista).map(|f| f.nombre.to_string());
                let Some(nombre) = nombre else { return };
                let que = EnLista::Agregar { lista, nombre, cancion: o.cancion(), recien_creada: false };
                self.cambiar_lista(Cambio { que, con_permiso: false }, reloj);
            }
            Comando::AgregarAEsta => self.agregar_a_la_abierta(o.cancion(), reloj),
            Comando::QuitarDeLista => {
                let cancion = o.cancion();
                if let Some((lista, nombre)) = o.lista {
                    let que = EnLista::Quitar { lista, nombre, cancion };
                    self.cambiar_lista(Cambio { que, con_permiso: false }, reloj);
                }
            }
            Comando::Renombrar => self.preguntar(Cuadro::Renombrar { lista: o.uri, antes: o.titulo }),
            Comando::Eliminar => {
                let ficha = self.biblioteca.lista(o.uri).map(|(_, f)| f);
                let propia = ficha.is_some_and(|f| f.es_de(&self.ajustes.usuario));
                self.preguntar(Cuadro::Eliminar { lista: o.uri, nombre: o.titulo, propia });
            }
            Comando::IrAlbum => self.abrir_referencia(o.album, reloj),
            Comando::IrArtista(uri) => self.abrir_referencia(Some(uri), reloj),
            Comando::IrContexto => self.accionar(Accion::VerContexto, reloj),
            Comando::AbrirEnSpotify => self.efecto(Efecto::Navegar(o.uri.enlace())),
            Comando::CopiarEnlace => {
                self.efecto(Efecto::Copiar(o.uri.enlace()));
                self.anunciar("Enlace copiado.", reloj);
            }
            _ => {}
        }
    }

    /// Verdadero si la fila corresponde a lo que suena.
    pub fn es_la_que_suena(&self, fila: Fila) -> bool {
        let actual = self.a_la_vista();
        !actual.vacia()
            && self.panel.pista(fila).is_some_and(|p| {
                p.uri.is_some_and(|u| u.to_string() == actual.uri)
                    || *p.titulo == *actual.nombre && p.duracion_ms == actual.duracion_ms
            })
    }
}

impl Objetivo {
    /// Una playlist, un álbum o un artista.
    fn entero(uri: Uri, titulo: &str, accion: Accion) -> Self {
        Self { uri, titulo: titulo.into(), album: None, artistas: Vec::new(), lista: None, accion }
    }

    fn cancion(&self) -> Cancion {
        Cancion { uri: self.uri, titulo: self.titulo.clone() }
    }
}

/// Un nombre que cabe en un menú o en un aviso. Hay playlists con nombres de cien letras.
pub(super) fn corto(nombre: &str) -> String {
    const LETRAS: usize = 40;
    if nombre.chars().count() <= LETRAS {
        return nombre.into();
    }
    let comienzo: String = nombre.chars().take(LETRAS - 1).collect();
    format!("{}…", comienzo.trim_end())
}

/// Parte de la ventana a la que pertenece cada zona.
fn parte_de(accion: Option<Accion>) -> Sucio {
    use Accion::*;
    match accion {
        None | Some(Cabecera) => Sucio::default(),
        Some(Cuadro(_)) => Sucio::TODO,
        Some(
            Pestana(_) | FilaBiblioteca(_) | BarraBiblioteca | Consumo | Ajustes | VolverAEntrar
            | LimpiarBusqueda,
        ) => Sucio::BIBLIOTECA,
        Some(
            Fila(_) | ReproducirFila(_) | AgregarSugerida(_) | OtrasSugeridas | BarraPanel | ReproducirTodo
            | TodoAleatorio | PanelEnSpotify | Atras | Reintentar | Asistente(_),
        ) => Sucio::PANEL,
        Some(_) => Sucio::BANDA,
    }
}

/// Botones que no llevan texto, o que lo pierden cuando falta lugar.
fn es_icono(accion: Accion) -> bool {
    use Accion::*;
    matches!(
        accion,
        Alternar
            | Siguiente
            | Anterior
            | Aleatorio
            | Repetir
            | GuardarActual
            | VerCola
            | EnSpotify
            | Silencio
            | Volumen
            | Consumo
            | Ajustes
            | TodoAleatorio
            | PanelEnSpotify
            | Atras
            | LimpiarBusqueda
    )
}

/// Punto del mango que se tomó. Un clic fuera del mango lo centra en el puntero.
fn agarrar(b: &Barra, y: i32) -> i32 {
    let mango = b.mango();
    if y >= mango.y && y < mango.abajo() { y - mango.y } else { mango.al / 2 }
}

/// Mueve la elección `pasos` filas saltando las que no se pueden elegir. Con 0 elige la primera si
/// no había ninguna.
fn mover_en(actual: Option<usize>, n: usize, pasos: i32, elegible: impl Fn(usize) -> bool) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let ultima = n as i64 - 1;
    let (mut i, sentido) = match (actual, pasos) {
        (Some(i), 0) if i < n && elegible(i) => return Some(i),
        (None, _) if pasos != i32::MAX => (0, 1),
        (Some(_) | None, i32::MIN) => (0, 1),
        (Some(_) | None, i32::MAX) => (ultima, -1),
        (Some(i), p) => ((i as i64 + p as i64).clamp(0, ultima), if p < 0 { -1 } else { 1 }),
        (None, _) => (0, 1),
    };
    // Si en ese sentido no queda ninguna, se busca en el otro.
    for sentido in [sentido, -sentido] {
        while (0..=ultima).contains(&i) {
            if elegible(i as usize) {
                return Some(i as usize);
            }
            i += sentido;
        }
        i = i.clamp(0, ultima);
    }
    None
}
