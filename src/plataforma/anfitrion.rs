//! Une el núcleo con Windows: recibe los avisos, ejecuta los efectos y lleva el reloj.
//!
//! Hay una ventana que nunca se muestra. Es la dueña del icono de la bandeja y existe siempre, así
//! que la música y las teclas siguen funcionando cuando la ventana grande se destruye.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WAIT_OBJECT_0, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, PROCESS_SYNCHRONIZE,
    ProcessPowerThrottling, SetProcessInformation, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{NIN_BALLOONUSERCLICK, NIN_SELECT, NINF_KEY};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

use super::bandeja::{self, Bandeja, WM_BANDEJA};
use super::buzon::{self, Aviso, WM_AVISO};
use super::motor::{self, Motor};
use super::red::Red;
use super::sesion::{Credencial, Entrada};
use super::sistema::{ancho, reloj};
use super::ventana::{self, Ventana};
use super::{archivos, memoria, sistema};
use crate::nucleo::ajustes::Ajustes;
use crate::nucleo::app::{App, Comando, Efecto, NOMBRE, Opcion};
use crate::nucleo::codificar::huella;
use crate::nucleo::tema::{self, ModoTema, Tema};

const CLASE: PCWSTR = w!("Sonus.Oculta");
const UNICA: PCWSTR = w!("Local\\Sonus.Unica");
const RELOJ: usize = 1;
const ESTANTE_MAXIMO: u64 = 8 * 1024 * 1024;
const AJUSTES_MAXIMO: u64 = 256 * 1024;
/// Número del icono dentro del ejecutable.
const ICONO: usize = 1;

pub struct Anfitrion {
    pub app: App,
    pub ventana: Option<Ventana>,
    /// Dónde abrir el próximo menú.
    pub punto_menu: POINT,
    oculta: HWND,
    bandeja: Bandeja,
    motor: Motor,
    red: Red,
    entrada: Option<Entrada>,
    entradas: u32,
    /// Huella de los ajustes que ya están en el disco.
    guardados: u64,
}

thread_local! {
    static ANFITRION: RefCell<Option<Anfitrion>> = const { RefCell::new(None) };
}

