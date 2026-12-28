//! La ventana en Wayland, que es lo que usa Plasma. Habla el protocolo directamente: GTK o Qt ocuparían más que
//! toda la app.
//!
//! La conexión dura lo mismo que la ventana, así que al cerrarla no queda nada de esto en la memoria.

use std::fs::File;
use std::io::{self, ErrorKind, PipeReader, Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::FileExt;

use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::WlDataDeviceManager;
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::{self, XdgActivationTokenV1};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{
    self, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};
use wayland_protocols_plasma::server_decoration_palette::client::org_kde_kwin_server_decoration_palette::OrgKdeKwinServerDecorationPalette;
use wayland_protocols_plasma::server_decoration_palette::client::org_kde_kwin_server_decoration_palette_manager::OrgKdeKwinServerDecorationPaletteManager;

use super::cursores;
use super::marco;
use super::sistema::{ID, reloj};
use super::superficie::{
    Borde, Boton, Cursor, Estado, PUNTOS_POR_PASO, Pedido, Pintor, Suceso, Superficie, TITULO, juntar, oido,
};
use super::teclado::Teclado;
use crate::nucleo::ajustes::Marco;
use crate::nucleo::distribucion::{ALTO_INICIAL, ALTO_MINIMO, ANCHO_INICIAL, ANCHO_MINIMO, Medidas};
use crate::nucleo::geometria::{Color, Rect};

/// Lo que se espera por la primera respuesta del escritorio, y por un permiso.
const PACIENCIA_MS: u64 = 5000;
const PACIENCIA_PERMISO_MS: u64 = 200;
/// Si en este tiempo el escritorio no pide otro cuadro, es que nadie está mirando la ventana.
const SIN_CUADROS_MS: u64 = 1000;
/// Lienzos que se turnan. El tercero solo hace falta si el escritorio tarda en devolverlos.
const LIENZOS: usize = 3;
/// Lo más que se acepta pegar, y cuánto se espera a que llegue.
const PEGADO_MAXIMO: usize = 64 * 1024;
const PEGADO_MS: u64 = 2000;
/// El protocolo no admite textos de más de 4 KB. Un título tampoco los necesita.
const TITULO_MAXIMO: usize = 400;
/// Tipos de texto que se entienden, del mejor al peor.
const TEXTOS: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];

/// Una pantalla sin aumentar, en las unidades del protocolo.
const SIN_AUMENTO: u32 = 120;

pub struct Wayland {
    conexion: Connection,
    cola: EventQueue<Nucleo>,
    n: Nucleo,
    /// El escritorio no alcanzó a recibir todo.
    atascada: bool,
}

/// Lo que el escritorio propone para la ventana, mientras no lo confirma.
#[derive(Debug, Clone, Copy, Default)]
struct Propuesta {
    /// En puntos. Con cero elige la ventana.
    an: i32,
    al: i32,
    /// Lugar que hay en la pantalla, si lo dijo.
    tope: (i32, i32),
    activa: bool,
    maximizada: bool,
    /// Pegada a un lado de la pantalla.
    pegada: bool,
    suspendida: bool,
    marco_propio: bool,
}

/// Una copia de la ventana en memoria que comparten la app y el escritorio.
struct Lienzo {
    memoria: Compartida,
    buffer: WlBuffer,
    numero: u32,
    an: i32,
    al: i32,
    /// La tiene el escritorio.
    prestado: bool,
    /// Lo que cambió mientras se mostraba otra.
    falta: Vec<Rect>,
}

impl Drop for Lienzo {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

/// Un cursor del tema de la persona, para los escritorios que no lo ponen ellos mismos.
struct CursorPropio {
    cual: (Cursor, u32),
    buffer: WlBuffer,
    /// Tamaño y punta de la flecha, en puntos.
    tamano: (i32, i32),
    punta: (i32, i32),
}

/// Otro programa está entregando lo que copió.
struct Recibo {
    tubo: PipeReader,
    datos: Vec<u8>,
    hasta: u64,
}

struct Nucleo {
    compositor: WlCompositor,
    shm: WlShm,
    formas: Option<WpCursorShapeManagerV1>,
    vistas: Option<WpViewporter>,
    activacion: Option<XdgActivationV1>,
    portapapeles: Option<WlDataDeviceManager>,

    superficie: WlSurface,
    cima: XdgToplevel,
    /// Por donde Plasma recibe los colores de la barra de título.
    colores: Option<OrgKdeKwinServerDecorationPalette>,
    vista: Option<WpViewport>,
    /// El escritorio dice la escala con decimales, así que la entera no se mira.
    con_fraccion: bool,

    propuesta: Propuesta,
    configurada: bool,
    /// Se aceptó algo que el escritorio aplica recién con la próxima confirmación.
    por_confirmar: bool,
    puntos: (i32, i32),
    /// Tamaño de la escena cuando no está maximizada, en puntos.
    flotante: (i32, i32),
    aumento: u32,
    estado: Estado,
    /// Lo último que se le contó a la ventana.
    dicho: (Estado, Medidas),
    sucesos: Vec<Suceso>,

    lienzos: Vec<Lienzo>,
    numero: u32,
    /// Tamaño de lo último que se mostró.
    mostrado: (i32, i32),
    /// Desde cuándo espera el visto bueno para dibujar otro cuadro.
    cuadro: Option<u64>,
    sin_cuadros: bool,

