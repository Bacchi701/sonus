//! La ventana en X11, para los escritorios que todavía no usan Wayland, como el de Linux Mint.
//!
//! La barra de título siempre la pone el administrador de ventanas. No se guarda una copia de lo dibujado: cada
//! parte se pinta, se manda y se suelta.

use std::cell::Cell;
use std::io;
use std::os::fd::AsRawFd;

use kbvm::xkb::x11::KbvmX11Ext;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::cursor::Handle;
use x11rb::errors::ReplyOrIdError;
use x11rb::properties::{WmHints, WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::Event;
use x11rb::protocol::xkb::{self, ConnectionExt as _, DeviceSpec};
use x11rb::protocol::xproto::*;
use x11rb::resource_manager::{Database, new_from_default};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{NONE, atom_manager};

use super::cursores;
use super::sistema::{ID, reloj};
use super::superficie::{Borde, Boton, Cursor, Estado, Pedido, Pintor, Suceso, Superficie, TITULO, oido};
use super::teclado::{Modos, Teclado};
use crate::nucleo::ajustes::Marco;
use crate::nucleo::distribucion::{ALTO_INICIAL, ANCHO_INICIAL, Medidas};
use crate::nucleo::geometria::{Color, Rect};
use crate::nucleo::iconos;

/// Una pantalla muestra a lo más unos 120 cuadros por segundo: dibujar más seguido es gastar de más.
const CUADRO_MS: u64 = 8;
/// Píxeles que se mandan juntos. Una ventana corriente cabe entera, así que se ve de una vez.
const TROZO: i32 = 1 << 20;
const PEGADO_MAXIMO: u32 = 64 * 1024;
const PEGADO_MS: u64 = 2000;
/// El tamaño nuevo de una ventana maximizada puede llegar antes que la noticia de que lo está.
const DUDA_MS: u64 = 150;
const LADO_DEL_ICONO: i32 = 48;
/// Entre estos tamaños caben las pantallas de hoy.
const ESCALAS: std::ops::RangeInclusive<f32> = 1.0..=4.0;

atom_manager! {
    Atomos: PedidoDeAtomos {
        CLIPBOARD,
        PEGADO: b"SONUS_PEGADO",
        TARGETS,
        TEXT,
        TEXTO: b"text/plain",
        TEXTO_UTF8: b"text/plain;charset=utf-8",
        UTF8_STRING,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        _GTK_THEME_VARIANT,
        _KDE_NET_WM_COLOR_SCHEME,
        _NET_ACTIVE_WINDOW,
        _NET_STARTUP_ID,
        _NET_STARTUP_INFO,
        _NET_STARTUP_INFO_BEGIN,
        _NET_WM_ICON,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_PING,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_USER_TIME,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_NORMAL,
    }
}

pub struct X11 {
    c: RustConnection,
    a: Atomos,
    raiz: Window,
    ventana: Window,
    pincel: Gcontext,
    escala: f32,
    /// En píxeles.
    tamano: (i32, i32),
    mapeada: bool,
    minimizada: bool,
    tapada: bool,
    estado: Estado,
    /// Dónde está cuando no está maximizada, dónde estaba antes de su último cambio, y cuándo fue.
    suelta: Rect,
    anterior: Rect,
    cambio: u64,
    /// Llegó un cambio de lugar o de tamaño.
    movida: bool,
    /// Dónde pidió abrirse, si pidió un lugar.
    lugar_pedido: Option<(i32, i32)>,
    sucesos: Vec<Suceso>,
    /// Pueden haber llegado sucesos mientras se esperaba una respuesta.
    revisar: Cell<bool>,

    /// Desde cuándo está en pantalla el último cuadro.
    cuadro: u64,
    dispositivo: Option<DeviceSpec>,
    teclado: Option<Teclado>,
    /// La última tecla que sigue abajo.
    abajo: Option<u8>,
    botones: u32,
    /// El puntero está encima, hasta donde sabe la ventana.
    dentro: bool,
    salio: bool,
    /// Hora del servidor de lo último que hizo la persona.
    hora: Timestamp,

    cursores: Vec<(Cursor, u32)>,
    tema: Option<Handle>,
    copiado: Option<String>,
    /// Hasta cuándo se espera lo que otro programa copió.
    pegado: Option<u64>,
}

impl X11 {
    /// `None` si no hay un escritorio de X11.
    pub fn abrir(pedido: &Pedido) -> Option<Self> {
        let (c, pantalla) = RustConnection::connect(None).ok()?;
        Self::con(c, pantalla, pedido)
    }

    fn con(c: RustConnection, pantalla: usize, pedido: &Pedido) -> Option<Self> {
        Self::crear(c, pantalla, pedido).ok().flatten()
    }

    fn crear(c: RustConnection, cual: usize, pedido: &Pedido) -> Result<Option<Self>, ReplyOrIdError> {
        let pantalla = c.setup().roots[cual].clone();
        let Some(visual) = visual_comun(c.setup(), &pantalla) else { return Ok(None) };
        let raiz = pantalla.root;
        let a = Atomos::new(&c)?.reply()?;
        let recursos = new_from_default(&c)?;
        let escala = escala_de(&recursos).unwrap_or(1.0);

        let marco = pedido.marco.unwrap_or(Marco {
            x: i32::MAX,
            y: i32::MAX,
            an: ANCHO_INICIAL,
            al: ALTO_INICIAL,
            maximizada: false,
        });
        let pixeles = |puntos: i32, tope: u16| ((puntos as f32 * escala).round() as i32).min(tope as i32);
        let an = pixeles(marco.an.max(pedido.minimo.0), pantalla.width_in_pixels);
        let al = pixeles(marco.al.max(pedido.minimo.1), pantalla.height_in_pixels);
        // Pudo quedar en una pantalla que ya no está. La barra de título tiene que quedar al alcance.
        let (tope_x, tope_y) = (pantalla.width_in_pixels as i32, pantalla.height_in_pixels as i32);
        let a_la_vista = (100 - an..tope_x - 100).contains(&marco.x) && (0..tope_y - 100).contains(&marco.y);
        let (x, y) = if a_la_vista {
            (marco.x, marco.y)
        } else {
            (((tope_x - an) / 2).max(0), ((tope_y - al) / 2).max(0))
        };

        let colores = c.generate_id()?;
        c.create_colormap(ColormapAlloc::NONE, colores, raiz, visual)?;
        let ventana = c.generate_id()?;
        let aspecto = CreateWindowAux::new()
            .colormap(colores)
            .border_pixel(0)
            // Al estirarla queda lo que había hasta que llega el dibujo nuevo.
            .bit_gravity(Gravity::NORTH_WEST)
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::STRUCTURE_NOTIFY
                    | EventMask::PROPERTY_CHANGE
                    | EventMask::VISIBILITY_CHANGE
                    | EventMask::FOCUS_CHANGE
                    | EventMask::KEY_PRESS
                    | EventMask::KEY_RELEASE
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::POINTER_MOTION
                    | EventMask::ENTER_WINDOW
                    | EventMask::LEAVE_WINDOW,
            );
        c.create_window(
            PROFUNDIDAD,
            ventana,
            raiz,
            x as i16,
            y as i16,
            an as u16,
            al as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &aspecto,
        )?;
        let pincel = c.generate_id()?;
        c.create_gc(pincel, ventana, &CreateGCAux::new().graphics_exposures(0))?;
        // Ahí avisa el escritorio si cambia la escala.
        let oir_raiz = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        c.change_window_attributes(raiz, &oir_raiz)?;

        let tema = Handle::new(&c, cual, &recursos)?.reply().ok();
        let mut x11 = Self {
            a,
            raiz,
            ventana,
            pincel,
            escala,
            tamano: (an, al),
            mapeada: false,
            minimizada: false,
            tapada: false,
            estado: Estado::default(),
            suelta: Rect::nuevo(x, y, an, al),
            anterior: Rect::nuevo(x, y, an, al),
            cambio: 0,
            movida: false,
            lugar_pedido: a_la_vista.then_some((x, y)),
            sucesos: Vec::new(),
            revisar: Cell::new(false),
            cuadro: 0,
            dispositivo: None,
            teclado: None,
            abajo: None,
            botones: 0,
            dentro: false,
            salio: false,
            hora: 0,
            cursores: Vec::new(),
            tema,
            copiado: None,
            pegado: None,
            c,
        };
        x11.presentarse(pedido)?;
        x11.oir_teclado();
        x11.c.map_window(ventana)?;
        if let Some(p) = pedido.permiso {
            x11.terminar_arranque(p);
        }
        x11.enviar();
        Ok(Some(x11))
    }

    /// Le cuenta al administrador de ventanas quién es y cómo quiere abrirse.
    fn presentarse(&self, pedido: &Pedido) -> Result<(), ReplyOrIdError> {
        let Self { c, a, ventana, .. } = self;
        self.poner_texto(AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), &format!("{ID}\0{ID}\0"));
        self.poner_titulo(TITULO);
        self.poner_numeros(a.WM_PROTOCOLS, AtomEnum::ATOM, &[a.WM_DELETE_WINDOW, a._NET_WM_PING]);
        self.poner_numeros(a._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, &[a._NET_WM_WINDOW_TYPE_NORMAL]);
        self.poner_numeros(a._NET_WM_PID, AtomEnum::CARDINAL, &[std::process::id()]);
        let equipo = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
        self.poner_texto(AtomEnum::WM_CLIENT_MACHINE.into(), AtomEnum::STRING.into(), equipo.trim_end());
        let lado = LADO_DEL_ICONO as u32;
        let icono: Vec<u32> = [lado, lado].into_iter().chain(iconos::placa(LADO_DEL_ICONO)).collect();
        self.poner_numeros(a._NET_WM_ICON, AtomEnum::CARDINAL, &icono);
        WmHints { input: Some(true), ..WmHints::new() }.set(c, *ventana)?;
        self.pistas(pedido.minimo.0, pedido.minimo.1)?;
        if pedido.marco.is_some_and(|m| m.maximizada) {
            let estados = [a._NET_WM_STATE_MAXIMIZED_HORZ, a._NET_WM_STATE_MAXIMIZED_VERT];
            self.poner_numeros(a._NET_WM_STATE, AtomEnum::ATOM, &estados);
        }
        if let Some(p) = pedido.permiso {
            self.poner_texto(a._NET_STARTUP_ID, a.UTF8_STRING, p);
            if let Some(hora) = hora_de(p) {
                self.poner_numeros(a._NET_WM_USER_TIME, AtomEnum::CARDINAL, &[hora]);
            }
        }
        Ok(())
    }

    /// El tamaño mínimo, en puntos, y el lugar donde abrirse.
    fn pistas(&self, an: i32, al: i32) -> Result<(), ReplyOrIdError> {
        let pixeles = |puntos: i32| (puntos as f32 * self.escala).round() as i32;
        let pistas = WmSizeHints {
            min_size: Some((pixeles(an), pixeles(al))),
            position: self.lugar_pedido.map(|(x, y)| (WmSizeHintsSpecification::UserSpecified, x, y)),
            // El lugar es el de la ventana, sin contar el marco.
            win_gravity: Some(Gravity::STATIC),
            ..WmSizeHints::new()
        };
        pistas.set_normal_hints(&self.c, self.ventana)?;
        Ok(())
    }

    // Un error al mandar significa que se cortó la conexión, y eso se descubre al leer.

    fn poner_texto(&self, propiedad: Atom, tipo: Atom, texto: &str) {
        let _ = self.c.change_property8(PropMode::REPLACE, self.ventana, propiedad, tipo, texto.as_bytes());
    }

    fn poner_numeros(&self, propiedad: Atom, tipo: AtomEnum, valores: &[u32]) {
        let _ = self.c.change_property32(PropMode::REPLACE, self.ventana, propiedad, tipo, valores);
    }

    fn poner_titulo(&self, texto: &str) {
        self.poner_texto(self.a._NET_WM_NAME, self.a.UTF8_STRING, texto);
        self.poner_texto(AtomEnum::WM_NAME.into(), self.a.UTF8_STRING, texto);
    }

    fn leer(&self, ventana: Window, propiedad: Atom, largo: u32) -> Option<GetPropertyReply> {
        self.revisar.set(true);
        self.c.get_property(false, ventana, propiedad, AtomEnum::ANY, 0, largo).ok()?.reply().ok()
    }

    /// Le habla al administrador de ventanas.
    fn pedir(&self, ventana: Window, tipo: Atom, datos: [u32; 5]) {
        let mascara = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
        let mensaje = ClientMessageEvent::new(32, ventana, tipo, datos);
        let _ = self.c.send_event(false, self.raiz, mascara, mensaje);
    }

    /// Le cuenta al escritorio que ya abrió, para que deje de mostrar el cursor de espera.
    fn terminar_arranque(&self, permiso: &str) {
        let texto = format!("remove: ID={permiso}\0");
        for (i, parte) in texto.as_bytes().chunks(20).enumerate() {
            let tipo = if i == 0 { self.a._NET_STARTUP_INFO_BEGIN } else { self.a._NET_STARTUP_INFO };
            let mut datos = [0; 20];
            datos[..parte.len()].copy_from_slice(parte);
            let mensaje = ClientMessageEvent::new(8, self.ventana, tipo, datos);
            let _ = self.c.send_event(false, self.raiz, EventMask::PROPERTY_CHANGE, mensaje);
        }
    }
}