/// Usa el estado, salvo que alguien más arriba ya lo esté usando.
pub fn con<R>(f: impl FnOnce(&mut Anfitrion) -> R) -> Option<R> {
    ANFITRION.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

impl Anfitrion {
    fn tema(&self) -> Tema {
        let oscuro = match self.app.ajustes.tema {
            ModoTema::Sistema => sistema::prefiere_oscuro(),
            ModoTema::Claro => false,
            ModoTema::Oscuro => true,
        };
        if oscuro { tema::OSCURO } else { tema::CLARO }
    }

    pub fn pedir_caratulas(&mut self) {
        let pedidos = self.app.caratulas.por_pedir();
        if !pedidos.is_empty() {
            self.red.caratulas(pedidos);
        }
    }

    fn guardar_ajustes(&mut self) {
        if let Some(v) = &self.ventana {
            self.app.ajustes.marco = ventana::marco_de(v.hwnd).or(self.app.ajustes.marco);
        }
        let texto = self.app.ajustes.a_json();
        let huella = huella(texto.as_bytes());
        if huella == self.guardados {
            return;
        }
        match archivos::guardar(&archivos::ruta(archivos::AJUSTES), texto.as_bytes()) {
            Ok(()) => self.guardados = huella,
            Err(e) => archivos::anotar(&format!("no se pudieron guardar los ajustes: {e}")),
        }
    }

    fn medir(&mut self) {
        let app = memoria::propia().privada;
        let motor = memoria::de_procesos(&self.motor.procesos()).privada;
        self.app.medida(app, motor, reloj());
    }

    /// Dibuja lo que cambió y deja puesto el próximo despertar.
    fn acomodar(&mut self) {
        let sucio = self.app.por_dibujar();
        let tema = self.tema_si_cambio();
        if let Some(v) = &mut self.ventana {
            if let Some(tema) = tema {
                v.cambiar_tema(tema);
            }
            v.ensuciar(&self.app, sucio);
        }
        unsafe {
            match self.app.proximo(reloj()) {
                // En los plazos largos Windows puede juntar este aviso con otros y ahorrar batería.
                Some(ms) => {
                    let holgura =
                        if ms > 2000 { (ms / 10).min(5000) as u32 } else { TIMERV_DEFAULT_COALESCING };
                    SetCoalescableTimer(self.oculta, RELOJ, ms.min(86_400_000) as u32, None, holgura);
                }
                None => {
                    KillTimer(self.oculta, RELOJ);
                }
            }
        }
    }

    fn tema_si_cambio(&self) -> Option<Tema> {
        self.ventana.as_ref()?;
        Some(self.tema())
    }
}

/// Ejecuta lo que la app dejó pedido y pone la pantalla al día. Se llama después de cada suceso.
pub fn atender() {
    while let Some(efectos) = con(|a| a.app.efectos()).filter(|e| !e.is_empty()) {
        for efecto in efectos {
            ejecutar(efecto);
        }
    }
    con(|a| a.acomodar());
}

fn ejecutar(efecto: Efecto) {
    match efecto {
        // Estos provocan mensajes de Windows, así que se hacen sin tener prestado el estado.
        Efecto::Menu(opciones) => {
            let Some((duena, p)) = con(|a| (a.ventana.as_ref().map(|v| v.hwnd), a.punto_menu)) else {
                return;
            };
            let Some(duena) = duena else { return };
            abrir_menu(duena, &opciones, p);
        }
        Efecto::EnfocarCampo => {
            // La escena nueva puede traer el campo que la anterior no tenía.
            con(|a| a.acomodar());
            ventana::enfocar_campo();
        }
        Efecto::SoltarCampo => ventana::soltar_campo(),
        Efecto::EscribirCampo(texto) => ventana::escribir_en_campo(&texto),
        Efecto::Navegar(url) => sistema::navegar(&url),
        Efecto::Copiar(texto) => {
            if let Some(h) = con(|a| a.oculta) {
                sistema::copiar(h, &texto);
            }
        }
        Efecto::Bandeja => poner_leyenda(),
        Efecto::Salir => salir(),
        otro => {
            con(|a| a.ejecutar(otro));
        }
    }
}

impl Anfitrion {
    fn ejecutar(&mut self, efecto: Efecto) {
        match efecto {
            Efecto::Api(asunto, peticion) => self.red.pedir(asunto, peticion),
            Efecto::Motor(pedido) => self.motor.atender(pedido),
            Efecto::IniciarSesion(id) => {
                self.entradas += 1;
                self.entrada = Some(Entrada::iniciar(self.entradas, id, self.red.clone()));
            }
            Efecto::CancelarSesion => self.entrada = None,
            Efecto::Desconectar => {
                self.entrada = None;
                self.red.salir();
                self.motor.apagar_del_todo();
                let quedan = archivos::borrar_datos();
                if !quedan.is_empty() {
                    let lista: Vec<_> = quedan.iter().map(|r| r.display().to_string()).collect();
                    let aviso = format!("Algo quedó sin borrar. Sal de Sonus y borra {}.", lista.join(" y "));
                    self.app.anunciar(aviso, reloj());
                }
            }
            Efecto::LeerEstante(seccion) => {
                let ruta = archivos::ruta(archivos::CACHE).join(seccion.archivo());
                if let Some(datos) = archivos::leer(&ruta, ESTANTE_MAXIMO) {
                    self.app.estante_leido(seccion, &datos);
                }
            }
            Efecto::GuardarEstante(seccion, texto) => {
                let ruta = archivos::ruta(archivos::CACHE).join(seccion.archivo());
                let _ = archivos::guardar(&ruta, texto.as_bytes());
            }
            Efecto::GuardarAjustes => self.guardar_ajustes(),
            Efecto::InicioConWindows(si) => sistema::iniciar_con_windows(si),
            Efecto::TeclasMultimedia(si) => bandeja::teclas_multimedia(self.oculta, si),
            Efecto::Medir => self.medir(),
            Efecto::Adelgazar { motor } => {
                if motor {
                    memoria::adelgazar_procesos(&self.motor.procesos());
                }
                memoria::adelgazar();
            }
            // Los demás se atienden sin tener prestado el estado.
            _ => {}
        }
    }

    fn recibir(&mut self, aviso: Aviso) {
        let reloj = reloj();
        match aviso {
            Aviso::Api(asunto, respuesta) => self.app.respuesta(asunto, respuesta, reloj),
            Aviso::Caratula(clave, imagen) => self.app.llego_caratula(clave, imagen),
            Aviso::CaratulaPendiente(clave) => self.app.caratulas.olvidar(clave),
            Aviso::Sesion(vuelta, aviso) => {
                if self.entrada.as_ref().is_some_and(|e| e.vuelta == vuelta) {
                    self.entrada = None;
                    self.app.sesion(aviso, reloj);
                    // El navegador quedó adelante: se vuelve a la app para seguir.
                    if let Some(v) = &self.ventana {
                        unsafe { PostMessageW(self.oculta, WM_ADELANTE, v.hwnd as WPARAM, 0) };
                    }
                }
            }
            Aviso::Motor(numero, aviso) => {
                if self.motor.vigente(numero) {
                    self.app.aviso_motor(aviso, reloj);
                }
            }
        }
    }
}

/// Trae la ventana adelante cuando ya no hay nada prestado.
const WM_ADELANTE: u32 = WM_APP + 3;

fn poner_leyenda() {
    let Some((leyenda, hwnd)) = con(|a| {
        let leyenda = a.app.leyenda();
        a.bandeja.decir(&leyenda);
        (leyenda, a.ventana.as_ref().map(|v| v.hwnd))
    }) else {
        return;
    };
    if let Some(hwnd) = hwnd {
        let titulo = match leyenda.split_once('\n') {
            Some((cancion, autor)) if !autor.is_empty() => format!("{cancion} – {autor}"),
            _ => leyenda,
        };
        unsafe { SetWindowTextW(hwnd, ancho(&titulo).as_ptr()) };
    }
}

fn abrir_menu(duena: HWND, opciones: &[Opcion], p: POINT) {
    let oscuro = con(|a| a.tema().oscuro) == Some(true);
    match bandeja::menu(duena, opciones, p, oscuro) {
        Some(Comando::AbrirVentana) => mostrar_ventana(),
        Some(comando) => {
            con(|a| a.app.comando(comando, reloj()));
            atender();
        }
        None => {}
    }
}

// ---- Ventana ----------------------------------------------------------------------------------

/// Con la ventana cerrada, Windows puede correr la app en los núcleos de bajo consumo.
fn en_segundo_plano(si: bool) {
    let estado = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if si { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
    };
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            &estado as *const _ as *const c_void,
            size_of_val(&estado) as u32,
        );
    }
}

