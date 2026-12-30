//! La ventana principal: qué hace cada tecla y cada clic, y qué hay que volver a dibujar.
//!
//! No sabe si está en Wayland o en X11; de eso se ocupa `Superficie`. Existe solo mientras está abierta. Las
//! coordenadas son las de la escena: la barra de título, si la pone la app, queda en las filas negativas.

use super::campo::{Adonde, Edicion};
use super::dibujo::Taller;
use super::escritorio;
use super::marco::{self, Aspecto, BotonDelMarco, Parte};
use super::menu::{Menu, Renglon, Respuesta};
use super::superficie::{Boton, Cursor, Estado, Suceso, Superficie, juntar};
use super::teclado::{Modos, Pulsacion, Simbolo};
use crate::nucleo::ajustes::Marco;
use crate::nucleo::app::entrada::Tecla;
use crate::nucleo::app::{Accion, App, Comando, Cual, Efecto, Foco, Opcion, Sucio};
use crate::nucleo::biblioteca::Seccion;
use crate::nucleo::distribucion::{ALTO_MINIMO, ANCHO_MINIMO, Medidas};
use crate::nucleo::escena::cambios;
use crate::nucleo::geometria::Rect;
use crate::nucleo::lienzo::Lienzo;
use crate::nucleo::pantalla::{Campo, Escena, componer};
use crate::nucleo::reproduccion::Reloj;
use crate::nucleo::tema::Tema;

/// Tiempo y distancia, en puntos, para que dos clics cuenten como uno doble.
const DOBLE_CLIC_MS: u32 = 400;
const DOBLE_CLIC: i32 = 5;
/// Cada cuánto aparece y desaparece el cursor del campo, y cuándo deja de hacerlo.
const PARPADEO_MS: u64 = 530;
const PARPADEO_HASTA_MS: u64 = 10_000;

/// Lo que se elige en un menú de la ventana.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Eleccion {
    App(Comando),
    Cortar,
    Copiar,
    Pegar,
    ElegirTodo,
}

/// Lo que tiene tomado el botón izquierdo.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Agarre {
    Escena,
    Campo,
    Menu,
    Marco(BotonDelMarco),
}

/// Cómo quedó la ventana después de atender lo que llegó.
#[derive(Debug, PartialEq, Eq)]
pub enum Vida {
    Sigue,
    /// La persona pidió cerrarla.
    Cerrar,
    /// El escritorio la cortó, y por qué.
    Perdida(String),
}

struct Clic {
    boton: Boton,
    cuando: u32,
    x: i32,
    y: i32,
}

pub struct Ventana {
    superficie: Box<dyn Superficie>,
    /// De todo lo que se dibuja, con la barra de título propia.
    m: Medidas,
    estado: Estado,
    taller: Taller,
    tema: Tema,
    titulo: String,
    escena: Option<Escena>,
    /// Algo cambió desde la última vez que se armó la escena.
    por_componer: bool,
    sucias: Vec<Rect>,
    campo: Option<Campo>,
    edicion: Edicion,
    /// Lo que se teclea va al campo.
    en_campo: bool,
    /// Cuándo se movió por última vez el cursor del campo, y si quedó a la vista.
    parpadeo: u64,
    cursor_visto: bool,
    menu: Option<Menu<Eleccion>>,
    /// Dónde abrir el próximo menú, y si lo pidió una tecla.
    punto_menu: (i32, i32),
    menu_con_teclado: bool,
    agarre: Option<Agarre>,
    puntero: (i32, i32),
    /// Botón de la barra propia que está bajo el puntero.
    encima: Option<BotonDelMarco>,
    ultimo: Option<Clic>,
    cursor: Cursor,
}

fn renglon(o: &Opcion) -> Renglon<Eleccion> {
    match o {
        Opcion::Comando { comando, texto, activa, .. } => {
            Renglon::Opcion { valor: Eleccion::App(*comando), texto: texto.clone(), activa: *activa }
        }
        Opcion::Submenu { texto, opciones, activa } => Renglon::Submenu {
            texto: texto.clone(),
            renglones: opciones.iter().map(renglon).collect(),
            activa: *activa,
        },
        Opcion::Separador => Renglon::Separador,
    }
}

impl Ventana {
    /// `None` si en el equipo no hay ninguna letra que sirva.
    pub fn nueva(mut superficie: Box<dyn Superficie>, tema: Tema) -> Option<Self> {
        let (m, estado) = (superficie.medidas(), superficie.estado());
        superficie.vestir(tema.oscuro, escritorio::paleta(&tema).as_deref());
        let mut v = Self {
            taller: Taller::nuevo(m.escala)?,
            superficie,
            m,
            estado,
            tema,
            titulo: String::new(),
            escena: None,
            por_componer: true,
            sucias: Vec::new(),
            campo: None,
            edicion: Edicion::default(),
            en_campo: false,
            parpadeo: 0,
            cursor_visto: false,
            menu: None,
            punto_menu: (0, 0),
            menu_con_teclado: false,
            agarre: None,
            puntero: (0, 0),
            encima: None,
            ultimo: None,
            cursor: Cursor::Flecha,
        };
        v.pedir_minimo();
        v.ensuciar_todo();
        Some(v)
    }

    /// Alto de la barra de título propia.
    fn barra(&self) -> i32 {
        if self.estado.marco_propio { self.m.p(marco::ALTO) } else { 0 }
    }

    fn pedir_minimo(&mut self) {
        let barra = if self.estado.marco_propio { marco::ALTO } else { 0 };
        self.superficie.minimo(ANCHO_MINIMO, ALTO_MINIMO + barra);
    }

    /// Lo que queda para la escena, sin la barra de título propia.
    pub fn medidas(&self) -> Medidas {
        Medidas { al: (self.m.al - self.barra()).max(1), ..self.m }
    }

    pub fn oidos(&self) -> Vec<libc::pollfd> {
        self.superficie.oidos()
    }

    /// Cuándo hay que llamar a `atender` aunque no llegue nada.
    pub fn plazo(&self, ahora: u64) -> Option<u64> {
        let quieto = ahora.saturating_sub(self.parpadeo);
        let parpadeo = (self.con_cursor() && quieto <= PARPADEO_HASTA_MS)
            .then(|| self.parpadeo + (quieto / PARPADEO_MS + 1) * PARPADEO_MS);
        [self.superficie.plazo(), parpadeo].into_iter().flatten().min()
    }

    pub fn enviar(&mut self) {
        self.superficie.enviar();
    }

    pub fn lugar(&self) -> Marco {
        self.superficie.lugar()
    }

    pub fn traer(&mut self, permiso: Option<&str>) {
        self.superficie.traer(permiso);
    }

    pub fn permiso(&mut self) -> Option<String> {
        self.superficie.permiso()
    }

    pub fn cambiar_tema(&mut self, tema: Tema) {
        if self.tema != tema {
            self.tema = tema;
            self.superficie.vestir(tema.oscuro, escritorio::paleta(&tema).as_deref());
            self.ensuciar_todo();
        }
    }

    pub fn titulo(&mut self, texto: &str) {
        if self.titulo != texto {
            self.titulo = texto.into();
            self.superficie.titulo(texto);
            self.ensuciar_barra();
        }
    }

    // ---- Dibujo ------------------------------------------------------------------------------

    fn ensuciar_todo(&mut self) {
        self.por_componer = true;
        self.sucias = vec![Rect::nuevo(0, -self.barra(), self.m.an, self.m.al)];
    }

    fn ensuciar_barra(&mut self) {
        let barra = self.barra();
        self.ensuciar_parte(Rect::nuevo(0, -barra, self.m.an, barra));
    }

    fn ensuciar_parte(&mut self, r: Rect) {
        let r = r.cruce(&Rect::nuevo(0, -self.barra(), self.m.an, self.m.al));
        juntar(&mut self.sucias, r);
    }

    /// La app dice que algo pudo cambiar. Qué partes son se ve al armar la escena de nuevo.
    pub fn ensuciar(&mut self, sucio: Sucio) {
        self.por_componer |= sucio != Sucio::default();
    }

    /// Pone la escena al día y anota en qué se diferencia de la anterior, que es la que está a la vista.
    fn componer(&mut self, app: &mut App, reloj: Reloj) {
        if !self.por_componer {
            return;
        }
        let antes = self.escena.take();
        self.escena = componer(app, &self.tema, &self.taller, reloj);
        match (&antes, &self.escena) {
            (Some(antes), Some(ahora)) => {
                let partes = cambios(&antes.trazadas, &ahora.trazadas);
                partes.into_iter().for_each(|r| self.ensuciar_parte(r));
            }
            _ => self.ensuciar_todo(),
        }
        self.por_componer = false;
        self.acomodar_campo(app);
    }

    /// Dibuja lo que cambió, si el escritorio ya lo puede recibir. Verdadero si dibujó algo.
    pub fn pintar(&mut self, app: &mut App, reloj: Reloj) -> bool {
        if !self.superficie.lista() {
            return false;
        }
        self.componer(app, reloj);
        let cursor = self.toca_cursor(reloj.mono);
        if std::mem::replace(&mut self.cursor_visto, cursor) != cursor
            && let Some(c) = self.campo
        {
            self.ensuciar_parte(c.r);
        }
        if self.sucias.is_empty() {
            return false;
        }
        let barra = self.barra();
        let sucias: Vec<Rect> =
            std::mem::take(&mut self.sucias).into_iter().map(|r| Rect { y: r.y + barra, ..r }).collect();
        let Self { superficie, taller, tema, escena: Some(escena), campo, edicion, menu, .. } = self else {
            return false;
        };
        let aspecto = Aspecto {
            titulo: &self.titulo,
            activa: self.estado.activa,
            maximizada: self.estado.maximizada,
            encima: self.encima,
        };
        superficie.presentar(&sucias, &mut |pixeles, zona, partes| {
            let en_escena = |r: Rect| Rect { y: r.y - barra, ..r };
            let zona_de_escena = en_escena(zona);
            for parte in partes {
                let visible = en_escena(*parte);
                taller.pintar(pixeles, zona_de_escena, &escena.trazadas, visible);
                let mut lienzo = Lienzo::nuevo(pixeles, zona_de_escena);
                if let Some(c) = campo.filter(|c| c.r.toca(&visible)) {
                    let letras = &taller.letras;
                    edicion.pintar(&mut lienzo, letras, c.r, visible, tema, c.sugerencia, self.cursor_visto);
                }
                if let Some(menu) = menu {
                    menu.pintar(&mut lienzo, &taller.letras, tema, visible);
                }
                if barra > 0 {
                    let mut lienzo = Lienzo::nuevo(pixeles, zona);
                    marco::pintar(&mut lienzo, &taller.letras, tema, &self.m, &aspecto, *parte);
                }
            }
        });
        true
    }