const PROFUNDIDAD: u8 = 24;

/// La forma de guardar los colores que usa la app, que ofrecen todas las pantallas de hoy.
fn visual_comun(setup: &Setup, pantalla: &Screen) -> Option<Visualid> {
    let formato = setup.pixmap_formats.iter().find(|f| f.depth == PROFUNDIDAD)?;
    let sirve = formato.bits_per_pixel == 32 && setup.image_byte_order == ImageOrder::LSB_FIRST;
    let visuales = pantalla.allowed_depths.iter().filter(|p| p.depth == PROFUNDIDAD).flat_map(|p| &p.visuals);
    let mut buenos = visuales.filter(|v| {
        v.class == VisualClass::TRUE_COLOR
            && (v.red_mask, v.green_mask, v.blue_mask) == (0xFF0000, 0xFF00, 0xFF)
    });
    let primero = buenos.clone().next().filter(|_| sirve)?;
    Some(buenos.find(|v| v.visual_id == pantalla.root_visual).unwrap_or(primero).visual_id)
}

fn escala_de(recursos: &Database) -> Option<f32> {
    let puntos: f32 = recursos.get_value("Xft.dpi", "").ok()??;
    puntos.is_finite().then(|| (puntos / 96.0).clamp(*ESCALAS.start(), *ESCALAS.end()))
}

