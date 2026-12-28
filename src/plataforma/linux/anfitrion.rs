//! Une el núcleo con Linux: recibe los avisos, ejecuta los efectos y lleva el reloj.
//!
//! Todo pasa en un solo hilo, que duerme hasta que llega algo del escritorio, de los hilos de trabajo, de otra copia
//! de la app o del reloj.

use std::io;
use std::ops::Range;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use super::buzon::{self, Aviso};
use super::enlace::{Encargo, Enlace};
use super::motor::{self, Motor};
use super::pantalla::Testigo;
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
use crate::nucleo::app::{App, Comando, Efecto, Sucio};
use crate::nucleo::codificar::huella;
use crate::nucleo::reproduccion::Reloj;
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
    enlace: Enlace,
    /// Avisa cuando la sesión termina.
    testigo: Option<Testigo>,
    /// Si el escritorio prefiere lo oscuro.
    oscuro: bool,
    /// Lo que muestra la bandeja ya no es lo que pasa en la app.
    bandeja_atrasada: bool,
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

    /// Ejecuta lo que la app dejó pedido, y pone al día la pantalla y el escritorio. Se llama después de cada suceso.
    fn atender(&mut self) {
        loop {
            let efectos = self.app.efectos();
            if efectos.is_empty() {
                break;
            }
            efectos.into_iter().for_each(|e| self.ejecutar(e));
        }
        let (tema, sucio) = (self.tema(), self.app.por_dibujar());
        if let Some(v) = &mut self.ventana {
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
        // El avance lo calcula cada uno por su cuenta.
        let cambios = std::mem::take(&mut self.bandeja_atrasada) || sucio.0 & !Sucio::AVANCE.0 != 0;
        self.enlace.actualizar(&self.app, reloj().mono, cambios);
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
            Efecto::TeclasMultimedia(si) => self.enlace.poner_controles(si),
            Efecto::Medir => {
                let app = memoria::propia().privada;
                let motor = memoria::de_procesos(&self.motor.procesos()).privada;
                self.app.medida(app, motor, reloj());
            }
            Efecto::Adelgazar { .. } => memoria::adelgazar(),
            Efecto::Bandeja => {
                self.bandeja_atrasada = true;
                self.poner_titulo();
            }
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

    /// Lo que piden el escritorio y los demás programas.
    fn cumplir(&mut self, encargo: Encargo, ahora: Reloj) {
        match encargo {
            Encargo::Mostrar(permiso) => self.mostrar_ventana(permiso.as_deref()),
            Encargo::Comando(comando) => self.app.comando(comando, ahora),
            Encargo::Colores(oscuros) => self.oscuro = oscuros.or_else(escritorio::oscuro).unwrap_or(false),
            Encargo::Dormir => {
                self.app.suspender(ahora);
                // La pausa tiene que llegar al motor antes de que el equipo se duerma.
                self.atender();
                self.enlace.a_dormir();
            }
            Encargo::Despertar => self.app.despertar(ahora),
        }
    }

    fn poner_titulo(&mut self) {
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
        if let Err(motivo) = self.abrir_ventana(permiso) {
            archivos::anotar(motivo);
        }
    }

    fn abrir_ventana(&mut self, permiso: Option<&str>) -> Result<(), &'static str> {
        if let Some(v) = &mut self.ventana {
            v.traer(permiso);
            return Ok(());
        }
        let pedido = Pedido { marco: self.app.ajustes.marco, permiso };
        let superficie = abrir_superficie(&pedido)
            .ok_or("no hay un escritorio donde abrir la ventana: ni Wayland ni X11")?;
        let v = Ventana::nueva(superficie, self.tema())
            .ok_or("no hay ninguna letra instalada con que escribir en la ventana")?;
        self.app.abrir_ventana(v.medidas(), reloj());
        self.ventana = Some(v);
        self.poner_titulo();
        self.enlace.vigilar_colores();
        Ok(())
    }

    /// La persona cerró la ventana. La app se queda si hay cómo volver a ella, o al menos algo que escuchar.
    fn cerrar_ventana(&mut self) {
        let (titulo, texto) = if self.enlace.con_bandeja() {
            (
                "Sonus sigue junto al reloj",
                "La música no se detiene. Haz clic en el icono para volver, o clic derecho para salir.",
            )
        } else if self.app.rep.en_marcha() || self.app.esperando() {
            (
                "Sonus sigue abierto",
                "La música no se detiene. Para volver, abre Sonus otra vez. Para salir, pon la música en pausa y cierra \
                 la ventana.",
            )
        } else {
            return self.app.comando(Comando::Salir, reloj());
        };
        self.quitar_ventana();
        if !std::mem::replace(&mut self.app.ajustes.bandeja_avisada, true) {
            self.enlace.avisar(titulo, texto);
        }
    }

    fn quitar_ventana(&mut self) {
        self.guardar_ajustes();
        if self.ventana.take().is_some() {
            self.app.cerrar_ventana(reloj());
            self.red.soltar();
        }
    }

    /// Se cortó la conexión con la pantalla. Si el escritorio se cayó y volvió, la app sigue con él. Si no, la sesión
    /// terminó y la música no puede quedar sonando sola.
    fn sin_pantalla(&mut self, ahora: Reloj) {
        self.testigo = Testigo::nuevo();
        if self.testigo.is_none() {
            return self.despedirse(ahora);
        }
        archivos::anotar("el escritorio se reinició");
        if self.ventana.is_some() {
            self.quitar_ventana();
            self.mostrar_ventana(None);
        }
    }

    /// La sesión se cierra, o alguien pidió que la app termine.
    fn despedirse(&mut self, ahora: Reloj) {
        self.app.despedida(ahora);
        self.atender();
        self.salir();
    }

    fn salir(&mut self) {
        self.guardar_ajustes();
        self.unica.callar();
        // El motor tarda un momento en despedirse; la ventana no tiene por qué esperarlo.
        self.ventana = None;
        self.enlace.cortar();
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
            let unica = agregar(&mut oidos, self.unica.oido());
            let testigo = agregar(&mut oidos, self.testigo.as_ref().map(Testigo::oido));
            let enlace = agregar(&mut oidos, self.enlace.oidos());
            let ventana = agregar(&mut oidos, self.ventana.iter().flat_map(Ventana::oidos));
            esperar(&mut oidos, plazo.map(|p| p.saturating_sub(ahora.mono)));

            let ahora = reloj();
            let sono = |cuales: Range<usize>| oidos[cuales].iter().any(|o| o.revents != 0);
            if sono(1..2) && leer_senales(senales.fd) {
                self.despedirse(ahora);
                break;
            }
            if sono(testigo) {
                self.sin_pantalla(ahora);
            }
            if sono(0..1) {
                buzon::callar();
                buzon::recoger().into_iter().for_each(|a| self.recibir(a));
            }
            if sono(unica) {
                for recado in self.unica.recados() {
                    match recado {
                        Recado::Mostrar(permiso) => self.mostrar_ventana(permiso.as_deref()),
                        Recado::Salir => self.app.comando(Comando::Salir, ahora),
                    }
                }
            }
            if sono(enlace) {
                for encargo in self.enlace.atender(&mut self.app, ahora) {
                    self.cumplir(encargo, ahora);
                }
            }
            if de_la_app.is_some_and(|p| ahora.mono >= p) {
                self.app.tic(ahora);
            }
            let vencida = de_la_ventana.is_some_and(|p| ahora.mono >= p);
            if (vencida || sono(ventana))
                && let Some(v) = &mut self.ventana
            {
                match v.atender(&mut self.app, ahora) {
                    Vida::Sigue => {}
                    Vida::Cerrar => self.cerrar_ventana(),
                    // Cuando se cae el escritorio, el testigo se entera casi a la vez.
                    Vida::Perdida(_) if self.testigo.as_ref().is_some_and(|t| t.cortado(100)) => {
                        self.sin_pantalla(ahora);
                    }
                    Vida::Perdida(motivo) => {
                        archivos::anotar(&format!("el escritorio cortó la ventana: {motivo}"));
                        self.quitar_ventana();
                    }
                }
            }
            if !self.terminada {
                self.atender();
            }
        }
    }
}