    // ---- Campo de texto ----------------------------------------------------------------------

    /// Pone el campo donde lo dejó la última escena.
    fn acomodar_campo(&mut self, app: &mut App) {
        let nuevo = self.escena.as_ref().and_then(|e| e.campo);
        if nuevo != self.campo {
            // Se dibuja encima de la escena, así que esta no dice que cambió.
            [self.campo, nuevo].into_iter().flatten().for_each(|c| self.ensuciar_parte(c.r));
        }
        let otro = self.campo.map(|c| c.cual) != nuevo.map(|c| c.cual);
        self.campo = nuevo;
        match nuevo {
            Some(c) if otro => self.edicion.poner(app.texto_de(c.cual), c.secreto),
            // Pudo tener la clave. Cuando vuelva a hacer falta se llena de nuevo.
            None if otro => {
                self.edicion.poner("", false);
                self.en_campo = false;
                app.campo_enfocado = false;
            }
            _ => {}
        }
    }

    fn enfocar(&mut self, app: &mut App, si: bool, reloj: Reloj) {
        self.en_campo = si && self.campo.is_some();
        self.mostrar_cursor(reloj.mono);
        self.avisar_foco(app);
    }

    fn avisar_foco(&mut self, app: &mut App) {
        let enfocado = self.con_cursor();
        if std::mem::replace(&mut app.campo_enfocado, enfocado) != enfocado {
            self.por_componer = true;
        }
    }

    fn con_cursor(&self) -> bool {
        self.en_campo && self.estado.activa && self.campo.is_some()
    }

    /// El cursor del campo se ve entero justo después de cada cambio.
    fn mostrar_cursor(&mut self, ahora: u64) {
        self.parpadeo = ahora;
        if let Some(c) = self.campo {
            self.ensuciar_parte(c.r);
        }
    }

    fn toca_cursor(&self, ahora: u64) -> bool {
        let quieto = ahora.saturating_sub(self.parpadeo);
        self.con_cursor() && (quieto > PARPADEO_HASTA_MS || (quieto / PARPADEO_MS).is_multiple_of(2))
    }

    /// Lo escrito cambió: se lo cuenta a la app.
    fn editado(&mut self, app: &mut App, reloj: Reloj) {
        self.mostrar_cursor(reloj.mono);
        if let Some(c) = self.campo {
            app.escribio(c.cual, self.edicion.texto(), reloj);
        }
    }

    fn escribir(&mut self, app: &mut App, texto: &str, reloj: Reloj) {
        if self.edicion.escribir(texto) {
            self.editado(app, reloj);
        }
    }

    fn copiar_elegido(&mut self) {
        if let Some(texto) = self.edicion.elegido() {
            self.superficie.copiar(texto);
        }
    }

    /// Verdadero si el efecto era de la ventana.
    pub fn efecto(&mut self, app: &mut App, efecto: &Efecto, reloj: Reloj) -> bool {
        match efecto {
            Efecto::Menu(opciones) => {
                self.abrir_menu(opciones.iter().map(renglon).collect());
            }
            Efecto::EnfocarCampo => {
                // La escena nueva puede traer el campo que la anterior no tenía.
                let sucio = app.por_dibujar();
                self.ensuciar(sucio);
                self.componer(app, reloj);
                self.enfocar(app, true, reloj);
                self.edicion.elegir_todo();
            }
            Efecto::SoltarCampo => self.enfocar(app, false, reloj),
            Efecto::EscribirCampo(texto) => {
                self.edicion.poner(texto, self.campo.is_some_and(|c| c.secreto));
                self.mostrar_cursor(reloj.mono);
            }
            Efecto::Copiar(texto) => self.superficie.copiar(texto),
            _ => return false,
        }
        true
    }

    // ---- Menús -------------------------------------------------------------------------------

    fn abrir_menu(&mut self, renglones: Vec<Renglon<Eleccion>>) {
        let m = self.medidas();
        let limite = Rect::nuevo(0, 0, m.an, m.al);
        let menu = Menu::abrir(renglones, self.punto_menu, limite, m, &self.taller);
        let menu = if std::mem::take(&mut self.menu_con_teclado) { menu.con_teclado() } else { menu };
        self.cerrar_menu();
        self.ensuciar_parte(menu.zona());
        self.menu = Some(menu);
    }

    fn cerrar_menu(&mut self) {
        if let Some(menu) = self.menu.take() {
            self.ensuciar_parte(menu.zona());
        }
        if self.agarre == Some(Agarre::Menu) {
            self.agarre = None;
        }
    }

    fn menu_del_campo(&mut self) {
        let opcion = |valor, texto: &str, activa| Renglon::Opcion { valor, texto: texto.into(), activa };
        let elegido = self.edicion.elegido().is_some();
        self.abrir_menu(vec![
            opcion(Eleccion::Cortar, "Cortar", elegido),
            opcion(Eleccion::Copiar, "Copiar", elegido),
            opcion(Eleccion::Pegar, "Pegar", true),
            Renglon::Separador,
            opcion(Eleccion::ElegirTodo, "Seleccionar todo", !self.edicion.texto().is_empty()),
        ]);
    }

    /// Le cuenta algo al menú abierto y hace lo que contesta.
    fn con_menu(
        &mut self,
        app: &mut App,
        reloj: Reloj,
        que: impl FnOnce(&mut Menu<Eleccion>) -> Respuesta<Eleccion>,
    ) {
        let Some(menu) = &mut self.menu else { return };
        let antes = menu.zona();
        let respuesta = que(menu);
        let ahora = menu.zona();
        match respuesta {
            Respuesta::Nada => {}
            Respuesta::Cambio => {
                // Un submenú que se cerró deja ver lo que tapaba.
                self.ensuciar_parte(antes);
                self.ensuciar_parte(ahora);
            }
            Respuesta::Cierra => self.cerrar_menu(),
            Respuesta::Elige(eleccion) => {
                self.cerrar_menu();
                match eleccion {
                    Eleccion::App(comando) => app.comando(comando, reloj),
                    Eleccion::Cortar => self.cortar(app, reloj),
                    Eleccion::Copiar => self.copiar_elegido(),
                    Eleccion::Pegar => self.superficie.pegar(),
                    Eleccion::ElegirTodo => {
                        self.edicion.elegir_todo();
                        self.mostrar_cursor(reloj.mono);
                    }
                }
            }
        }
    }

    fn cortar(&mut self, app: &mut App, reloj: Reloj) {
        if self.edicion.elegido().is_some() {
            self.copiar_elegido();
            self.edicion.borrar(Adonde::Antes);
            self.editado(app, reloj);
        }
    }

    /// Dónde está dibujada la fila elegida, para abrir su menú con el teclado.
    fn lugar_elegido(&self, app: &App) -> Option<Rect> {
        let buscada = match app.foco {
            Foco::Panel => Accion::Fila(app.panel.elegida?),
            Foco::Biblioteca => Accion::FilaBiblioteca(app.biblioteca.elegida?),
        };
        self.escena.as_ref()?.zonas.iter().find(|z| z.accion == buscada).map(|z| z.r)
    }

    // ---- Sucesos -----------------------------------------------------------------------------

    pub fn atender(&mut self, app: &mut App, reloj: Reloj) -> Vida {
        let mut sucesos = Vec::new();
        let vivo = self.superficie.atender(&mut sucesos);
        for suceso in sucesos {
            if self.suceso(app, suceso, reloj) == Vida::Cerrar {
                return Vida::Cerrar;
            }
        }
        vivo.map_or_else(|e| Vida::Perdida(e.to_string()), |()| Vida::Sigue)
    }

    fn suceso(&mut self, app: &mut App, suceso: Suceso, reloj: Reloj) -> Vida {
        match suceso {
            Suceso::Tamano(m) => self.redimensionar(app, m, reloj),
            Suceso::Estado(e) => self.cambiar_estado(app, e, reloj),
            Suceso::Puntero(x, y) => {
                self.puntero = (x, y - self.barra());
                self.mover(app, reloj);
            }
            Suceso::Salio => {
                app.salio_puntero();
                self.poner_encima(None);
            }
            Suceso::Boton { boton, abajo: true, cuando } => self.apretar(app, boton, cuando, reloj),
            Suceso::Boton { boton: Boton::Izquierdo, .. } => return self.soltar(app, reloj),
            Suceso::Boton { .. } => {}
            Suceso::Rueda(pasos, modos) => self.rueda(app, pasos, modos, reloj),
            Suceso::Tecla(p) => self.tecla(app, &p, reloj),
            Suceso::Pegado(texto) => {
                if self.en_campo {
                    self.escribir(app, &texto, reloj);
                }
            }
            Suceso::Repintar(r) => self.ensuciar_parte(Rect { y: r.y - self.barra(), ..r }),
            Suceso::Cerrar => return Vida::Cerrar,
        }
        Vida::Sigue
    }