/// La hora que viene al final de un permiso.
fn hora_de(permiso: &str) -> Option<Timestamp> {
    permiso.rsplit_once("_TIME")?.1.parse().ok()
}

impl Superficie for X11 {
    fn medidas(&self) -> Medidas {
        Medidas { an: self.tamano.0, al: self.tamano.1, escala: self.escala }
    }

    fn estado(&self) -> Estado {
        self.estado
    }

    fn oidos(&self) -> Vec<libc::pollfd> {
        vec![oido(self.c.stream().as_raw_fd(), false)]
    }

    fn plazo(&self) -> Option<u64> {
        if self.revisar.get() || !self.sucesos.is_empty() {
            return Some(0);
        }
        let cuadro = Some(self.cuadro + CUADRO_MS).filter(|c| *c > reloj().mono);
        [cuadro, self.pegado].into_iter().flatten().min()
    }

    fn atender(&mut self, sucesos: &mut Vec<Suceso>) -> io::Result<()> {
        let vivo = loop {
            match self.c.poll_for_event() {
                Ok(Some(e)) => self.suceso(e),
                Ok(None) if self.movida => {
                    self.movida = false;
                    self.ubicar();
                }
                Ok(None) => break Ok(()),
                Err(e) => break Err(io::Error::other(e)),
            }
        };
        self.revisar.set(false);
        self.pegado = self.pegado.filter(|hasta| reloj().mono < *hasta);
        sucesos.append(&mut self.sucesos);
        vivo
    }