    asiento: Option<WlSeat>,
    puntero: Option<WlPointer>,
    forma: Option<WpCursorShapeDeviceV1>,
    /// Número con que el puntero entró a la ventana. Sin él, está afuera.
    entrada: Option<u32>,
    cursor: Cursor,
    dibujo_cursor: Option<(WlSurface, Option<WpViewport>)>,
    cursores: Vec<CursorPropio>,
    giro: Giro,
    /// Números del último clic y de lo último que hizo la persona: prueban que un pedido viene de ella.
    clic: u32,
    gesto: u32,

    teclas: Option<WlKeyboard>,
    teclado: Option<Teclado>,
    repeticion: Repeticion,

    dispositivo: Option<WlDataDevice>,
    oferta: Option<(WlDataOffer, Vec<String>)>,
    seleccion: Option<(WlDataOffer, Vec<String>)>,
    fuente: Option<WlDataSource>,
    copiado: String,
    recibo: Option<Recibo>,
    permiso: Option<String>,
}

impl Wayland {
    /// `None` si no hay un escritorio de Wayland o le falta algo sin lo que no se puede.
    pub fn abrir(pedido: &Pedido) -> Option<Self> {
        Self::con(Connection::connect_to_env().ok()?, pedido)
    }

    fn con(conexion: Connection, pedido: &Pedido) -> Option<Self> {
        let (globales, cola) = registry_queue_init::<Nucleo>(&conexion).ok()?;
        let qh = cola.handle();
        let compositor: WlCompositor = globales.bind(&qh, 4..=6, ()).ok()?;
        let shm: WlShm = globales.bind(&qh, 1..=1, ()).ok()?;
        let base: XdgWmBase = globales.bind(&qh, 1..=6, ()).ok()?;

        let superficie = compositor.create_surface(&qh, ());
        let cima = base.get_xdg_surface(&superficie, &qh, ()).get_toplevel(&qh, ());
        cima.set_app_id(ID.into());
        cima.set_title(TITULO.into());
        let decorador: Option<ZxdgDecorationManagerV1> = globales.bind(&qh, 1..=1, ()).ok();
        if let Some(d) = &decorador {
            d.get_toplevel_decoration(&cima, &qh, ()).set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        }
        let paletas: Option<OrgKdeKwinServerDecorationPaletteManager> = globales.bind(&qh, 1..=1, ()).ok();
        let colores = paletas.map(|p| p.create(&superficie, &qh, ()));
        let vistas: Option<WpViewporter> = globales.bind(&qh, 1..=1, ()).ok();
        let vista = vistas.as_ref().map(|v| v.get_viewport(&superficie, &qh, ()));
        let fracciones: Option<WpFractionalScaleManagerV1> = globales.bind(&qh, 1..=1, ()).ok();
        let fracciones = fracciones.filter(|_| vista.is_some());
        if let Some(f) = &fracciones {
            f.get_fractional_scale(&superficie, &qh, ());
        }

        let marco = pedido.marco.unwrap_or(Marco {
            x: 0,
            y: 0,
            an: ANCHO_INICIAL,
            al: ALTO_INICIAL,
            maximizada: false,
        });
        if marco.maximizada {
            cima.set_maximized();
        }
        let activacion: Option<XdgActivationV1> = globales.bind(&qh, 1..=1, ()).ok();
        if let (Some(a), Some(p)) = (&activacion, pedido.permiso) {
            a.activate(p.into(), &superficie);
        }

        let mut n = Nucleo {
            compositor,
            shm,
            formas: globales.bind(&qh, 1..=1, ()).ok(),
            vistas,
            activacion,
            portapapeles: globales.bind(&qh, 1..=3, ()).ok(),
            superficie,
            cima,
            colores,
            vista,
            con_fraccion: fracciones.is_some(),
            propuesta: Propuesta { marco_propio: true, ..Propuesta::default() },
            configurada: false,
            por_confirmar: false,
            puntos: (0, 0),
            flotante: (marco.an.max(ANCHO_MINIMO), marco.al.max(ALTO_MINIMO)),
            aumento: SIN_AUMENTO,
            estado: Estado::default(),
            dicho: (Estado::default(), Medidas { an: 0, al: 0, escala: 1.0 }),
            sucesos: Vec::new(),
            lienzos: Vec::new(),
            numero: 0,
            mostrado: (0, 0),
            cuadro: None,
            sin_cuadros: false,
            asiento: None,
            puntero: None,
            forma: None,
            entrada: None,
            cursor: Cursor::default(),
            dibujo_cursor: None,
            cursores: Vec::new(),
            giro: Giro::default(),
            clic: 0,
            gesto: 0,
            teclas: None,
            teclado: None,
            repeticion: Repeticion::default(),
            dispositivo: None,
            oferta: None,
            seleccion: None,
            fuente: None,
            copiado: String::new(),
            recibo: None,
            permiso: None,
        };
        if let Ok(asiento) = globales.bind(&qh, 1..=9, ()) {
            n.sentar(asiento, &qh);
        }
        n.superficie.commit();

        let mut w = Self { conexion, cola, n, atascada: false };
        if !w.esperar(PACIENCIA_MS, |n| n.configurada) {
            return None;
        }
        // La ventana parte sabiendo esto: no hace falta contárselo.
        w.n.dicho = (w.n.estado, w.n.medidas());
        w.n.sucesos.clear();
        Some(w)
    }

    /// Atiende al escritorio hasta que se cumpla algo. Falso si no alcanzó el tiempo o se cortó.
    fn esperar(&mut self, ms: u64, listo: impl Fn(&Nucleo) -> bool) -> bool {
        let hasta = reloj().mono + ms;
        loop {
            self.enviar();
            if self.recibir().is_err() {
                return false;
            }
            if listo(&self.n) {
                return true;
            }
            let queda = hasta.saturating_sub(reloj().mono);
            if queda == 0 {
                return false;
            }
            let mut oido = self.oido();
            unsafe { libc::poll(&mut oido, 1, queda as i32) };
        }
    }