    fn redimensionar(&mut self, app: &mut App, m: Medidas, reloj: Reloj) {
        if m.escala != self.m.escala {
            if let Some(taller) = Taller::nuevo(m.escala) {
                self.taller = taller;
            }
            self.edicion.olvidar_medidas();
        }
        self.m = m;
        self.cerrar_menu();
        self.ensuciar_todo();
        app.redimensionar(self.medidas(), reloj);
    }

    fn cambiar_estado(&mut self, app: &mut App, e: Estado, reloj: Reloj) {
        let antes = std::mem::replace(&mut self.estado, e);
        if antes.marco_propio != e.marco_propio {
            self.pedir_minimo();
            app.redimensionar(self.medidas(), reloj);
        }
        if !e.activa {
            self.cerrar_menu();
        }
        if e.activa && !antes.activa {
            self.mostrar_cursor(reloj.mono);
        }
        app.oculta = e.oculta;
        self.avisar_foco(app);
        let marco = |e: Estado| (e.activa, e.maximizada, e.marco_propio);
        // Al volver, lo dibujado puede ser de hace mucho.
        if antes.oculta && !e.oculta || e.marco_propio && marco(antes) != marco(e) {
            self.ensuciar_todo();
        }
    }

    // ---- Ratón -------------------------------------------------------------------------------

    fn en(&self, (x, y): (i32, i32)) -> Option<Accion> {
        self.escena.as_ref()?.en(x, y)
    }

    fn sobre_el_campo(&self) -> bool {
        self.campo.is_some_and(|c| c.r.contiene(self.puntero.0, self.puntero.1))
    }

    fn parte(&self) -> Parte {
        if !self.estado.marco_propio {
            return Parte::Dentro;
        }
        marco::parte(&self.m, self.estado.maximizada, self.puntero.0, self.puntero.1 + self.barra())
    }

    fn poner_encima(&mut self, boton: Option<BotonDelMarco>) {
        if std::mem::replace(&mut self.encima, boton) != boton {
            self.ensuciar_barra();
        }
    }

    fn mover(&mut self, app: &mut App, reloj: Reloj) {
        let (x, y) = self.puntero;
        let mut cursor = Cursor::Flecha;
        match self.agarre {
            Some(Agarre::Campo) => {
                cursor = Cursor::Texto;
                if let Some(c) = self.campo {
                    self.edicion.pulsar(&self.taller.letras, x - c.r.x, true);
                    self.mostrar_cursor(reloj.mono);
                }
            }
            Some(Agarre::Escena) => app.mover(x, y, self.en(self.puntero), reloj),
            Some(Agarre::Marco(b)) => {
                let sigue = self.parte() == Parte::Boton(b);
                self.poner_encima(sigue.then_some(b));
            }
            _ if self.menu.is_some() => {
                self.con_menu(app, reloj, |m| m.mover(x, y));
            }
            _ => {
                let parte = self.parte();
                self.poner_encima(if let Parte::Boton(b) = parte { Some(b) } else { None });
                match parte {
                    Parte::Dentro if self.sobre_el_campo() => {
                        cursor = Cursor::Texto;
                        app.salio_puntero();
                    }
                    Parte::Dentro => {
                        let que = self.en(self.puntero);
                        if matches!(que, Some(Accion::VerAlbum | Accion::VerArtista | Accion::VerContexto)) {
                            cursor = Cursor::Mano;
                        }
                        app.mover(x, y, que, reloj);
                    }
                    Parte::Borde(b) => {
                        cursor = Cursor::Estirar(b);
                        app.salio_puntero();
                    }
                    Parte::Barra | Parte::Boton(_) => app.salio_puntero(),
                }
            }
        }
        if std::mem::replace(&mut self.cursor, cursor) != cursor {
            self.superficie.cursor(cursor);
        }
    }

    /// Verdadero si es el segundo de dos clics seguidos en el mismo lugar.
    fn es_doble(&mut self, boton: Boton, cuando: u32) -> bool {
        let (x, y) = self.puntero;
        let lejos = self.m.p(DOBLE_CLIC);
        let doble = self.ultimo.take().is_some_and(|u| {
            u.boton == boton
                && cuando.wrapping_sub(u.cuando) <= DOBLE_CLIC_MS
                && (x - u.x).abs() <= lejos
                && (y - u.y).abs() <= lejos
        });
        if !doble {
            self.ultimo = Some(Clic { boton, cuando, x, y });
        }
        doble
    }

    fn apretar(&mut self, app: &mut App, boton: Boton, cuando: u32, reloj: Reloj) {
        let (x, y) = self.puntero;
        let doble = self.es_doble(boton, cuando);
        if let Some(menu) = &mut self.menu {
            if menu.contiene(x, y) {
                self.agarre = (boton == Boton::Izquierdo).then_some(Agarre::Menu);
            } else {
                // Un clic afuera solo lo cierra.
                self.cerrar_menu();
                self.ultimo = None;
            }
            return;
        }
        let parte = self.parte();
        match (boton, parte) {
            (Boton::Atras, _) => app.tecla(Tecla::Atras, reloj),
            (Boton::Izquierdo, Parte::Borde(b)) => self.superficie.estirar(b),
            (Boton::Izquierdo, Parte::Boton(b)) => self.agarre = Some(Agarre::Marco(b)),
            (Boton::Izquierdo, Parte::Barra) if doble => self.superficie.maximizar(!self.estado.maximizada),
            (Boton::Izquierdo, Parte::Barra) => self.superficie.mover(),
            (Boton::Derecho, Parte::Barra) => self.superficie.menu_del_marco(x, y + self.barra()),
            (Boton::Izquierdo | Boton::Derecho, Parte::Dentro) if self.sobre_el_campo() => {
                let Some(c) = self.campo else { return };
                self.enfocar(app, true, reloj);
                let letras = &self.taller.letras;
                match boton {
                    Boton::Izquierdo if doble => self.edicion.elegir_palabra(letras, x - c.r.x),
                    Boton::Izquierdo => {
                        self.agarre = Some(Agarre::Campo);
                        self.edicion.pulsar(letras, x - c.r.x, false);
                    }
                    _ => {
                        self.punto_menu = self.puntero;
                        self.menu_del_campo();
                    }
                }
            }
            (Boton::Izquierdo, Parte::Dentro) => {
                if app.cuadro.is_none() {
                    self.enfocar(app, false, reloj);
                }
                self.agarre = Some(Agarre::Escena);
                let que = self.en(self.puntero);
                if doble { app.doble_clic(que, reloj) } else { app.pulsar(que, x, y, reloj) }
            }
            (Boton::Derecho, Parte::Dentro) => {
                self.punto_menu = self.puntero;
                app.menu(self.en(self.puntero));
            }
            _ => {}
        }
    }

    fn soltar(&mut self, app: &mut App, reloj: Reloj) -> Vida {
        match self.agarre.take() {
            Some(Agarre::Escena) => app.soltar(reloj),
            Some(Agarre::Menu) => {
                let (x, y) = self.puntero;
                self.con_menu(app, reloj, |m| m.soltar(x, y));
            }
            Some(Agarre::Marco(b)) if self.parte() == Parte::Boton(b) => match b {
                BotonDelMarco::Minimizar => self.superficie.minimizar(),
                BotonDelMarco::Maximizar => self.superficie.maximizar(!self.estado.maximizada),
                BotonDelMarco::Cerrar => return Vida::Cerrar,
            },
            _ => {}
        }
        Vida::Sigue
    }

    fn rueda(&mut self, app: &mut App, pasos: f32, modos: Modos, reloj: Reloj) {
        if self.menu.is_some() {
            return self.con_menu(app, reloj, |m| m.rueda(pasos));
        }
        let (x, y) = self.puntero;
        // Con Ctrl, la rueda siempre es el volumen.
        let (rx, ry) = match app.distribucion().filter(|_| modos.ctrl) {
            Some(d) => (d.banda.x + d.banda.an / 2, d.banda.y + d.banda.al / 2),
            None => (x, y),
        };
        app.rueda(rx, ry, pasos, reloj);
        // Lo que quedó bajo el puntero ya es otra fila.
        if self.parte() == Parte::Dentro && !self.sobre_el_campo() {
            let sucio = app.por_dibujar();
            self.ensuciar(sucio);
            self.componer(app, reloj);
            app.mover(x, y, self.en(self.puntero), reloj);
        }
    }

    // ---- Teclado -----------------------------------------------------------------------------

    fn tecla(&mut self, app: &mut App, p: &Pulsacion, reloj: Reloj) {
        if self.menu.is_some() {
            return self.con_menu(app, reloj, |m| m.tecla(p.simbolo));
        }
        let comando = match p.simbolo {
            Simbolo::Alternar => Some(Comando::Alternar),
            Simbolo::Detener => Some(Comando::Detener),
            Simbolo::Siguiente => Some(Comando::Siguiente),
            Simbolo::Anterior => Some(Comando::Anterior),
            _ => None,
        };
        if let Some(comando) = comando {
            return app.comando(comando, reloj);
        }
        match self.campo.filter(|_| self.en_campo) {
            Some(campo) => self.tecla_en_campo(app, campo, p, reloj),
            None => self.tecla_en_ventana(app, p, reloj),
        }
    }

    fn tecla_en_ventana(&mut self, app: &mut App, p: &Pulsacion, reloj: Reloj) {
        if p.simbolo == Simbolo::Menu {
            if let Some(r) = self.lugar_elegido(app).filter(|_| app.cuadro.is_none()) {
                self.punto_menu = (r.x + r.an.min(r.al * 2), r.y + r.al / 2);
                self.menu_con_teclado = true;
                app.tecla(Tecla::Menu, reloj);
            }
            return;
        }
        match tecla_de(p) {
            // Mantener pulsada la barra no debe alternar sin parar.
            Some(Tecla::Espacio | Tecla::Intro) if p.repetida => {}
            Some(t) => app.tecla(t, reloj),
            // Empezar a escribir es empezar a buscar.
            None => {
                let buscador = self.campo.is_some_and(|c| c.cual == Cual::Buscador);
                if buscador && !app.en_asistente() && p.texto.starts_with(|c| c > ' ') {
                    self.enfocar(app, true, reloj);
                    self.escribir(app, &p.texto, reloj);
                }
            }
        }
    }

