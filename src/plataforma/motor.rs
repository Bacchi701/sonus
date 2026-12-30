//! El motor de audio: Soloist, el reproductor oficial de Spotify que no tiene ventana.
//!
//! La app lo lanza, le habla por un WebSocket en este mismo equipo y lo apaga. Cada tarea lleva un
//! número, para no confundir un aviso atrasado del motor anterior con uno del actual.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddrV4, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::buzon::{self, Aviso};
use super::cripto::azar;
use super::proceso::{Orden as Lanzar, Proceso, SIN_CONSOLA, Salientes, Trabajo, lanzar};
use super::{archivos, instalador, paquete};
use crate::nucleo::app::{AvisoMotor, NOMBRE, PedidoMotor};
use crate::nucleo::soloist::{Orden, Registro, Suceso, leer_registro, leer_suceso};
use crate::nucleo::websocket::{
    Mensaje, Receptor, revisar_saludo, saludo, trama_cierre, trama_pong, trama_texto,
};

/// RAM que Windows le deja usar al motor. Con esto y su proceso auxiliar, que ocupa unos 2 MB, el
/// motor completo no pasa de 60 MB: lo que queda de la meta al descontar la app. En Linux un tope así
/// detendría la música: cada vez que el motor crece se recupera lo que no esté usando.
#[cfg(windows)]
pub const MAXIMO: usize = 56 * 1024 * 1024;
/// Código con el que termina cuando su versión ya no sirve.
const VENCIDO: u32 = 10;
const PLAZO_ARRANQUE: Duration = Duration::from_secs(15);
/// Lo que puede ocupar en el disco con música ya escuchada.
const CACHE_MB: &str = "500";
const REGISTRO: &str = "motor.log";

/// Carpeta del motor. Dentro van el programa (`actual`), sus datos y su copia de música.
pub fn carpeta(nombre: &str) -> PathBuf {
    archivos::ruta(archivos::MOTOR).join(nombre)
}

/// En Linux, lo que se puede volver a descargar va en la carpeta de las cachés.
fn carpeta_de_musica() -> PathBuf {
    if cfg!(windows) { carpeta("cache") } else { archivos::ruta(archivos::CACHE).join("musica") }
}

pub fn programa() -> PathBuf {
    #[cfg(feature = "simulacion")]
    if let Some(r) = std::env::var_os("SONUS_MOTOR") {
        return r.into();
    }
    carpeta("actual").join(paquete::PROGRAMA)
}