pub fn mostrar_ventana() {
    let Some((abierta, marco, tema)) =
        con(|a| (a.ventana.as_ref().map(|v| v.hwnd), a.app.ajustes.marco, a.tema()))
    else {
        return;
    };
    if let Some(hwnd) = abierta {
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
        return;
    }
    en_segundo_plano(false);
    let Some(v) = Ventana::crear(marco, tema) else {
        archivos::anotar("Windows no pudo crear la ventana");
        return;
    };
    let hwnd = v.hwnd;
    con(|a| {
        a.ventana = Some(v);
        a.app.abrir_ventana(ventana::medidas_de(hwnd), reloj());
    });
    poner_leyenda();
    atender();
    unsafe {
        ShowWindow(hwnd, if marco.is_some_and(|m| m.maximizada) { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        SetForegroundWindow(hwnd);
    }
}

/// Cierra la ventana y deja la app en la bandeja.
pub fn cerrar_ventana() {
    let hwnd = con(|a| {
        a.guardar_ajustes();
        a.ventana.as_ref().map(|v| v.hwnd)
    });
    if let Some(Some(hwnd)) = hwnd {
        unsafe { DestroyWindow(hwnd) };
    }
}

pub fn ventana_destruida() {
    con(|a| {
        if a.ventana.take().is_none() {
            return;
        }
        a.app.cerrar_ventana(reloj());
        a.red.soltar();
        if !std::mem::replace(&mut a.app.ajustes.bandeja_avisada, true) {
            a.bandeja.avisar(
                "Sonus sigue junto al reloj",
                "La música no se detiene. Haz clic en el icono para volver, o clic derecho para salir.",
            );
        }
    });
    en_segundo_plano(true);
    atender();
}

fn salir() {
    let hwnd = con(|a| {
        a.guardar_ajustes();
        a.ventana.as_ref().map(|v| v.hwnd)
    });
    if let Some(Some(hwnd)) = hwnd {
        // El motor tarda un momento en despedirse; la ventana no tiene por qué esperarlo.
        unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
    con(|a| {
        a.entrada = None;
        a.motor.apagar_del_todo();
        bandeja::teclas_multimedia(a.oculta, false);
        a.bandeja.quitar();
    });
    unsafe { PostQuitMessage(0) };
}

// ---- La ventana que no se ve ------------------------------------------------------------------

/// Mensaje con el que una segunda copia pide mostrar la ventana de la primera.
fn aviso_mostrar() -> u32 {
    static MENSAJE: OnceLock<u32> = OnceLock::new();
    *MENSAJE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("Sonus.Mostrar")) })
}

