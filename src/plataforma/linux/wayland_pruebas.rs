//! La ventana de Wayland frente a un escritorio de mentira, que anota lo que recibe y manda lo que se le pide.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use kbvm::xkb::Context;
use kbvm::xkb::rmlvo::Group;
use wayland_client::Connection;
use wayland_protocols::wp::cursor_shape::v1::server::wp_cursor_shape_device_v1::{
    self, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::server::wp_cursor_shape_manager_v1::{
    self, WpCursorShapeManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_manager_v1::{
    self, WpFractionalScaleManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::viewporter::server::wp_viewport::{self, WpViewport};
use wayland_protocols::wp::viewporter::server::wp_viewporter::{self, WpViewporter};
use wayland_protocols::xdg::activation::v1::server::xdg_activation_token_v1::{self, XdgActivationTokenV1};
use wayland_protocols::xdg::activation::v1::server::xdg_activation_v1::{self, XdgActivationV1};
use wayland_protocols::xdg::decoration::zv1::server::zxdg_decoration_manager_v1::{
    self, ZxdgDecorationManagerV1,
};
use wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::{
    self, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::shell::server::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::server::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::server::xdg_wm_base::{self, XdgWmBase};
use wayland_protocols_plasma::server_decoration_palette::server::org_kde_kwin_server_decoration_palette::{
    self, OrgKdeKwinServerDecorationPalette,
};
use wayland_protocols_plasma::server_decoration_palette::server::org_kde_kwin_server_decoration_palette_manager::{
    self, OrgKdeKwinServerDecorationPaletteManager,
};
use wayland_server::protocol::wl_buffer::WlBuffer;
use wayland_server::protocol::wl_callback::WlCallback;
use wayland_server::protocol::wl_compositor::{self, WlCompositor};
use wayland_server::protocol::wl_data_device::{self, WlDataDevice};
use wayland_server::protocol::wl_data_device_manager::{self, WlDataDeviceManager};
use wayland_server::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_server::protocol::wl_data_source::{self, WlDataSource};
use wayland_server::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_server::protocol::wl_pointer::{self, WlPointer};
use wayland_server::protocol::wl_seat::{self, WlSeat};
use wayland_server::protocol::wl_shm::{self, WlShm};
use wayland_server::protocol::wl_shm_pool::{self, WlShmPool};
use wayland_server::protocol::wl_surface::{self, WlSurface};
use wayland_server::{Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New, Resource};

use super::*;
use crate::plataforma::superficie::DONDE_SEA;
use crate::plataforma::teclado::{Modos, Simbolo};

// ---- El escritorio de mentira --------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Opciones {
    /// Pone la barra de título.
    decora: bool,
    /// Devuelve cada lienzo apenas lo recibe.
    devuelve: bool,
    /// Entrega permisos para pasar adelante.
    da_permisos: bool,
    /// Tiene su propio juego de cursores.
    con_cursores: bool,
    escala_fraccionaria: bool,
    /// Acepta colores para la barra de título.
    con_colores: bool,
}

/// Como Plasma.
const PLASMA: Opciones = Opciones {
    decora: true,
    devuelve: true,
    da_permisos: true,
    con_cursores: true,
    escala_fraccionaria: true,
    con_colores: true,
};

struct Lienzo {
    archivo: Arc<File>,
    desde: i32,
    an: i32,
    al: i32,
    paso: i32,
}

/// Lo que se vio en pantalla cada vez.
#[derive(Clone)]
struct Cuadro {
    buffer: WlBuffer,
    danos: Vec<Rect>,
    destino: Option<(i32, i32)>,
}

struct Escritorio {
    o: Opciones,
    mango: DisplayHandle,
    cliente: Client,
    sello: u32,
    base: Option<XdgWmBase>,
    superficie: Option<WlSurface>,
    xdg: Option<XdgSurface>,
    cima: Option<XdgToplevel>,
    decoracion: Option<ZxdgToplevelDecorationV1>,
    fraccion: Option<WpFractionalScaleV1>,
    asiento: Option<WlSeat>,
    puntero: Option<WlPointer>,
    teclado: Option<WlKeyboard>,
    portapapeles: Option<WlDataDevice>,
    fuente: Option<WlDataSource>,
    /// Lo que la ventana prepara antes de confirmar.
    buffer: Option<WlBuffer>,
    danos: Vec<Rect>,
    destino: Option<(i32, i32)>,
    avisos: Vec<WlCallback>,
    confirmaciones: usize,
    /// Cuadros que esperan el visto bueno para dibujar el siguiente.
    pendientes: Vec<WlCallback>,
    cuadros: Vec<Cuadro>,
    /// Último tamaño que la ventana aceptó.
    aceptado: u32,
    pedidos: Vec<String>,
}

impl Escritorio {
    fn siguiente(&mut self) -> u32 {
        self.sello += 1;
        self.sello
    }

    fn anotar(&mut self, pedido: impl Into<String>) {
        self.pedidos.push(pedido.into());
    }

    /// Propone un tamaño. Con cero elige la ventana.
    fn proponer(&mut self, an: i32, al: i32, estados: &[xdg_toplevel::State]) -> u32 {
        let estados = estados.iter().flat_map(|e| (*e as u32).to_ne_bytes()).collect();
        self.cima.as_ref().unwrap().configure(an, al, estados);
        if let Some(d) = &self.decoracion {
            d.configure(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        }
        let sello = self.siguiente();
        self.xdg.as_ref().unwrap().configure(sello);
        sello
    }

    fn escalar(&self, en_120_avos: u32) {
        self.fraccion.as_ref().unwrap().preferred_scale(en_120_avos);
    }

    fn seguir_dibujando(&mut self) {
        self.pendientes.drain(..).for_each(|c| c.done(0));
    }

    fn ultimo(&self) -> &Cuadro {
        self.cuadros.last().expect("no llegó ningún cuadro")
    }

    fn tamano(&self) -> (i32, i32) {
        let lienzo = self.ultimo().buffer.data::<Lienzo>().unwrap();
        (lienzo.an, lienzo.al)
    }

    fn pixel(&self, x: i32, y: i32) -> Color {
        let lienzo = self.ultimo().buffer.data::<Lienzo>().unwrap();
        let mut color = [0; 4];
        let lugar = lienzo.desde + y * lienzo.paso + x * 4;
        lienzo.archivo.read_exact_at(&mut color, lugar as u64).unwrap();
        u32::from_ne_bytes(color)
    }

    fn entrar(&mut self, x: f64, y: f64) {
        let sello = self.siguiente();
        let p = self.puntero.as_ref().unwrap();
        p.enter(sello, self.superficie.as_ref().unwrap(), x, y);
        p.frame();
    }

    fn boton(&mut self, codigo: u32, abajo: bool) -> u32 {
        let sello = self.siguiente();
        let p = self.puntero.as_ref().unwrap();
        let estado = if abajo { wl_pointer::ButtonState::Pressed } else { wl_pointer::ButtonState::Released };
        p.button(sello, 5000 + sello, codigo, estado);
        p.frame();
        sello
    }

    /// Un teclado con este mapa pasa a escribir en la ventana.
    fn teclear_en(&mut self, mapa: &str) {
        let mut archivo = tempfile_en_memoria();
        archivo.write_all(mapa.as_bytes()).unwrap();
        archivo.write_all(&[0]).unwrap();
        let sello = self.siguiente();
        let t = self.teclado.as_ref().unwrap();
        t.keymap(wl_keyboard::KeymapFormat::XkbV1, archivo.as_fd(), mapa.len() as u32 + 1);
        t.repeat_info(50, 100);
        t.enter(sello, self.superficie.as_ref().unwrap(), Vec::new());
        t.modifiers(sello, 0, 0, 0, 0);
    }

    fn tecla(&mut self, codigo: u32, abajo: bool) -> u32 {
        let sello = self.siguiente();
        let estado = if abajo { wl_keyboard::KeyState::Pressed } else { wl_keyboard::KeyState::Released };
        self.teclado.as_ref().unwrap().key(sello, 0, codigo, estado);
        sello
    }

    /// Otro programa copió esto. Lo entrega cuando se lo pidan, si es que lo entrega.
    fn otro_copia(&mut self, tipos: &[&str], texto: Option<&'static str>) {
        let d = self.portapapeles.as_ref().unwrap();
        let oferta = self
            .cliente
            .create_resource::<WlDataOffer, Option<&'static str>, Self>(&self.mango, d.version(), texto)
            .unwrap();
        d.data_offer(&oferta);
        tipos.iter().for_each(|t| oferta.offer(t.to_string()));
        d.selection(Some(&oferta));
    }
}

fn tempfile_en_memoria() -> File {
    let fd = unsafe { libc::memfd_create(c"prueba".as_ptr(), libc::MFD_CLOEXEC) };
    assert!(fd >= 0);
    unsafe { File::from_raw_fd(fd) }
}

/// Un global que solo hay que entregar.
macro_rules! ofrece {
    ($($tipo:ty: |$e:ident, $objeto:ident| $cuerpo:expr),* $(,)?) => {$(
        impl GlobalDispatch<$tipo, ()> for Escritorio {
            fn bind(
                $e: &mut Self,
                _: &DisplayHandle,
                _: &Client,
                nuevo: New<$tipo>,
                _: &(),
                inicio: &mut DataInit<'_, Self>,
            ) {
                let $objeto = inicio.init(nuevo, ());
                $cuerpo
            }
        }
    )*};
}

macro_rules! atiende {
    ($($tipo:ty, $dato:ty: |$e:ident, $objeto:ident, $datos:ident, $inicio:ident| {$($caso:pat $(if $si:expr)? => $cuerpo:expr),* $(,)?})*) => {$(
        impl Dispatch<$tipo, $dato> for Escritorio {
            fn request(
                $e: &mut Self,
                _: &Client,
                $objeto: &$tipo,
                pedido: <$tipo as Resource>::Request,
                $datos: &$dato,
                _: &DisplayHandle,
                $inicio: &mut DataInit<'_, Self>,
            ) {
                #[allow(unreachable_patterns)]
                match pedido {
                    $($caso $(if $si)? => $cuerpo,)*
                    _ => {}
                }
            }
        }
    )*};
}

ofrece! {
    WlCompositor: |_e, _o| {},
    WlShm: |_e, shm| {
        shm.format(wl_shm::Format::Argb8888);
        shm.format(wl_shm::Format::Xrgb8888);
    },
    XdgWmBase: |e, base| e.base = Some(base),
    WlSeat: |e, asiento| {
        asiento.capabilities(wl_seat::Capability::Pointer | wl_seat::Capability::Keyboard);
        e.asiento = Some(asiento);
    },
    WlDataDeviceManager: |_e, _o| {},
    ZxdgDecorationManagerV1: |_e, _o| {},
    WpViewporter: |_e, _o| {},
    WpFractionalScaleManagerV1: |_e, _o| {},
    WpCursorShapeManagerV1: |_e, _o| {},
    XdgActivationV1: |_e, _o| {},
    OrgKdeKwinServerDecorationPaletteManager: |_e, _o| {},
}

atiende! {
    WlCompositor, (): |_e, _o, _d, inicio| {
        wl_compositor::Request::CreateSurface { id } => { inicio.init(id, ()); },
    }
    WlSurface, (): |e, superficie, _d, inicio| {
        wl_surface::Request::Attach { buffer, .. } => e.buffer = buffer,
        wl_surface::Request::DamageBuffer { x, y, width, height } => e.danos.push(Rect::nuevo(x, y, width, height)),
        wl_surface::Request::Frame { callback } => { let c = inicio.init(callback, ()); e.avisos.push(c); },
        wl_surface::Request::Commit => {
            if e.superficie.as_ref() != Some(superficie) {
                return;
            }
            e.confirmaciones += 1;
            e.pendientes.append(&mut e.avisos);
            // Con la primera, la ventana pregunta de qué tamaño será.
            if e.sello == 0 {
                e.proponer(0, 0, &[]);
            }
            let danos = std::mem::take(&mut e.danos);
            if let Some(buffer) = e.buffer.take() {
                if e.o.devuelve {
                    buffer.release();
                }
                e.cuadros.push(Cuadro { buffer, danos, destino: e.destino });
            }
        },
    }
    WlCallback, (): |_e, _o, _d, _inicio| {}
    WlShm, (): |_e, _o, _d, inicio| {
        wl_shm::Request::CreatePool { id, fd, .. } => { inicio.init(id, Arc::new(File::from(fd))); },
    }
    WlShmPool, Arc<File>: |_e, _o, archivo, inicio| {
        wl_shm_pool::Request::CreateBuffer { id, offset, width, height, stride, .. } => {
            let archivo = archivo.clone();
            inicio.init(id, Lienzo { archivo, desde: offset, an: width, al: height, paso: stride });
        },
    }
    WlBuffer, Lienzo: |_e, _o, _d, _inicio| {}
    XdgWmBase, (): |e, _o, _d, inicio| {
        xdg_wm_base::Request::GetXdgSurface { id, surface } => {
            e.superficie = Some(surface);
            e.xdg = Some(inicio.init(id, ()));
        },
        xdg_wm_base::Request::Pong { serial } => e.anotar(format!("pong {serial}")),
    }
    XdgSurface, (): |e, _o, _d, inicio| {
        xdg_surface::Request::GetToplevel { id } => e.cima = Some(inicio.init(id, ())),
        xdg_surface::Request::AckConfigure { serial } => e.aceptado = serial,
    }
    XdgToplevel, (): |e, _o, _d, _inicio| {
        xdg_toplevel::Request::SetTitle { title } => e.anotar(format!("titulo {title}")),
        xdg_toplevel::Request::SetAppId { app_id } => e.anotar(format!("app {app_id}")),
        xdg_toplevel::Request::SetMinSize { width, height } => e.anotar(format!("minimo {width}x{height}")),
        xdg_toplevel::Request::Move { serial, .. } => e.anotar(format!("mover {serial}")),
        xdg_toplevel::Request::Resize { serial, edges, .. } =>
            e.anotar(format!("estirar {serial} {:?}", edges.into_result().unwrap())),
        xdg_toplevel::Request::SetMaximized => e.anotar("maximizar"),
        xdg_toplevel::Request::UnsetMaximized => e.anotar("restaurar"),
        xdg_toplevel::Request::SetMinimized => e.anotar("minimizar"),
        xdg_toplevel::Request::ShowWindowMenu { serial, x, y, .. } => e.anotar(format!("menu {serial} {x},{y}")),
    }
    WlSeat, (): |e, _o, _d, inicio| {
        wl_seat::Request::GetPointer { id } => e.puntero = Some(inicio.init(id, ())),
        wl_seat::Request::GetKeyboard { id } => e.teclado = Some(inicio.init(id, ())),
    }
    WlPointer, (): |e, _o, _d, _inicio| {
        wl_pointer::Request::SetCursor { serial, surface, .. } =>
            e.anotar(format!("cursor propio {serial} {}", surface.is_some())),
    }
    WlKeyboard, (): |_e, _o, _d, _inicio| {}
    WlDataDeviceManager, (): |e, _o, _d, inicio| {
        wl_data_device_manager::Request::CreateDataSource { id } => e.fuente = Some(inicio.init(id, ())),
        wl_data_device_manager::Request::GetDataDevice { id, .. } => e.portapapeles = Some(inicio.init(id, ())),
    }
    WlDataSource, (): |e, _o, _d, _inicio| {
        wl_data_source::Request::Offer { mime_type } => e.anotar(format!("ofrece {mime_type}")),
    }
    WlDataDevice, (): |e, _o, _d, _inicio| {
        wl_data_device::Request::SetSelection { serial, source } =>
            e.anotar(format!("copiar {serial} {}", source.is_some())),
    }
    WlDataOffer, Option<&'static str>: |e, _o, texto, _inicio| {
        wl_data_offer::Request::Receive { mime_type, fd } => {
            e.anotar(format!("pide {mime_type}"));
            match texto {
                Some(texto) => File::from(fd).write_all(texto.as_bytes()).unwrap(),
                // Un programa colgado: no entrega nada, pero tampoco cierra.
                None => std::mem::forget(fd),
            }
        },
    }
    ZxdgDecorationManagerV1, (): |e, _o, _d, inicio| {
        zxdg_decoration_manager_v1::Request::GetToplevelDecoration { id, .. } => e.decoracion = Some(inicio.init(id, ())),
    }
    ZxdgToplevelDecorationV1, (): |e, _o, _d, _inicio| {
        zxdg_toplevel_decoration_v1::Request::SetMode { mode } =>
            e.anotar(format!("marco {:?}", mode.into_result().unwrap())),
    }
    WpViewporter, (): |_e, _o, _d, inicio| {
        wp_viewporter::Request::GetViewport { id, .. } => { inicio.init(id, ()); },
    }
    WpViewport, (): |e, _o, _d, _inicio| {
        wp_viewport::Request::SetDestination { width, height } => e.destino = Some((width, height)),
    }
    WpFractionalScaleManagerV1, (): |e, _o, _d, inicio| {
        wp_fractional_scale_manager_v1::Request::GetFractionalScale { id, .. } => e.fraccion = Some(inicio.init(id, ())),
    }
    WpFractionalScaleV1, (): |_e, _o, _d, _inicio| {}
    WpCursorShapeManagerV1, (): |_e, _o, _d, inicio| {
        wp_cursor_shape_manager_v1::Request::GetPointer { cursor_shape_device, .. } => { inicio.init(cursor_shape_device, ()); },
    }
    WpCursorShapeDeviceV1, (): |e, _o, _d, _inicio| {
        wp_cursor_shape_device_v1::Request::SetShape { serial, shape } =>
            e.anotar(format!("cursor {serial} {:?}", shape.into_result().unwrap())),
    }
    XdgActivationV1, (): |e, _o, _d, inicio| {
        xdg_activation_v1::Request::GetActivationToken { id } => { inicio.init(id, ()); },
        xdg_activation_v1::Request::Activate { token, .. } => e.anotar(format!("traer {token}")),
    }
    XdgActivationTokenV1, (): |e, ficha, _d, _inicio| {
        xdg_activation_token_v1::Request::SetSerial { serial, .. } => e.anotar(format!("permiso {serial}")),
        xdg_activation_token_v1::Request::Commit if e.o.da_permisos => ficha.done("abc-123".into()),
    }
    OrgKdeKwinServerDecorationPaletteManager, (): |e, _o, _d, inicio| {
        org_kde_kwin_server_decoration_palette_manager::Request::Create { id, surface } => {
            assert_eq!(e.superficie.as_ref(), Some(&surface));
            inicio.init(id, ());
        },
    }
    OrgKdeKwinServerDecorationPalette, (): |e, _o, _d, _inicio| {
        org_kde_kwin_server_decoration_palette::Request::SetPalette { palette } => e.anotar(format!("colores {palette}")),
    }
}

type Orden = Box<dyn FnOnce(&mut Escritorio) + Send>;

fn servir(socket: UnixStream, o: Opciones, ordenes: Receiver<Orden>) {
    let mut pantalla = Display::<Escritorio>::new().unwrap();
    let mut mango = pantalla.handle();
    mango.create_global::<Escritorio, WlCompositor, ()>(6, ());
    mango.create_global::<Escritorio, WlShm, ()>(1, ());
    mango.create_global::<Escritorio, XdgWmBase, ()>(6, ());
    mango.create_global::<Escritorio, WlSeat, ()>(9, ());
    mango.create_global::<Escritorio, WlDataDeviceManager, ()>(3, ());
    mango.create_global::<Escritorio, WpViewporter, ()>(1, ());
    mango.create_global::<Escritorio, XdgActivationV1, ()>(1, ());
    if o.escala_fraccionaria {
        mango.create_global::<Escritorio, WpFractionalScaleManagerV1, ()>(1, ());
    }
    if o.decora {
        mango.create_global::<Escritorio, ZxdgDecorationManagerV1, ()>(1, ());
    }
    if o.con_cursores {
        mango.create_global::<Escritorio, WpCursorShapeManagerV1, ()>(1, ());
    }
    if o.con_colores {
        mango.create_global::<Escritorio, OrgKdeKwinServerDecorationPaletteManager, ()>(1, ());
    }
    let cliente = mango.insert_client(socket, Arc::new(())).unwrap();
    let mut e = Escritorio {
        o,
        mango,
        cliente,
        sello: 0,
        base: None,
        superficie: None,
        xdg: None,
        cima: None,
        decoracion: None,
        fraccion: None,
        asiento: None,
        puntero: None,
        teclado: None,
        portapapeles: None,
        fuente: None,
        buffer: None,
        danos: Vec::new(),
        destino: None,
        avisos: Vec::new(),
        confirmaciones: 0,
        pendientes: Vec::new(),
        cuadros: Vec::new(),
        aceptado: 0,
        pedidos: Vec::new(),
    };
    loop {
        let orden = ordenes.recv_timeout(Duration::from_millis(1));
        // Lo que la ventana mandó antes de la orden se atiende antes.
        pantalla.dispatch_clients(&mut e).unwrap();
        match orden {
            Ok(orden) => orden(&mut e),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        pantalla.flush_clients().unwrap();
    }
}

struct Prueba {
    w: Wayland,
    ordenes: Sender<Orden>,
}

impl Prueba {
    fn abrir(o: Opciones, pedido: &Pedido) -> Self {
        let (mio, suyo) = UnixStream::pair().unwrap();
        let (ordenes, llegan) = channel();
        std::thread::spawn(move || servir(suyo, o, llegan));
        let conexion = Connection::from_socket(mio).unwrap();
        Self { w: Wayland::con(conexion, pedido).expect("no abrió la ventana"), ordenes }
    }

    fn nueva(o: Opciones) -> Self {
        Self::abrir(o, &Pedido::default())
    }

    /// Hace algo en el escritorio, después de que reciba todo lo que la ventana ya pidió.
    fn haz<T: Send + 'static>(&mut self, f: impl FnOnce(&mut Escritorio) -> T + Send + 'static) -> T {
        self.w.enviar();
        let (contesta, respuesta) = channel();
        let orden = move |e: &mut Escritorio| {
            let r = f(e);
            e.mango.flush_clients().unwrap();
            let _ = contesta.send(r);
        };
        self.ordenes.send(Box::new(orden)).unwrap();
        respuesta.recv().expect("el escritorio de mentira se cayó")
    }

    fn sucesos(&mut self) -> Vec<Suceso> {
        let mut v = Vec::new();
        self.w.atender(&mut v).expect("se perdió la ventana");
        v
    }

    fn pedidos(&mut self) -> Vec<String> {
        self.haz(|e| std::mem::take(&mut e.pedidos))
    }

    /// Dibuja estas partes de un color y devuelve las que hubo que dibujar de verdad.
    fn pintar(&mut self, sucias: &[Rect], color: Color) -> Vec<Rect> {
        assert!(self.w.lista(), "todavía no se puede dibujar");
        let mut pintadas = Vec::new();
        self.w.presentar(sucias, &mut |pixeles, zona, partes| {
            pintadas = partes.to_vec();
            for r in partes {
                for y in r.y..r.abajo() {
                    let fila = ((y - zona.y) * zona.an + r.x - zona.x) as usize;
                    pixeles[fila..fila + r.an as usize].fill(color);
                }
            }
        });
        pintadas
    }

    fn entera(&self) -> Rect {
        let m = self.w.medidas();
        Rect::nuevo(0, 0, m.an, m.al)
    }

    /// Ya con algo en pantalla y lista para el cuadro que sigue.
    fn mostrada(o: Opciones) -> Self {
        let mut p = Self::nueva(o);
        let todo = p.entera();
        p.pintar(&[todo], 0x111111);
        p.haz(|e| e.seguir_dibujando());
        p.sucesos();
        p
    }

    /// Espera a que se cumpla el próximo plazo de la ventana.
    fn esperar_plazo(&mut self) -> Vec<Suceso> {
        let plazo = self.w.plazo().expect("no espera nada");
        std::thread::sleep(Duration::from_millis(plazo.saturating_sub(reloj().mono) + 2));
        self.sucesos()
    }
}

// ---- Tamaño, escala y estado ---------------------------------------------------------------------

use xdg_toplevel::State;

#[test]
fn abre_del_tamano_de_siempre_si_el_escritorio_no_opina() {
    let mut p = Prueba::nueva(PLASMA);
    assert_eq!(p.w.medidas(), Medidas { an: 980, al: 700, escala: 1.0 });
    assert_eq!(p.w.estado(), Estado::default(), "la barra de título la pone el escritorio");
    let pedidos = p.pedidos();
    for pedido in ["titulo Sonus", "app sonus", "marco ServerSide"] {
        assert!(pedidos.iter().any(|p| p == pedido), "falta {pedido}: {pedidos:?}");
    }
    assert_eq!(p.haz(|e| e.aceptado), 1);
}

#[test]
fn vuelve_a_abrir_como_estaba() {
    let marco = Marco { x: 5, y: 6, an: 1100, al: 640, maximizada: true };
    let mut p =
        Prueba::abrir(PLASMA, &Pedido { marco: Some(marco), permiso: Some("ficha"), ..Pedido::default() });
    let pedidos = p.pedidos();
    assert!(pedidos.contains(&"maximizar".into()) && pedidos.contains(&"traer ficha".into()), "{pedidos:?}");
    assert_eq!((p.w.medidas().an, p.w.medidas().al), (1100, 640));
    // El escritorio la agranda y al restaurarla deja elegir a la ventana.
    p.haz(|e| e.proponer(1920, 1000, &[State::Maximized, State::Activated]));
    let activa = Estado { activa: true, ..Estado::default() };
    assert_eq!(
        p.sucesos(),
        [
            Suceso::Estado(Estado { maximizada: true, ..activa }),
            Suceso::Tamano(Medidas { an: 1920, al: 1000, escala: 1.0 })
        ]
    );
    // Wayland no dice dónde quedó: se recuerda lo último que se supo en una sesión de X11.
    assert_eq!(p.w.lugar(), Marco { x: 5, y: 6, an: 1100, al: 640, maximizada: true });
    p.haz(|e| e.proponer(0, 0, &[State::Activated]));
    assert_eq!(
        p.sucesos(),
        [Suceso::Estado(activa), Suceso::Tamano(Medidas { an: 1100, al: 640, escala: 1.0 })]
    );
    p.haz(|e| e.proponer(900, 600, &[State::Activated]));
    p.sucesos();
    assert_eq!(p.w.lugar(), Marco { x: 5, y: 6, an: 900, al: 600, maximizada: false });
    // Pegada a un lado no es su tamaño propio.
    p.haz(|e| e.proponer(700, 1000, &[State::TiledLeft]));
    p.sucesos();
    assert_eq!(p.w.lugar(), Marco { x: 5, y: 6, an: 900, al: 600, maximizada: false });
}

#[test]
fn donde_el_escritorio_no_pone_barra_deja_lugar_para_la_propia() {
    let mut p = Prueba::nueva(Opciones { decora: false, ..PLASMA });
    assert!(p.w.estado().marco_propio);
    assert_eq!((p.w.medidas().an, p.w.medidas().al), (980, 700 + marco::ALTO));
    assert_eq!(p.w.lugar(), Marco { x: DONDE_SEA, y: DONDE_SEA, an: 980, al: 700, maximizada: false });
    p.haz(|e| e.proponer(900, 600 + marco::ALTO, &[]));
    p.sucesos();
    assert_eq!((p.w.lugar().an, p.w.lugar().al), (900, 600));
}

#[test]
fn le_da_al_escritorio_los_colores_de_la_barra_de_titulo() {
    let mut p = Prueba::nueva(PLASMA);
    p.pedidos();
    p.w.vestir(true, Some("/casa/oscuro.colors"));
    p.w.vestir(false, Some("/casa/claro.colors"));
    p.w.vestir(true, None);
    assert_eq!(p.pedidos(), ["colores /casa/oscuro.colors", "colores /casa/claro.colors"]);
    let mut p = Prueba::nueva(Opciones { con_colores: false, ..PLASMA });
    p.pedidos();
    p.w.vestir(true, Some("/casa/oscuro.colors"));
    assert_eq!(p.pedidos(), [""; 0]);
}

#[test]
fn a_una_escala_con_decimales_dibuja_los_pixeles_justos() {
    let mut p = Prueba::nueva(PLASMA);
    p.haz(|e| e.escalar(150));
    let m = Medidas { an: 1225, al: 875, escala: 1.25 };
    assert_eq!(p.sucesos(), [Suceso::Tamano(m)]);
    p.pintar(&[p.entera()], 0x123456);
    assert_eq!(p.haz(|e| (e.tamano(), e.ultimo().destino)), ((1225, 875), Some((980, 700))));
    p.haz(|e| e.entrar(10.0, 20.5));
    assert_eq!(p.sucesos(), [Suceso::Puntero(12, 25)]);
}

#[test]
fn sin_escala_fraccionaria_usa_la_entera() {
    let mut p = Prueba::nueva(Opciones { escala_fraccionaria: false, ..PLASMA });
    p.haz(|e| e.superficie.as_ref().unwrap().preferred_buffer_scale(2));
    assert_eq!(p.sucesos(), [Suceso::Tamano(Medidas { an: 1960, al: 1400, escala: 2.0 })]);
}

#[test]
fn acepta_lo_que_no_obliga_a_redibujar() {
    let mut p = Prueba::mostrada(PLASMA);
    let antes = p.haz(|e| e.confirmaciones);
    let sello = p.haz(|e| e.proponer(980, 700, &[State::Activated]));
    assert_eq!(p.sucesos(), [Suceso::Estado(Estado { activa: true, ..Estado::default() })]);
    assert_eq!(p.haz(|e| (e.aceptado, e.confirmaciones, e.cuadros.len())), (sello, antes + 1, 1));
    // Con otro tamaño, la confirmación va con el dibujo nuevo y no antes.
    p.haz(|e| e.proponer(800, 700, &[State::Activated]));
    p.sucesos();
    assert_eq!(p.haz(|e| e.confirmaciones), antes + 1);
    p.pintar(&[p.entera()], 0);
    assert_eq!(p.haz(|e| (e.confirmaciones, e.tamano())), (antes + 2, (800, 700)));
}

#[test]
fn contesta_que_sigue_viva_y_avisa_que_la_cierran() {
    let mut p = Prueba::nueva(PLASMA);
    p.haz(|e| e.base.as_ref().unwrap().ping(77));
    assert_eq!(p.sucesos(), []);
    assert!(p.pedidos().contains(&"pong 77".into()));
    p.haz(|e| e.cima.as_ref().unwrap().close());
    assert_eq!(p.sucesos(), [Suceso::Cerrar]);
}

#[test]
fn si_el_escritorio_se_va_la_ventana_se_pierde() {
    let mut p = Prueba::nueva(PLASMA);
    p.ordenes = channel().0;
    std::thread::sleep(Duration::from_millis(50));
    assert!(p.w.atender(&mut Vec::new()).is_err());
}

// ---- Dibujo --------------------------------------------------------------------------------------

#[test]
fn muestra_lo_dibujado_y_manda_solo_lo_que_cambio() {
    let mut p = Prueba::nueva(PLASMA);
    let (todo, parte) = (p.entera(), Rect::nuevo(10, 20, 30, 40));
    assert_eq!(p.pintar(&[todo], 0xABCDEF), [todo]);
    assert_eq!(p.haz(|e| (e.pixel(0, 0), e.pixel(979, 699))), (0xABCDEF, 0xABCDEF));
    p.haz(|e| e.seguir_dibujando());
    assert_eq!(p.sucesos(), []);
    assert_eq!(p.pintar(&[parte], 0x654321), [parte]);
    assert_eq!(
        p.haz(|e| (e.ultimo().danos.clone(), e.pixel(10, 20), e.pixel(9, 20))),
        (vec![parte], 0x654321, 0xABCDEF)
    );
}

#[test]
fn espera_a_que_le_pidan_el_cuadro_siguiente() {
    let mut p = Prueba::nueva(PLASMA);
    assert!(p.w.lista());
    p.pintar(&[p.entera()], 0);
    p.sucesos();
    assert!(!p.w.lista());
    p.haz(|e| e.seguir_dibujando());
    p.sucesos();
    assert!(p.w.lista());
}

#[test]
fn cada_lienzo_se_pone_al_dia_con_lo_que_se_perdio() {
    let mut p = Prueba::mostrada(Opciones { devuelve: false, ..PLASMA });
    let (a, b, c) = (Rect::nuevo(0, 0, 10, 10), Rect::nuevo(0, 300, 10, 10), Rect::nuevo(0, 600, 10, 10));
    // El primero sigue en pantalla, así que hace falta otro y parte de cero.
    assert_eq!(p.pintar(&[a], 0xAA), [p.entera()]);
    p.haz(|e| {
        e.cuadros[0].buffer.release();
        e.seguir_dibujando();
    });
    p.sucesos();
    // Vuelve el primero, que no alcanzó a mostrar `a`.
    let pintadas = p.pintar(&[b], 0xBB);
    assert!(pintadas.contains(&a) && pintadas.contains(&b) && pintadas.len() == 2, "{pintadas:?}");
    assert_eq!(
        p.haz(|e| (e.ultimo().danos.clone(), e.cuadros[0].buffer == e.cuadros[2].buffer)),
        (vec![b], true)
    );
    p.haz(|e| {
        e.cuadros[1].buffer.release();
        e.seguir_dibujando();
    });
    p.sucesos();
    let pintadas = p.pintar(&[c], 0xCC);
    assert!(pintadas.contains(&b) && pintadas.contains(&c) && pintadas.len() == 2, "{pintadas:?}");
}

#[test]
fn no_acumula_lienzos_si_el_escritorio_no_los_devuelve() {
    let mut p = Prueba::nueva(Opciones { devuelve: false, ..PLASMA });
    let mut cuadros = 0;
    while p.w.lista() && cuadros < 10 {
        p.pintar(&[p.entera()], 0);
        p.haz(|e| e.seguir_dibujando());
        p.sucesos();
        cuadros += 1;
    }
    assert_eq!(cuadros, 3);
    p.haz(|e| e.cuadros[0].buffer.release());
    p.sucesos();
    assert!(p.w.lista());
}

#[test]
fn si_nadie_mira_deja_de_dibujar() {
    let mut p = Prueba::nueva(PLASMA);
    p.pintar(&[p.entera()], 0);
    let oculta = Estado { oculta: true, ..Estado::default() };
    assert_eq!(p.sucesos(), []);
    assert_eq!(p.esperar_plazo(), [Suceso::Estado(oculta)]);
    assert_eq!(p.w.plazo(), None);
    p.haz(|e| e.seguir_dibujando());
    assert_eq!(p.sucesos(), [Suceso::Estado(Estado::default())]);
    // Los escritorios nuevos lo dicen.
    p.haz(|e| e.proponer(980, 700, &[State::Suspended]));
    assert_eq!(p.sucesos(), [Suceso::Estado(oculta)]);
}

// ---- Ratón ---------------------------------------------------------------------------------------

const VERTICAL: wl_pointer::Axis = wl_pointer::Axis::VerticalScroll;

#[test]
fn cuenta_lo_que_hace_el_raton() {
    let mut p = Prueba::nueva(PLASMA);
    p.haz(|e| {
        e.entrar(5.0, 6.0);
        let puntero = e.puntero.as_ref().unwrap();
        // Lo que llega junto vale por el último lugar.
        puntero.motion(1, 7.0, 8.0);
        puntero.frame();
        puntero.motion(2, 9.9, 10.2);
        puntero.frame();
    });
    assert_eq!(p.sucesos(), [Suceso::Puntero(9, 10)]);
    for (codigo, boton) in [
        (0x110, Boton::Izquierdo),
        (0x111, Boton::Derecho),
        (0x112, Boton::Medio),
        (0x113, Boton::Atras),
        (0x116, Boton::Atras),
    ] {
        let cuando = 5000 + p.haz(move |e| e.boton(codigo, true));
        assert_eq!(p.sucesos(), [Suceso::Boton { boton, abajo: true, cuando }]);
        p.haz(move |e| e.boton(codigo, false));
        assert!(matches!(p.sucesos()[..], [Suceso::Boton { abajo: false, .. }]));
    }
    p.haz(|e| {
        e.boton(0x114, true);
        let sello = e.siguiente();
        let puntero = e.puntero.as_ref().unwrap();
        puntero.leave(sello, e.superficie.as_ref().unwrap());
        puntero.frame();
    });
    assert_eq!(p.sucesos(), [Suceso::Salio]);
}

#[test]
fn la_rueda_avanza_por_puntos_y_el_panel_tactil_como_el_dedo() {
    let mut p = Prueba::nueva(PLASMA);
    p.haz(|e| {
        e.entrar(5.0, 6.0);
        let puntero = e.puntero.as_ref().unwrap();
        puntero.axis_source(wl_pointer::AxisSource::Wheel);
        puntero.axis_value120(VERTICAL, 120);
        puntero.axis(3, VERTICAL, 15.0);
        puntero.frame();
        puntero.axis_source(wl_pointer::AxisSource::Finger);
        puntero.axis(4, VERTICAL, -56.0);
        puntero.axis(4, wl_pointer::Axis::HorizontalScroll, 500.0);
        puntero.frame();
        puntero.axis(5, wl_pointer::Axis::HorizontalScroll, 500.0);
        puntero.frame();
    });
    let nada = Modos::default();
    assert_eq!(p.sucesos(), [Suceso::Puntero(5, 6), Suceso::Rueda(-1.0, nada), Suceso::Rueda(0.5, nada)]);
}

#[test]
fn pide_el_cursor_que_corresponde() {
    let mut p = Prueba::nueva(PLASMA);
    p.w.cursor(Cursor::Mano);
    p.pedidos();
    p.haz(|e| e.entrar(1.0, 1.0));
    p.sucesos();
    let entrada = p.haz(|e| e.sello);
    assert_eq!(p.pedidos(), [format!("cursor {entrada} Pointer")]);
    p.w.cursor(Cursor::Estirar(Borde { horizontal: 1, vertical: -1 }));
    p.w.cursor(Cursor::Texto);
    p.w.cursor(Cursor::Flecha);
    assert_eq!(p.pedidos(), ["NeResize", "Text", "Default"].map(|c| format!("cursor {entrada} {c}")));
}

#[test]
fn mueve_y_estira_con_el_boton_que_la_tomo() {
    let mut p = Prueba::nueva(PLASMA);
    p.pedidos();
    p.haz(|e| e.entrar(5.0, 6.0));
    let sello = p.haz(|e| e.boton(0x110, true));
    p.haz(|e| e.boton(0x110, false));
    p.sucesos();
    p.pedidos();
    p.w.mover();
    p.w.estirar(Borde { horizontal: -1, vertical: 1 });
    p.w.menu_del_marco(30, 12);
    p.w.maximizar(true);
    p.w.maximizar(false);
    p.w.minimizar();
    assert_eq!(
        p.pedidos(),
        [
            format!("mover {sello}"),
            format!("estirar {sello} BottomLeft"),
            format!("menu {sello} 30,12"),
            "maximizar".into(),
            "restaurar".into(),
            "minimizar".into()
        ]
    );
}

// ---- Teclado -------------------------------------------------------------------------------------

fn mapa_latino() -> String {
    let grupos: Vec<_> = Group::from_layouts_and_variants("latam", "").collect();
    let mapa = Context::default().keymap_from_names(
        kbvm::xkb::diagnostic::WriteToStderr,
        None,
        None,
        Some(&grupos),
        None,
    );
    format!("{}", mapa.format())
}

const TECLA_A: u32 = 30;
const TECLA_ENE: u32 = 39;

fn tecleado(sucesos: &[Suceso]) -> String {
    let texto = |s: &Suceso| if let Suceso::Tecla(p) = s { p.texto.clone() } else { format!("{s:?}") };
    sucesos.iter().map(texto).collect()
}

#[test]
fn escribe_con_el_mapa_del_escritorio() {
    let mut p = Prueba::nueva(PLASMA);
    let mapa = mapa_latino();
    p.haz(move |e| {
        e.teclear_en(&mapa);
        for tecla in [TECLA_A, TECLA_ENE] {
            e.tecla(tecla, true);
            e.tecla(tecla, false);
        }
        let sello = e.siguiente();
        e.teclado.as_ref().unwrap().modifiers(sello, 4, 0, 0, 0);
        e.tecla(TECLA_A, true);
        e.tecla(TECLA_A, false);
    });
    let sucesos = p.sucesos();
    assert_eq!(tecleado(&sucesos[..2]), "añ");
    let Suceso::Tecla(ultima) = &sucesos[2] else { panic!("{sucesos:?}") };
    assert_eq!((ultima.simbolo, ultima.modos.ctrl, ultima.repetida), (Simbolo::Letra('a'), true, false));
    p.haz(|e| {
        e.entrar(0.0, 0.0);
        let puntero = e.puntero.as_ref().unwrap();
        puntero.axis_value120(VERTICAL, -120);
        puntero.frame();
    });
    assert!(matches!(p.sucesos()[..], [_, Suceso::Rueda(1.0, Modos { ctrl: true, .. })]));
}

#[test]
fn repite_la_tecla_que_sigue_abajo() {
    let mut p = Prueba::nueva(PLASMA);
    let mapa = mapa_latino();
    p.haz(move |e| {
        e.teclear_en(&mapa);
        e.tecla(TECLA_A, true);
    });
    assert_eq!(tecleado(&p.sucesos()), "a");
    let espera = p.w.plazo().unwrap() - reloj().mono;
    assert!((60..=100).contains(&espera), "{espera}");
    for _ in 0..2 {
        let sucesos = p.esperar_plazo();
        assert!(matches!(&sucesos[..], [Suceso::Tecla(p)] if p.repetida && p.texto == "a"), "{sucesos:?}");
    }
    // Si la app se atrasó no suelta un montón de letras de golpe.
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!((tecleado(&p.sucesos()), p.sucesos()), ("a".into(), vec![]));
    p.haz(|e| e.tecla(TECLA_A, false));
    p.sucesos();
    assert_eq!(p.w.plazo(), None);
    // Tampoco sigue si el teclado se va a otra ventana.
    p.haz(|e| {
        e.tecla(TECLA_A, true);
        let sello = e.siguiente();
        e.teclado.as_ref().unwrap().leave(sello, e.superficie.as_ref().unwrap());
    });
    p.sucesos();
    assert_eq!(p.w.plazo(), None);
}

// ---- Portapapeles y permisos ---------------------------------------------------------------------

#[test]
fn copia_para_los_demas_y_para_si_misma() {
    let mut p = Prueba::nueva(PLASMA);
    p.haz(|e| e.entrar(5.0, 6.0));
    let sello = p.haz(|e| e.boton(0x110, true));
    p.sucesos();
    p.pedidos();
    p.w.copiar("https://ejemplo.cl/ñandú");
    let pedidos = p.pedidos();
    assert!(pedidos.contains(&"ofrece text/plain;charset=utf-8".into()), "{pedidos:?}");
    assert_eq!(pedidos.last().unwrap(), &format!("copiar {sello} true"));
    let mut tubo = p.haz(|e| {
        let (lee, escribe) = std::io::pipe().unwrap();
        e.fuente.as_ref().unwrap().send("text/plain;charset=utf-8".into(), escribe.as_fd());
        lee
    });
    p.sucesos();
    let mut texto = String::new();
    tubo.read_to_string(&mut texto).unwrap();
    assert_eq!(texto, "https://ejemplo.cl/ñandú");
    // Lo suyo no da la vuelta por el escritorio.
    p.w.pegar();
    assert!(p.w.plazo().unwrap() <= reloj().mono);
    assert_eq!(p.sucesos(), [Suceso::Pegado("https://ejemplo.cl/ñandú".into())]);
    // Otro programa copió algo: lo anterior ya no vale.
    p.haz(|e| e.fuente.as_ref().unwrap().cancelled());
    p.sucesos();
    p.w.pegar();
    assert_eq!(p.sucesos(), []);
}

#[test]
fn pega_lo_que_copio_otro_programa() {
    let mut p = Prueba::nueva(PLASMA);
    p.haz(|e| {
        e.teclear_en(&mapa_latino());
        e.otro_copia(&["text/html", "text/plain", "text/plain;charset=utf-8"], Some("Violeta Parra"));
    });
    p.sucesos();
    p.w.pegar();
    p.haz(|_| {});
    assert_eq!(p.sucesos(), [Suceso::Pegado("Violeta Parra".into())]);
    assert!(p.pedidos().contains(&"pide text/plain;charset=utf-8".into()));
    // Una imagen no se puede escribir.
    p.haz(|e| e.otro_copia(&["image/png"], Some("x")));
    p.sucesos();
    p.w.pegar();
    p.haz(|_| {});
    assert_eq!(p.sucesos(), []);
}

#[test]
fn un_programa_colgado_no_detiene_el_pegado() {
    let mut p = Prueba::nueva(PLASMA);
    p.haz(|e| {
        e.teclear_en(&mapa_latino());
        e.otro_copia(&["UTF8_STRING"], None);
    });
    p.sucesos();
    let oidos = p.w.oidos().len();
    p.w.pegar();
    assert_eq!(p.w.oidos().len(), oidos + 1);
    assert_eq!(p.esperar_plazo(), []);
    assert_eq!((p.w.oidos().len(), p.w.plazo()), (oidos, None));
}

#[test]
fn pide_permiso_para_que_otro_pase_adelante() {
    let mut p = Prueba::nueva(PLASMA);
    p.haz(|e| e.entrar(5.0, 6.0));
    let sello = p.haz(|e| e.boton(0x110, true));
    p.sucesos();
    p.pedidos();
    // Lo que llega mientras espera no se pierde.
    p.haz(|e| e.boton(0x110, false));
    assert_eq!(p.w.permiso().as_deref(), Some("abc-123"));
    assert_eq!(p.pedidos(), [format!("permiso {sello}")]);
    assert!(p.w.plazo().unwrap() <= reloj().mono);
    assert!(matches!(p.sucesos()[..], [Suceso::Boton { abajo: false, .. }]));
    p.w.traer(Some("otra-ficha"));
    assert_eq!(p.pedidos(), ["traer otra-ficha"]);

    let mut mudo = Prueba::nueva(Opciones { da_permisos: false, ..PLASMA });
    let antes = std::time::Instant::now();
    assert_eq!(mudo.w.permiso(), None);
    assert!(antes.elapsed() < Duration::from_millis(600));
}

// ---- Piezas sueltas ------------------------------------------------------------------------------

#[test]
fn el_titulo_no_pasa_del_largo_que_admite_el_escritorio() {
    let mut p = Prueba::nueva(PLASMA);
    p.pedidos();
    p.w.titulo(&"ñ".repeat(5000));
    let pedidos = p.pedidos();
    assert!(pedidos[0].len() < 2000 && pedidos[0].starts_with("titulo ñññ"), "{}", pedidos[0].len());
}

#[test]
fn redondea_los_pixeles_como_el_protocolo() {
    let casos = [(703, 150), (701, 150), (101, 180), (980, 120), (980, 240)].map(|(p, a)| a_pixeles(p, a));
    assert_eq!(casos, [879, 876, 152, 980, 1960]);
}

#[test]
fn elige_el_mejor_texto_de_lo_copiado() {
    let tipos = |v: &[&str]| v.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    assert_eq!(mejor_texto(&tipos(&["STRING", "text/plain", "UTF8_STRING"])), Some("UTF8_STRING"));
    assert_eq!(mejor_texto(&tipos(&["text/plain;charset=UTF-8"])), Some("text/plain;charset=UTF-8"));
    assert_eq!(mejor_texto(&tipos(&["text/uri-list", "image/png"])), None);
}