    fn tecla_en_campo(&mut self, app: &mut App, campo: Campo, p: &Pulsacion, reloj: Reloj) {
        use Simbolo as S;
        // El campo de un cuadro no se suelta: con él abierto no hay otra cosa donde escribir.
        let suelto = app.cuadro.is_none();
        let Modos { ctrl, alt, mayus, .. } = p.modos;
        let hacia = match (p.simbolo, ctrl) {
            _ if alt => None,
            (S::Izquierda, false) | (S::Retroceso, false) => Some(Adonde::Antes),
            (S::Derecha, false) | (S::Suprimir, false) => Some(Adonde::Despues),
            (S::Izquierda, true) | (S::Retroceso, true) => Some(Adonde::PalabraAntes),
            (S::Derecha, true) | (S::Suprimir, true) => Some(Adonde::PalabraDespues),
            (S::Inicio, _) => Some(Adonde::Inicio),
            (S::Fin, _) => Some(Adonde::Fin),
            _ => None,
        };
        match (p.simbolo, hacia) {
            (S::Suprimir, _) if mayus => self.cortar(app, reloj),
            (S::Retroceso | S::Suprimir, Some(hacia)) => {
                if self.edicion.borrar(hacia) {
                    self.editado(app, reloj);
                }
            }
            (_, Some(hacia)) => {
                self.edicion.mover(hacia, mayus);
                self.mostrar_cursor(reloj.mono);
            }
            (S::Letra('a'), _) if ctrl => {
                self.edicion.elegir_todo();
                self.mostrar_cursor(reloj.mono);
            }
            (S::Letra('c') | S::Insertar, _) if ctrl => self.copiar_elegido(),
            (S::Letra('x'), _) if ctrl => self.cortar(app, reloj),
            (S::Letra('v'), _) if ctrl => self.superficie.pegar(),
            (S::Insertar, _) if mayus => self.superficie.pegar(),
            (S::Intro, _) => {
                if !p.repetida {
                    app.intro_en_campo(campo.cual, reloj);
                }
            }
            (S::Menu, _) => {
                self.punto_menu = (campo.r.x, campo.r.abajo());
                self.menu_con_teclado = true;
                self.menu_del_campo();
            }
            (S::Escape, _) if suelto && self.edicion.texto().is_empty() => self.enfocar(app, false, reloj),
            (S::Arriba | S::Abajo | S::PaginaArriba | S::PaginaAbajo | S::Tabulador, _) if suelto => {
                self.enfocar(app, false, reloj);
                app.foco = Foco::Panel;
                if p.simbolo != S::Tabulador {
                    self.tecla_en_ventana(app, p, reloj);
                }
            }
            _ if !p.texto.is_empty() => self.escribir(app, &p.texto, reloj),
            _ => {
                if let Some(t) = tecla_de(p) {
                    app.tecla(t, reloj);
                }
            }
        }
    }
}

/// Lo que significa una tecla cuando no se está escribiendo.
fn tecla_de(p: &Pulsacion) -> Option<Tecla> {
    use Simbolo as S;
    if p.modos.logo {
        return None;
    }
    Some(match (p.simbolo, p.modos.ctrl, p.modos.alt) {
        (S::Izquierda, false, true) | (S::Atras, ..) | (S::Retroceso, false, false) => Tecla::Atras,
        (_, _, true) => return None,
        (S::Arriba, true, _) => Tecla::SubirVolumen,
        (S::Abajo, true, _) => Tecla::BajarVolumen,
        (S::Derecha, true, _) => Tecla::Siguiente,
        (S::Izquierda, true, _) => Tecla::Anterior,
        (S::Letra('f' | 'k' | 'l' | 'e'), true, _) => Tecla::Buscar,
        (S::Letra('r'), true, _) | (S::Recargar, ..) => Tecla::Recargar,
        (S::Letra(n @ '1'..='3'), true, _) => Tecla::Seccion(Seccion::TODAS[n as usize - '1' as usize]),
        (_, true, _) => return None,
        (S::Arriba, ..) => Tecla::Arriba,
        (S::Abajo, ..) => Tecla::Abajo,
        (S::PaginaArriba, ..) => Tecla::PaginaArriba,
        (S::PaginaAbajo, ..) => Tecla::PaginaAbajo,
        (S::Inicio, ..) => Tecla::Inicio,
        (S::Fin, ..) => Tecla::Fin,
        (S::Intro, ..) => Tecla::Intro,
        (S::Espacio, ..) => Tecla::Espacio,
        (S::Tabulador | S::Izquierda | S::Derecha, ..) => Tecla::OtraColumna,
        (S::Escape, ..) => Tecla::Escape,
        _ => return None,
    })
}

#[cfg(test)]
pub mod pruebas {
    use std::cell::RefCell;
    use std::io;
    use std::rc::Rc;

    use super::*;
    use crate::nucleo::ajustes::Ajustes;
    use crate::nucleo::api::{Asunto, Datos};
    use crate::nucleo::app::AvisoMotor;
    use crate::nucleo::geometria::Color;
    use crate::nucleo::modelo::{Ficha, Imagenes, Pagina};
    use crate::nucleo::soloist::{self, Ancla, Entidad, Foto, Marcha};
    use crate::nucleo::tema::{CLARO, OSCURO};
    use crate::nucleo::uri::Uri;
    use crate::plataforma::superficie::{Borde, Pintor};

    pub const SIN_PINTAR: Color = 0x00FF00;

    /// Un escritorio de mentira: entrega los sucesos que se le ponen y anota lo que se le pide.
    #[derive(Default)]
    pub struct Escritorio {
        pub llegan: Vec<Suceso>,
        pub estado: Estado,
        pub ocupada: bool,
        pub roto: bool,
        pub pixeles: Vec<Color>,
        pub sucias: Vec<Rect>,
        pub cursor: Cursor,
        pub titulo: String,
        pub copiado: String,
        pub pedidos: Vec<&'static str>,
        pub minimo: (i32, i32),
        pub oscura: Option<bool>,
    }

    pub struct Falsa(pub Rc<RefCell<Escritorio>>, pub Medidas);

    impl Superficie for Falsa {
        fn medidas(&self) -> Medidas {
            self.1
        }
        fn estado(&self) -> Estado {
            self.0.borrow().estado
        }
        fn oidos(&self) -> Vec<libc::pollfd> {
            Vec::new()
        }
        fn plazo(&self) -> Option<u64> {
            let e = self.0.borrow();
            (e.roto || !e.llegan.is_empty()).then_some(0)
        }
        fn atender(&mut self, sucesos: &mut Vec<Suceso>) -> io::Result<()> {
            let mut e = self.0.borrow_mut();
            for s in e.llegan.drain(..) {
                if let Suceso::Tamano(m) = s {
                    self.1 = m;
                }
                sucesos.push(s);
            }
            if e.roto { Err(io::ErrorKind::BrokenPipe.into()) } else { Ok(()) }
        }
        fn enviar(&mut self) {}
        fn lista(&self) -> bool {
            !self.0.borrow().ocupada
        }
        fn presentar(&mut self, sucias: &[Rect], pintar: &mut Pintor) {
            let mut e = self.0.borrow_mut();
            let zona = Rect::nuevo(0, 0, self.1.an, self.1.al);
            assert!(sucias.iter().all(|r| !r.vacio() && r.cruce(&zona) == *r), "{sucias:?}");
            let mut pixeles = std::mem::take(&mut e.pixeles);
            if pixeles.len() != (zona.an * zona.al) as usize {
                pixeles = vec![SIN_PINTAR; (zona.an * zona.al) as usize];
            }
            pintar(&mut pixeles, zona, sucias);
            e.pixeles = pixeles;
            e.sucias = sucias.to_vec();
        }
        fn titulo(&mut self, texto: &str) {
            self.0.borrow_mut().titulo = texto.into();
        }
        fn minimo(&mut self, an: i32, al: i32) {
            self.0.borrow_mut().minimo = (an, al);
        }
        fn cursor(&mut self, cursor: Cursor) {
            self.0.borrow_mut().cursor = cursor;
        }
        fn vestir(&mut self, oscura: bool, _: Option<&str>) {
            self.0.borrow_mut().oscura = Some(oscura);
        }
        fn traer(&mut self, _: Option<&str>) {}
        fn permiso(&mut self) -> Option<String> {
            None
        }
        fn copiar(&mut self, texto: &str) {
            self.0.borrow_mut().copiado = texto.into();
        }
        fn pegar(&mut self) {
            self.0.borrow_mut().pedidos.push("pegar");
        }
        fn mover(&mut self) {
            self.0.borrow_mut().pedidos.push("mover");
        }
        fn estirar(&mut self, _: Borde) {
            self.0.borrow_mut().pedidos.push("estirar");
        }
        fn maximizar(&mut self, si: bool) {
            self.0.borrow_mut().pedidos.push(if si { "maximizar" } else { "restaurar" });
        }
        fn minimizar(&mut self) {
            self.0.borrow_mut().pedidos.push("minimizar");
        }
        fn menu_del_marco(&mut self, _: i32, _: i32) {
            self.0.borrow_mut().pedidos.push("menu del marco");
        }
        fn lugar(&self) -> Marco {
            Marco { x: 0, y: 0, an: self.1.an, al: self.1.al, maximizada: false }
        }
    }

    const M: Medidas = Medidas { an: 980, al: 700, escala: 1.0 };

    struct Prueba {
        app: App,
        v: Ventana,
        e: Rc<RefCell<Escritorio>>,
        reloj: Reloj,
        efectos: Vec<Efecto>,
        cuando: u32,
    }

