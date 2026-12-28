//! La ventana de X11 en un servidor de verdad, sin pantalla. Otra conexión hace de persona y de administrador de
//! ventanas. Necesita Xvfb y setxkbmap.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xtest::ConnectionExt as _;

use super::*;
use crate::nucleo::distribucion::{ALTO_INICIAL, ANCHO_INICIAL};
use crate::plataforma::teclado::{Pulsacion, Simbolo};

const ANCHO: i32 = 1280;
const ALTO: i32 = 1024;

struct Servidor {
    proceso: Child,
    pantalla: String,
}

impl Servidor {
    fn nuevo() -> Self {
        let mut proceso = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", &format!("{ANCHO}x{ALTO}x24"), "-nolisten", "tcp"])
            .args(["-noreset"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("falta instalar Xvfb");
        let mut numero = String::new();
        BufReader::new(proceso.stdout.take().unwrap()).read_line(&mut numero).unwrap();
        Self { proceso, pantalla: format!(":{}", numero.trim()) }
    }

    fn conectar(&self) -> RustConnection {
        RustConnection::connect(Some(&self.pantalla)).unwrap().0
    }

    fn teclado(&self, distribucion: &str) {
        let hecho = Command::new("setxkbmap")
            .args(["-display", &self.pantalla])
            .args(distribucion.split(' '))
            .status();
        assert!(hecho.expect("falta instalar setxkbmap").success());
    }
}

impl Drop for Servidor {
    fn drop(&mut self) {
        let _ = self.proceso.kill();
        let _ = self.proceso.wait();
    }
}

struct Prueba {
    v: X11,
    c: RustConnection,
    raiz: Window,
    s: Servidor,
}

impl Prueba {
    fn nueva() -> Self {
        Self::con(&Pedido::default())
    }

    fn con(pedido: &Pedido) -> Self {
        Self::en(Servidor::nuevo(), pedido)
    }

    fn en(s: Servidor, pedido: &Pedido) -> Self {
        let c = s.conectar();
        let raiz = c.setup().roots[0].root;
        let v = X11::con(s.conectar(), 0, pedido).expect("no abrió");
        let mut p = Self { v, c, raiz, s };
        p.esperar(|v| v.lista());
        p.sucesos();
        p
    }

    /// Lo que cuenta la ventana hasta que se queda callada.
    fn sucesos(&mut self) -> Vec<Suceso> {
        self.v.enviar();
        self.c.sync().unwrap();
        let mut todos = Vec::new();
        loop {
            let antes = todos.len();
            self.v.atender(&mut todos).unwrap();
            self.v.enviar();
            let mut oidos = self.v.oidos();
            let llego = unsafe { libc::poll(oidos.as_mut_ptr(), oidos.len() as libc::nfds_t, 30) };
            if llego == 0 && todos.len() == antes && self.v.plazo() != Some(0) {
                return todos;
            }
        }
    }

    fn esperar(&mut self, listo: impl Fn(&X11) -> bool) {
        let hasta = Instant::now() + Duration::from_secs(5);
        while !listo(&self.v) {
            assert!(Instant::now() < hasta, "no pasó");
            self.v.atender(&mut Vec::new()).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn atomo(&self, nombre: &str) -> Atom {
        self.c.intern_atom(false, nombre.as_bytes()).unwrap().reply().unwrap().atom
    }

    fn propiedad(&self, ventana: Window, nombre: &str) -> GetPropertyReply {
        self.c
            .get_property(false, ventana, self.atomo(nombre), AtomEnum::ANY, 0, 1 << 20)
            .unwrap()
            .reply()
            .unwrap()
    }

    fn texto(&self, nombre: &str) -> String {
        String::from_utf8(self.propiedad(self.v.ventana, nombre).value).unwrap()
    }

    fn numeros(&self, nombre: &str) -> Vec<u32> {
        self.propiedad(self.v.ventana, nombre).value32().map(Iterator::collect).unwrap_or_default()
    }

    fn poner(&self, ventana: Window, nombre: &str, valores: &[&str]) {
        let atomos: Vec<Atom> = valores.iter().map(|v| self.atomo(v)).collect();
        self.c
            .change_property32(PropMode::REPLACE, ventana, self.atomo(nombre), AtomEnum::ATOM, &atomos)
            .unwrap();
    }

    fn mandar(&self, tipo: &str, datos: [u32; 5]) {
        let e = ClientMessageEvent::new(32, self.v.ventana, self.atomo(tipo), datos);
        self.c.send_event(false, self.v.ventana, EventMask::NO_EVENT, e).unwrap();
    }

    /// Mueve el ratón, en coordenadas de la ventana.
    fn mover(&self, x: i32, y: i32) {
        let en = self.c.translate_coordinates(self.v.ventana, self.raiz, x as i16, y as i16).unwrap();
        let en = en.reply().unwrap();
        self.c.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, self.raiz, en.dst_x, en.dst_y, 0).unwrap();
    }

    fn boton(&self, cual: u8, abajo: bool) {
        let tipo = if abajo { BUTTON_PRESS_EVENT } else { BUTTON_RELEASE_EVENT };
        self.c.xtest_fake_input(tipo, cual, 0, self.raiz, 0, 0, 0).unwrap();
    }

    /// `codigo` es el del núcleo de Linux.
    fn tecla(&self, codigo: u8, abajo: bool) {
        let tipo = if abajo { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT };
        self.c.xtest_fake_input(tipo, codigo + 8, 0, self.raiz, 0, 0, 0).unwrap();
    }

    fn enfocar(&self, ventana: Window) {
        self.c.set_input_focus(InputFocus::PARENT, ventana, 0u32).unwrap();
    }

    fn pixel(&self, x: i32, y: i32) -> Color {
        let imagen = self.c.get_image(ImageFormat::Z_PIXMAP, self.v.ventana, x as i16, y as i16, 1, 1, !0);
        let datos = imagen.unwrap().reply().unwrap().data;
        u32::from_ne_bytes(datos.try_into().unwrap()) & 0xFFFFFF
    }

    /// Pinta de un color y cuenta las zonas y las partes que pidió dibujar.
    fn pintar(&mut self, sucias: &[Rect], color: Color) -> Vec<(Rect, Vec<Rect>)> {
        let mut pedidas = Vec::new();
        self.v.presentar(sucias, &mut |pixeles, zona, partes| {
            assert_eq!(pixeles.len(), (zona.an * zona.al) as usize);
            pixeles.fill(color);
            pedidas.push((zona, partes.to_vec()));
        });
        self.v.enviar();
        self.v.c.sync().unwrap();
        pedidas
    }

    /// Una ventana de otro programa.
    fn otra(&self, r: Rect) -> Window {
        let id = self.c.generate_id().unwrap();
        let aparte = CreateWindowAux::new().override_redirect(1).event_mask(EventMask::PROPERTY_CHANGE);
        self.c
            .create_window(
                0,
                id,
                self.raiz,
                r.x as i16,
                r.y as i16,
                r.an as u16,
                r.al as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &aparte,
            )
            .unwrap();
        self.c.map_window(id).unwrap();
        self.c.sync().unwrap();
        id
    }

    /// Espera un suceso del servidor en la otra conexión.
    fn oir<T>(&mut self, que: impl Fn(&Event) -> Option<T>) -> T {
        let hasta = Instant::now() + Duration::from_secs(5);
        loop {
            self.v.atender(&mut Vec::new()).unwrap();
            self.v.enviar();
            while let Some(e) = self.c.poll_for_event().unwrap() {
                if let Some(t) = que(&e) {
                    return t;
                }
            }
            assert!(Instant::now() < hasta, "no llegó");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn escuchar_raiz(&self) {
        let mascara = EventMask::PROPERTY_CHANGE | EventMask::SUBSTRUCTURE_NOTIFY;
        self.c
            .change_window_attributes(self.raiz, &ChangeWindowAttributesAux::new().event_mask(mascara))
            .unwrap();
        self.c.sync().unwrap();
    }

    fn pulsaciones(&mut self) -> Vec<Pulsacion> {
        let teclas = self.sucesos().into_iter().filter_map(|s| match s {
            Suceso::Tecla(p) => Some(p),
            _ => None,
        });
        teclas.collect()
    }
}

fn mensaje(e: &Event, tipo: Atom) -> Option<ClientMessageEvent> {
    match e {
        Event::ClientMessage(m) if m.type_ == tipo => Some(*m),
        _ => None,
    }
}

const E: u8 = 18;
const A: u8 = 30;
const MAYUS: u8 = 42;
const CTRL: u8 = 29;
/// En un teclado latinoamericano, el acento agudo.
const ACENTO: u8 = 26;

// ---- Ventana -------------------------------------------------------------------------------------

#[test]
fn se_presenta_con_su_nombre_y_su_icono() {
    let mut p = Prueba::nueva();
    assert_eq!(p.v.medidas(), Medidas { an: ANCHO_INICIAL, al: ALTO_INICIAL, escala: 1.0 });
    assert_eq!(p.texto("WM_CLASS"), "sonus\0sonus\0");
    assert_eq!((p.texto("WM_NAME"), p.texto("_NET_WM_NAME")), ("Sonus".into(), "Sonus".into()));
    let protocolos = p.numeros("WM_PROTOCOLS");
    assert!(["WM_DELETE_WINDOW", "_NET_WM_PING"].iter().all(|a| protocolos.contains(&p.atomo(a))));
    assert_eq!(p.numeros("_NET_WM_PID"), [std::process::id()]);
    let icono = p.numeros("_NET_WM_ICON");
    assert_eq!(icono[..2], [48, 48]);
    assert_eq!(icono.len(), 2 + 48 * 48);
    p.v.titulo("Canción – Ñandú");
    p.v.enviar();
    p.v.c.sync().unwrap();
    assert_eq!(p.texto("_NET_WM_NAME"), "Canción – Ñandú");
    assert!(!p.v.estado().marco_propio);
}

#[test]
fn respeta_el_tamano_minimo_y_vuelve_a_su_lugar() {
    let marco = Marco { x: 100, y: 50, an: 1000, al: 720, maximizada: false };
    let mut p = Prueba::con(&Pedido { marco: Some(marco), ..Pedido::default() });
    p.v.minimo(720, 480);
    p.v.enviar();
    p.v.c.sync().unwrap();
    let pistas = WmSizeHints::get_normal_hints(&p.c, p.v.ventana).unwrap().reply().unwrap().unwrap();
    assert_eq!(pistas.min_size, Some((720, 480)));
    assert!(matches!(pistas.position, Some((WmSizeHintsSpecification::UserSpecified, 100, 50))));
    assert_eq!(pistas.win_gravity, Some(Gravity::STATIC));
    assert_eq!(p.v.lugar(), marco);
    // La persona la mueve y la estira.
    let cambio = ConfigureWindowAux::new().x(200).y(80).width(900).height(600);
    p.c.configure_window(p.v.ventana, &cambio).unwrap();
    let m = Medidas { an: 900, al: 600, escala: 1.0 };
    assert_eq!(p.sucesos().first(), Some(&Suceso::Tamano(m)));
    assert_eq!(p.v.medidas(), m);
    assert_eq!(p.v.lugar(), Marco { x: 200, y: 80, an: 900, al: 600, maximizada: false });
}

#[test]
fn no_se_abre_fuera_de_la_pantalla() {
    let marco = Marco { x: 3000, y: -900, an: 1000, al: 720, maximizada: false };
    let p = Prueba::con(&Pedido { marco: Some(marco), ..Pedido::default() });
    let pistas = WmSizeHints::get_normal_hints(&p.c, p.v.ventana).unwrap().reply().unwrap().unwrap();
    assert!(pistas.position.is_none());
    let lugar = p.v.lugar();
    assert_eq!((lugar.an, lugar.al), (1000, 720));
    assert!((0..ANCHO).contains(&lugar.x) && (0..ALTO).contains(&lugar.y));
}

#[test]
fn maximizada_recuerda_el_tamano_de_antes() {
    let marco = Marco { x: 10, y: 20, an: 1000, al: 720, maximizada: true };
    let mut p = Prueba::con(&Pedido { marco: Some(marco), ..Pedido::default() });
    let pedidos = p.numeros("_NET_WM_STATE");
    let [ancho, alto] = ["_NET_WM_STATE_MAXIMIZED_HORZ", "_NET_WM_STATE_MAXIMIZED_VERT"];
    assert!([ancho, alto].iter().all(|a| pedidos.contains(&p.atomo(a))));
    let llenar = ConfigureWindowAux::new().x(0).y(0).width(ANCHO as u32).height(ALTO as u32);
    p.c.configure_window(p.v.ventana, &llenar).unwrap();
    p.sucesos();
    assert!(p.v.estado().maximizada);
    assert_eq!(p.v.lugar(), marco);

    // Vuelve a su tamaño, y esta vez el tamaño llega antes que el estado.
    p.poner(p.v.ventana, "_NET_WM_STATE", &[]);
    p.sucesos();
    let suelta = ConfigureWindowAux::new().x(30).y(40).width(800).height(600);
    p.c.configure_window(p.v.ventana, &suelta).unwrap();
    p.sucesos();
    let suelta = Marco { x: 30, y: 40, an: 800, al: 600, maximizada: false };
    assert_eq!(p.v.lugar(), suelta);
    p.c.configure_window(p.v.ventana, &llenar).unwrap();
    p.sucesos();
    p.poner(p.v.ventana, "_NET_WM_STATE", &[ancho, alto]);
    let maximizada = Estado { maximizada: true, ..Estado::default() };
    assert_eq!(p.sucesos(), [Suceso::Estado(maximizada)]);
    assert_eq!(p.v.lugar(), Marco { maximizada: true, ..suelta });
    // A lo ancho solamente no es maximizada.
    p.poner(p.v.ventana, "_NET_WM_STATE", &[ancho]);
    assert_eq!(p.sucesos(), [Suceso::Estado(Estado::default())]);
}

#[test]
fn usa_la_escala_del_escritorio_y_sigue_sus_cambios() {
    let s = Servidor::nuevo();
    let c = s.conectar();
    let raiz = c.setup().roots[0].root;
    let recursos = |puntos: &str| {
        let texto = format!("Xcursor.size:\t24\nXft.dpi:\t{puntos}\nXft.hinting:\t1\n");
        let (propiedad, tipo) = (AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING);
        c.change_property8(PropMode::REPLACE, raiz, propiedad, tipo, texto.as_bytes()).unwrap();
        c.sync().unwrap();
    };
    recursos("120");
    let mut p = Prueba::en(s, &Pedido::default());
    let (an, al) = (ANCHO_INICIAL * 5 / 4, ALTO_INICIAL * 5 / 4);
    assert_eq!(p.v.medidas(), Medidas { an, al, escala: 1.25 });
    p.v.minimo(720, 480);
    p.v.enviar();
    p.v.c.sync().unwrap();
    let pistas = WmSizeHints::get_normal_hints(&p.c, p.v.ventana).unwrap().reply().unwrap().unwrap();
    assert_eq!(pistas.min_size, Some((900, 600)));
    assert_eq!((p.v.lugar().an, p.v.lugar().al), (ANCHO_INICIAL, ALTO_INICIAL));
    recursos("96");
    assert_eq!(p.sucesos(), [Suceso::Tamano(Medidas { an, al, escala: 1.0 })]);
    recursos("cualquiera");
    assert_eq!(p.sucesos(), []);
}

#[test]
fn cuenta_lo_que_le_pasa_a_la_ventana() {
    let mut p = Prueba::nueva();
    let base = Estado::default();
    assert_eq!(p.v.estado(), base);
    p.enfocar(p.v.ventana);
    assert_eq!(p.sucesos(), [Suceso::Estado(Estado { activa: true, ..base })]);
    // Un atajo del escritorio toma el teclado por un momento, pero la ventana sigue siendo la activa.
    let tomar = p.c.grab_keyboard(false, p.raiz, 0u32, GrabMode::ASYNC, GrabMode::ASYNC).unwrap();
    assert_eq!(tomar.reply().unwrap().status, GrabStatus::SUCCESS);
    p.c.ungrab_keyboard(0u32).unwrap();
    assert_eq!(p.sucesos(), []);
    p.enfocar(p.raiz);
    assert_eq!(p.sucesos(), [Suceso::Estado(base)]);

    p.poner(p.v.ventana, "_NET_WM_STATE", &["_NET_WM_STATE_HIDDEN"]);
    assert_eq!(p.sucesos(), [Suceso::Estado(Estado { oculta: true, ..base })]);
    p.poner(p.v.ventana, "_NET_WM_STATE", &[]);
    assert_eq!(p.sucesos(), [Suceso::Estado(base)]);
    // Sin un administrador que lo cuente, basta con que la tapen entera.
    p.mover(-1, -1);
    p.sucesos();
    let encima = p.otra(Rect::nuevo(0, 0, ANCHO, ALTO));
    assert_eq!(p.sucesos(), [Suceso::Estado(Estado { oculta: true, ..base })]);
    p.c.destroy_window(encima).unwrap();
    assert!(p.sucesos().contains(&Suceso::Estado(base)));

    p.mandar("WM_PROTOCOLS", [p.atomo("WM_DELETE_WINDOW"), 0, 0, 0, 0]);
    assert_eq!(p.sucesos(), [Suceso::Cerrar]);
}

#[test]
fn responde_que_sigue_viva() {
    let mut p = Prueba::nueva();
    p.escuchar_raiz();
    let ping = [p.atomo("_NET_WM_PING"), 1234, p.v.ventana, 0, 0];
    p.mandar("WM_PROTOCOLS", ping);
    let protocolos = p.atomo("WM_PROTOCOLS");
    let respuesta = p.oir(|e| mensaje(e, protocolos));
    assert_eq!((respuesta.window, respuesta.data.as_data32()), (p.raiz, ping));
}

#[test]
fn se_entera_de_que_se_cayo_el_escritorio() {
    let mut p = Prueba::nueva();
    p.s.proceso.kill().unwrap();
    p.s.proceso.wait().unwrap();
    let hasta = Instant::now() + Duration::from_secs(5);
    while p.v.atender(&mut Vec::new()).is_ok() {
        assert!(Instant::now() < hasta, "no se enteró");
        std::thread::sleep(Duration::from_millis(5));
    }
    p.v.enviar();
}

// ---- Dibujo --------------------------------------------------------------------------------------

#[test]
fn dibuja_solo_lo_que_cambio() {
    let mut p = Prueba::nueva();
    let todo = Rect::nuevo(0, 0, ANCHO_INICIAL, ALTO_INICIAL);
    assert_eq!(p.pintar(&[todo], 0x112233), [(todo, vec![todo])]);
    assert_eq!((p.pixel(0, 0), p.pixel(979, 699)), (0x112233, 0x112233));
    let (a, b) = (Rect::nuevo(10, 20, 30, 40), Rect::nuevo(970, 690, 100, 100));
    let visible = Rect::nuevo(970, 690, 10, 10);
    assert_eq!(p.pintar(&[a, b], 0x445566), [(a, vec![a]), (visible, vec![visible])]);
    assert_eq!((p.pixel(10, 20), p.pixel(39, 59), p.pixel(979, 699)), (0x445566, 0x445566, 0x445566));
    assert_eq!((p.pixel(9, 20), p.pixel(40, 59), p.pixel(969, 699)), (0x112233, 0x112233, 0x112233));
}

#[test]
fn una_ventana_enorme_se_dibuja_por_partes() {
    let mut p = Prueba::nueva();
    let (an, al) = (3840, 2160);
    p.c.configure_window(p.v.ventana, &ConfigureWindowAux::new().width(an as u32).height(al as u32)).unwrap();
    p.sucesos();
    let todo = Rect::nuevo(0, 0, an, al);
    let pedidas = p.pintar(&[todo], 0x336699);
    assert!(pedidas.iter().all(|(z, _)| z.an * z.al <= TROZO));
    assert_eq!(pedidas.iter().map(|(z, _)| z.al).sum::<i32>(), al);
    assert_eq!((p.pixel(0, 0), p.pixel(1100, 850)), (0x336699, 0x336699));
}

#[test]
fn no_dibuja_mas_seguido_de_lo_que_se_alcanza_a_ver() {
    let mut p = Prueba::nueva();
    assert!(p.v.lista());
    p.pintar(&[Rect::nuevo(0, 0, 5, 5)], 0);
    p.v.cuadro = reloj().mono;
    assert!(!p.v.lista());
    assert_eq!(p.v.plazo(), Some(p.v.cuadro + CUADRO_MS));
    std::thread::sleep(Duration::from_millis(CUADRO_MS + 2));
    assert!(p.v.lista());
    assert_eq!(p.v.plazo(), None);
}

#[test]
fn pide_repetir_lo_que_quedo_al_descubierto() {
    let mut p = Prueba::nueva();
    let lugar = p.v.lugar();
    let encima = p.otra(Rect::nuevo(lugar.x + 20, lugar.y + 30, 40, 50));
    p.sucesos();
    p.c.destroy_window(encima).unwrap();
    assert_eq!(p.sucesos(), [Suceso::Repintar(Rect::nuevo(20, 30, 40, 50))]);
}

// ---- Ratón ---------------------------------------------------------------------------------------

#[test]
fn cuenta_lo_que_hace_el_raton() {
    let mut p = Prueba::nueva();
    p.mover(10, 20);
    assert_eq!(p.sucesos(), [Suceso::Puntero(10, 20)]);
    p.mover(11, 21);
    p.mover(12, 22);
    p.mover(13, 23);
    assert_eq!(p.sucesos(), [Suceso::Puntero(13, 23)], "de varios seguidos vale el último");
    let mut vistos = Vec::new();
    for boton in [1, 2, 3, 8, 9] {
        p.boton(boton, true);
        p.boton(boton, false);
    }
    for s in p.sucesos() {
        if let Suceso::Boton { boton, abajo, cuando } = s {
            assert!(cuando > 0);
            vistos.push((boton, abajo));
        }
    }
    let ambos = |b| [(b, true), (b, false)];
    let esperados =
        [Boton::Izquierdo, Boton::Medio, Boton::Derecho, Boton::Atras].into_iter().flat_map(ambos);
    assert_eq!(vistos, esperados.collect::<Vec<_>>());
}

#[test]
fn la_rueda_cuenta_pasos_y_sabe_si_hay_ctrl() {
    let mut p = Prueba::nueva();
    p.enfocar(p.v.ventana);
    p.mover(10, 20);
    p.sucesos();
    for boton in [4, 5, 6, 7] {
        p.boton(boton, true);
        p.boton(boton, false);
    }
    let sin = Modos::default();
    assert_eq!(p.sucesos(), [Suceso::Rueda(1.0, sin), Suceso::Rueda(-1.0, sin)]);
    p.tecla(CTRL, true);
    p.sucesos();
    p.boton(4, true);
    p.boton(4, false);
    p.tecla(CTRL, false);
    assert_eq!(p.sucesos().first(), Some(&Suceso::Rueda(1.0, Modos { ctrl: true, ..sin })));
}

#[test]
fn al_arrastrar_hacia_afuera_no_suelta_lo_tomado() {
    let mut p = Prueba::nueva();
    p.mover(10, 20);
    p.boton(1, true);
    p.sucesos();
    p.mover(-30, 20);
    assert_eq!(p.sucesos(), [Suceso::Puntero(-30, 20)]);
    p.boton(1, false);
    let fin = p.sucesos();
    assert!(matches!(fin[..], [Suceso::Boton { boton: Boton::Izquierdo, abajo: false, .. }, Suceso::Salio]));
    p.mover(10, 20);
    p.sucesos();
    p.mover(-30, 20);
    assert_eq!(p.sucesos(), [Suceso::Salio]);
}

#[test]
fn pone_el_cursor_que_corresponde() {
    let mut p = Prueba::nueva();
    p.mover(10, 20);
    p.sucesos();
    p.c.xfixes_query_version(5, 0).unwrap().reply().unwrap();
    let cual = |p: &Prueba| p.c.xfixes_get_cursor_image().unwrap().reply().unwrap().cursor_serial;
    let puesto = |p: &mut Prueba, c| {
        p.v.cursor(c);
        p.sucesos();
        cual(p)
    };
    let flecha = puesto(&mut p, Cursor::Flecha);
    let mano = puesto(&mut p, Cursor::Mano);
    let texto = puesto(&mut p, Cursor::Texto);
    assert!(flecha != mano && mano != texto && texto != flecha);
    assert_eq!(puesto(&mut p, Cursor::Mano), mano, "no lo vuelve a cargar");
}

// ---- Teclado -------------------------------------------------------------------------------------

#[test]
fn escribe_con_acentos_y_mayusculas() {
    let s = Servidor::nuevo();
    s.teclado("latam");
    let mut p = Prueba::en(s, &Pedido::default());
    p.enfocar(p.v.ventana);
    p.sucesos();
    let pulsar = |p: &Prueba, codigo| {
        p.tecla(codigo, true);
        p.tecla(codigo, false);
    };
    pulsar(&p, A);
    p.tecla(MAYUS, true);
    pulsar(&p, A);
    p.tecla(MAYUS, false);
    pulsar(&p, ACENTO);
    pulsar(&p, E);
    let escrito: String = p.pulsaciones().into_iter().map(|t| t.texto).collect();
    assert_eq!(escrito, "aAé");
    p.tecla(CTRL, true);
    pulsar(&p, A);
    p.tecla(CTRL, false);
    let atajo = p.pulsaciones().pop().unwrap();
    assert_eq!((atajo.simbolo, atajo.texto.as_str(), atajo.modos.ctrl), (Simbolo::Letra('a'), "", true));
}

#[test]
fn sigue_los_cambios_de_distribucion() {
    let mut p = Prueba::nueva();
    p.enfocar(p.v.ventana);
    p.s.teclado("us,ru -option grp:shifts_toggle");
    p.sucesos();
    p.tecla(A, true);
    p.tecla(A, false);
    assert_eq!(p.pulsaciones()[0].texto, "a");
    // Las dos teclas de mayúsculas cambian de alfabeto.
    for (codigo, abajo) in [(MAYUS, true), (54, true), (54, false), (MAYUS, false), (A, true), (A, false)] {
        p.tecla(codigo, abajo);
    }
    let escrito: String = p.pulsaciones().into_iter().map(|t| t.texto).collect();
    assert_eq!(escrito, "ф");
    p.s.teclado("de");
    p.sucesos();
    p.tecla(39, true);
    p.tecla(39, false);
    assert_eq!(p.pulsaciones()[0].texto, "ö");
}

#[test]
fn distingue_las_teclas_repetidas() {
    let mut p = Prueba::nueva();
    p.enfocar(p.v.ventana);
    p.c.xkb_use_extension(1, 0).unwrap().reply().unwrap();
    p.sucesos();
    p.tecla(A, true);
    p.c.sync().unwrap();
    std::thread::sleep(Duration::from_millis(900));
    p.tecla(A, false);
    let teclas = p.pulsaciones();
    assert!(teclas.len() > 2, "{}", teclas.len());
    assert!(!teclas[0].repetida && teclas[1..].iter().all(|t| t.repetida));
    p.tecla(A, true);
    p.tecla(A, false);
    assert!(!p.pulsaciones()[0].repetida);
}

// ---- Portapapeles --------------------------------------------------------------------------------

/// Pide lo copiado como lo haría otro programa.
fn pedir(p: &mut Prueba, ventana: Window, tipo: &str) -> Option<GetPropertyReply> {
    let (seleccion, tipo, donde) = (p.atomo("CLIPBOARD"), p.atomo(tipo), p.atomo("DESTINO"));
    p.c.convert_selection(ventana, seleccion, tipo, donde, 0u32).unwrap();
    p.c.sync().unwrap();
    let llego = p.oir(|e| if let Event::SelectionNotify(n) = e { Some(n.property) } else { None });
    (llego != x11rb::NONE).then(|| p.propiedad(ventana, "DESTINO"))
}

#[test]
fn copia_para_los_demas_y_para_si_misma() {
    let mut p = Prueba::nueva();
    let otra = p.otra(Rect::nuevo(0, 0, 5, 5));
    p.v.copiar("Ñandú");
    p.v.enviar();
    p.v.pegar();
    assert_eq!(p.sucesos(), [Suceso::Pegado("Ñandú".into())]);
    for tipo in ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain", "TEXT"] {
        assert_eq!(pedir(&mut p, otra, tipo).unwrap().value, "Ñandú".as_bytes(), "{tipo}");
    }
    assert_eq!(pedir(&mut p, otra, "STRING").unwrap().value, b"\xD1and\xFA", "STRING es latín 1");
    let tipos: Vec<u32> = pedir(&mut p, otra, "TARGETS").unwrap().value32().unwrap().collect();
    assert!(["TARGETS", "UTF8_STRING", "STRING"].iter().all(|t| tipos.contains(&p.atomo(t))));
    assert!(pedir(&mut p, otra, "image/png").is_none());
    // Otro programa copia algo: lo anterior ya no se entrega.
    p.c.set_selection_owner(otra, p.atomo("CLIPBOARD"), 0u32).unwrap();
    p.sucesos();
    assert!(p.v.copiado.is_none());
}

#[test]
fn pega_lo_que_copio_otro_programa() {
    let mut p = Prueba::nueva();
    let otra = p.otra(Rect::nuevo(0, 0, 5, 5));
    p.c.set_selection_owner(otra, p.atomo("CLIPBOARD"), 0u32).unwrap();
    p.c.sync().unwrap();
    // Uno antiguo, que solo sabe entregar latín 1.
    let (antiguo, moderno) = (p.atomo("STRING"), p.atomo("UTF8_STRING"));
    for (sabe, entrega) in [(moderno, "Señal".as_bytes()), (antiguo, b"Se\xF1al")] {
        p.v.pegar();
        loop {
            let pedido = p.oir(|e| if let Event::SelectionRequest(r) = e { Some(*r) } else { None });
            let bien = pedido.target == sabe;
            if bien {
                p.c.change_property8(PropMode::REPLACE, pedido.requestor, pedido.property, sabe, entrega)
                    .unwrap();
            }
            let aviso = SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: pedido.time,
                requestor: pedido.requestor,
                selection: pedido.selection,
                target: pedido.target,
                property: if bien { pedido.property } else { x11rb::NONE },
            };
            p.c.send_event(false, pedido.requestor, EventMask::NO_EVENT, aviso).unwrap();
            p.c.sync().unwrap();
            if bien {
                break;
            }
        }
        assert_eq!(p.sucesos(), [Suceso::Pegado("Señal".into())]);
    }
}

#[test]
fn sin_nada_copiado_no_pega_nada() {
    let mut p = Prueba::nueva();
    p.v.pegar();
    assert_eq!(p.sucesos(), []);
}

// ---- Pasar adelante ------------------------------------------------------------------------------

/// Los anuncios de arranque vienen repartidos en mensajes de 20 letras.
fn anuncio(p: &mut Prueba) -> String {
    let (primero, resto) = (p.atomo("_NET_STARTUP_INFO_BEGIN"), p.atomo("_NET_STARTUP_INFO"));
    let mut texto = p.oir(|e| mensaje(e, primero)).data.as_data8().to_vec();
    while !texto.contains(&0) {
        texto.extend(p.oir(|e| mensaje(e, resto)).data.as_data8());
    }
    let fin = texto.iter().position(|b| *b == 0).unwrap();
    String::from_utf8(texto[..fin].to_vec()).unwrap()
}

#[test]
fn presenta_el_permiso_con_que_la_abrieron() {
    let s = Servidor::nuevo();
    let c = s.conectar();
    let raiz = c.setup().roots[0].root;
    let id = "plasmashell-77-equipo-12_TIME4567";
    let mut p = {
        let mascara = EventMask::PROPERTY_CHANGE | EventMask::SUBSTRUCTURE_NOTIFY;
        c.change_window_attributes(raiz, &ChangeWindowAttributesAux::new().event_mask(mascara)).unwrap();
        c.sync().unwrap();
        let v = X11::con(s.conectar(), 0, &Pedido { permiso: Some(id), ..Pedido::default() }).unwrap();
        Prueba { v, c, raiz, s }
    };
    assert_eq!(p.texto("_NET_STARTUP_ID"), id);
    assert_eq!(p.numeros("_NET_WM_USER_TIME"), [4567]);
    assert_eq!(anuncio(&mut p), format!("remove: ID={id}"));
}

#[test]
fn pasa_adelante_con_el_permiso_de_quien_lo_pidio() {
    let mut p = Prueba::nueva();
    p.escuchar_raiz();
    let activar = p.atomo("_NET_ACTIVE_WINDOW");
    p.v.traer(None);
    let m = p.oir(|e| mensaje(e, activar));
    assert_eq!((m.window, m.data.as_data32()[0]), (p.v.ventana, 2), "lo pidió la persona");
    p.v.traer(Some("otra_TIME99"));
    let m = p.oir(|e| mensaje(e, activar));
    assert_eq!(m.data.as_data32()[..2], [1, 99]);
    assert_eq!(anuncio(&mut p), "remove: ID=otra_TIME99");
    // El navegador recibe la hora de lo último que hizo la persona.
    p.mover(10, 20);
    p.boton(1, true);
    p.boton(1, false);
    p.sucesos();
    let permiso = p.v.permiso().unwrap();
    assert_eq!(hora_de(&permiso), Some(p.v.hora));
    assert!(p.v.hora > 0);
}

#[test]
fn cuenta_como_debe_verse_su_barra_de_titulo() {
    let mut p = Prueba::nueva();
    for (oscura, variante, colores) in
        [(true, "dark", "/casa/Bibliotéca/oscuro.colors"), (false, "light", "/casa/claro.colors")]
    {
        p.v.vestir(oscura, Some(colores));
        p.v.enviar();
        p.v.c.sync().unwrap();
        assert_eq!(p.texto("_GTK_THEME_VARIANT"), variante);
        // KWin solo la lee si es de este tipo.
        let esquema = p.propiedad(p.v.ventana, "_KDE_NET_WM_COLOR_SCHEME");
        assert_eq!((esquema.type_, esquema.format), (AtomEnum::STRING.into(), 8));
        assert_eq!(esquema.value, colores.as_bytes());
    }
}

#[test]
fn sin_archivo_de_colores_no_nombra_ninguno() {
    let mut p = Prueba::nueva();
    p.v.vestir(true, None);
    p.v.enviar();
    p.v.c.sync().unwrap();
    assert_eq!(p.texto("_GTK_THEME_VARIANT"), "dark");
    assert_eq!(p.propiedad(p.v.ventana, "_KDE_NET_WM_COLOR_SCHEME").type_, NONE);
}