/// Soloist guarda la clave en su propia carpeta. La app no conserva ninguna copia.
pub fn tiene_clave() -> bool {
    let ruta = carpeta("datos").join("credentials").join("api_key");
    fs::metadata(ruta).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// Lo último que anotó el motor. Mientras suena escribe una línea cada diez segundos, así que el registro
/// puede ser largo.
fn ultimo_registro(registro: &Path) -> Option<Registro> {
    const FINAL: u64 = 16 * 1024;
    let mut registro = File::open(registro).ok()?;
    let largo = registro.metadata().ok()?.len();
    registro.seek(SeekFrom::Start(largo.saturating_sub(FINAL))).ok()?;
    let mut texto = Vec::new();
    registro.take(FINAL).read_to_end(&mut texto).ok()?;
    leer_registro(&String::from_utf8_lossy(&texto))
}

/// Una tarea en marcha: el motor sonando, la instalación o el guardado de la clave.
struct Control {
    trabajo: Trabajo,
    socket: Mutex<Option<TcpStream>>,
    /// La app pidió terminar, así que el final no es una caída.
    apagado: AtomicBool,
}

impl Control {
    fn apagado(&self) -> bool {
        self.apagado.load(Ordering::Acquire)
    }

    fn escribir(&self, datos: &[u8]) {
        if let Some(s) = &mut *self.socket.lock().unwrap()
            && s.write_all(datos).is_err()
        {
            // Quien está leyendo se entera y da el aviso.
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    /// Abre un programa que vive lo que dure la tarea. Si justo entonces se pidió apagar, nació cuando
    /// ya nadie lo iba a cerrar, así que se cierra aquí.
    fn lanzar(&self, orden: Lanzar) -> io::Result<Proceso> {
        let proceso = lanzar(orden)?;
        if self.apagado() {
            self.trabajo.terminar().esperar(Duration::from_secs(3));
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(proceso)
    }
}

type Avisar<'a> = &'a dyn Fn(AvisoMotor);

#[derive(Default)]
pub struct Motor {
    numero: u32,
    control: Option<Arc<Control>>,
    /// Lo que quedaba de la tarea anterior, que puede tener archivos tomados todavía.
    salientes: Salientes,
}

impl Motor {
    /// Los avisos de una tarea anterior ya no interesan.
    pub fn vigente(&self, numero: u32) -> bool {
        numero == self.numero
    }

    pub fn procesos(&self) -> Vec<u32> {
        self.control.as_ref().map(|c| c.trabajo.procesos()).unwrap_or_default()
    }

    pub fn atender(&mut self, pedido: PedidoMotor) {
        match pedido {
            PedidoMotor::Enviar(orden) => self.enviar(&orden),
            PedidoMotor::LeerRegistro => {
                if let Some(r) = ultimo_registro(&carpeta(REGISTRO)) {
                    buzon::dejar(Aviso::Motor(self.numero, AvisoMotor::Registro(r)));
                }
            }
            PedidoMotor::MirarCortafuegos => self.mirar_cortafuegos(),
            PedidoMotor::Apagar => self.apagar(),
            PedidoMotor::Instalar => self.empezar(instalar),
            PedidoMotor::GuardarClave(clave) => self.empezar(move |c, _| guardar_clave(c, &clave)),
            PedidoMotor::Encender { volumen, igualar } => {
                self.empezar(move |c, avisar| funcionar(c, volumen, igualar, avisar))
            }
        }
    }

    /// Lo mira otro hilo, porque hay un cortafuegos que contesta cuando puede. En Windows no hace falta: el sistema
    /// avisa por su cuenta.
    fn mirar_cortafuegos(&self) {
        #[cfg(target_os = "linux")]
        if let Some(control) = self.control.clone() {
            let numero = self.numero;
            let mirar = move || {
                let orden = super::cortafuegos::orden(&control.trabajo.procesos());
                buzon::dejar(Aviso::Motor(numero, AvisoMotor::Cortafuegos(orden)));
            };
            let _ = thread::Builder::new().name("cortafuegos".into()).stack_size(128 * 1024).spawn(mirar);
        }
    }

    fn enviar(&self, orden: &Orden) {
        if let Some(c) = &self.control {
            for mensaje in orden.mensajes() {
                c.escribir(&trama_texto(&mensaje, azar()));
            }
        }
    }

    fn apagar(&mut self) {
        self.numero = self.numero.wrapping_add(1);
        let Some(control) = self.control.take() else { return };
        control.apagado.store(true, Ordering::Release);
        control.escribir(&trama_cierre(azar()));
        if let Some(s) = control.socket.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        self.salientes = control.trabajo.terminar();
    }

    /// Apaga y espera un momento a que suelte sus archivos.
    pub fn apagar_del_todo(&mut self) {
        self.apagar();
        self.salientes.esperar(Duration::from_secs(2));
    }

    /// Hace una tarea en otro hilo. La anterior se termina primero, porque Soloist no acepta que
    /// dos copias usen los mismos datos.
    fn empezar(&mut self, tarea: impl FnOnce(&Control, Avisar) -> AvisoMotor + Send + 'static) {
        self.apagar();
        let mut anterior = std::mem::take(&mut self.salientes);
        let numero = self.numero;
        let avisar = move |a| buzon::dejar(Aviso::Motor(numero, a));
        let trabajo = match Trabajo::nuevo() {
            Ok(t) => t,
            Err(e) => return avisar(AvisoMotor::Fallo(format!("No se pudo preparar el motor: {e}."))),
        };
        let control =
            Arc::new(Control { trabajo, socket: Mutex::new(None), apagado: AtomicBool::new(false) });
        self.control = Some(control.clone());
        let hilo = thread::Builder::new().name("motor".into()).stack_size(256 * 1024).spawn(move || {
            anterior.esperar(Duration::from_secs(3));
            if control.apagado() {
                return;
            }
            let ultimo = tarea(&control, &avisar);
            control.trabajo.terminar().esperar(Duration::from_secs(3));
            if !control.apagado() {
                avisar(ultimo);
            }
        });
        if let Err(e) = hilo {
            avisar(AvisoMotor::Fallo(format!("No se pudo preparar el motor: {e}.")));
        }
    }
}

// ---- Reproducir -------------------------------------------------------------------------------

/// Dónde atiende el motor. Su puerto no pide clave ni se fija en quién llama, así que una página web
/// podría encontrarlo probando los puertos de 127.0.0.1 y manejar la música. Pero todas las direcciones
/// que empiezan con 127 son este mismo equipo: se usa una al azar, y ya no hay cómo adivinarla.
///
/// Si con una al azar no abre, la vez siguiente se prueba con la común, por si esa versión del motor no acepta otra.
/// Un arranque puede fallar por muchas cosas, así que después se vuelve al azar: la común se queda solo cuando ya
/// resultó dos veces donde la otra no.
struct Direcciones {
    comun: bool,
    /// Veces seguidas que no abrió con una al azar, sin contar las que tampoco abrió con la común.
    fallos: u8,
}

static DIRECCIONES: Mutex<Direcciones> = Mutex::new(Direcciones { comun: false, fallos: 0 });

impl Direcciones {
    fn elegir(&self) -> Ipv4Addr {
        if self.comun {
            return Ipv4Addr::LOCALHOST;
        }
        let [a, b, c] = azar::<3>().map(|n| n.clamp(1, 254));
        Ipv4Addr::new(127, a, b, c)
    }

    /// Cómo le fue al motor con la dirección que se eligió.
    fn anotar(&mut self, abrio: bool) {
        match (self.comun, abrio) {
            (false, false) => {
                self.fallos += 1;
                self.comun = true;
            }
            (true, true) => self.comun = self.fallos >= 2,
            // O la al azar sirve, o el problema no es la dirección.
            _ => *self = Self { comun: false, fallos: 0 },
        }
    }
}

fn funcionar(c: &Control, volumen: u8, igualar: bool, avisar: Avisar) -> AvisoMotor {
    let (datos, cache) = (carpeta("datos"), carpeta_de_musica());
    for d in [&datos, &cache] {
        if let Err(e) = fs::create_dir_all(d) {
            return AvisoMotor::Fallo(format!("No se pudo crear la carpeta del motor: {e}."));
        }
    }
    // Si quedaran de antes, la app hablaría con un puerto que ya no es del motor.
    for viejo in ["ws.port", "ws.addr"] {
        let _ = fs::remove_file(datos.join(viejo));
    }
    let volumen = volumen.min(100).to_string();
    let direccion = DIRECCIONES.lock().unwrap().elegir();
    let orden = Lanzar {
        exe: &programa(),
        argumentos: &[
            "-n",
            NOMBRE,
            // Spotify pide que no cambie nunca, y con este se emparejaron las primeras versiones.
            "--integrator-name",
            "chincol",
            "-D",
            &datos.to_string_lossy(),
            "-C",
            &cache.to_string_lossy(),
            "-z",
            CACHE_MB,
            "-w",
            &format!("{direccion}:0"),
            "-i",
            &volumen,
            "--volume-normalization",
            if igualar { "normal" } else { "off" },
        ],
        carpeta: &datos,
        trabajo: &c.trabajo,
        con_entrada: false,
        con_salida: false,
        registro: File::create(carpeta(REGISTRO)).ok(),
        banderas: SIN_CONSOLA,
    };
    #[cfg(target_os = "linux")]
    super::memoria::traer_copia(orden.exe);
    let proceso = match c.lanzar(orden) {
        Ok(p) => p,
        Err(e) => return AvisoMotor::Fallo(format!("No se pudo abrir el motor: {e}.")),
    };
    #[cfg(windows)]
    if !super::memoria::limitar(proceso.id, MAXIMO) {
        archivos::anotar("Windows no aceptó el límite de memoria del motor");
    }
    match conectar(c, &proceso, direccion, &datos.join("ws.port")) {
        Some((socket, receptor)) => {
            DIRECCIONES.lock().unwrap().anotar(true);
            escuchar(c, socket, receptor, avisar)
        }
        None if !c.apagado() => {
            archivos::anotar("el motor no abrió su puerto");
            DIRECCIONES.lock().unwrap().anotar(false);
        }
        None => {}
    }
    let codigo = proceso.esperar(2000);
    if !c.apagado() {
        archivos::anotar(&format!("el motor terminó con código {codigo:?}"));
    }
    if codigo == Some(VENCIDO) { AvisoMotor::Vencido } else { AvisoMotor::Cayo }
}

/// Espera a que el motor diga en qué puerto quedó y abre la conexión.
fn conectar(
    c: &Control,
    proceso: &Proceso,
    direccion: Ipv4Addr,
    archivo: &Path,
) -> Option<(TcpStream, Receptor)> {
    let limite = Instant::now() + PLAZO_ARRANQUE;
    while !c.apagado() && Instant::now() < limite && proceso.esperar(60).is_none() {
        let puerto = fs::read_to_string(archivo).ok().and_then(|t| t.trim().parse().ok());
        let Some(puerto) = puerto.filter(|p| *p != 0) else { continue };
        if let Ok((socket, receptor)) = saludar(SocketAddrV4::new(direccion, puerto)) {
            *c.socket.lock().unwrap() = Some(socket.try_clone().ok()?);
            return Some((socket, receptor));
        }
    }
    None
}

fn saludar(servidor: SocketAddrV4) -> io::Result<(TcpStream, Receptor)> {
    let mut s = TcpStream::connect_timeout(&servidor.into(), Duration::from_secs(2))?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    // Las órdenes se escriben desde el hilo de la ventana, que no puede quedarse esperando.
    s.set_write_timeout(Some(Duration::from_millis(200)))?;
    let clave = azar::<16>();
    s.write_all(saludo(servidor, &clave).as_bytes())?;
    let mut recibido = Vec::new();
    let mut buf = [0; 1024];
    let largo = loop {
        let n = s.read(&mut buf)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        recibido.extend_from_slice(&buf[..n]);
        match revisar_saludo(&recibido, &clave) {
            Ok(Some(largo)) => break largo,
            Ok(None) => {}
            Err(_) => return Err(io::ErrorKind::InvalidData.into()),
        }
    };
    let mut receptor = Receptor::default();
    receptor.agregar(&recibido[largo..]);
    s.set_read_timeout(None)?;
    Ok((s, receptor))
}

/// Lee lo que cuenta el motor hasta que se corte la conexión.
fn escuchar(c: &Control, mut socket: TcpStream, mut receptor: Receptor, avisar: Avisar) {
    let mut buf = vec![0; 4096];
    loop {
        loop {
            match receptor.siguiente() {
                Ok(Some(Mensaje::Texto(texto))) => match leer_suceso(&texto) {
                    Ok(Suceso::Otro) => {}
                    Ok(suceso) => avisar(AvisoMotor::Suceso(suceso)),
                    Err(_) => archivos::anotar("el motor mandó un mensaje que no se entiende"),
                },
                Ok(Some(Mensaje::Ping(datos))) => c.escribir(&trama_pong(&datos, azar())),
                Ok(Some(Mensaje::Cierre)) | Err(_) => return,
                Ok(None) => break,
            }
        }
        match socket.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => receptor.agregar(&buf[..n]),
        }
    }
}

// ---- Preparar ---------------------------------------------------------------------------------

/// La clave va por la entrada del programa: en la línea de órdenes la vería cualquier proceso.
fn guardar_clave(c: &Control, clave: &str) -> AvisoMotor {
    let datos = carpeta("datos");
    let falla = |motivo: String| {
        archivos::anotar(&format!("clave del motor: {motivo}"));
        AvisoMotor::Fallo("No se pudo guardar la clave. Revísala y vuelve a intentarlo.".into())
    };
    if let Err(e) = fs::create_dir_all(&datos) {
        return falla(e.to_string());
    }
    let orden = Lanzar {
        exe: &programa(),
        argumentos: &["setup-api-key", "-D", &datos.to_string_lossy()],
        carpeta: &datos,
        trabajo: &c.trabajo,
        con_entrada: true,
        con_salida: false,
        registro: None,
        banderas: SIN_CONSOLA,
    };
    let mut proceso = match c.lanzar(orden) {
        Ok(p) => p,
        Err(e) => return falla(e.to_string()),
    };
    if let Some(mut entrada) = proceso.entrada.take() {
        let _ = entrada.write_all(format!("{clave}\n").as_bytes());
    }
    match proceso.esperar(20_000) {
        Some(0) if tiene_clave() => AvisoMotor::ClaveGuardada,
        Some(VENCIDO) => AvisoMotor::Vencido,
        codigo => falla(format!("código {codigo:?}")),
    }
}

/// La descarga y la revisión de lo descargado cargan componentes grandes del sistema, así que ocurren en
/// otro proceso que después desaparece.
fn instalar(c: &Control, avisar: Avisar) -> AvisoMotor {
    #[cfg(feature = "simulacion")]
    if std::env::var_os("SONUS_MOTOR").is_some() {
        for hecho in 0..=20 {
            avisar(AvisoMotor::Avance { hecho: hecho * 500_000, total: 10_000_000 });
            thread::sleep(Duration::from_millis(60));
        }
        return AvisoMotor::Instalado { fecha: super::sistema::reloj().epoca / 1000 };
    }
    let mut ultimo = AvisoMotor::Fallo("La instalación del motor se interrumpió.".into());
    let Ok(exe) = std::env::current_exe() else { return ultimo };
    let orden = Lanzar {
        exe: &exe,
        argumentos: &[instalador::ARGUMENTO],
        carpeta: archivos::base(),
        trabajo: &c.trabajo,
        con_entrada: false,
        con_salida: true,
        registro: None,
        banderas: 0,
    };
    let salida = match c.lanzar(orden) {
        Ok(mut p) => p.salida.take(),
        Err(e) => return AvisoMotor::Fallo(format!("No se pudo empezar la instalación: {e}.")),
    };
    for linea in BufReader::new(salida.unwrap()).lines().map_while(Result::ok) {
        match instalador::leer_linea(&linea) {
            Some(avance @ AvisoMotor::Avance { .. }) => avisar(avance),
            Some(final_) => ultimo = final_,
            None => {}
        }
    }
    ultimo
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_motor_atiende_donde_nadie_lo_busca() {
        let donde = Direcciones { comun: false, fallos: 0 };
        let varias: Vec<_> = (0..8).map(|_| donde.elegir()).collect();
        assert!(varias.iter().all(|d| d.is_loopback() && *d != Ipv4Addr::LOCALHOST));
        assert!(varias.iter().any(|d| *d != varias[0]));
        // Y el nombre de la dirección llega entero al pedido.
        let pedido = saludo(SocketAddrV4::new(varias[0], 5000), &azar());
        assert!(pedido.contains(&format!("Host: {}:5000\r\n", varias[0])));
    }

    #[test]
    fn un_arranque_fallido_no_deja_el_motor_en_la_direccion_comun() {
        let mut donde = Direcciones { comun: false, fallos: 0 };
        // Qué pasa en cada arranque, y si el siguiente va en la común.
        let mut probar = |pasos: &[(bool, bool)]| {
            for (i, (abrio, comun)) in pasos.iter().enumerate() {
                donde.anotar(*abrio);
                assert_eq!(donde.elegir() == Ipv4Addr::LOCALHOST, *comun, "arranque {i} de {pasos:?}");
            }
        };
        // Un tropiezo cualquiera: se prueba una vez con la común y se vuelve al azar.
        probar(&[(true, false), (false, true), (true, false), (true, false)]);
        // Si tampoco abre con la común, no era por la dirección.
        probar(&[(false, true), (false, false), (false, true), (false, false)]);
        // Un motor que de verdad solo acepta la común se queda en ella, hasta que tampoco ahí abra.
        probar(&[(false, true), (true, false), (false, true), (true, true), (true, true), (false, false)]);
    }

    #[test]
    fn lee_el_final_de_un_registro_largo() {
        let ruta = std::env::temp_dir().join(format!("sonus-registro-{}.log", std::process::id()));
        // Lo escribe el motor mientras la app lo lee.
        let mut registro = File::create(&ruta).unwrap();
        assert_eq!(ultimo_registro(&ruta), None);
        registro.write_all("2026-12-26 12:00:00.000: waiting for login — connect…\n".as_bytes()).unwrap();
        assert_eq!(ultimo_registro(&ruta), Some(Registro::SinCuenta));
        registro.write_all(b"logged in as alguien\n").unwrap();
        for _ in 0..2000 {
            registro.write_all("playing spotify:track:x \"Canción\" [1:00 / 3:00]\n".as_bytes()).unwrap();
        }
        let suena = Registro::Suena { uri: "spotify:track:x".into(), posicion_ms: 60_000 };
        assert_eq!(ultimo_registro(&ruta), Some(suena));
        registro.write_all(b"logged out\nlogin failed: make sure the API key is valid\n").unwrap();
        assert_eq!(ultimo_registro(&ruta), Some(Registro::Rechazo));
        drop(registro);
        fs::remove_file(&ruta).unwrap();
        assert_eq!(ultimo_registro(&ruta), None);
    }
}
