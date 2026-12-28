//! Une el núcleo con Linux: recibe los avisos, ejecuta los efectos y lleva el reloj.
//!
//! Todo pasa en un solo hilo, que duerme hasta que llega algo del escritorio, de los hilos de trabajo, de otra copia
//! de la app o del reloj.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use super::buzon::{self, Aviso};
use super::motor::{self, Motor};
use super::red::Red;
use super::sesion::{Credencial, Entrada};
use super::sistema::{self, reloj};
use super::superficie::{Pedido, Superficie, oido};
use super::unica::{self, Recado, Unica};
use super::ventana::{Ventana, Vida};
use super::wayland::Wayland;
use super::x11::X11;
use super::{archivos, escritorio, memoria};
use crate::nucleo::ajustes::Ajustes;
use crate::nucleo::app::{App, Comando, Efecto};
use crate::nucleo::codificar::huella;
use crate::nucleo::tema::{self, ModoTema, Tema};

const ESTANTE_MAXIMO: u64 = 8 * 1024 * 1024;
const AJUSTES_MAXIMO: u64 = 256 * 1024;

struct Anfitrion {
    app: App,
    ventana: Option<Ventana>,
    motor: Motor,
    red: Red,
    entrada: Option<Entrada>,
    entradas: u32,
    /// Huella de los ajustes que ya están en el disco.
    guardados: u64,
    unica: Unica,
    /// Si el escritorio prefiere lo oscuro.
    oscuro: bool,
    terminada: bool,
}

impl Anfitrion {
    fn tema(&self) -> Tema {
        let oscuro = match self.app.ajustes.tema {
            ModoTema::Sistema => self.oscuro,
            ModoTema::Claro => false,
            ModoTema::Oscuro => true,
        };
        if oscuro { tema::OSCURO } else { tema::CLARO }
    }

