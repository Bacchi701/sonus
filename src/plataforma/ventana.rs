//! La ventana principal y su campo de texto. Existe solo mientras está abierta.
//!
//! Aquí se traducen los mensajes de Windows a llamadas del núcleo. Las funciones que provocan otros
//! mensajes se llaman siempre sin tener prestado el estado: Windows entra por la misma puerta.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{
    APPCOMMAND_BROWSER_BACKWARD, APPCOMMAND_MEDIA_NEXTTRACK, APPCOMMAND_MEDIA_PAUSE, APPCOMMAND_MEDIA_PLAY,
    APPCOMMAND_MEDIA_PLAY_PAUSE, APPCOMMAND_MEDIA_PREVIOUSTRACK, APPCOMMAND_MEDIA_STOP, MK_CONTROL,
};
use windows_sys::Win32::UI::Controls::{
    EM_GETSEL, EM_LIMITTEXT, EM_REPLACESEL, EM_SETMARGINS, EM_SETPASSWORDCHAR, EM_SETSEL, WM_MOUSELEAVE,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

use super::anfitrion::{atender, con};
use super::dibujo::{Taller, a_rect, colorref, de_rect, sugerencia};
use super::sistema::{ancho, reloj};
use crate::nucleo::ajustes::Marco;
use crate::nucleo::app::entrada::Tecla;
use crate::nucleo::app::{Accion, App, Comando, Foco, NOMBRE, Sucio};
use crate::nucleo::biblioteca::Seccion;
use crate::nucleo::distribucion::{ALTO_INICIAL, ALTO_MINIMO, ANCHO_INICIAL, ANCHO_MINIMO, Medidas};
use crate::nucleo::escena::Fuente;
use crate::nucleo::geometria::Rect;
use crate::nucleo::pantalla::{Campo, Escena, componer};
use crate::nucleo::tema::Tema;

pub const CLASE: PCWSTR = w!("Sonus.Ventana");
const ESTILO: u32 = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
const TEXTO_MAXIMO: usize = 512;
const TAPADO: usize = 0x25CF;

pub struct Ventana {
    pub hwnd: HWND,
    pub campo: HWND,
    taller: Taller,
    tema: Tema,
    pincel: HBRUSH,
    escena: Option<Escena>,
    /// Algo cambió desde la última vez que se armó la escena.
    por_componer: bool,
    campo_puesto: Option<Campo>,
    /// La app está escribiendo en el campo, no la persona.
    escribiendo: bool,
    /// Al volver a la ventana, el cursor vuelve al campo.
    volver_al_campo: bool,
    vigilando_salida: bool,
}

impl Drop for Ventana {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.pincel) };
    }
}

// ---- Crear y destruir -------------------------------------------------------------------------

/// Procedimiento original de los campos de texto de Windows.
static mut EDITAR: WNDPROC = None;

pub fn registrar(icono: HICON, icono_chico: HICON) {
    unsafe {
        let clase = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(procesar),
            hInstance: GetModuleHandleW(null()),
            hIcon: icono,
            hIconSm: icono_chico,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: CLASE,
            ..Default::default()
        };
        RegisterClassExW(&clase);
    }
}

pub fn escala_de(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0
}

pub fn medidas_de(hwnd: HWND) -> Medidas {
    let mut r = RECT::default();
    unsafe { GetClientRect(hwnd, &mut r) };
    Medidas { an: r.right, al: r.bottom, escala: escala_de(hwnd) }
}

/// Tamaño de ventana que deja este espacio útil, en puntos.
fn tamano_para(hwnd: HWND, an: i32, al: i32) -> (i32, i32) {
    let escala = escala_de(hwnd);
    let mut r =
        RECT { left: 0, top: 0, right: (an as f32 * escala) as i32, bottom: (al as f32 * escala) as i32 };
    unsafe { AdjustWindowRectExForDpi(&mut r, ESTILO, 0, 0, (escala * 96.0).round() as u32) };
    (r.right - r.left, r.bottom - r.top)
}