    fn oido(&self) -> libc::pollfd {
        oido(self.conexion.as_fd().as_raw_fd(), self.atascada)
    }

    fn recibir(&mut self) -> io::Result<()> {
        let roto = |e| io::Error::other(e);
        self.cola.dispatch_pending(&mut self.n).map_err(roto)?;
        if let Some(lectura) = self.cola.prepare_read() {
            match lectura.read() {
                Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(io::Error::other(e)),
                Ok(_) => {}
            }
        }
        self.cola.dispatch_pending(&mut self.n).map_err(roto)?;
        Ok(())
    }
}

impl Superficie for Wayland {
    fn medidas(&self) -> Medidas {
        self.n.medidas()
    }

    fn estado(&self) -> Estado {
        self.n.estado
    }

    fn oidos(&self) -> Vec<libc::pollfd> {
        let pegado = self.n.recibo.as_ref().map(|r| oido(r.tubo.as_raw_fd(), false));
        std::iter::once(self.oido()).chain(pegado).collect()
    }

    fn plazo(&self) -> Option<u64> {
        if !self.n.sucesos.is_empty() {
            return Some(0);
        }
        let cuadro = self.n.cuadro.filter(|_| !self.n.sin_cuadros).map(|c| c + SIN_CUADROS_MS);
        let pegado = self.n.recibo.as_ref().map(|r| r.hasta);
        [cuadro, pegado, self.n.repeticion.plazo()].into_iter().flatten().min()
    }

    fn atender(&mut self, sucesos: &mut Vec<Suceso>) -> io::Result<()> {
        let vivo = self.recibir();
        let ahora = reloj().mono;
        self.n.leer_pegado(ahora);
        self.n.repetir(ahora);
        self.n.vigilar_cuadros(ahora);
        sucesos.append(&mut self.n.sucesos);
        vivo
    }

    fn enviar(&mut self) {
        // Si cambió el tamaño, la confirmación va con el dibujo nuevo.
        if self.n.por_confirmar && self.n.mostrado == self.n.pixeles() {
            self.n.por_confirmar = false;
            self.n.superficie.commit();
        }
        // Los demás errores los descubre la próxima lectura.
        self.atascada =
            matches!(self.conexion.flush(), Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock);
    }

    fn lista(&self) -> bool {
        let n = &self.n;
        let hay_lienzo = n.lienzos.len() < LIENZOS || n.lienzos.iter().any(|l| !l.prestado);
        n.configurada && n.cuadro.is_none() && hay_lienzo
    }

    fn presentar(&mut self, sucias: &[Rect], pintar: &mut Pintor) {
        let qh = self.cola.handle();
        self.n.presentar(sucias, pintar, &qh);
    }

    fn titulo(&mut self, texto: &str) {
        self.n.cima.set_title(texto.chars().take(TITULO_MAXIMO).collect());
    }

    fn minimo(&mut self, an: i32, al: i32) {
        self.n.cima.set_min_size(an, al);
        self.n.por_confirmar = true;
    }

    fn cursor(&mut self, cursor: Cursor) {
        self.n.cursor = cursor;
        self.n.poner_cursor(&self.cola.handle());
    }

    fn vestir(&mut self, _oscura: bool, paleta: Option<&str>) {
        if let (Some(colores), Some(ruta)) = (&self.n.colores, paleta) {
            colores.set_palette(ruta.into());
        }
    }

    fn traer(&mut self, permiso: Option<&str>) {
        if let (Some(a), Some(p)) = (&self.n.activacion, permiso) {
            a.activate(p.into(), &self.n.superficie);
        }
    }

    fn permiso(&mut self) -> Option<String> {
        let ficha = self.n.activacion.as_ref()?.get_activation_token(&self.cola.handle(), ());
        if let Some(asiento) = &self.n.asiento {
            ficha.set_serial(self.n.gesto, asiento);
        }
        ficha.set_surface(&self.n.superficie);
        ficha.commit();
        self.n.permiso = None;
        self.esperar(PACIENCIA_PERMISO_MS, |n| n.permiso.is_some());
        ficha.destroy();
        self.n.permiso.take()
    }

    fn copiar(&mut self, texto: &str) {
        let qh = self.cola.handle();
        let n = &mut self.n;
        let (Some(p), Some(d)) = (&n.portapapeles, &n.dispositivo) else { return };
        let fuente = p.create_data_source(&qh, ());
        TEXTOS.iter().for_each(|t| fuente.offer(t.to_string()));
        d.set_selection(Some(&fuente), n.gesto);
        n.copiado = texto.into();
        if let Some(anterior) = n.fuente.replace(fuente) {
            anterior.destroy();
        }
    }

    fn pegar(&mut self) {
        self.n.pegar(reloj().mono);
    }

    fn mover(&mut self) {
        if let Some(asiento) = &self.n.asiento {
            self.n.cima._move(asiento, self.n.clic);
        }
    }

    fn estirar(&mut self, borde: Borde) {
        if let Some(asiento) = &self.n.asiento {
            self.n.cima.resize(asiento, self.n.clic, lado_de(borde));
        }
    }

    fn maximizar(&mut self, si: bool) {
        if si { self.n.cima.set_maximized() } else { self.n.cima.unset_maximized() }
    }