    fn enviar(&mut self) {
        let _ = self.c.flush();
    }

    fn lista(&self) -> bool {
        self.mapeada && reloj().mono >= self.cuadro + CUADRO_MS
    }

    fn presentar(&mut self, sucias: &[Rect], pintar: &mut Pintor) {
        let todo = Rect::nuevo(0, 0, self.tamano.0, self.tamano.1);
        // En cada pedido va una cabecera antes de los píxeles.
        let caben = ((self.c.maximum_request_bytes() - 64) / size_of::<Color>()) as i32;
        for r in sucias.iter().map(|r| r.cruce(&todo)).filter(|r| !r.vacio()) {
            let filas = (caben.min(TROZO) / r.an).max(1);
            for y in (r.y..r.abajo()).step_by(filas as usize) {
                let zona = Rect { y, al: filas.min(r.abajo() - y), ..r };
                let mut pixeles = vec![0; (zona.an * zona.al) as usize];
                pintar(&mut pixeles, zona, &[zona]);
                self.mandar(zona, &pixeles);
            }
        }
        self.cuadro = reloj().mono;
    }

    fn titulo(&mut self, texto: &str) {
        self.poner_titulo(texto);
    }

    fn minimo(&mut self, an: i32, al: i32) {
        let _ = self.pistas(an, al);
    }