    impl Prueba {
        fn con(ajustes: Ajustes, m: Medidas, estado: Estado) -> Self {
            let reloj = Reloj { mono: 50_000, epoca: 1_798_300_000_000 };
            let e = Rc::new(RefCell::new(Escritorio { estado, ..Escritorio::default() }));
            let con_cuenta = !ajustes.id_cliente.is_empty();
            let app = App::nueva(ajustes, true, con_cuenta, reloj);
            let v = Ventana::nueva(Box::new(Falsa(e.clone(), m)), CLARO)
                .expect("hace falta fontconfig y una letra instalada");
            let mut p = Self { app, v, e, reloj, efectos: Vec::new(), cuando: 1000 };
            p.app.abrir_ventana(p.v.medidas(), reloj);
            p.seguir();
            p
        }

        /// Con todo preparado y sin cuenta: se ve la biblioteca vacía y el buscador.
        fn nueva() -> Self {
            Self::con(Self::preparada(), M, Self::ACTIVA)
        }

        /// Con cuenta y una playlist propia en la biblioteca, con su clic derecho abierto y esta opción elegida.
        fn preguntando(comando: &str) -> Self {
            let ajustes = Ajustes {
                con_biblioteca: true,
                id_cliente: "0123456789abcdef0123456789abcdef".into(),
                usuario: "violeta".into(),
                cambia_listas: true,
                ..Self::preparada()
            };
            let mut p = Self::con(ajustes, M, Self::ACTIVA);
            let ficha = Ficha {
                uri: Uri::leer("spotify:playlist:3cEYpjA9oz9GiPac4AsH4n").unwrap(),
                nombre: "Asado".into(),
                detalle: "De Violeta, 3 canciones".into(),
                imagenes: Imagenes::default(),
                total: 3,
                dueno: "violeta".into(),
                compartida: false,
            };
            let estante = |e| match e {
                Efecto::Api(a @ Asunto::Estante { seccion: Seccion::Listas, .. }, _) => Some(a),
                _ => None,
            };
            let asunto = std::mem::take(&mut p.efectos).into_iter().find_map(estante).unwrap();
            p.app.respuesta(asunto, Ok(Datos::Fichas(Pagina::de(vec![ficha], 1))), p.reloj);
            p.seguir();
            p.teclear("algo");
            let (x, y) = p.centro(Accion::FilaBiblioteca(1));
            p.boton(Boton::Derecho, true, x, y);
            // Desde el final: copiar el enlace, abrir en Spotify, eliminar y cambiar el nombre.
            for _ in 0..if comando == "Eliminar" { 3 } else { 4 } {
                p.tecla(Simbolo::Arriba, NADA);
            }
            p.tecla(Simbolo::Intro, NADA);
            p.efectos.clear();
            p
        }

        fn cambios(&self) -> usize {
            self.efectos.iter().filter(|e| matches!(e, Efecto::Api(Asunto::Cambio { .. }, _))).count()
        }

        const ACTIVA: Estado = Estado { activa: true, maximizada: false, marco_propio: false, oculta: false };

        fn preparada() -> Ajustes {
            Ajustes { con_biblioteca: false, motor_fecha: 1, emparejado: true, ..Ajustes::default() }
        }

        /// Lo mismo que hace la app después de cada suceso.
        fn seguir(&mut self) {
            loop {
                let efectos = self.app.efectos();
                if efectos.is_empty() {
                    break;
                }
                for x in efectos {
                    if !self.v.efecto(&mut self.app, &x, self.reloj) {
                        self.efectos.push(x);
                    }
                }
            }
            let sucio = self.app.por_dibujar();
            self.v.ensuciar(sucio);
            self.v.pintar(&mut self.app, self.reloj);
            self.comprobar();
        }

        /// El motor cuenta que suena esta canción, desde el minuto 1.
        fn sonar(&mut self, cual: usize) {
            let conectado =
                AvisoMotor::Suceso(soloist::Suceso::Sesion { conectado: true, activo: Some(true) });
            self.app.aviso_motor(conectado, self.reloj);
            let foto = Foto {
                marcha: Marcha::Sonando,
                pista: Entidad {
                    uri: format!("spotify:track:{cual:022}"),
                    nombre: format!("Canción número {cual}"),
                    duracion_ms: 222_000,
                    ..Entidad::default()
                },
                ancla: Ancla { posicion_ms: 60_000, momento_ms: self.reloj.epoca, velocidad: 1.0 },
                activo: Some(true),
                volumen: Some(60),
                ..Foto::default()
            };
            self.app.aviso_motor(AvisoMotor::Suceso(soloist::Suceso::Foto(Box::new(foto))), self.reloj);
            self.seguir();
        }

        fn pasan(&mut self, ms: u64) {
            self.reloj.mono += ms;
            self.reloj.epoca += ms as i64;
            self.app.tic(self.reloj);
            self.seguir();
        }

        /// Lo que está a la vista tiene que ser lo mismo que quedaría al dibujar todo de nuevo.
        fn comprobar(&mut self) {
            let (pixeles, sucias) = {
                let mut e = self.e.borrow_mut();
                if e.ocupada {
                    return;
                }
                (std::mem::take(&mut e.pixeles), std::mem::take(&mut e.sucias))
            };
            self.v.ensuciar_todo();
            assert!(self.v.pintar(&mut self.app, self.reloj));
            let mut e = self.e.borrow_mut();
            assert!(e.pixeles == pixeles, "algo cambió y no se volvió a dibujar");
            e.sucias = sucias;
        }

        fn llega(&mut self, sucesos: impl IntoIterator<Item = Suceso>) -> Vida {
            self.e.borrow_mut().llegan.extend(sucesos);
            let vida = self.v.atender(&mut self.app, self.reloj);
            self.seguir();
            vida
        }

        fn tecla(&mut self, simbolo: Simbolo, modos: Modos) {
            let pulsacion = Pulsacion { simbolo, texto: String::new(), modos, repetida: false };
            self.llega([Suceso::Tecla(pulsacion)]);
        }

        fn teclear(&mut self, texto: &str) {
            for c in texto.chars() {
                let simbolo = match c {
                    ' ' => Simbolo::Espacio,
                    c if c.is_ascii_alphanumeric() => Simbolo::Letra(c.to_ascii_lowercase()),
                    _ => Simbolo::Otro,
                };
                let pulsacion =
                    Pulsacion { simbolo, texto: c.into(), modos: Modos::default(), repetida: false };
                self.llega([Suceso::Tecla(pulsacion)]);
            }
        }

        fn boton(&mut self, boton: Boton, abajo: bool, x: i32, y: i32) {
            self.cuando += 1000;
            let suceso = Suceso::Boton { boton, abajo, cuando: self.cuando };
            self.llega([Suceso::Puntero(x, y), suceso]);
        }

        fn clic(&mut self, (x, y): (i32, i32)) {
            self.boton(Boton::Izquierdo, true, x, y);
            self.boton(Boton::Izquierdo, false, x, y);
        }

        fn zona(&self, accion: Accion) -> Rect {
            let escena = self.v.escena.as_ref().unwrap();
            escena.zonas.iter().find(|z| z.accion == accion).expect("no se ve").r
        }

        fn centro(&self, accion: Accion) -> (i32, i32) {
            let r = self.zona(accion);
            (r.x + r.an / 2, r.y + r.al / 2)
        }

        fn campo(&self) -> Rect {
            self.v.campo.unwrap().r
        }

        fn escrito(&self) -> &str {
            self.app.texto_de(Cual::Buscador)
        }
    }

    const CTRL: Modos = Modos { ctrl: true, alt: false, mayus: false, logo: false };
    const ALT: Modos = Modos { ctrl: false, alt: true, mayus: false, logo: false };
    const NADA: Modos = Modos { ctrl: false, alt: false, mayus: false, logo: false };

    // ---- Dibujo ------------------------------------------------------------------------------

    #[test]
    fn la_primera_vez_se_pinta_todo_y_despues_solo_lo_que_cambia() {
        let mut p = Prueba::nueva();
        assert!(p.e.borrow().pixeles.iter().all(|c| *c != SIN_PINTAR));
        assert_eq!(p.e.borrow().sucias, [Rect::nuevo(0, 0, 980, 700)]);
        // Sin cambios no se vuelve a pintar, aunque la app avise por si acaso.
        assert!(!p.v.pintar(&mut p.app, p.reloj));
        p.v.ensuciar(Sucio::TODO);
        assert!(!p.v.pintar(&mut p.app, p.reloj));
        // El fondo que toma la fila al pasar el puntero, y nada más.
        let (x, y) = p.centro(Accion::Ajustes);
        p.llega([Suceso::Puntero(x, y)]);
        let boton = p.zona(Accion::Ajustes);
        let sucias = p.e.borrow().sucias.clone();
        assert!(
            !sucias.is_empty() && sucias.iter().all(|r| r.cruce(&boton) == *r),
            "{sucias:?} en {boton:?}"
        );
    }

    /// Mientras suena una canción esto se repite cada segundo, así que es lo que más pesa.
    #[test]
    fn cada_segundo_se_pinta_solo_lo_que_avanzo() {
        let mut p = Prueba::nueva();
        p.sonar(1);
        let d = p.app.distribucion().unwrap();
        p.pasan(1000);
        let sucias = p.e.borrow().sucias.clone();
        let hora = |r: &Rect| r.cruce(&d.transcurrido) == *r;
        assert_eq!(sucias.iter().filter(|r| hora(r)).count(), 1, "{sucias:?}");
        // Lo demás es una franja angosta donde va el avance.
        assert!(
            sucias.iter().filter(|r| !hora(r)).all(|r| r.an < 20 && r.cruce(&d.banda) == *r),
            "{sucias:?}"
        );
        assert!(sucias.len() <= 3, "{sucias:?}");
        // La cifra de la memoria cambia cada cinco.
        p.app.medida(5_100_000, 12_300_000, p.reloj);
        p.seguir();
        let sucias = p.e.borrow().sucias.clone();
        assert_eq!(sucias, [p.zona(Accion::Consumo)]);
        p.app.medida(5_100_000, 12_300_000, p.reloj);
        p.e.borrow_mut().sucias.clear();
        p.seguir();
        assert!(p.e.borrow().sucias.is_empty(), "la misma cifra no se vuelve a pintar");
    }