impl Ventana {
    /// Crea la ventana sin mostrarla todavía.
    pub fn crear(marco: Option<Marco>, tema: Tema) -> Option<Self> {
        unsafe {
            let modulo = GetModuleHandleW(null());
            let titulo = ancho(NOMBRE);
            let hwnd = CreateWindowExW(
                0,
                CLASE,
                titulo.as_ptr(),
                ESTILO,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                null_mut(),
                null_mut(),
                modulo,
                null(),
            );
            if hwnd.is_null() {
                return None;
            }
            colocar(hwnd, marco);
            let campo = CreateWindowExW(
                0,
                w!("EDIT"),
                null(),
                WS_CHILD | ES_AUTOHSCROLL as u32,
                0,
                0,
                0,
                0,
                hwnd,
                null_mut(),
                modulo,
                null(),
            );
            let anterior = SetWindowLongPtrW(campo, GWLP_WNDPROC, procesar_campo as *const () as isize);
            EDITAR = std::mem::transmute::<isize, WNDPROC>(anterior);
            SendMessageW(campo, EM_LIMITTEXT, TEXTO_MAXIMO, 0);
            vestir_marco(hwnd, &tema);
            let taller = Taller::nuevo(escala_de(hwnd));
            SendMessageW(campo, WM_SETFONT, taller.letra(Fuente::Cuerpo) as usize, 0);
            SendMessageW(campo, EM_SETMARGINS, (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize, 0);
            Some(Self {
                hwnd,
                campo,
                taller,
                tema,
                pincel: CreateSolidBrush(colorref(tema.campo)),
                escena: None,
                por_componer: true,
                campo_puesto: None,
                escribiendo: false,
                volver_al_campo: false,
                vigilando_salida: false,
            })
        }
    }

    pub fn cambiar_tema(&mut self, tema: Tema) {
        if self.tema == tema {
            return;
        }
        self.tema = tema;
        self.por_componer = true;
        unsafe {
            DeleteObject(self.pincel);
            self.pincel = CreateSolidBrush(colorref(tema.campo));
            vestir_marco(self.hwnd, &tema);
            InvalidateRect(self.hwnd, null(), 0);
            InvalidateRect(self.campo, null(), 1);
        }
    }

    /// Pide a Windows que mande a dibujar las partes que cambiaron.
    pub fn ensuciar(&mut self, app: &App, sucio: Sucio) {
        if sucio == Sucio::default() {
            return;
        }
        self.por_componer = true;
        let Some(d) = app.distribucion().filter(|_| sucio != Sucio::TODO) else {
            unsafe { InvalidateRect(self.hwnd, null(), 0) };
            return;
        };
        let columna = |r: Option<Rect>| r.unwrap_or_default();
        let partes = [
            (Sucio::AVANCE, d.avance),
            // El tiempo que acompaña al puntero flota un poco más arriba.
            (Sucio::BANDA, Rect { y: d.banda.y - d.m.p(36), al: d.banda.al + d.m.p(36), ..d.banda }),
            (Sucio::BIBLIOTECA, columna(d.biblioteca)),
            (Sucio::PANEL, columna(d.panel)),
        ];
        for (parte, r) in partes {
            if sucio.tiene(parte) && !r.vacio() {
                unsafe { InvalidateRect(self.hwnd, &a_rect(r), 0) };
            }
        }
    }

    pub fn pintar(&mut self, app: &App, dc: HDC, sucia: Rect) {
        if self.por_componer || self.escena.is_none() {
            self.escena = componer(app, &self.tema, &self.taller, reloj());
            self.por_componer = false;
        }
        if let Some(escena) = &self.escena {
            self.taller.ajustar(escena.d.m.an);
            self.taller.pintar(dc, escena, sucia);
        }
    }

    fn en(&self, x: i32, y: i32) -> Option<Accion> {
        self.escena.as_ref()?.en(x, y)
    }

    /// Dónde está dibujada la fila elegida, para abrir su menú con el teclado.
    fn lugar_elegido(&self, app: &App) -> Option<Rect> {
        let buscada = match app.foco {
            Foco::Panel => Accion::Fila(app.panel.elegida?),
            Foco::Biblioteca => Accion::FilaBiblioteca(app.biblioteca.elegida?),
        };
        self.escena.as_ref()?.zonas.iter().find(|z| z.accion == buscada).map(|z| z.r)
    }
}

/// La vuelve a dejar donde estaba, o centrada la primera vez.
unsafe fn colocar(hwnd: HWND, marco: Option<Marco>) {
    let mut lugar = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    GetWindowPlacement(hwnd, &mut lugar);
    lugar.showCmd = SW_HIDE as u32;
    lugar.flags = 0;
    if let Some(m) = marco {
        lugar.rcNormalPosition = RECT { left: m.x, top: m.y, right: m.x + m.an, bottom: m.y + m.al };
    } else {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY), &mut info);
        let libre = de_rect(&info.rcWork);
        let (an, al) = tamano_para(hwnd, ANCHO_INICIAL, ALTO_INICIAL);
        // Las coordenadas de esta función parten en la zona libre de la pantalla.
        let r = Rect::nuevo(0, 0, libre.an, libre.al).centrado(an.min(libre.an), al.min(libre.al));
        lugar.rcNormalPosition = a_rect(r);
    }
    SetWindowPlacement(hwnd, &lugar);
}