    fn cursor(&mut self, cursor: Cursor) {
        let id = self.cursores.iter().find(|(c, _)| *c == cursor).map(|(_, id)| *id);
        let Some(id) = id.or_else(|| self.cargar_cursor(cursor)) else { return };
        let _ = self.c.change_window_attributes(self.ventana, &ChangeWindowAttributesAux::new().cursor(id));
    }

    fn vestir(&mut self, oscura: bool, paleta: Option<&str>) {
        let variante = if oscura { "dark" } else { "light" };
        self.poner_texto(self.a._GTK_THEME_VARIANT, self.a.UTF8_STRING, variante);
        if let Some(ruta) = paleta {
            self.poner_texto(self.a._KDE_NET_WM_COLOR_SCHEME, AtomEnum::STRING.into(), ruta);
        }
    }

    fn traer(&mut self, permiso: Option<&str>) {
        // Sin una hora que lo pruebe, hay que decir que fue la persona quien lo pidió.
        let (quien, hora) = permiso.and_then(hora_de).map_or((2, self.hora), |h| (1, h));
        let _ = self.c.map_window(self.ventana);
        self.pedir(self.ventana, self.a._NET_ACTIVE_WINDOW, [quien, hora, 0, 0, 0]);
        if let Some(p) = permiso {
            self.terminar_arranque(p);
        }
    }

    fn permiso(&mut self) -> Option<String> {
        Some(format!("{ID}-{}_TIME{}", std::process::id(), self.hora))
    }

    fn copiar(&mut self, texto: &str) {
        self.copiado = Some(texto.into());
        let _ = self.c.set_selection_owner(self.ventana, self.a.CLIPBOARD, self.hora);
    }

    fn pegar(&mut self) {
        match &self.copiado {
            Some(texto) => self.sucesos.push(Suceso::Pegado(texto.clone())),
            None => self.pedir_pegado(self.a.UTF8_STRING),
        }
    }

    // De todo esto se encarga la barra de título, que nunca es de la app.
    fn mover(&mut self) {}
    fn estirar(&mut self, _: Borde) {}
    fn maximizar(&mut self, _: bool) {}
    fn minimizar(&mut self) {}
    fn menu_del_marco(&mut self, _: i32, _: i32) {}

    fn lugar(&self) -> Marco {
        let puntos = |v: i32| (v as f32 / self.escala).round() as i32;
        let r = self.suelta;
        Marco { x: r.x, y: r.y, an: puntos(r.an), al: puntos(r.al), maximizada: self.estado.maximizada }
    }
}

impl X11 {
    fn mandar(&self, zona: Rect, pixeles: &[Color]) {
        // El orden de los bytes se comprobó al abrir.
        let bytes = unsafe { std::slice::from_raw_parts(pixeles.as_ptr().cast(), size_of_val(pixeles)) };
        let _ = self.c.put_image(
            ImageFormat::Z_PIXMAP,
            self.ventana,
            self.pincel,
            zona.an as u16,
            zona.al as u16,
            zona.x as i16,
            zona.y as i16,
            0,
            PROFUNDIDAD,
            bytes,
        );
    }

    fn cargar_cursor(&mut self, cursor: Cursor) -> Option<u32> {
        let (nombres, figura) = cursores::nombres(cursor);
        let del_tema = |tema: &Handle| {
            nombres.iter().filter_map(|n| tema.load_cursor(&self.c, n).ok()).find(|id| *id != NONE)
        };
        let id = self.tema.as_ref().and_then(del_tema).or_else(|| self.cursor_basico(figura))?;
        self.revisar.set(true);
        self.cursores.push((cursor, id));
        Some(id)
    }

    fn cursor_basico(&self, figura: u16) -> Option<u32> {
        let (letra, id) = (self.c.generate_id().ok()?, self.c.generate_id().ok()?);
        self.c.open_font(letra, b"cursor").ok()?;
        let blanco = u16::MAX;
        self.c
            .create_glyph_cursor(id, letra, letra, figura, figura + 1, 0, 0, 0, blanco, blanco, blanco)
            .ok()?;
        self.c.close_font(letra).ok()?;
        Some(id)
    }

    // ---- Lo que llega ------------------------------------------------------------------------