    /// El motor avisa varias veces por canción, y cada aviso puede cambiar cualquier parte.
    #[test]
    fn otra_cancion_no_repinta_la_ventana_entera() {
        let mut p = Prueba::nueva();
        p.sonar(1);
        p.sonar(2);
        let area = |r: &Rect| r.an * r.al;
        let banda = area(&p.app.distribucion().unwrap().banda);
        let pintado: i32 = p.e.borrow().sucias.iter().map(area).sum();
        assert!(pintado > 0 && pintado < banda, "{pintado} de {banda}: {:?}", p.e.borrow().sucias);
        p.e.borrow_mut().sucias.clear();
        p.sonar(2);
        assert!(p.e.borrow().sucias.is_empty(), "el mismo aviso otra vez");
    }

    #[test]
    fn mientras_el_escritorio_esta_ocupado_se_junta_lo_pendiente() {
        let mut p = Prueba::nueva();
        p.sonar(1);
        p.e.borrow_mut().ocupada = true;
        p.e.borrow_mut().sucias.clear();
        p.pasan(1000);
        p.app.medida(5_100_000, 12_300_000, p.reloj);
        p.pasan(1000);
        assert!(p.e.borrow().sucias.is_empty());
        p.e.borrow_mut().ocupada = false;
        p.seguir();
        let d = p.app.distribucion().unwrap();
        let en = |parte: Rect| p.e.borrow().sucias.iter().any(|r| r.toca(&parte));
        assert!(en(d.transcurrido) && en(d.biblioteca.unwrap()), "{:?}", p.e.borrow().sucias);
        assert!(!en(d.titulo), "{:?}", p.e.borrow().sucias);
    }

    #[test]
    fn cambia_de_tamano_de_escala_y_de_tema() {
        let mut p = Prueba::nueva();
        let m = Medidas { an: 1500, al: 1200, escala: 1.5 };
        p.llega([Suceso::Tamano(m)]);
        assert_eq!((p.app.medidas, p.v.medidas()), (Some(m), m));
        assert_eq!(p.e.borrow().pixeles.len(), 1500 * 1200);
        assert!(p.e.borrow().pixeles.iter().all(|c| *c != SIN_PINTAR));
        let claro = p.e.borrow().pixeles[0];
        p.v.cambiar_tema(OSCURO);
        p.seguir();
        assert_ne!(p.e.borrow().pixeles[0], claro);
        assert_eq!(p.e.borrow().oscura, Some(true));
        p.e.borrow_mut().sucias.clear();
        p.v.cambiar_tema(OSCURO);
        p.seguir();
        assert!(p.e.borrow().sucias.is_empty());
        p.llega([Suceso::Repintar(Rect::nuevo(20, 30, 40, 50))]);
        assert_eq!(p.e.borrow().sucias, [Rect::nuevo(20, 30, 40, 50)]);
    }

    #[test]
    fn oculta_no_gasta_y_al_volver_se_pone_al_dia() {
        let mut p = Prueba::nueva();
        p.llega([Suceso::Estado(Estado { oculta: true, ..Prueba::ACTIVA })]);
        assert!(p.app.oculta);
        p.e.borrow_mut().sucias.clear();
        p.llega([Suceso::Estado(Prueba::ACTIVA)]);
        assert!(!p.app.oculta);
        assert_eq!(p.e.borrow().sucias, [Rect::nuevo(0, 0, 980, 700)]);
        assert_eq!(p.llega([Suceso::Cerrar]), Vida::Cerrar);
        p.e.borrow_mut().roto = true;
        assert!(matches!(p.llega([]), Vida::Perdida(_)));
    }

    // ---- Teclado -----------------------------------------------------------------------------

    #[test]
    fn empezar_a_escribir_es_empezar_a_buscar() {
        let mut p = Prueba::nueva();
        assert!(!p.app.campo_enfocado);
        p.teclear("ñandú azul");
        assert!(p.app.campo_enfocado);
        assert_eq!(p.escrito(), "ñandú azul");
        // El espacio no pausa mientras se escribe, y las flechas mueven el cursor.
        p.tecla(Simbolo::Inicio, NADA);
        p.teclear("un ");
        assert_eq!(p.escrito(), "un ñandú azul");
        p.tecla(Simbolo::Fin, NADA);
        p.tecla(Simbolo::Retroceso, CTRL);
        assert_eq!(p.v.edicion.texto(), "un ñandú ");
        // Con Escape la app borra la búsqueda; con el campo vacío, el teclado vuelve a la ventana.
        p.tecla(Simbolo::Escape, NADA);
        assert_eq!(p.escrito(), "");
        p.tecla(Simbolo::Escape, NADA);
        assert!(!p.app.campo_enfocado);
        // El espacio solo no busca nada.
        p.teclear(" ");
        assert!(!p.app.campo_enfocado);
    }

    #[test]
    fn el_campo_copia_corta_y_pega() {
        let mut p = Prueba::nueva();
        p.teclear("uno dos");
        p.tecla(Simbolo::Letra('a'), CTRL);
        p.tecla(Simbolo::Letra('c'), CTRL);
        assert_eq!(p.e.borrow().copiado, "uno dos");
        p.tecla(Simbolo::Fin, NADA);
        p.tecla(Simbolo::Izquierda, Modos { mayus: true, ..CTRL });
        p.tecla(Simbolo::Letra('x'), CTRL);
        assert_eq!((p.v.edicion.texto(), p.e.borrow().copiado.as_str()), ("uno ", "dos"));
        p.tecla(Simbolo::Letra('v'), CTRL);
        p.tecla(Simbolo::Insertar, Modos { mayus: true, ..NADA });
        assert_eq!(p.e.borrow().pedidos, ["pegar", "pegar"]);
        p.llega([Suceso::Pegado("tres\n".into())]);
        assert_eq!(p.escrito(), "uno tres");
        // Lo que llega cuando ya no se está escribiendo se ignora.
        p.tecla(Simbolo::Tabulador, NADA);
        p.llega([Suceso::Pegado("cuatro".into())]);
        assert_eq!(p.escrito(), "uno tres");
    }

    #[test]
    fn las_teclas_del_campo_salen_de_el_cuando_corresponde() {
        let mut p = Prueba::nueva();
        p.teclear("algo");
        p.tecla(Simbolo::Tabulador, NADA);
        assert_eq!((p.app.campo_enfocado, p.app.foco), (false, Foco::Panel));
        // Ctrl+F vuelve y deja todo elegido, para escribir encima.
        p.tecla(Simbolo::Letra('f'), CTRL);
        assert!(p.app.campo_enfocado);
        p.teclear("x");
        assert_eq!(p.escrito(), "x");
        p.tecla(Simbolo::Abajo, NADA);
        assert!(!p.app.campo_enfocado);
        p.tecla(Simbolo::Letra('f'), CTRL);
        p.tecla(Simbolo::Letra('2'), CTRL);
        assert_eq!(p.app.biblioteca.seccion, Seccion::TODAS[1]);
        // Ctrl y una flecha hacia arriba cambian el volumen también desde el campo.
        p.tecla(Simbolo::Letra('f'), CTRL);
        let antes = p.app.ajustes.volumen;
        p.tecla(Simbolo::Arriba, CTRL);
        assert!(p.app.ajustes.volumen > antes);
        p.teclear("hola");
        p.tecla(Simbolo::Intro, NADA);
        assert!(!p.app.campo_enfocado);
    }

    #[test]
    fn cada_tecla_hace_lo_suyo() {
        let p = |simbolo, modos| Pulsacion { simbolo, texto: String::new(), modos, repetida: false };
        for (simbolo, modos, esperada) in [
            (Simbolo::Izquierda, ALT, Some(Tecla::Atras)),
            (Simbolo::Retroceso, NADA, Some(Tecla::Atras)),
            (Simbolo::Atras, NADA, Some(Tecla::Atras)),
            (Simbolo::Arriba, CTRL, Some(Tecla::SubirVolumen)),
            (Simbolo::Abajo, CTRL, Some(Tecla::BajarVolumen)),
            (Simbolo::Derecha, CTRL, Some(Tecla::Siguiente)),
            (Simbolo::Izquierda, CTRL, Some(Tecla::Anterior)),
            (Simbolo::Letra('k'), CTRL, Some(Tecla::Buscar)),
            (Simbolo::Letra('r'), CTRL, Some(Tecla::Recargar)),
            (Simbolo::Recargar, NADA, Some(Tecla::Recargar)),
            (Simbolo::Letra('3'), CTRL, Some(Tecla::Seccion(Seccion::TODAS[2]))),
            (Simbolo::Arriba, NADA, Some(Tecla::Arriba)),
            (Simbolo::PaginaAbajo, NADA, Some(Tecla::PaginaAbajo)),
            (Simbolo::Fin, NADA, Some(Tecla::Fin)),
            (Simbolo::Intro, NADA, Some(Tecla::Intro)),
            (Simbolo::Espacio, NADA, Some(Tecla::Espacio)),
            (Simbolo::Tabulador, NADA, Some(Tecla::OtraColumna)),
            (Simbolo::Derecha, NADA, Some(Tecla::OtraColumna)),
            (Simbolo::Escape, NADA, Some(Tecla::Escape)),
            (Simbolo::Letra('q'), CTRL, None),
            (Simbolo::Letra('f'), NADA, None),
            (Simbolo::Intro, ALT, None),
            (Simbolo::Arriba, Modos { logo: true, ..NADA }, None),
        ] {
            assert_eq!(tecla_de(&p(simbolo, modos)), esperada, "{simbolo:?} {modos:?}");
        }
    }