    fn guardar_ajustes(&mut self) {
        if let Some(v) = &self.ventana {
            self.app.ajustes.marco = Some(v.lugar());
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

    // ---- Efectos -----------------------------------------------------------------------------

    /// Ejecuta lo que la app dejó pedido y pone la pantalla al día. Se llama después de cada suceso.
    fn atender(&mut self) {
        loop {
            let efectos = self.app.efectos();
            if efectos.is_empty() {
                break;
            }
            efectos.into_iter().for_each(|e| self.ejecutar(e));
        }
        let (tema, sucio) = (self.tema(), self.app.por_dibujar());
        let Some(v) = &mut self.ventana else { return };
        v.cambiar_tema(tema);
        v.ensuciar(&self.app, sucio);
        if v.pintar(&mut self.app, reloj()) {
            let pedidos = self.app.caratulas.por_pedir();
            if !pedidos.is_empty() {
                self.red.caratulas(pedidos);
            }
        }
        v.enviar();
    }

    fn ejecutar(&mut self, efecto: Efecto) {
        if let Some(v) = &mut self.ventana
            && v.efecto(&mut self.app, &efecto, reloj())
        {
            return;
        }
        match efecto {
            Efecto::Api(asunto, peticion) => self.red.pedir(asunto, peticion),
            Efecto::Motor(pedido) => self.motor.atender(pedido),
            Efecto::IniciarSesion(id) => {
                self.ceder_el_paso();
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
            Efecto::InicioConWindows(si) => sistema::iniciar_con_la_sesion(si),
            Efecto::TeclasMultimedia(_) => {}
            Efecto::Medir => {
                let app = memoria::propia().privada;
                let motor = memoria::de_procesos(&self.motor.procesos()).privada;
                self.app.medida(app, motor, reloj());
            }
            Efecto::Adelgazar { .. } => memoria::adelgazar(),
            Efecto::Bandeja => self.poner_leyenda(),
            Efecto::Navegar(url) => {
                self.ceder_el_paso();
                sistema::navegar(&url);
            }
            Efecto::Salir => self.salir(),
            // Solo tienen sentido con la ventana abierta.
            Efecto::Menu(_)
            | Efecto::EnfocarCampo
            | Efecto::SoltarCampo
            | Efecto::EscribirCampo(_)
            | Efecto::Copiar(_) => {}
        }
    }

    /// El navegador se abrirá delante de la app.
    fn ceder_el_paso(&mut self) {
        sistema::dejar_pasar_al_navegador(self.ventana.as_mut().and_then(Ventana::permiso));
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
                    if let Some(v) = &mut self.ventana {
                        v.traer(None);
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

    fn poner_leyenda(&mut self) {
        let leyenda = self.app.leyenda();
        if let Some(v) = &mut self.ventana {
            v.titulo(&match leyenda.split_once('\n') {
                Some((cancion, autor)) if !autor.is_empty() => format!("{cancion} – {autor}"),
                Some((cancion, _)) => cancion.into(),
                None => leyenda,
            });
        }
    }

    // ---- Ventana -----------------------------------------------------------------------------

    fn mostrar_ventana(&mut self, permiso: Option<&str>) {
        if let Some(v) = &mut self.ventana {
            return v.traer(permiso);
        }
        let pedido = Pedido { marco: self.app.ajustes.marco, permiso };
        let Some(superficie) = abrir_superficie(&pedido) else {
            return archivos::anotar("no hay un escritorio donde abrir la ventana");
        };
        let Some(v) = Ventana::nueva(superficie, self.tema()) else {
            return archivos::anotar("no hay ninguna letra instalada con que escribir");
        };
        self.app.abrir_ventana(v.medidas(), reloj());
        self.ventana = Some(v);
        self.poner_leyenda();
    }

    fn cerrar_ventana(&mut self) {
        self.guardar_ajustes();
        if self.ventana.take().is_some() {
            self.app.cerrar_ventana(reloj());
            self.red.soltar();
        }
    }

    fn salir(&mut self) {
        self.guardar_ajustes();
        self.unica.callar();
        // El motor tarda un momento en despedirse; la ventana no tiene por qué esperarlo.
        self.ventana = None;
        self.entrada = None;
        self.motor.apagar_del_todo();
        self.terminada = true;
    }

    // ---- Espera ------------------------------------------------------------------------------

    fn correr(&mut self, avisos: libc::pollfd, senales: libc::pollfd) {
        while !self.terminada {
            let ahora = reloj();
            let de_la_app = self.app.proximo(ahora).map(|ms| ahora.mono + ms);
            let de_la_ventana = self.ventana.as_ref().and_then(|v| v.plazo(ahora.mono));
            let plazo = [de_la_app, de_la_ventana].into_iter().flatten().min();
            let mut oidos = vec![avisos, senales];
            oidos.extend(self.unica.oido());
            let comunes = oidos.len();
            if let Some(v) = &self.ventana {
                oidos.extend(v.oidos());
            }
            esperar(&mut oidos, plazo.map(|p| p.saturating_sub(ahora.mono)));

            let ahora = reloj();
            let sono = |o: &libc::pollfd| o.revents != 0;
            if sono(&oidos[1]) && leer_senales(oidos[1].fd) {
                // La sesión se cierra o alguien pidió que termine.
                self.app.despedida(ahora);
                self.atender();
                self.salir();
                continue;
            }
            if sono(&oidos[0]) {
                buzon::callar();
                buzon::recoger().into_iter().for_each(|a| self.recibir(a));
            }
            if oidos[2..comunes].iter().any(sono) {
                for recado in self.unica.recados() {
                    match recado {
                        Recado::Mostrar(permiso) => self.mostrar_ventana(permiso.as_deref()),
                        Recado::Salir => self.app.comando(Comando::Salir, ahora),
                    }
                }
            }
            if de_la_app.is_some_and(|p| ahora.mono >= p) {
                self.app.tic(ahora);
            }
            let vencida = de_la_ventana.is_some_and(|p| ahora.mono >= p);
            if (vencida || oidos[comunes..].iter().any(sono))
                && let Some(v) = &mut self.ventana
            {
                match v.atender(&mut self.app, ahora) {
                    Vida::Sigue => {}
                    Vida::Cerrar => self.cerrar_ventana(),
                    Vida::Perdida => {
                        archivos::anotar("el escritorio dejó de atender a la ventana");
                        self.cerrar_ventana();
                    }
                }
            }
            self.atender();
        }
    }
}

/// Primero Wayland. En una sesión de X11, o si falla, la ventana de siempre.
fn abrir_superficie(pedido: &Pedido) -> Option<Box<dyn Superficie>> {
    if let Some(w) = Wayland::abrir(pedido) {
        return Some(Box::new(w));
    }
    Some(Box::new(X11::abrir(pedido)?))
}

/// Duerme hasta que uno de los oídos tenga algo o se cumpla el plazo, en milisegundos.
fn esperar(oidos: &mut [libc::pollfd], plazo: Option<u64>) {
    let ms = plazo.map_or(-1, |p| p.min(86_400_000) as i32);
    if unsafe { libc::poll(oidos.as_mut_ptr(), oidos.len() as libc::nfds_t, ms) } < 0 {
        // Una señal la interrumpió: lo que tenga que decir llega por su propio oído.
        oidos.iter_mut().for_each(|o| o.revents = 0);
    }
}

/// Las señales que piden terminar llegan como una lectura más. Va antes de crear cualquier hilo.
fn escuchar_senales() -> io::Result<OwnedFd> {
    unsafe {
        let mut cuales: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut cuales);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut cuales, s);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &cuales, std::ptr::null_mut());
        let fd = libc::signalfd(-1, &cuales, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK);
        if fd < 0 { Err(io::Error::last_os_error()) } else { Ok(OwnedFd::from_raw_fd(fd)) }
    }
}

fn leer_senales(fd: i32) -> bool {
    let mut s = std::mem::MaybeUninit::<libc::signalfd_siginfo>::uninit();
    let largo = size_of_val(&s);
    unsafe { libc::read(fd, s.as_mut_ptr() as *mut libc::c_void, largo) == largo as isize }
}

/// Lo que entregó quien abrió la app para que su ventana salga adelante. No lo heredan los demás programas.
fn permiso_de_inicio() -> Option<String> {
    let mut permiso = None;
    for variable in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        permiso = permiso.or(std::env::var(variable).ok().filter(|p| !p.is_empty()));
        // Todavía no hay otros hilos que puedan estar leyendo las variables.
        unsafe { std::env::remove_var(variable) };
    }
    permiso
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
    archivos::preparar();
    let permiso = permiso_de_inicio();
    let unica = match Unica::tomar() {
        Some(u) => u,
        None if en_bandeja || unica::llamar(&Recado::Mostrar(permiso.clone())) => return,
        // La otra ya viene saliendo.
        None => match Unica::esperar() {
            Some(u) => u,
            None => return,
        },
    };
    let (senales, avisos) = match (escuchar_senales(), buzon::abrir()) {
        (Ok(s), Ok(a)) => (s, a),
        (s, a) => return archivos::anotar(&format!("no se pudo partir: {:?} {:?}", s.err(), a.err())),
    };

    let (ajustes, guardados) = leer_ajustes();
    let credencial = Credencial::leer().filter(|c| c.id_cliente == ajustes.id_cliente);
    let mut app = App::nueva(ajustes, motor::tiene_clave(), credencial.is_some(), reloj());
    app.inicio_con_windows = sistema::inicia_con_la_sesion();
    let mut a = Anfitrion {
        app,
        ventana: None,
        motor: Motor::default(),
        red: Red::nueva(credencial),
        entrada: None,
        entradas: 0,
        guardados,
        unica,
        oscuro: escritorio::oscuro().unwrap_or(false),
        terminada: false,
    };
    if en_bandeja {
        memoria::adelgazar();
    } else {
        a.mostrar_ventana(permiso.as_deref());
        if let Some(texto) = novedad {
            a.app.anunciar(texto, reloj());
        }
    }
    a.atender();
    a.correr(oido(avisos, false), oido(senales.as_raw_fd(), false));
}