    fn suceso(&mut self, suceso: Event) {
        match suceso {
            Event::Expose(e) => {
                let r = Rect::nuevo(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                self.sucesos.push(Suceso::Repintar(r));
            }
            Event::MapNotify(_) => {
                self.mapeada = true;
                self.contar();
            }
            Event::UnmapNotify(_) => {
                self.mapeada = false;
                self.contar();
            }
            Event::VisibilityNotify(e) => {
                self.tapada = e.state == Visibility::FULLY_OBSCURED;
                self.contar();
            }
            Event::ConfigureNotify(e) => {
                self.movida = true;
                let tamano = (e.width as i32, e.height as i32);
                if std::mem::replace(&mut self.tamano, tamano) != tamano {
                    self.contar_tamano();
                }
            }
            Event::ReparentNotify(_) => self.movida = true,
            Event::PropertyNotify(e) => self.cambio_una_propiedad(e),
            Event::ClientMessage(e) if e.type_ == self.a.WM_PROTOCOLS && e.format == 32 => {
                let datos = e.data.as_data32();
                if datos[0] == self.a.WM_DELETE_WINDOW {
                    self.sucesos.push(Suceso::Cerrar);
                } else if datos[0] == self.a._NET_WM_PING {
                    self.pedir(self.raiz, self.a.WM_PROTOCOLS, datos);
                }
            }
            Event::FocusIn(e) => self.cambiar_foco(e, true),
            Event::FocusOut(e) => self.cambiar_foco(e, false),
            Event::MotionNotify(e) => self.mover_puntero(e.event_x, e.event_y),
            Event::EnterNotify(e) => {
                self.salio = false;
                self.mover_puntero(e.event_x, e.event_y);
            }
            Event::LeaveNotify(_) => {
                self.salio = true;
                self.contar_salida();
            }
            Event::ButtonPress(e) => self.apretar(e),
            Event::ButtonRelease(e) => self.soltar(e),
            Event::KeyPress(e) => self.teclear(e),
            Event::KeyRelease(e) => self.abajo = self.abajo.filter(|t| *t != e.detail),
            Event::MappingNotify(e) if e.request != Mapping::POINTER => self.leer_teclado(),
            Event::XkbNewKeyboardNotify(_) | Event::XkbMapNotify(_) => self.leer_teclado(),
            Event::SelectionRequest(e) => self.entregar(e),
            Event::SelectionNotify(e) => self.recibir(e),
            Event::SelectionClear(_) => self.copiado = None,
            _ => {}
        }
    }

    fn contar(&mut self) {
        let oculta = !self.mapeada || self.minimizada || self.tapada;
        let ahora = Estado { oculta, ..self.estado };
        self.cambiar_estado(ahora);
    }

    fn cambiar_estado(&mut self, ahora: Estado) {
        if std::mem::replace(&mut self.estado, ahora) != ahora {
            self.sucesos.push(Suceso::Estado(ahora));
        }
    }

    fn contar_tamano(&mut self) {
        // De varios seguidos vale el último.
        let nuevo = Suceso::Tamano(self.medidas());
        match self.sucesos.last_mut() {
            Some(ultimo @ Suceso::Tamano(_)) => *ultimo = nuevo,
            _ => self.sucesos.push(nuevo),
        }
    }

    /// Averigua dónde quedó.
    fn ubicar(&mut self) {
        let pedido = self.c.translate_coordinates(self.ventana, self.raiz, 0, 0);
        let Some(en) = pedido.ok().and_then(|p| p.reply().ok()) else { return };
        let ahora = Rect::nuevo(en.dst_x as i32, en.dst_y as i32, self.tamano.0, self.tamano.1);
        if !self.estado.maximizada && ahora != self.suelta {
            self.anterior = std::mem::replace(&mut self.suelta, ahora);
            self.cambio = reloj().mono;
        }
    }

    fn cambio_una_propiedad(&mut self, e: PropertyNotifyEvent) {
        if e.window == self.raiz {
            if e.atom == u32::from(AtomEnum::RESOURCE_MANAGER)
                && let Ok(recursos) = new_from_default(&self.c)
                && let Some(escala) = escala_de(&recursos)
                && std::mem::replace(&mut self.escala, escala) != escala
            {
                self.contar_tamano();
            }
            return;
        }
        if e.atom != self.a._NET_WM_STATE {
            return;
        }
        let estados: Vec<Atom> = self
            .leer(self.ventana, self.a._NET_WM_STATE, 64)
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default();
        let a = &self.a;
        let tiene = |cual| estados.contains(&cual);
        let maximizada = tiene(a._NET_WM_STATE_FULLSCREEN)
            || tiene(a._NET_WM_STATE_MAXIMIZED_HORZ) && tiene(a._NET_WM_STATE_MAXIMIZED_VERT);
        self.minimizada = tiene(a._NET_WM_STATE_HIDDEN);
        if maximizada && !self.estado.maximizada && reloj().mono < self.cambio + DUDA_MS {
            self.suelta = self.anterior;
        }
        let oculta = !self.mapeada || self.minimizada || self.tapada;
        self.cambiar_estado(Estado { maximizada, oculta, ..self.estado });
    }

    fn cambiar_foco(&mut self, e: FocusInEvent, activa: bool) {
        // Un atajo del escritorio toma el teclado por un momento, y el puntero encima no es trabajar en ella.
        let de_paso = matches!(e.mode, NotifyMode::GRAB | NotifyMode::UNGRAB)
            || matches!(e.detail, NotifyDetail::POINTER | NotifyDetail::POINTER_ROOT | NotifyDetail::NONE);
        if de_paso {
            return;
        }
        if !activa {
            self.abajo = None;
            if let Some(t) = &mut self.teclado {
                t.olvidar();
            }
        }
        self.cambiar_estado(Estado { activa, ..self.estado });
    }

    // ---- Ratón -------------------------------------------------------------------------------

    fn mover_puntero(&mut self, x: i16, y: i16) {
        self.dentro = true;
        let lugar = Suceso::Puntero(x as i32, y as i32);
        match self.sucesos.last_mut() {
            Some(ultimo @ Suceso::Puntero(..)) => *ultimo = lugar,
            _ => self.sucesos.push(lugar),
        }
    }

    /// Mientras hay un botón abajo, lo tomado sigue al puntero aunque salga de la ventana.
    fn contar_salida(&mut self) {
        if self.salio && self.botones == 0 && std::mem::take(&mut self.dentro) {
            self.sucesos.push(Suceso::Salio);
        }
    }

    fn apretar(&mut self, e: ButtonPressEvent) {
        self.hora = e.time;
        match e.detail {
            4 | 5 => {
                let paso = if e.detail == 4 { 1.0 } else { -1.0 };
                self.sucesos.push(Suceso::Rueda(paso, modos_de(e.state)));
            }
            _ => {
                self.botones |= 1 << e.detail.min(31);
                if let Some(boton) = boton_de(e.detail) {
                    self.sucesos.push(Suceso::Boton { boton, abajo: true, cuando: e.time });
                }
            }
        }
    }

    fn soltar(&mut self, e: ButtonReleaseEvent) {
        self.botones &= !(1 << e.detail.min(31));
        if let Some(boton) = boton_de(e.detail) {
            self.sucesos.push(Suceso::Boton { boton, abajo: false, cuando: e.time });
        }
        self.contar_salida();
    }

    // ---- Teclado -----------------------------------------------------------------------------

    fn oir_teclado(&mut self) {
        let listo = self.c.setup_xkb_extension().is_ok();
        self.dispositivo = listo.then(|| self.c.get_xkb_core_device_id().ok()).flatten();
        let Some(dispositivo) = self.dispositivo else { return };
        let cuales = xkb::EventType::NEW_KEYBOARD_NOTIFY | xkb::EventType::MAP_NOTIFY;
        let partes = xkb::MapPart::KEY_TYPES
            | xkb::MapPart::KEY_SYMS
            | xkb::MapPart::MODIFIER_MAP
            | xkb::MapPart::VIRTUAL_MODS
            | xkb::MapPart::VIRTUAL_MOD_MAP;
        let nada = xkb::EventType::from(0u16);
        let aparte = xkb::SelectEventsAux::new();
        let _ = self.c.xkb_select_events(dispositivo, nada, cuales, partes, partes, &aparte);
        // Así una tecla que se repite no parece que se suelta cada vez.
        let sin_soltar = xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT;
        let ninguno = xkb::BoolCtrl::from(0u32);
        let _ = self.c.xkb_per_client_flags(dispositivo, sin_soltar, sin_soltar, ninguno, ninguno, ninguno);
        self.leer_teclado();
    }

    fn leer_teclado(&mut self) {
        self.revisar.set(true);
        let mapa = self.dispositivo.and_then(|d| self.c.get_xkb_keymap(d).ok());
        if let Some(mapa) = mapa {
            self.teclado = Some(Teclado::nuevo(&mapa));
        }
    }

    fn teclear(&mut self, e: KeyPressEvent) {
        self.hora = e.time;
        let repetida = self.abajo.replace(e.detail) == Some(e.detail);
        let Some(teclado) = &mut self.teclado else { return };
        // El suceso trae las teclas de modo pulsadas y, más arriba, la distribución activa.
        let estado = u32::from(u16::from(e.state));
        teclado.modos(estado & 0xFF, 0, 0, estado >> 13 & 3);
        let codigo = u32::from(e.detail).saturating_sub(8);
        self.sucesos.push(Suceso::Tecla(teclado.pulsar(codigo, repetida)));
    }

    // ---- Portapapeles ------------------------------------------------------------------------

    /// Otro programa quiere lo que se copió aquí.
    fn entregar(&mut self, e: SelectionRequestEvent) {
        let a = &self.a;
        // Los programas antiguos no dicen dónde lo quieren.
        let donde = if e.property == NONE { e.target } else { e.property };
        let texto = self.copiado.as_deref().unwrap_or_default();
        let en_utf8 = [a.UTF8_STRING, a.TEXTO_UTF8, a.TEXTO, a.TEXT];
        let latin: Atom = AtomEnum::STRING.into();
        let en_texto = |tipo: Atom, datos: &[u8]| {
            self.c.change_property8(PropMode::REPLACE, e.requestor, donde, tipo, datos).is_ok()
        };
        let hecho = if self.copiado.is_none() {
            false
        } else if e.target == a.TARGETS {
            let tipos: Vec<Atom> = [a.TARGETS].into_iter().chain(en_utf8).chain([latin]).collect();
            self.c.change_property32(PropMode::REPLACE, e.requestor, donde, AtomEnum::ATOM, &tipos).is_ok()
        } else if en_utf8.contains(&e.target) {
            en_texto(if e.target == a.TEXT { a.UTF8_STRING } else { e.target }, texto.as_bytes())
        } else if e.target == latin {
            let datos: Vec<u8> = texto.chars().map(|c| u8::try_from(c).unwrap_or(b'?')).collect();
            en_texto(latin, &datos)
        } else {
            false
        };
        let aviso = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: e.time,
            requestor: e.requestor,
            selection: e.selection,
            target: e.target,
            property: if hecho { donde } else { NONE },
        };
        let _ = self.c.send_event(false, e.requestor, EventMask::NO_EVENT, aviso);
    }