/// La barra de título sigue los colores de la biblioteca, que queda justo debajo.
unsafe fn vestir_marco(hwnd: HWND, tema: &Tema) {
    let atributos = [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(tema.oscuro)),
        (DWMWA_CAPTION_COLOR, colorref(tema.fondo)),
        (DWMWA_TEXT_COLOR, colorref(tema.suave)),
    ];
    for (cual, valor) in atributos {
        // Las versiones que no conocen un atributo lo ignoran.
        DwmSetWindowAttribute(hwnd, cual as u32, &valor as *const u32 as _, 4);
    }
}

pub fn marco_de(hwnd: HWND) -> Option<Marco> {
    let mut lugar = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    if unsafe { GetWindowPlacement(hwnd, &mut lugar) } == 0 {
        return None;
    }
    let r = de_rect(&lugar.rcNormalPosition);
    let maximizada = lugar.showCmd == SW_SHOWMAXIMIZED as u32
        || lugar.showCmd == SW_SHOWMINIMIZED as u32 && lugar.flags & WPF_RESTORETOMAXIMIZED != 0;
    (r.an > 0 && r.al > 0).then_some(Marco { x: r.x, y: r.y, an: r.an, al: r.al, maximizada })
}

// ---- Campo de texto ---------------------------------------------------------------------------

fn ventana<R>(f: impl FnOnce(&mut Ventana, &mut App) -> R) -> Option<R> {
    con(|a| a.ventana.as_mut().map(|v| f(v, &mut a.app))).flatten()
}

/// Escribe en el campo sin que parezca que lo hizo la persona.
pub fn escribir_en_campo(texto: &str) {
    let Some(campo) = ventana(|v, _| {
        v.escribiendo = true;
        v.campo
    }) else {
        return;
    };
    let datos = ancho(texto);
    unsafe {
        SetWindowTextW(campo, datos.as_ptr());
        SendMessageW(campo, EM_SETSEL, datos.len(), datos.len() as isize);
    }
    ventana(|v, _| v.escribiendo = false);
}

pub fn enfocar_campo() {
    // En la vista angosta el buscador puede no haberse dibujado todavía.
    let Some((hwnd, campo)) = ventana(|v, _| (v.hwnd, v.campo)) else { return };
    unsafe {
        UpdateWindow(hwnd);
        if IsWindowVisible(campo) != 0 {
            SetFocus(campo);
            SendMessageW(campo, EM_SETSEL, 0, -1);
        }
    }
}

pub fn soltar_campo() {
    if let Some((hwnd, campo)) = ventana(|v, _| (v.hwnd, v.campo)) {
        unsafe {
            if GetFocus() == campo {
                SetFocus(hwnd);
            }
        }
    }
}