    #[test]
    fn las_teclas_multimedia_sirven_en_toda_la_ventana() {
        let mut p = Prueba::nueva();
        p.teclear("a");
        p.efectos.clear();
        let antes = p.app.a_la_vista().clone();
        p.tecla(Simbolo::Siguiente, NADA);
        assert!(p.app.campo_enfocado, "no hay por qué salir del campo");
        assert_eq!(p.app.a_la_vista(), &antes);
        // Mantener pulsada la barra no alterna sin parar.
        p.tecla(Simbolo::Tabulador, NADA);
        let columna = p.app.foco;
        let repetida =
            Pulsacion { simbolo: Simbolo::Espacio, texto: " ".into(), modos: NADA, repetida: true };
        p.llega([Suceso::Tecla(repetida)]);
        assert_eq!(p.app.foco, columna);
    }

    // ---- Cuadros -----------------------------------------------------------------------------

    #[test]
    fn el_nombre_de_una_playlist_se_escribe_en_la_misma_ventana() {
        let mut p = Prueba::preguntando("Cambiar nombre");
        assert_eq!(p.v.campo.unwrap().cual, Cual::Nombre);
        assert_eq!((p.app.campo_enfocado, p.v.edicion.elegido()), (true, Some("Asado")), "se escribe encima");
        // La tecla con que se eligió la opción puede seguir abajo.
        let repetida =
            Pulsacion { simbolo: Simbolo::Intro, texto: String::new(), modos: NADA, repetida: true };
        p.llega([Suceso::Tecla(repetida)]);
        // Mientras tanto no hay otra cosa donde escribir.
        for salir in [Simbolo::Tabulador, Simbolo::Arriba, Simbolo::Abajo, Simbolo::PaginaAbajo] {
            p.tecla(salir, NADA);
        }
        p.clic((5, 5));
        assert!(p.app.cuadro.is_some() && p.app.campo_enfocado);
        p.teclear("Domingo");
        assert_eq!((p.app.texto_de(Cual::Nombre), p.escrito()), ("Domingo", "algo"));
        p.tecla(Simbolo::Intro, NADA);
        assert_eq!((p.app.cuadro.is_none(), p.app.campo_enfocado, p.cambios()), (true, false, 1));
        // El buscador queda como estaba.
        assert_eq!((p.v.campo.unwrap().cual, p.v.edicion.texto()), (Cual::Buscador, "algo"));

        // Sin nada escrito, Escape también cierra.
        let mut p = Prueba::preguntando("Cambiar nombre");
        p.tecla(Simbolo::Retroceso, NADA);
        assert_eq!(p.v.edicion.texto(), "");
        p.tecla(Simbolo::Intro, NADA);
        assert!(p.app.cuadro.is_some(), "no hay playlists sin nombre");
        p.tecla(Simbolo::Escape, NADA);
        assert_eq!((p.app.cuadro.is_none(), p.cambios()), (true, 0));
    }

    #[test]
    fn eliminar_se_contesta_con_el_teclado_y_sin_campo() {
        let mut p = Prueba::preguntando("Eliminar");
        assert!(p.v.campo.is_none() && !p.app.campo_enfocado);
        p.teclear("hola");
        p.app.foco = Foco::Biblioteca;
        p.tecla(Simbolo::Menu, NADA);
        assert!(p.app.cuadro.is_some() && p.v.menu.is_none());
        p.tecla(Simbolo::Escape, NADA);
        assert_eq!((p.app.cuadro.is_none(), p.cambios(), p.escrito()), (true, 0, "algo"));
        // El menú siguiente se abre con el ratón: no viene con nada elegido.
        let (x, y) = p.centro(Accion::FilaBiblioteca(1));
        p.boton(Boton::Derecho, true, x, y);
        p.tecla(Simbolo::Intro, NADA);
        assert!(p.v.menu.is_some());

        let mut p = Prueba::preguntando("Eliminar");
        p.tecla(Simbolo::Intro, NADA);
        assert_eq!((p.app.cuadro.is_none(), p.cambios()), (true, 1));
    }

    // ---- Campos del asistente ----------------------------------------------------------------

    #[test]
    fn el_asistente_recibe_el_client_id_y_la_clave_sin_mostrarla() {
        let id = "0123456789abcdef0123456789abcdef";
        let mut p = Prueba::con(Ajustes::default(), M, Prueba::ACTIVA);
        assert_eq!(p.v.campo.unwrap().cual, Cual::IdCliente);
        // Aquí escribir sin haber entrado al campo no hace nada.
        p.teclear("abc");
        assert_eq!(p.app.texto_de(Cual::IdCliente), "");
        let r = p.campo();
        p.clic((r.x + 5, r.y + 5));
        assert!(p.app.campo_enfocado);
        p.tecla(Simbolo::Letra('v'), CTRL);
        p.llega([Suceso::Pegado(format!(" {id}\n"))]);
        assert!(p.app.texto_de(Cual::IdCliente).contains(id));
        p.tecla(Simbolo::Intro, NADA);
        assert!(p.efectos.contains(&Efecto::IniciarSesion(id.into())), "{:?}", p.efectos);

        let mut p = Prueba::con(Ajustes { con_biblioteca: false, ..Ajustes::default() }, M, Prueba::ACTIVA);
        p.app.tiene_clave = false;
        p.llega([Suceso::Tamano(Medidas { al: 720, ..M })]);
        assert_eq!(p.v.campo.unwrap().cual, Cual::Clave);
        let r = p.campo();
        p.clic((r.x + 5, r.y + 5));
        p.teclear("secreto");
        assert_eq!(p.app.texto_de(Cual::Clave), "secreto");
        p.tecla(Simbolo::Letra('a'), CTRL);
        p.tecla(Simbolo::Letra('c'), CTRL);
        assert_eq!(p.e.borrow().copiado, "");
        // Al irse el campo no queda rastro de la clave en la ventana.
        p.app.tiene_clave = true;
        p.app.ajustes.motor_fecha = 1;
        p.app.ajustes.emparejado = true;
        p.llega([Suceso::Tamano(M)]);
        assert!(p.v.campo.is_none_or(|c| c.cual != Cual::Clave));
        assert_eq!(p.v.edicion.texto(), "");
    }

    /// Un paso del comienzo puede traer otro campo en el lugar del anterior, y la escena quedar igual.
    #[test]
    fn otro_campo_en_el_mismo_lugar_se_vuelve_a_dibujar() {
        let mut p = Prueba::nueva();
        let buscador = p.v.campo.unwrap();
        p.v.campo = Some(Campo { cual: Cual::Clave, ..buscador });
        p.v.ensuciar(Sucio::TODO);
        p.seguir();
        assert_eq!(p.e.borrow().sucias, [buscador.r]);
    }

    /// Si justo cuando le toca cambiar se dibuja otra cosa, el cursor no puede quedar como estaba.
    #[test]
    fn el_cursor_parpadea_aunque_se_dibuje_por_otro_motivo() {
        let mut p = Prueba::nueva();
        p.sonar(1);
        p.tecla(Simbolo::Letra('f'), CTRL);
        assert!(p.v.cursor_visto);
        p.pasan(PARPADEO_MS);
        assert!(!p.v.cursor_visto);
        p.pasan(PARPADEO_MS);
        assert!(p.v.cursor_visto);
    }

    #[test]
    fn el_campo_se_apaga_con_la_ventana_y_parpadea() {
        let mut p = Prueba::nueva();
        p.tecla(Simbolo::Letra('f'), CTRL);
        assert!(p.app.campo_enfocado);
        let desde = p.reloj.mono;
        assert_eq!(p.v.plazo(p.reloj.mono), Some(desde + PARPADEO_MS));
        p.e.borrow_mut().sucias.clear();
        p.reloj.mono += PARPADEO_MS;
        p.llega([]);
        assert_eq!(p.e.borrow().sucias, [p.campo()]);
        // Pasado un rato deja de parpadear y no despierta más a la app.
        p.reloj.mono = desde + PARPADEO_HASTA_MS + 1;
        p.llega([]);
        assert_eq!(p.v.plazo(p.reloj.mono), None);
        p.teclear("a");
        assert!(p.v.plazo(p.reloj.mono).is_some());

        p.llega([Suceso::Estado(Estado { activa: false, ..Prueba::ACTIVA })]);
        assert_eq!((p.app.campo_enfocado, p.v.plazo(p.reloj.mono)), (false, None));
        p.llega([Suceso::Estado(Prueba::ACTIVA)]);
        assert!(p.app.campo_enfocado);
        p.teclear("b");
        assert_eq!(p.escrito(), "ab");
    }

    // ---- Ratón -------------------------------------------------------------------------------

    #[test]
    fn los_clics_llegan_a_la_escena() {
        let mut p = Prueba::nueva();
        let ajustes = p.centro(Accion::Ajustes);
        p.llega([Suceso::Puntero(ajustes.0, ajustes.1)]);
        assert_eq!(p.app.encima, Some(Accion::Ajustes));
        p.clic(ajustes);
        // El botón de atrás del ratón vuelve.
        assert!(p.app.puede_volver());
        p.boton(Boton::Atras, true, 500, 300);
        assert!(!p.app.puede_volver());
        p.llega([Suceso::Salio]);
        assert_eq!(p.app.encima, None);
    }

    #[test]
    fn se_arrastra_aunque_el_puntero_se_salga() {
        let mut p = Prueba::nueva();
        let volumen = p.app.distribucion().unwrap().volumen;
        let y = volumen.y + volumen.al / 2;
        p.boton(Boton::Izquierdo, true, volumen.x + 4, y);
        assert!(p.app.arrastre.is_some());
        let bajo = p.app.ajustes.volumen;
        p.llega([Suceso::Puntero(volumen.derecha() + 500, y + 900)]);
        assert!(p.app.ajustes.volumen > bajo);
        p.boton(Boton::Izquierdo, false, volumen.derecha() + 500, y + 900);
        assert!(p.app.arrastre.is_none());
    }