    fn pedir_pegado(&mut self, tipo: Atom) {
        let a = &self.a;
        let _ = self.c.convert_selection(self.ventana, a.CLIPBOARD, tipo, a.PEGADO, self.hora);
        self.pegado = Some(reloj().mono + PEGADO_MS);
    }

    fn recibir(&mut self, e: SelectionNotifyEvent) {
        if self.pegado.take().is_none() {
            return;
        }
        let latin: Atom = AtomEnum::STRING.into();
        if e.property == NONE {
            if e.target == self.a.UTF8_STRING {
                self.pedir_pegado(latin);
            }
            return;
        }
        let Some(r) = self.leer(self.ventana, self.a.PEGADO, PEGADO_MAXIMO / 4) else { return };
        let _ = self.c.delete_property(self.ventana, self.a.PEGADO);
        let texto = if r.type_ == latin {
            r.value.iter().map(|b| char::from(*b)).collect()
        } else if r.type_ == self.a.UTF8_STRING {
            String::from_utf8_lossy(&r.value).into_owned()
        } else {
            // Lo muy grande se entrega de a poco, y aquí nadie pega algo así.
            return;
        };
        self.sucesos.push(Suceso::Pegado(texto.trim_end_matches('\0').into()));
    }
}

fn boton_de(numero: u8) -> Option<Boton> {
    Some(match numero {
        1 => Boton::Izquierdo,
        2 => Boton::Medio,
        3 => Boton::Derecho,
        8 => Boton::Atras,
        _ => return None,
    })
}

fn modos_de(estado: KeyButMask) -> Modos {
    let hay = |m: KeyButMask| u16::from(estado) & u16::from(m) != 0;
    Modos {
        ctrl: hay(KeyButMask::CONTROL),
        alt: hay(KeyButMask::MOD1),
        mayus: hay(KeyButMask::SHIFT),
        logo: hay(KeyButMask::MOD4),
    }
}

#[cfg(test)]
#[path = "x11_pruebas.rs"]
mod pruebas;