    fn minimizar(&mut self) {
        self.n.cima.set_minimized();
    }

    fn menu_del_marco(&mut self, x: i32, y: i32) {
        if let Some(asiento) = &self.n.asiento {
            let puntos = |v: i32| (v as i64 * SIN_AUMENTO as i64 / self.n.aumento as i64) as i32;
            self.n.cima.show_window_menu(asiento, self.n.clic, puntos(x), puntos(y));
        }
    }

    fn lugar(&self) -> Marco {
        // Wayland no dice en qué parte de la pantalla está.
        let (an, al) = self.n.flotante;
        Marco { x: 0, y: 0, an, al, maximizada: self.n.estado.maximizada }
    }
}

// ---- Tamaño y estado -----------------------------------------------------------------------------

impl Nucleo {
    fn pixeles(&self) -> (i32, i32) {
        (a_pixeles(self.puntos.0, self.aumento), a_pixeles(self.puntos.1, self.aumento))
    }

    fn escala(&self) -> f32 {
        self.aumento as f32 / SIN_AUMENTO as f32
    }

    fn medidas(&self) -> Medidas {
        let (an, al) = self.pixeles();
        Medidas { an, al, escala: self.escala() }
    }

    /// Adopta lo que el escritorio propuso.
    fn acomodar(&mut self) {
        let p = self.propuesta;
        let barra = if p.marco_propio { marco::ALTO } else { 0 };
        if p.an > 0 && p.al > barra && !p.maximizada && !p.pegada {
            self.flotante = (p.an, p.al - barra);
        }
        let caber = |v: i32, tope: i32| if tope > 0 { v.min(tope) } else { v };
        let elegir = |propuesto, propio, tope| if propuesto > 0 { propuesto } else { caber(propio, tope) };
        self.puntos =
            (elegir(p.an, self.flotante.0, p.tope.0), elegir(p.al, self.flotante.1 + barra, p.tope.1));
        self.configurada = true;
        self.contar();
    }

    /// Le cuenta a la ventana lo que cambió desde la última vez.
    fn contar(&mut self) {
        let p = self.propuesta;
        self.estado = Estado {
            activa: p.activa,
            maximizada: p.maximizada,
            marco_propio: p.marco_propio,
            oculta: p.suspendida || self.sin_cuadros,
        };
        let ahora = (self.estado, self.medidas());
        if self.dicho.0 != ahora.0 {
            self.sucesos.push(Suceso::Estado(ahora.0));
        }
        if self.dicho.1 != ahora.1 {
            self.sucesos.push(Suceso::Tamano(ahora.1));
        }
        self.dicho = ahora;
    }

    fn aumentar(&mut self, aumento: u32) {
        if aumento > 0 && aumento != self.aumento {
            self.aumento = aumento;
            if self.configurada {
                self.contar();
            }
        }
    }