    #[test]
    fn dos_clics_rapidos_en_el_mismo_lugar_son_uno_doble() {
        let mut p = Prueba::nueva();
        p.teclear("uno dos tres");
        let r = p.campo();
        let x = r.x + p.v.taller.letras.linea("uno d", crate::nucleo::escena::Fuente::Cuerpo).ancho / 64;
        let y = r.y + 5;
        let apretar = |cuando| Suceso::Boton { boton: Boton::Izquierdo, abajo: true, cuando };
        let soltar = |cuando| Suceso::Boton { boton: Boton::Izquierdo, abajo: false, cuando };
        p.llega([Suceso::Puntero(x, y), apretar(100), soltar(150), apretar(300), soltar(350)]);
        assert_eq!(p.v.edicion.elegido(), Some("dos"));
        // Lento no es doble, y el reloj del escritorio puede dar la vuelta.
        p.llega([apretar(9000), soltar(9100), apretar(9700), soltar(9800)]);
        assert_eq!(p.v.edicion.elegido(), None);
        p.llega([apretar(u32::MAX - 50), soltar(u32::MAX), apretar(200), soltar(250)]);
        assert_eq!(p.v.edicion.elegido(), Some("dos"));
        // Arrastrar elige, también más allá del borde.
        p.llega([apretar(20_000), Suceso::Puntero(5000, 0)]);
        assert_eq!(p.v.edicion.elegido(), Some("os tres"));
    }

    #[test]
    fn la_rueda_desplaza_y_con_ctrl_cambia_el_volumen() {
        let mut p = Prueba::nueva();
        p.llega([Suceso::Puntero(700, 300)]);
        let antes = p.app.ajustes.volumen;
        p.llega([Suceso::Rueda(1.0, NADA)]);
        assert_eq!(p.app.ajustes.volumen, antes);
        p.llega([Suceso::Rueda(1.0, CTRL)]);
        assert!(p.app.ajustes.volumen > antes);
    }

    #[test]
    fn el_cursor_dice_que_se_puede_hacer() {
        let mut p = Prueba::nueva();
        let r = p.campo();
        p.llega([Suceso::Puntero(r.x + 3, r.y + 3)]);
        assert_eq!((p.e.borrow().cursor, p.app.encima), (Cursor::Texto, None));
        p.llega([Suceso::Puntero(700, 300)]);
        assert_eq!(p.e.borrow().cursor, Cursor::Flecha);
    }

    // ---- Menús -------------------------------------------------------------------------------

    fn opciones() -> Efecto {
        let opcion = |comando, texto: &str| Opcion::Comando {
            comando,
            texto: texto.into(),
            activa: true,
            marcada: false,
        };
        Efecto::Menu(vec![opcion(Comando::Detener, "Una"), Opcion::Separador, opcion(Comando::Salir, "Otra")])
    }

    #[test]
    fn el_menu_se_abre_donde_se_hizo_clic_y_manda_su_comando() {
        let mut p = Prueba::nueva();
        p.boton(Boton::Derecho, true, 700, 300);
        assert!(p.v.efecto(&mut p.app, &opciones(), p.reloj));
        p.seguir();
        let caja = p.v.menu.as_ref().unwrap().zona();
        assert_eq!((caja.x, caja.y), (700, 300));
        // Con el menú abierto la escena no se entera del puntero ni de las teclas.
        let ajustes = p.centro(Accion::Ajustes);
        p.llega([Suceso::Puntero(ajustes.0, ajustes.1)]);
        assert_ne!(p.app.encima, Some(Accion::Ajustes));
        p.clic((caja.x + 30, caja.abajo() - 20));
        assert!(p.v.menu.is_none());
        assert!(p.efectos.contains(&Efecto::Salir));

        // Un clic afuera solo lo cierra.
        p.efectos.clear();
        p.v.efecto(&mut p.app, &opciones(), p.reloj);
        p.clic(ajustes);
        assert!(p.v.menu.is_none() && !p.app.puede_volver() && p.efectos.is_empty());
        // Con el teclado también se elige, y Escape lo cierra.
        p.v.efecto(&mut p.app, &opciones(), p.reloj);
        p.tecla(Simbolo::Arriba, NADA);
        p.tecla(Simbolo::Intro, NADA);
        assert!(p.efectos.contains(&Efecto::Salir));
        p.v.efecto(&mut p.app, &opciones(), p.reloj);
        p.tecla(Simbolo::Escape, NADA);
        assert!(p.v.menu.is_none());
        // Se cierra si se cambia de ventana.
        p.v.efecto(&mut p.app, &opciones(), p.reloj);
        p.llega([Suceso::Estado(Estado { activa: false, ..Prueba::ACTIVA })]);
        assert!(p.v.menu.is_none());
    }

    #[test]
    fn el_campo_tiene_su_propio_menu() {
        let mut p = Prueba::nueva();
        p.teclear("uno dos");
        let r = p.campo();
        p.boton(Boton::Derecho, true, r.x + 10, r.y + 10);
        p.boton(Boton::Derecho, false, r.x + 10, r.y + 10);
        assert!(p.v.menu.is_some() && p.app.campo_enfocado);
        // Sin nada elegido no se puede cortar ni copiar: la primera opción activa es pegar.
        p.tecla(Simbolo::Inicio, NADA);
        p.tecla(Simbolo::Intro, NADA);
        assert_eq!(p.e.borrow().pedidos, ["pegar"]);
        p.boton(Boton::Derecho, true, r.x + 10, r.y + 10);
        p.tecla(Simbolo::Fin, NADA);
        p.tecla(Simbolo::Intro, NADA);
        assert_eq!(p.v.edicion.elegido(), Some("uno dos"));
        p.boton(Boton::Derecho, true, r.x + 10, r.y + 10);
        p.tecla(Simbolo::Inicio, NADA);
        p.tecla(Simbolo::Intro, NADA);
        assert_eq!((p.escrito(), p.e.borrow().copiado.as_str()), ("", "uno dos"));
    }

    // ---- Barra de título propia --------------------------------------------------------------

    #[test]
    fn la_barra_propia_corre_la_escena_y_maneja_la_ventana() {
        let suelta = Estado { marco_propio: true, ..Prueba::ACTIVA };
        let mut p = Prueba::con(Prueba::preparada(), Medidas { al: 736, ..M }, suelta);
        assert_eq!(p.app.medidas, Some(M));
        assert_eq!(p.e.borrow().minimo, (ANCHO_MINIMO, ALTO_MINIMO + 36));
        assert!(p.e.borrow().pixeles.iter().all(|c| *c != SIN_PINTAR));
        // La escena empieza debajo de la barra.
        let ajustes = p.centro(Accion::Ajustes);
        p.clic((ajustes.0, ajustes.1 + 36));
        assert!(p.app.puede_volver());

        p.boton(Boton::Izquierdo, true, 300, 18);
        p.boton(Boton::Derecho, true, 300, 18);
        p.boton(Boton::Izquierdo, true, 0, 300);
        assert_eq!(p.e.borrow().pedidos, ["mover", "menu del marco", "estirar"]);
        assert_eq!(p.e.borrow().cursor, Cursor::Estirar(Borde { horizontal: -1, vertical: 0 }));
        p.e.borrow_mut().pedidos.clear();
        let apretar = |cuando| Suceso::Boton { boton: Boton::Izquierdo, abajo: true, cuando };
        p.llega([Suceso::Puntero(300, 18), apretar(90_000), apretar(90_200)]);
        assert_eq!(p.e.borrow().pedidos, ["mover", "maximizar"]);
        // Los botones responden al soltar, y solo si el puntero sigue encima.
        p.e.borrow_mut().pedidos.clear();
        p.clic((980 - 2 * 38 - 10, 18));
        p.clic((980 - 38 - 10, 18));
        assert_eq!(p.e.borrow().pedidos, ["minimizar", "maximizar"]);
        p.boton(Boton::Izquierdo, true, 965, 18);
        let suelta_afuera = Suceso::Boton { boton: Boton::Izquierdo, abajo: false, cuando: 99_000 };
        assert_eq!(p.llega([Suceso::Puntero(300, 300), suelta_afuera.clone()]), Vida::Sigue);
        p.boton(Boton::Izquierdo, true, 965, 18);
        assert_eq!(p.llega([suelta_afuera]), Vida::Cerrar);

        // Si el escritorio la pone, la escena ocupa todo.
        p.llega([Suceso::Estado(Prueba::ACTIVA)]);
        assert_eq!(p.app.medidas, Some(Medidas { al: 736, ..M }));
        assert_eq!(p.e.borrow().minimo, (ANCHO_MINIMO, ALTO_MINIMO));
    }

    #[test]
    fn el_titulo_llega_al_escritorio_y_a_la_barra_propia() {
        let suelta = Estado { marco_propio: true, ..Prueba::ACTIVA };
        let mut p = Prueba::con(Prueba::preparada(), Medidas { al: 736, ..M }, suelta);
        let antes = p.e.borrow().pixeles.clone();
        p.v.titulo("Canción – Autor");
        p.seguir();
        assert_eq!(p.e.borrow().titulo, "Canción – Autor");
        assert_eq!(p.e.borrow().sucias, [Rect::nuevo(0, 0, 980, 36)]);
        assert!(p.e.borrow().pixeles[..980 * 36] != antes[..980 * 36]);
        // El menú de la escena se dibuja en su lugar, debajo de la barra.
        p.boton(Boton::Derecho, true, 700, 336);
        p.v.efecto(&mut p.app, &opciones(), p.reloj);
        assert_eq!((p.v.menu.as_ref().unwrap().zona().x, p.v.menu.as_ref().unwrap().zona().y), (700, 300));
    }
}