/// Suma oídos a la lista y dice en qué lugares quedaron.
fn agregar(oidos: &mut Vec<libc::pollfd>, mas: impl IntoIterator<Item = libc::pollfd>) -> Range<usize> {
    let desde = oidos.len();
    oidos.extend(mas);
    desde..oidos.len()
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
    // En los plazos largos Linux puede juntar este aviso con otros y ahorrar batería. Cero es lo de siempre.
    let holgura = |ns: libc::c_ulong| unsafe { libc::prctl(libc::PR_SET_TIMERSLACK, ns, 0, 0, 0) };
    let flexible = ms >= 500;
    if flexible {
        holgura((ms as libc::c_ulong * 50_000).min(1_000_000_000));
    }
    let n = unsafe { libc::poll(oidos.as_mut_ptr(), oidos.len() as libc::nfds_t, ms) };
    if flexible {
        holgura(0);
    }
    if n < 0 {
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
    let enlace = Enlace::nuevo(app.ajustes.teclas_multimedia);
    let mut a = Anfitrion {
        app,
        ventana: None,
        motor: Motor::default(),
        red: Red::nueva(credencial),
        entrada: None,
        entradas: 0,
        guardados,
        unica,
        enlace,
        testigo: Testigo::nuevo(),
        oscuro: escritorio::oscuro().unwrap_or(false),
        bandeja_atrasada: false,
        terminada: false,
    };
    if en_bandeja {
        memoria::adelgazar();
    } else {
        if let Err(motivo) = a.abrir_ventana(permiso.as_deref()) {
            archivos::anotar(motivo);
            eprintln!("Sonus: {motivo}");
            std::process::exit(1);
        }
        if let Some(texto) = novedad {
            a.app.anunciar(texto, reloj());
        }
    }
    a.atender();
    a.correr(oido(avisos, false), oido(senales.as_raw_fd(), false));
}