/// Llega cuando el Explorador se reinicia y los iconos de la bandeja se pierden.
fn aviso_barra() -> u32 {
    static MENSAJE: OnceLock<u32> = OnceLock::new();
    *MENSAJE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

unsafe extern "system" fn procesar(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_AVISO => {
            for aviso in buzon::recoger() {
                con(|a| a.recibir(aviso));
            }
            atender();
        }
        WM_TIMER if w == RELOJ => {
            // El próximo lo pone `atender`; este no debe repetirse.
            KillTimer(h, RELOJ);
            con(|a| a.app.tic(reloj()));
            atender();
        }
        WM_HOTKEY => {
            if let Some(comando) = bandeja::comando_de_tecla(w) {
                con(|a| a.app.comando(comando, reloj()));
                atender();
            }
        }
        WM_BANDEJA => {
            const CON_TECLADO: u32 = NIN_SELECT | NINF_KEY;
            match l as u32 & 0xFFFF {
                NIN_SELECT | CON_TECLADO | NIN_BALLOONUSERCLICK => mostrar_ventana(),
                WM_MBUTTONUP => {
                    con(|a| a.app.comando(Comando::Alternar, reloj()));
                    atender();
                }
                WM_CONTEXTMENU => {
                    let p = POINT { x: (w & 0xFFFF) as i16 as i32, y: (w >> 16 & 0xFFFF) as i16 as i32 };
                    if let Some(opciones) = con(|a| a.app.menu_bandeja()) {
                        abrir_menu(h, &opciones, p);
                    }
                }
                _ => {}
            }
        }
        WM_ADELANTE => {
            let hwnd = w as HWND;
            if con(|a| a.ventana.as_ref().is_some_and(|v| v.hwnd == hwnd)) == Some(true) {
                SetForegroundWindow(hwnd);
            }
        }
        // Cambiaron los colores de Windows, entre otras cosas.
        WM_SETTINGCHANGE => {
            con(|a| a.acomodar());
        }
        WM_POWERBROADCAST => {
            match w as u32 {
                PBT_APMSUSPEND => con(|a| a.app.suspender(reloj())),
                PBT_APMRESUMEAUTOMATIC => con(|a| a.app.despertar(reloj())),
                _ => return 1,
            };
            atender();
            return 1;
        }
        WM_ENDSESSION if w != 0 => {
            con(|a| {
                a.app.despedida(reloj());
                a.guardar_ajustes();
                a.motor.apagar_del_todo();
            });
        }
        // Lo pide el instalador de otra versión, o `taskkill` sin forzar.
        WM_CLOSE => {
            con(|a| a.app.comando(Comando::Salir, reloj()));
            atender();
        }
        _ if m == aviso_mostrar() => mostrar_ventana(),
        _ if m == aviso_barra() => {
            con(|a| a.bandeja.poner(&a.app.leyenda()));
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    0
}

/// Verdadero si esta es la única copia abierta. La marca vive hasta que el proceso termina.
fn es_la_unica() -> bool {
    unsafe {
        let marca = CreateMutexW(null(), 1, UNICA);
        marca.is_null() || GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// Le pide salir a la app que tiene esa ventana y espera a que termine.
fn cerrar_app(clase: PCWSTR) {
    unsafe {
        let otra = FindWindowW(clase, null());
        if otra.is_null() {
            return;
        }
        let mut id = 0;
        GetWindowThreadProcessId(otra, &mut id);
        let proceso = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
        PostMessageW(otra, WM_CLOSE, 0, 0);
        if !proceso.is_null() {
            if WaitForSingleObject(proceso, 10_000) != WAIT_OBJECT_0 {
                archivos::anotar("la app que estaba abierta no se cerró");
            }
            CloseHandle(proceso);
        }
    }
}

/// Para reemplazar el programa o quitarlo.
pub fn cerrar_la_abierta() {
    cerrar_app(CLASE);
}

/// Toma el lugar de la app con su nombre anterior, Chincol, que usa la misma carpeta y el mismo motor.
fn relevar_a_chincol() {
    cerrar_app(w!("Chincol.Oculta"));
    // Con su marca tomada, si alguien la abre por costumbre se cierra sola.
    unsafe { CreateMutexW(null(), 1, w!("Local\\Chincol.Unica")) };
    sistema::heredar_inicio("Chincol");
}

fn llamar_a_la_otra() {
    unsafe {
        let otra = FindWindowW(CLASE, null());
        if !otra.is_null() {
            let mut id = 0;
            GetWindowThreadProcessId(otra, &mut id);
            AllowSetForegroundWindow(id);
            PostMessageW(otra, aviso_mostrar(), 0, 0);
        }
    }
}

fn icono(lado: SYSTEM_METRICS_INDEX) -> HICON {
    unsafe {
        let lado = GetSystemMetrics(lado);
        LoadImageW(GetModuleHandleW(null()), ICONO as PCWSTR, IMAGE_ICON, lado, lado, LR_DEFAULTCOLOR)
    }
}

fn crear_oculta(icono: HICON) -> HWND {
    unsafe {
        let clase = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procesar),
            hInstance: GetModuleHandleW(null()),
            hIcon: icono,
            lpszClassName: CLASE,
            ..Default::default()
        };
        RegisterClassExW(&clase);
        let nombre = ancho(NOMBRE);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASE,
            nombre.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            clase.hInstance,
            null(),
        )
    }
}

fn leer_ajustes() -> (Ajustes, u64) {
    let datos = archivos::leer(&archivos::ruta(archivos::AJUSTES), AJUSTES_MAXIMO).unwrap_or_default();
    let mut ajustes = Ajustes::leer(&datos);
    if ajustes.motor_fecha > 0 && !motor::programa().is_file() {
        // Alguien borró la carpeta del motor.
        ajustes.motor_fecha = 0;
    }
    (ajustes, huella(&datos))
}

/// Abre la app y no vuelve hasta que se cierra. Con una novedad, la cuenta al abrir la ventana.
pub fn correr(en_bandeja: bool, novedad: Option<&str>) {
    if !es_la_unica() {
        if !en_bandeja {
            llamar_a_la_otra();
        }
        return;
    }
    relevar_a_chincol();
    let (chico, grande) = (icono(SM_CXSMICON), icono(SM_CXICON));
    let oculta = crear_oculta(grande);
    if oculta.is_null() {
        archivos::anotar("Windows no pudo crear la ventana de la bandeja");
        return;
    }
    ventana::registrar(grande, chico);
    buzon::abrir(oculta);
    memoria::habilitar_limites();

    let (ajustes, guardados) = leer_ajustes();
    let credencial = Credencial::leer().filter(|c| c.id_cliente == ajustes.id_cliente);
    let teclas = ajustes.teclas_multimedia;
    let mut app = App::nueva(ajustes, motor::tiene_clave(), credencial.is_some(), reloj());
    app.inicio_con_windows = sistema::inicia_con_windows();
    let bandeja = Bandeja::nueva(oculta, chico, grande);
    bandeja.poner(&app.leyenda());
    bandeja::teclas_multimedia(oculta, teclas);
    let anfitrion = Anfitrion {
        app,
        ventana: None,
        punto_menu: POINT::default(),
        oculta,
        bandeja,
        motor: Motor::default(),
        red: Red::nueva(credencial),
        entrada: None,
        entradas: 0,
        guardados,
    };
    ANFITRION.with(|a| *a.borrow_mut() = Some(anfitrion));

    if en_bandeja {
        en_segundo_plano(true);
        memoria::adelgazar();
        atender();
    } else {
        mostrar_ventana();
        if let Some(texto) = novedad {
            con(|a| a.app.anunciar(texto, reloj()));
            atender();
        }
    }
    unsafe {
        let mut m = MSG::default();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    // Se suelta aquí y no al terminar el hilo, cuando Windows ya empezó a desarmar el proceso.
    drop(ANFITRION.with(|a| a.borrow_mut().take()));
}