/// El campo de un cuadro no se suelta: con él abierto no hay otra cosa donde escribir.
fn preguntando() -> bool {
    ventana(|_, app| app.cuadro.is_some()).unwrap_or(false)
}

fn texto_del_campo(campo: HWND) -> String {
    let mut buf = [0_u16; TEXTO_MAXIMO + 1];
    let n = unsafe { GetWindowTextW(campo, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Mueve el campo de texto a donde lo dejó la última escena.
fn acomodar_campo() {
    let cambio = ventana(|v, app| {
        let nuevo = v.escena.as_ref().and_then(|e| e.campo);
        if nuevo == v.campo_puesto {
            return None;
        }
        let antes = std::mem::replace(&mut v.campo_puesto, nuevo);
        let otro = antes.map(|a| a.cual) != nuevo.map(|n| n.cual);
        let texto = nuevo.filter(|_| otro).map(|n| app.texto_de(n.cual).to_string());
        Some((v.hwnd, v.campo, nuevo, texto))
    });
    let Some(Some((hwnd, campo, nuevo, texto))) = cambio else { return };
    unsafe {
        let Some(c) = nuevo else {
            if GetFocus() == campo {
                SetFocus(hwnd);
            }
            ShowWindow(campo, SW_HIDE);
            // Pudo tener la clave. Cuando vuelva a hacer falta se llena de nuevo.
            escribir_en_campo("");
            return;
        };
        if let Some(texto) = texto {
            SendMessageW(campo, EM_SETPASSWORDCHAR, if c.secreto { TAPADO } else { 0 }, 0);
            escribir_en_campo(&texto);
        }
        let quieto = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_SHOWWINDOW;
        SetWindowPos(campo, null_mut(), c.r.x, c.r.y, c.r.an, c.r.al, quieto);
        InvalidateRect(campo, null(), 1);
    }
}

unsafe extern "system" fn procesar_campo(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_KEYDOWN => {
            let tecla = w as u16;
            let ctrl = pulsada(VK_CONTROL);
            match tecla {
                VK_A if ctrl => {
                    SendMessageW(h, EM_SETSEL, 0, -1);
                    return 0;
                }
                // La misma pulsación que abrió un cuadro no debe aceptarlo.
                VK_RETURN if l & 1 << 30 != 0 => return 0,
                VK_RETURN => {
                    ventana(|v, app| {
                        if let Some(c) = v.campo_puesto {
                            app.intro_en_campo(c.cual, reloj());
                        }
                    });
                    atender();
                    return 0;
                }
                VK_ESCAPE if texto_del_campo(h).is_empty() && !preguntando() => {
                    SetFocus(GetParent(h));
                    return 0;
                }
                VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_TAB if !preguntando() => {
                    SetFocus(GetParent(h));
                    con(|a| a.app.foco = Foco::Panel);
                    return if tecla == VK_TAB { 0 } else { SendMessageW(GetParent(h), m, w, l) };
                }
                VK_ESCAPE | VK_F5 | VK_BROWSER_BACK => return SendMessageW(GetParent(h), m, w, l),
                _ if ctrl && matches!(tecla, VK_F | VK_K | VK_L | VK_E | VK_1 | VK_2 | VK_3) => {
                    return SendMessageW(GetParent(h), m, w, l);
                }
                _ => {}
            }
        }
        WM_CHAR => match w {
            // Ctrl+Retroceso borra una palabra, como en los campos modernos.
            0x7F => {
                borrar_palabra(h);
                return 0;
            }
            // Estas teclas ya se atendieron arriba; el campo solo haría sonar un aviso.
            0x01 | 0x05 | 0x06 | 0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x1B => return 0,
            _ => {}
        },
        _ => {}
    }
    let r = CallWindowProcW(EDITAR, h, m, w, l);
    if m == WM_PAINT && GetWindowTextLengthW(h) == 0 {
        ventana(|v, _| {
            if let Some(c) = v.campo_puesto {
                let mut r = RECT::default();
                GetClientRect(h, &mut r);
                sugerencia(h, v.taller.letra(Fuente::Cuerpo), c.sugerencia, v.tema.suave, &mut r);
            }
        });
    }
    r
}

unsafe fn borrar_palabra(h: HWND) {
    let (mut desde, mut hasta) = (0_u32, 0_u32);
    SendMessageW(h, EM_GETSEL, &mut desde as *mut u32 as usize, &mut hasta as *mut u32 as isize);
    if desde == hasta {
        let mut buf = [0_u16; TEXTO_MAXIMO + 1];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) as u32;
        let espacio = |i: u32| buf[i as usize - 1] == b' ' as u16;
        desde = desde.min(n);
        while desde > 0 && espacio(desde) {
            desde -= 1;
        }
        while desde > 0 && !espacio(desde) {
            desde -= 1;
        }
        SendMessageW(h, EM_SETSEL, desde as usize, hasta as isize);
    }
    SendMessageW(h, EM_REPLACESEL, 1, w!("") as isize);
}

// ---- Teclado ----------------------------------------------------------------------------------

fn pulsada(tecla: u16) -> bool {
    unsafe { GetKeyState(tecla as i32) < 0 }
}

fn tecla_de(tecla: u16, ctrl: bool, alt: bool) -> Option<Tecla> {
    Some(match (tecla, ctrl, alt) {
        (VK_LEFT, false, true) | (VK_BROWSER_BACK, ..) | (VK_BACK, false, false) => Tecla::Atras,
        (_, _, true) => return None,
        (VK_UP, true, _) => Tecla::SubirVolumen,
        (VK_DOWN, true, _) => Tecla::BajarVolumen,
        (VK_RIGHT, true, _) => Tecla::Siguiente,
        (VK_LEFT, true, _) => Tecla::Anterior,
        (VK_F | VK_K | VK_L | VK_E, true, _) => Tecla::Buscar,
        (VK_R, true, _) | (VK_F5, ..) => Tecla::Recargar,
        (VK_1, true, _) => Tecla::Seccion(Seccion::TODAS[0]),
        (VK_2, true, _) => Tecla::Seccion(Seccion::TODAS[1]),
        (VK_3, true, _) => Tecla::Seccion(Seccion::TODAS[2]),
        (_, true, _) => return None,
        (VK_UP, ..) => Tecla::Arriba,
        (VK_DOWN, ..) => Tecla::Abajo,
        (VK_PRIOR, ..) => Tecla::PaginaArriba,
        (VK_NEXT, ..) => Tecla::PaginaAbajo,
        (VK_HOME, ..) => Tecla::Inicio,
        (VK_END, ..) => Tecla::Fin,
        (VK_RETURN, ..) => Tecla::Intro,
        (VK_SPACE, ..) => Tecla::Espacio,
        (VK_TAB | VK_LEFT | VK_RIGHT, ..) => Tecla::OtraColumna,
        (VK_ESCAPE, ..) => Tecla::Escape,
        _ => return None,
    })
}

// ---- Mensajes ---------------------------------------------------------------------------------

fn punto(l: LPARAM) -> (i32, i32) {
    ((l & 0xFFFF) as i16 as i32, (l >> 16 & 0xFFFF) as i16 as i32)
}

fn alta(w: WPARAM) -> u16 {
    (w >> 16 & 0xFFFF) as u16
}

/// Le pasa un suceso a la app con lo que hay bajo ese punto y atiende las consecuencias.
fn con_raton(x: i32, y: i32, f: impl FnOnce(&mut App, Option<Accion>)) {
    ventana(|v, app| f(app, v.en(x, y)));
    atender();
}

unsafe extern "system" fn procesar(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            let mut hoja = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut hoja);
            ventana(|v, app| v.pintar(app, dc, de_rect(&hoja.rcPaint)));
            EndPaint(h, &hoja);
            acomodar_campo();
            con(|a| a.pedir_caratulas());
        }
        WM_ERASEBKGND => return 1,
        WM_SIZE => {
            let minimizada = w as u32 == SIZE_MINIMIZED;
            ventana(|_, app| {
                app.oculta = minimizada;
                if !minimizada {
                    app.redimensionar(medidas_de(h), reloj());
                }
            });
            atender();
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(l as *mut MINMAXINFO);
            let (an, al) = tamano_para(h, ANCHO_MINIMO, ALTO_MINIMO);
            info.ptMinTrackSize = POINT { x: an, y: al };
        }
        WM_DPICHANGED => {
            let r = *(l as *const RECT);
            let taller = Taller::nuevo((w & 0xFFFF) as f32 / 96.0);
            let campo = ventana(|v, _| {
                v.taller = taller;
                v.por_componer = true;
                v.campo_puesto = None;
                (v.campo, v.taller.letra(Fuente::Cuerpo) as usize)
            });
            if let Some((campo, letra)) = campo {
                SendMessageW(campo, WM_SETFONT, letra, 1);
            }
            let quieto = SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, quieto);
            ventana(|_, app| app.redimensionar(medidas_de(h), reloj()));
            atender();
        }

        WM_MOUSEMOVE => {
            let (x, y) = punto(l);
            let vigilar = ventana(|v, _| !std::mem::replace(&mut v.vigilando_salida, true));
            if vigilar == Some(true) {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut t);
            }
            con_raton(x, y, |app, que| app.mover(x, y, que, reloj()));
        }
        WM_MOUSELEAVE => {
            ventana(|v, app| {
                v.vigilando_salida = false;
                app.salio_puntero();
            });
            atender();
        }
        WM_LBUTTONDOWN => {
            let (x, y) = punto(l);
            if !preguntando() {
                SetFocus(h);
            }
            SetCapture(h);
            con_raton(x, y, |app, que| app.pulsar(que, x, y, reloj()));
        }
        WM_LBUTTONDBLCLK => {
            let (x, y) = punto(l);
            SetCapture(h);
            con_raton(x, y, |app, que| app.doble_clic(que, reloj()));
        }
        // Soltar el botón suelta la captura, y eso termina el arrastre.
        WM_LBUTTONUP => {
            ReleaseCapture();
        }
        WM_CAPTURECHANGED => {
            con(|a| a.app.soltar(reloj()));
            atender();
        }
        WM_XBUTTONUP => {
            if alta(w) == XBUTTON1 {
                con(|a| a.app.tecla(Tecla::Atras, reloj()));
                atender();
            }
            return 1;
        }
        WM_MOUSEWHEEL => {
            let (x, y) = punto(l);
            let mut p = POINT { x, y };
            ScreenToClient(h, &mut p);
            let pasos = alta(w) as i16 as f32 / WHEEL_DELTA as f32;
            // Con Ctrl, la rueda siempre es el volumen.
            let y = if w as u32 & MK_CONTROL != 0 { 1 } else { p.y };
            con(|a| a.app.rueda(p.x, y, pasos, reloj()));
            // Lo que quedó bajo el puntero ya es otra fila.
            con_raton(p.x, p.y, |app, que| app.mover(p.x, p.y, que, reloj()));
        }
        WM_CONTEXTMENU => {
            let teclado = l == -1;
            let mut p = POINT::default();
            if teclado {
                let lugar = ventana(|v, app| v.lugar_elegido(app)).flatten();
                let Some(r) = lugar else { return 0 };
                p = POINT { x: r.x + r.an.min(r.al * 2), y: r.y + r.al / 2 };
                ClientToScreen(h, &mut p);
                con(|a| a.app.tecla(Tecla::Menu, reloj()));
            } else {
                (p.x, p.y) = punto(l);
                let mut dentro = p;
                ScreenToClient(h, &mut dentro);
                ventana(|v, app| app.menu(v.en(dentro.x, dentro.y)));
            }
            con(|a| a.punto_menu = p);
            atender();
        }
        WM_SETCURSOR if l as u32 & 0xFFFF == HTCLIENT => {
            let mut p = POINT::default();
            GetCursorPos(&mut p);
            ScreenToClient(h, &mut p);
            let enlace = ventana(|v, _| {
                matches!(v.en(p.x, p.y), Some(Accion::VerAlbum | Accion::VerArtista | Accion::VerContexto))
            });
            if enlace != Some(true) || w != h as usize {
                return DefWindowProcW(h, m, w, l);
            }
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            return 1;
        }

        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let tecla = tecla_de(w as u16, pulsada(VK_CONTROL), m == WM_SYSKEYDOWN);
            // Mantener pulsada la barra no debe alternar sin parar.
            let repetida = l & 1 << 30 != 0;
            match tecla {
                Some(Tecla::Espacio | Tecla::Intro) if repetida => {}
                Some(t) => {
                    con(|a| a.app.tecla(t, reloj()));
                    atender();
                }
                None => return DefWindowProcW(h, m, w, l),
            }
        }
        // Empezar a escribir es empezar a buscar.
        WM_CHAR if w > 0x20 && w != 0x7F && !pulsada(VK_CONTROL) => {
            let campo = ventana(|v, app| {
                let hay = v.campo_puesto.is_some_and(|c| c.cual == crate::nucleo::app::Cual::Buscador);
                (hay && !app.en_asistente()).then_some(v.campo)
            });
            if let Some(Some(campo)) = campo {
                SetFocus(campo);
                SendMessageW(campo, m, w, l);
            }
        }
        WM_APPCOMMAND => {
            let comando = match alta(l as usize) as u32 & 0xFFF {
                APPCOMMAND_MEDIA_PLAY_PAUSE | APPCOMMAND_MEDIA_PLAY | APPCOMMAND_MEDIA_PAUSE => {
                    Comando::Alternar
                }
                APPCOMMAND_MEDIA_NEXTTRACK => Comando::Siguiente,
                APPCOMMAND_MEDIA_PREVIOUSTRACK => Comando::Anterior,
                APPCOMMAND_MEDIA_STOP => Comando::Detener,
                APPCOMMAND_BROWSER_BACKWARD => {
                    con(|a| a.app.tecla(Tecla::Atras, reloj()));
                    atender();
                    return 1;
                }
                _ => return DefWindowProcW(h, m, w, l),
            };
            con(|a| a.app.comando(comando, reloj()));
            atender();
            return 1;
        }

        WM_COMMAND if l != 0 => match alta(w) as u32 {
            EN_CHANGE => {
                let campo = l as HWND;
                let texto = texto_del_campo(campo);
                InvalidateRect(campo, null(), 1);
                ventana(|v, app| {
                    if let Some(c) = v.campo_puesto.filter(|_| !v.escribiendo) {
                        app.escribio(c.cual, &texto, reloj());
                    }
                });
                atender();
            }
            EN_SETFOCUS | EN_KILLFOCUS => {
                ventana(|v, app| {
                    app.campo_enfocado = alta(w) as u32 == EN_SETFOCUS;
                    v.ensuciar(app, Sucio::TODO);
                });
            }
            _ => {}
        },
        WM_CTLCOLOREDIT => {
            let pincel = ventana(|v, _| {
                SetTextColor(w as HDC, colorref(v.tema.texto));
                SetBkColor(w as HDC, colorref(v.tema.campo));
                v.pincel
            });
            return pincel.map_or_else(|| DefWindowProcW(h, m, w, l), |p| p as LRESULT);
        }
        WM_ACTIVATE => {
            if w & 0xFFFF == WA_INACTIVE as usize {
                ventana(|v, _| v.volver_al_campo = GetFocus() == v.campo);
            }
            return DefWindowProcW(h, m, w, l);
        }
        WM_SETFOCUS => {
            if let Some(Some(campo)) = ventana(|v, _| {
                std::mem::take(&mut v.volver_al_campo).then_some(v.campo).filter(|c| IsWindowVisible(*c) != 0)
            }) {
                SetFocus(campo);
            }
        }

        WM_CLOSE => super::anfitrion::cerrar_ventana(),
        WM_DESTROY => super::anfitrion::ventana_destruida(),
        _ => return DefWindowProcW(h, m, w, l),
    }
    0
}