    fn vigilar_cuadros(&mut self, ahora: u64) {
        if !self.sin_cuadros && self.cuadro.is_some_and(|desde| ahora >= desde + SIN_CUADROS_MS) {
            self.sin_cuadros = true;
            self.contar();
        }
    }
}

/// Redondea como lo pide el protocolo.
fn a_pixeles(puntos: i32, aumento: u32) -> i32 {
    ((puntos as i64 * aumento as i64 + SIN_AUMENTO as i64 / 2) / SIN_AUMENTO as i64) as i32
}

fn lado_de(borde: Borde) -> xdg_toplevel::ResizeEdge {
    use xdg_toplevel::ResizeEdge as R;
    match (borde.horizontal, borde.vertical) {
        (-1, -1) => R::TopLeft,
        (0, -1) => R::Top,
        (1, -1) => R::TopRight,
        (-1, 0) => R::Left,
        (1, 0) => R::Right,
        (-1, 1) => R::BottomLeft,
        (0, 1) => R::Bottom,
        (1, 1) => R::BottomRight,
        _ => R::None,
    }
}

impl Dispatch<XdgToplevel, ()> for Nucleo {
    fn event(
        n: &mut Self,
        _: &XdgToplevel,
        evento: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use xdg_toplevel::State as S;
        match evento {
            xdg_toplevel::Event::Configure { width, height, states } => {
                let tiene = |buscados: &[S]| {
                    let (estados, _) = states.as_chunks::<4>();
                    estados.iter().any(|e| buscados.iter().any(|s| *s as u32 == u32::from_ne_bytes(*e)))
                };
                n.propuesta = Propuesta {
                    an: width,
                    al: height,
                    activa: tiene(&[S::Activated]),
                    maximizada: tiene(&[S::Maximized, S::Fullscreen]),
                    pegada: tiene(&[S::TiledLeft, S::TiledRight, S::TiledTop, S::TiledBottom]),
                    suspendida: tiene(&[S::Suspended]),
                    ..n.propuesta
                };
            }
            xdg_toplevel::Event::ConfigureBounds { width, height } => n.propuesta.tope = (width, height),
            xdg_toplevel::Event::Close => n.sucesos.push(Suceso::Cerrar),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, ()> for Nucleo {
    fn event(
        n: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        evento: zxdg_toplevel_decoration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = evento {
            n.propuesta.marco_propio = mode != WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        }
    }
}

impl Dispatch<XdgSurface, ()> for Nucleo {
    fn event(
        n: &mut Self,
        xdg: &XdgSurface,
        evento: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = evento {
            xdg.ack_configure(serial);
            n.por_confirmar = true;
            n.acomodar();
        }
    }
}

impl Dispatch<XdgWmBase, ()> for Nucleo {
    fn event(
        _: &mut Self,
        base: &XdgWmBase,
        evento: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = evento {
            base.pong(serial);
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for Nucleo {
    fn event(
        n: &mut Self,
        _: &WpFractionalScaleV1,
        evento: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = evento {
            n.aumentar(scale);
        }
    }
}

impl Dispatch<WlSurface, ()> for Nucleo {
    fn event(
        n: &mut Self,
        superficie: &WlSurface,
        evento: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = evento
            && *superficie == n.superficie
            && !n.con_fraccion
        {
            n.aumentar(factor.max(1) as u32 * SIN_AUMENTO);
        }
    }
}

// ---- Dibujo --------------------------------------------------------------------------------------

/// Memoria que se puede entregar a otro proceso.
struct Compartida {
    fd: OwnedFd,
    datos: *mut libc::c_void,
    largo: usize,
}

impl Compartida {
    fn nueva(largo: usize) -> io::Result<Self> {
        let fd =
            unsafe { libc::memfd_create(c"sonus".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        if unsafe { libc::ftruncate(fd.as_raw_fd(), largo as libc::off_t) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // Así el escritorio sabe que nadie se la achica mientras la lee.
        unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL) };
        let permisos = libc::PROT_READ | libc::PROT_WRITE;
        let datos =
            unsafe { libc::mmap(std::ptr::null_mut(), largo, permisos, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
        if datos == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { fd, datos, largo })
    }

    fn pixeles(&mut self) -> &mut [Color] {
        // La memoria parte en una página, así que está bien alineada, y recién creada vale cero.
        unsafe { std::slice::from_raw_parts_mut(self.datos as *mut Color, self.largo / 4) }
    }
}

impl Drop for Compartida {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.datos, self.largo) };
    }
}

impl Nucleo {
    /// Un lienzo libre del tamaño pedido. Los que quedaron de otro tamaño se van.
    fn tomar_lienzo(&mut self, an: i32, al: i32, qh: &QueueHandle<Self>) -> Option<usize> {
        self.lienzos.retain(|l| l.prestado || (l.an, l.al) == (an, al));
        if let Some(i) = self.lienzos.iter().position(|l| !l.prestado) {
            return Some(i);
        }
        let memoria = Compartida::nueva(an as usize * al as usize * 4).ok()?;
        self.numero += 1;
        let formato = wl_shm::Format::Xrgb8888;
        let buffer = compartir(&self.shm, &memoria, an, al, formato, qh, Some(self.numero));
        let falta = vec![Rect::nuevo(0, 0, an, al)];
        self.lienzos.push(Lienzo { memoria, buffer, numero: self.numero, an, al, prestado: false, falta });
        Some(self.lienzos.len() - 1)
    }

    fn presentar(&mut self, sucias: &[Rect], pintar: &mut Pintor, qh: &QueueHandle<Self>) {
        let (an, al) = self.pixeles();
        let todo = Rect::nuevo(0, 0, an, al);
        let Some(i) = self.tomar_lienzo(an, al, qh) else { return };
        let sucias: Vec<Rect> = sucias.iter().map(|r| r.cruce(&todo)).filter(|r| !r.vacio()).collect();
        for l in &mut self.lienzos {
            sucias.iter().for_each(|r| juntar(&mut l.falta, *r));
        }
        let l = &mut self.lienzos[i];
        let partes = std::mem::take(&mut l.falta);
        pintar(l.memoria.pixeles(), todo, &partes);
        l.prestado = true;

        let s = &self.superficie;
        s.attach(Some(&l.buffer), 0, 0);
        // En pantalla está el cuadro anterior: solo cambia lo nuevo.
        sucias.iter().for_each(|r| s.damage_buffer(r.x, r.y, r.an, r.al));
        match &self.vista {
            Some(v) => v.set_destination(self.puntos.0, self.puntos.1),
            None => s.set_buffer_scale((self.aumento / SIN_AUMENTO) as i32),
        }
        s.frame(qh, ());
        s.commit();
        self.cuadro = Some(reloj().mono);
        self.mostrado = (an, al);
        self.por_confirmar = false;
    }
}

/// Le entrega la memoria al escritorio como una imagen. Con número es un lienzo de la ventana.
fn compartir(
    shm: &WlShm,
    memoria: &Compartida,
    an: i32,
    al: i32,
    formato: wl_shm::Format,
    qh: &QueueHandle<Nucleo>,
    numero: Option<u32>,
) -> WlBuffer {
    let pozo = shm.create_pool(memoria.fd.as_fd(), memoria.largo as i32, qh, ());
    let buffer = pozo.create_buffer(0, an, al, an * 4, formato, qh, numero);
    pozo.destroy();
    buffer
}

impl Dispatch<WlBuffer, Option<u32>> for Nucleo {
    fn event(
        n: &mut Self,
        _: &WlBuffer,
        _: wl_buffer::Event,
        numero: &Option<u32>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Lo único que dice es que ya no lo ocupa.
        let tamano = n.pixeles();
        n.lienzos.retain_mut(|l| {
            let es = Some(l.numero) == *numero;
            l.prestado &= !es;
            !es || (l.an, l.al) == tamano
        });
    }
}

impl Dispatch<WlCallback, ()> for Nucleo {
    fn event(
        n: &mut Self,
        _: &WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        n.cuadro = None;
        if std::mem::take(&mut n.sin_cuadros) {
            n.contar();
        }
    }
}

// ---- Ratón ---------------------------------------------------------------------------------------

/// Junta lo que la rueda avanzó en un mismo momento.
#[derive(Debug, Default)]
struct Giro {
    /// Lo que recorrió un dedo, en puntos.
    puntos: f64,
    /// Las ruedas cuentan sus pasos aparte.
    pasos: Option<f64>,
}

impl Giro {
    fn sumar_pasos(&mut self, pasos: f64) {
        *self.pasos.get_or_insert(0.0) += pasos;
    }

    /// Pasos hacia arriba.
    fn cerrar(&mut self) -> Option<f32> {
        let g = std::mem::take(self);
        let pasos = g.pasos.unwrap_or(g.puntos / PUNTOS_POR_PASO as f64);
        (pasos != 0.0).then_some(-pasos as f32)
    }
}

impl Nucleo {
    /// Se queda con el ratón, el teclado y el portapapeles de quien usa el equipo.
    fn sentar(&mut self, asiento: WlSeat, qh: &QueueHandle<Self>) {
        self.dispositivo = self.portapapeles.as_ref().map(|p| p.get_data_device(&asiento, qh, ()));
        self.asiento = Some(asiento);
    }

    fn mover_puntero(&mut self, x: f64, y: f64) {
        let pixel = |v: f64| (v * self.aumento as f64 / SIN_AUMENTO as f64).floor() as i32;
        let lugar = Suceso::Puntero(pixel(x), pixel(y));
        // De varios movimientos seguidos vale el último.
        match self.sucesos.last_mut() {
            Some(ultimo @ Suceso::Puntero(..)) => *ultimo = lugar,
            _ => self.sucesos.push(lugar),
        }
    }

    fn girar(&mut self) {
        if let Some(pasos) = self.giro.cerrar() {
            let modos = self.teclado.as_ref().map(Teclado::modos_actuales).unwrap_or_default();
            self.sucesos.push(Suceso::Rueda(pasos, modos));
        }
    }

    fn poner_cursor(&mut self, qh: &QueueHandle<Self>) {
        let Some(entrada) = self.entrada else { return };
        if let Some(forma) = &self.forma {
            return forma.set_shape(entrada, forma_de(self.cursor));
        }
        let cual = (self.cursor, self.aumento);
        if !self.cursores.iter().any(|c| c.cual == cual) {
            let nuevo = self.cursor_del_tema(cual, qh);
            self.cursores.extend(nuevo);
        }
        // Sin tema queda el que ponga el escritorio.
        let (Some(c), Some(puntero)) = (self.cursores.iter().find(|c| c.cual == cual), &self.puntero) else {
            return;
        };
        let (superficie, vista) = self.dibujo_cursor.get_or_insert_with(|| {
            let s = self.compositor.create_surface(qh, ());
            let vista = self.vistas.as_ref().map(|v| v.get_viewport(&s, qh, ()));
            (s, vista)
        });
        superficie.attach(Some(&c.buffer), 0, 0);
        superficie.damage_buffer(0, 0, i32::MAX, i32::MAX);
        if let Some(v) = vista {
            v.set_destination(c.tamano.0, c.tamano.1);
        }
        superficie.commit();
        puntero.set_cursor(entrada, Some(superficie), c.punta.0, c.punta.1);
    }

    fn cursor_del_tema(&self, cual: (Cursor, u32), qh: &QueueHandle<Self>) -> Option<CursorPropio> {
        // Sin vistas no hay cómo mostrarlo más chico que sus píxeles.
        let aumento = if self.vistas.is_some() { cual.1 } else { SIN_AUMENTO };
        let imagen = cursores::del_tema(cual.0, aumento as f32 / SIN_AUMENTO as f32)?;
        let mut memoria = Compartida::nueva(imagen.pixeles.len() * 4).ok()?;
        memoria.pixeles().copy_from_slice(&imagen.pixeles);
        let formato = wl_shm::Format::Argb8888;
        let buffer = compartir(&self.shm, &memoria, imagen.an, imagen.al, formato, qh, None);
        let puntos = |v: i32| (v as f32 * SIN_AUMENTO as f32 / aumento as f32).round() as i32;
        Some(CursorPropio {
            cual,
            buffer,
            tamano: (puntos(imagen.an).max(1), puntos(imagen.al).max(1)),
            punta: (puntos(imagen.punta.0), puntos(imagen.punta.1)),
        })
    }
}

fn forma_de(cursor: Cursor) -> Shape {
    match cursor {
        Cursor::Flecha => Shape::Default,
        Cursor::Mano => Shape::Pointer,
        Cursor::Texto => Shape::Text,
        Cursor::Estirar(b) => match (b.horizontal, b.vertical) {
            (-1, -1) => Shape::NwResize,
            (0, -1) => Shape::NResize,
            (1, -1) => Shape::NeResize,
            (-1, 0) => Shape::WResize,
            (1, 0) => Shape::EResize,
            (-1, 1) => Shape::SwResize,
            (0, 1) => Shape::SResize,
            (1, 1) => Shape::SeResize,
            _ => Shape::Default,
        },
    }
}

/// Los códigos son los del núcleo.
fn boton_de(codigo: u32) -> Option<Boton> {
    Some(match codigo {
        0x110 => Boton::Izquierdo,
        0x111 => Boton::Derecho,
        0x112 => Boton::Medio,
        0x113 | 0x116 => Boton::Atras,
        _ => return None,
    })
}

impl Dispatch<WlPointer, ()> for Nucleo {
    fn event(
        n: &mut Self,
        puntero: &WlPointer,
        evento: wl_pointer::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use wl_pointer::Event as E;
        const VERTICAL: WEnum<wl_pointer::Axis> = WEnum::Value(wl_pointer::Axis::VerticalScroll);
        match evento {
            E::Enter { serial, surface_x, surface_y, .. } => {
                n.entrada = Some(serial);
                n.mover_puntero(surface_x, surface_y);
                n.poner_cursor(qh);
            }
            E::Leave { .. } => {
                n.entrada = None;
                n.sucesos.push(Suceso::Salio);
            }
            E::Motion { surface_x, surface_y, .. } => n.mover_puntero(surface_x, surface_y),
            E::Button { serial, time, button, state } => {
                let abajo = state == WEnum::Value(wl_pointer::ButtonState::Pressed);
                if abajo {
                    (n.clic, n.gesto) = (serial, serial);
                }
                if let Some(boton) = boton_de(button) {
                    n.sucesos.push(Suceso::Boton { boton, abajo, cuando: time });
                }
            }
            E::Axis { axis: VERTICAL, value, .. } => {
                n.giro.puntos += value;
                // Los escritorios antiguos no dicen dónde termina el momento.
                if puntero.version() < 5 {
                    n.girar();
                }
            }
            E::AxisValue120 { axis: VERTICAL, value120 } => n.giro.sumar_pasos(value120 as f64 / 120.0),
            E::AxisDiscrete { axis: VERTICAL, discrete } => n.giro.sumar_pasos(discrete as f64),
            E::Frame => n.girar(),
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for Nucleo {
    fn event(
        n: &mut Self,
        asiento: &WlSeat,
        evento: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(tiene) } = evento else { return };
        if !tiene.contains(wl_seat::Capability::Pointer) {
            n.forma.take().inspect(WpCursorShapeDeviceV1::destroy);
            n.puntero.take().inspect(|p| {
                if p.version() >= 3 {
                    p.release()
                }
            });
            if n.entrada.take().is_some() {
                n.sucesos.push(Suceso::Salio);
            }
        } else if n.puntero.is_none() {
            let puntero = asiento.get_pointer(qh, ());
            n.forma = n.formas.as_ref().map(|f| f.get_pointer(&puntero, qh, ()));
            n.puntero = Some(puntero);
        }
        if !tiene.contains(wl_seat::Capability::Keyboard) {
            n.teclas.take().inspect(|t| {
                if t.version() >= 3 {
                    t.release()
                }
            });
            n.repeticion.tecla = None;
        } else if n.teclas.is_none() {
            n.teclas = Some(asiento.get_keyboard(qh, ()));
        }
    }
}

// ---- Teclado -------------------------------------------------------------------------------------

/// En Wayland, repetir la tecla que sigue abajo es cosa de cada programa.
#[derive(Debug)]
struct Repeticion {
    /// Cada cuánto, y después de cuánto parte. Sin esto, la persona la tiene apagada.
    ritmo: Option<(u64, u64)>,
    /// Cuál está abajo y cuándo toca de nuevo.
    tecla: Option<(u32, u64)>,
}

impl Default for Repeticion {
    fn default() -> Self {
        Self { ritmo: Some((40, 600)), tecla: None }
    }
}

impl Repeticion {
    fn plazo(&self) -> Option<u64> {
        self.tecla.map(|(_, cuando)| cuando)
    }

    fn apretar(&mut self, codigo: u32, ahora: u64) {
        self.tecla = self.ritmo.map(|(_, espera)| (codigo, ahora + espera));
    }

    fn soltar(&mut self, codigo: u32) {
        self.tecla = self.tecla.filter(|(c, _)| *c != codigo);
    }

    /// La tecla que toca repetir. Si la app se atrasó, lo perdido no se recupera.
    fn toca(&mut self, ahora: u64) -> Option<u32> {
        let ((codigo, cuando), (cada, _)) = (self.tecla?, self.ritmo?);
        (ahora >= cuando).then(|| {
            self.tecla = Some((codigo, ahora + cada));
            codigo
        })
    }
}

impl Nucleo {
    fn repetir(&mut self, ahora: u64) {
        if let Some(codigo) = self.repeticion.toca(ahora)
            && let Some(teclado) = &mut self.teclado
        {
            self.sucesos.push(Suceso::Tecla(teclado.pulsar(codigo, true)));
        }
    }
}

fn leer_mapa(fd: OwnedFd, largo: u32) -> Option<Teclado> {
    // Los más grandes no pasan de 100 KB.
    let mut texto = vec![0; largo.min(1 << 20) as usize];
    File::from(fd).read_exact_at(&mut texto, 0).ok()?;
    let fin = texto.iter().position(|b| *b == 0).unwrap_or(texto.len());
    Teclado::leer(&texto[..fin])
}

impl Dispatch<WlKeyboard, ()> for Nucleo {
    fn event(
        n: &mut Self,
        _: &WlKeyboard,
        evento: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_keyboard::Event as E;
        match evento {
            E::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } => {
                n.teclado = leer_mapa(fd, size);
                n.repeticion.tecla = None;
            }
            E::Leave { .. } => {
                n.repeticion.tecla = None;
                if let Some(t) = &mut n.teclado {
                    t.olvidar();
                }
            }
            E::Key { serial, key, state, .. } => {
                if state != WEnum::Value(wl_keyboard::KeyState::Pressed) {
                    return n.repeticion.soltar(key);
                }
                n.gesto = serial;
                if let Some(t) = &mut n.teclado {
                    n.sucesos.push(Suceso::Tecla(t.pulsar(key, false)));
                    if t.repite(key) {
                        n.repeticion.apretar(key, reloj().mono);
                    }
                }
            }
            E::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                if let Some(t) = &mut n.teclado {
                    t.modos(mods_depressed, mods_latched, mods_locked, group);
                }
            }
            E::RepeatInfo { rate, delay } => {
                n.repeticion.ritmo = (rate > 0).then(|| (1000 / rate as u64, delay.max(0) as u64));
            }
            _ => {}
        }
    }
}

// ---- Portapapeles --------------------------------------------------------------------------------

fn mejor_texto(tipos: &[String]) -> Option<&str> {
    TEXTOS.iter().find_map(|t| tipos.iter().find(|x| x.eq_ignore_ascii_case(t))).map(String::as_str)
}

fn sin_esperar(fd: RawFd) {
    unsafe {
        let actuales = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, actuales | libc::O_NONBLOCK);
    }
}

impl Nucleo {
    fn pegar(&mut self, ahora: u64) {
        if self.fuente.is_some() {
            return self.sucesos.push(Suceso::Pegado(self.copiado.clone()));
        }
        let Some((oferta, tipos)) = &self.seleccion else { return };
        let Some(tipo) = mejor_texto(tipos) else { return };
        let Ok((tubo, entrada)) = io::pipe() else { return };
        sin_esperar(tubo.as_raw_fd());
        oferta.receive(tipo.into(), entrada.as_fd());
        self.recibo = Some(Recibo { tubo, datos: Vec::new(), hasta: ahora + PEGADO_MS });
    }

    fn leer_pegado(&mut self, ahora: u64) {
        let Some(mut r) = self.recibo.take() else { return };
        let mut trozo = [0; 4096];
        loop {
            match r.tubo.read(&mut trozo) {
                Ok(n) if n > 0 && r.datos.len() < PEGADO_MAXIMO => r.datos.extend_from_slice(&trozo[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if ahora < r.hasta {
                        self.recibo = Some(r);
                    }
                    return;
                }
                _ => break,
            }
        }
        let texto = String::from_utf8_lossy(&r.datos);
        self.sucesos.push(Suceso::Pegado(texto.trim_end_matches('\0').into()));
    }
}

impl Dispatch<WlDataDevice, ()> for Nucleo {
    fn event(
        n: &mut Self,
        _: &WlDataDevice,
        evento: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event as E;
        match evento {
            E::DataOffer { id } => n.oferta = Some((id, Vec::new())),
            E::Selection { id } => {
                let nueva = n.oferta.take_if(|(o, _)| Some(&*o) == id.as_ref());
                if let Some((anterior, _)) = std::mem::replace(&mut n.seleccion, nueva) {
                    anterior.destroy();
                }
            }
            // No se puede soltar nada sobre la ventana.
            E::Enter { .. } => {
                n.oferta.take().inspect(|(o, _)| o.destroy());
            }
            _ => {}
        }
    }

    event_created_child!(Nucleo, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for Nucleo {
    fn event(
        n: &mut Self,
        oferta: &WlDataOffer,
        evento: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = evento
            && let Some((o, tipos)) = &mut n.oferta
            && o == oferta
        {
            tipos.push(mime_type);
        }
    }
}

impl Dispatch<WlDataSource, ()> for Nucleo {
    fn event(
        n: &mut Self,
        fuente: &WlDataSource,
        evento: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evento {
            // Cabe entero en el tubo, así que quien lo pide no puede detener a la app.
            wl_data_source::Event::Send { fd, .. } => {
                sin_esperar(fd.as_raw_fd());
                let _ = File::from(fd).write_all(n.copiado.as_bytes());
            }
            // Otro programa copió algo.
            wl_data_source::Event::Cancelled => {
                fuente.destroy();
                if n.fuente.as_ref() == Some(fuente) {
                    n.fuente = None;
                    n.copiado.clear();
                }
            }
            _ => {}
        }
    }
}

// ---- Lo demás ------------------------------------------------------------------------------------

impl Dispatch<XdgActivationTokenV1, ()> for Nucleo {
    fn event(
        n: &mut Self,
        _: &XdgActivationTokenV1,
        evento: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = evento {
            n.permiso = Some(token);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Nucleo {
    fn event(
        n: &mut Self,
        registro: &WlRegistry,
        evento: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        // Algunos escritorios recién ofrecen el teclado y el ratón cuando se conecta uno.
        if let wl_registry::Event::Global { name, interface, version } = evento
            && interface == WlSeat::interface().name
            && n.asiento.is_none()
        {
            let asiento = registro.bind(name, version.min(9), qh, ());
            n.sentar(asiento, qh);
        }
    }
}

delegate_noop!(Nucleo: WlCompositor);
delegate_noop!(Nucleo: ignore WlShm);
delegate_noop!(Nucleo: WlShmPool);
delegate_noop!(Nucleo: OrgKdeKwinServerDecorationPalette);
delegate_noop!(Nucleo: OrgKdeKwinServerDecorationPaletteManager);
delegate_noop!(Nucleo: WlDataDeviceManager);
delegate_noop!(Nucleo: WpCursorShapeManagerV1);
delegate_noop!(Nucleo: WpCursorShapeDeviceV1);
delegate_noop!(Nucleo: WpFractionalScaleManagerV1);
delegate_noop!(Nucleo: WpViewporter);
delegate_noop!(Nucleo: WpViewport);
delegate_noop!(Nucleo: XdgActivationV1);
delegate_noop!(Nucleo: ZxdgDecorationManagerV1);

#[cfg(test)]
#[path = "wayland_pruebas.rs"]
mod pruebas;
