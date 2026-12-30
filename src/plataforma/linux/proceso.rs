//! Lanzar otros programas que terminan junto con la app.
//!
//! Linux no tiene un grupo que se cierre solo, como el objeto de trabajo de Windows, así que se arma con tres
//! piezas: el sistema mata a cada programa si muere el hilo que lo abrió, una marca en su entorno permite encontrar
//! a los que ellos hayan abierto, y un descriptor por proceso evita confundirlo con otro que reuse su número.

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MARCA: &str = "SONUS_TRABAJO";
/// Un programa que se abrió hace menos que esto todavía puede estar abriendo a los suyos.
const ASENTARSE: Duration = Duration::from_secs(10);
/// Cada cuánto se busca otra vez si aparecieron más.
const CADA_TANTO: Duration = Duration::from_secs(600);
/// Cuánto se espera a que un programa termine por las buenas.
const POR_LAS_BUENAS: Duration = Duration::from_millis(1000);

/// Un programa que abrió la app. Mientras no se lea cómo terminó, el sistema le guarda el número.
struct Hijo {
    id: u32,
    fd: OwnedFd,
    desde: Instant,
    codigo: Mutex<Option<u32>>,
}

impl Hijo {
    fn esperar(&self, plazo: Duration) -> Option<u32> {
        if let Some(codigo) = *self.codigo.lock().unwrap() {
            return Some(codigo);
        }
        termino(&self.fd, plazo);
        let mut codigo = self.codigo.lock().unwrap();
        if codigo.is_none() {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let opciones = libc::WEXITED | libc::WNOHANG;
            let fd = self.fd.as_raw_fd() as libc::id_t;
            let bien = unsafe { libc::waitid(libc::P_PIDFD, fd, &mut info, opciones) } == 0;
            if bien && unsafe { info.si_pid() } != 0 {
                let estado = unsafe { info.si_status() } as u32;
                // Como lo cuentan las consolas: terminado por una señal es 128 más su número.
                *codigo = Some(if info.si_code == libc::CLD_EXITED { estado } else { 128 + estado });
            }
        }
        *codigo
    }

    fn mandar(&self, senal: i32) {
        // Con el código ya leído, el número puede ser de otro.
        if self.codigo.lock().unwrap().is_none() {
            senal_por(&self.fd, senal);
        }
    }
}

fn termino(fd: &OwnedFd, plazo: Duration) -> bool {
    let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let ms = plazo.as_millis().min(i32::MAX as u128) as i32;
    unsafe { libc::poll(&mut p, 1, ms) == 1 }
}

fn senal_por(fd: &OwnedFd, senal: i32) {
    unsafe { libc::syscall(libc::SYS_pidfd_send_signal, fd.as_raw_fd(), senal, 0_usize, 0) };
}

fn abrir_fd(id: u32) -> io::Result<OwnedFd> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, id as libc::pid_t, 0) };
    if fd < 0 { Err(io::Error::last_os_error()) } else { Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) }) }
}

/// Un programa que no abrió la app, sino uno de los que ella abrió.
struct Ajeno {
    id: u32,
    fd: OwnedFd,
}

/// Los que se encontraron la última vez. Buscarlos es mirar todos los procesos del equipo.
#[derive(Default)]
struct Ajenos {
    vistos: Vec<Ajeno>,
    buscados: Option<Instant>,
}

impl Ajenos {
    fn toca_buscar(&self, ultimo_abierto: Instant, ahora: Instant) -> bool {
        self.buscados.is_none_or(|b| b < ultimo_abierto + ASENTARSE || ahora >= b + CADA_TANTO)
    }
}

/// Grupo de procesos. Si la app termina de cualquier forma, terminan todos.
pub struct Trabajo {
    marca: String,
    hijos: Mutex<Vec<Arc<Hijo>>>,
    ajenos: Mutex<Ajenos>,
}

impl Trabajo {
    pub fn nuevo() -> io::Result<Self> {
        static CUENTA: AtomicU32 = AtomicU32::new(0);
        let n = CUENTA.fetch_add(1, Ordering::Relaxed);
        // El reloj distingue esta app de otra anterior que haya tenido el mismo número.
        let reloj = super::sistema::reloj().mono;
        let marca = format!("{}.{reloj}.{n}", std::process::id());
        Ok(Self { marca, hijos: Mutex::default(), ajenos: Mutex::default() })
    }

    /// Pide a todo el grupo que termine. Lo que devuelve sirve para esperarlos.
    pub fn terminar(&self) -> Salientes {
        let mut hijos: Vec<_> = self.hijos.lock().unwrap().clone();
        let marca = if hijos.is_empty() { String::new() } else { self.marca.clone() };
        let otros = abrir_marcados(&marca, &hijos);
        hijos.retain(|h| h.esperar(Duration::ZERO).is_none());
        for h in &hijos {
            h.mandar(libc::SIGTERM);
        }
        Salientes { hijos, otros, marca, desde: Some(Instant::now()) }
    }

    /// Procesos que siguen vivos dentro del grupo, también los que abrieron los propios programas. Uno de estos
    /// que aparezca cuando el resto ya estaba andando puede tardar en verse.
    pub fn procesos(&self) -> Vec<u32> {
        self.procesos_al(Instant::now())
    }

    fn procesos_al(&self, ahora: Instant) -> Vec<u32> {
        let hijos: Vec<_> = self.hijos.lock().unwrap().clone();
        let Some(ultimo) = hijos.iter().map(|h| h.desde).max() else { return Vec::new() };
        let mut ajenos = self.ajenos.lock().unwrap();
        if ajenos.toca_buscar(ultimo, ahora) {
            *ajenos = Ajenos { vistos: abrir_marcados(&self.marca, &hijos), buscados: Some(ahora) };
        }
        ajenos.vistos.retain(|a| !termino(&a.fd, Duration::ZERO));
        let vivos = hijos.iter().filter(|h| h.esperar(Duration::ZERO).is_none()).map(|h| h.id);
        vivos.chain(ajenos.vistos.iter().map(|a| a.id)).collect()
    }
}

impl Drop for Trabajo {
    fn drop(&mut self) {
        drop(self.terminar());
    }
}

/// Procesos de esta cuenta que nacieron con esa marca en su entorno.
fn con_marca(marca: &str) -> Vec<u32> {
    let buscada = format!("{MARCA}={marca}");
    let yo = unsafe { libc::getuid() };
    let Ok(lista) = fs::read_dir("/proc") else { return Vec::new() };
    let id_de = |e: fs::DirEntry| e.file_name().to_str()?.parse::<u32>().ok();
    lista
        .flatten()
        .filter_map(id_de)
        .filter(|id| {
            let carpeta = format!("/proc/{id}");
            if fs::metadata(&carpeta).map_or(true, |m| m.uid() != yo) {
                return false;
            }
            let mut entorno = Vec::new();
            let leido = File::open(format!("{carpeta}/environ"))
                .and_then(|f| f.take(256 * 1024).read_to_end(&mut entorno));
            leido.is_ok() && entorno.split(|b| *b == 0).any(|v| v == buscada.as_bytes())
        })
        .collect()
}

/// Los que llevan la marca y no son de los que abrió la app. Con la marca vacía, ninguno.
fn abrir_marcados(marca: &str, hijos: &[Arc<Hijo>]) -> Vec<Ajeno> {
    if marca.is_empty() {
        return Vec::new();
    }
    let ajenos = con_marca(marca).into_iter().filter(|id| hijos.iter().all(|h| h.id != *id));
    ajenos.filter_map(|id| Some(Ajeno { id, fd: abrir_fd(id).ok()? })).collect()
}

/// Procesos a los que ya se les pidió terminar. Al soltarlos, los que queden terminan por la fuerza.
#[derive(Default)]
pub struct Salientes {
    hijos: Vec<Arc<Hijo>>,
    otros: Vec<Ajeno>,
    /// Vacía si no había nada que terminar.
    marca: String,
    desde: Option<Instant>,
}

impl Salientes {
    /// Espera a que desaparezcan y suelten sus archivos. Falso si alguno no alcanzó.
    pub fn esperar(&mut self, plazo: Duration) -> bool {
        let limite = Instant::now() + plazo;
        let buenas = self.desde.map_or(limite, |d| d + POR_LAS_BUENAS).min(limite);
        self.quedan(buenas);
        // Uno que justo estaba cambiando de programa no se vio la primera vez: su entorno aparece vacío.
        self.otros = abrir_marcados(&self.marca, &self.hijos);
        self.obligar();
        self.quedan(limite);
        self.hijos.is_empty() && self.otros.is_empty()
    }

    fn quedan(&mut self, limite: Instant) {
        let resto = || limite.saturating_duration_since(Instant::now());
        self.hijos.retain(|h| h.esperar(resto()).is_none());
        self.otros.retain(|a| !termino(&a.fd, resto()));
    }

    fn obligar(&self) {
        for h in &self.hijos {
            h.mandar(libc::SIGKILL);
        }
        for a in &self.otros {
            senal_por(&a.fd, libc::SIGKILL);
        }
    }
}

impl Drop for Salientes {
    fn drop(&mut self) {
        if self.hijos.is_empty() && self.otros.is_empty() {
            return;
        }
        self.quedan(Instant::now());
        self.obligar();
        // Después de obligarlos es cosa de un instante, y si no se espera quedan anotados como terminados sin
        // que nadie lo haya visto.
        self.quedan(Instant::now() + Duration::from_millis(500));
    }
}

/// Aquí no se abren consolas solas.
pub const SIN_CONSOLA: u32 = 0;

pub struct Orden<'a> {
    pub exe: &'a Path,
    pub argumentos: &'a [&'a str],
    pub carpeta: &'a Path,
    pub trabajo: &'a Trabajo,
    /// Se le va a escribir por la entrada estándar.
    pub con_entrada: bool,
    /// Se va a leer lo que imprima. Si no, va a `registro`, y si tampoco hay, se pierde.
    pub con_salida: bool,
    pub registro: Option<File>,
    /// Solo significa algo en Windows.
    pub banderas: u32,
}

pub struct Proceso {
    hijo: Arc<Hijo>,
    pub entrada: Option<File>,
    pub salida: Option<File>,
}

impl Proceso {
    /// Código con el que terminó, o `None` si no terminó en ese plazo.
    pub fn esperar(&self, ms: u32) -> Option<u32> {
        self.hijo.esperar(Duration::from_millis(ms as u64))
    }
}

/// Abre un programa dentro del grupo. Vive a lo más lo que viva el hilo que lo abre.
pub fn lanzar(orden: Orden) -> io::Result<Proceso> {
    let _ = orden.banderas;
    let mut c = Command::new(orden.exe);
    c.args(orden.argumentos).current_dir(orden.carpeta).env(MARCA, &orden.trabajo.marca);
    c.stdin(if orden.con_entrada { Stdio::piped() } else { Stdio::null() });
    let mut salida = None;
    if orden.con_salida {
        let (lee, escribe) = io::pipe()?;
        c.stdout(escribe.try_clone()?).stderr(escribe);
        salida = Some(File::from(OwnedFd::from(lee)));
    } else if let Some(registro) = orden.registro {
        c.stdout(registro.try_clone()?).stderr(registro);
    } else {
        c.stdout(Stdio::null()).stderr(Stdio::null());
    }
    let app = std::process::id() as libc::pid_t;
    unsafe {
        c.pre_exec(move || {
            // Lo que guarde es solo para esta cuenta, y no puede ganar permisos que la app no tiene.
            libc::umask(0o077);
            libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
            // Algunas distribuciones, como CachyOS, dan la memoria de a 2 MB aunque el programa use solo una parte.
            libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0);
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) != 0 {
                return Err(io::Error::last_os_error());
            }
            // La app pudo morir justo antes de pedirlo.
            if libc::getppid() == app { Ok(()) } else { Err(io::ErrorKind::Interrupted.into()) }
        });
    }
    let mut nacido = c.spawn()?;
    let id = nacido.id();
    let fd = abrir_fd(id).inspect_err(|_| {
        let _ = nacido.kill().and_then(|()| nacido.wait());
    })?;
    let hijo = Arc::new(Hijo { id, fd, desde: Instant::now(), codigo: Mutex::new(None) });
    orden.trabajo.hijos.lock().unwrap().push(hijo.clone());
    let entrada = nacido.stdin.take().map(|e| File::from(OwnedFd::from(e)));
    Ok(Proceso { hijo, entrada, salida })
}

/// Abre un programa que sigue su vida aparte, como el navegador: ni termina con la app ni queda a su nombre.
pub fn soltar(c: &mut Command) -> io::Result<()> {
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe {
        c.pre_exec(|| match libc::fork() {
            -1 => Err(io::Error::last_os_error()),
            0 => {
                libc::setsid();
                Ok(())
            }
            // El de entremedio termina y el otro queda a cargo del sistema.
            _ => libc::_exit(0),
        });
    }
    c.spawn()?.wait()?;
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use std::io::Write;
    use std::thread;

    use super::*;

    fn orden<'a>(trabajo: &'a Trabajo, exe: &'a str, argumentos: &'a [&'a str]) -> Orden<'a> {
        Orden {
            exe: Path::new(exe),
            argumentos,
            carpeta: Path::new("/"),
            trabajo,
            con_entrada: false,
            con_salida: false,
            registro: None,
            banderas: 0,
        }
    }

    /// CachyOS da de a 2 MB por omisión, aunque el programa use solo una parte.
    #[test]
    fn no_recibe_memoria_de_mas() {
        let trabajo = Trabajo::nuevo().unwrap();
        let pedido = ["THP_enabled", "/proc/self/status"];
        let mut p = lanzar(Orden { con_salida: true, ..orden(&trabajo, "grep", &pedido) }).unwrap();
        let mut texto = String::new();
        p.salida.take().unwrap().read_to_string(&mut texto).unwrap();
        assert_eq!(texto.split_ascii_whitespace().last(), Some("0"), "{texto}");
    }

    #[test]
    fn lanza_habla_y_termina() {
        let trabajo = Trabajo::nuevo().unwrap();
        // `sort` lee la entrada hasta el final y la devuelve ordenada.
        let mut p =
            lanzar(Orden { con_entrada: true, con_salida: true, ..orden(&trabajo, "sort", &[]) }).unwrap();
        p.entrada.take().unwrap().write_all(b"pera\nmanzana\n").unwrap();
        let mut texto = String::new();
        p.salida.take().unwrap().read_to_string(&mut texto).unwrap();
        assert_eq!(texto, "manzana\npera\n");
        assert_eq!(p.esperar(5000), Some(0));

        let p = lanzar(orden(&trabajo, "sh", &["-c", "exit 7"])).unwrap();
        assert_eq!(p.esperar(10_000), Some(7));
        assert_eq!(p.esperar(0), Some(7), "se puede volver a preguntar");
        assert!(trabajo.procesos().is_empty());
        assert!(lanzar(orden(&trabajo, "/no/existe", &[])).is_err());

        // Uno que espera para siempre muere con el grupo.
        let p = lanzar(orden(&trabajo, "sleep", &["1000"])).unwrap();
        assert_eq!(p.esperar(50), None);
        assert_eq!(trabajo.procesos(), [p.hijo.id]);
        assert!(trabajo.terminar().esperar(Duration::from_secs(5)));
        assert_eq!(p.esperar(0), Some(128 + libc::SIGTERM as u32));
        assert!(trabajo.procesos().is_empty());
    }

    #[test]
    fn lo_que_se_queja_tambien_se_lee() {
        let trabajo = Trabajo::nuevo().unwrap();
        let o = orden(&trabajo, "sh", &["-c", "echo uno; echo dos >&2"]);
        let p = lanzar(Orden { con_salida: true, ..o }).unwrap();
        let mut texto = String::new();
        p.salida.unwrap().read_to_string(&mut texto).unwrap();
        assert_eq!(texto, "uno\ndos\n");
    }

    #[test]
    fn el_que_no_hace_caso_termina_igual() {
        let trabajo = Trabajo::nuevo().unwrap();
        let o = orden(&trabajo, "sh", &["-c", "trap '' TERM; echo listo; while :; do sleep 0.1; done"]);
        let mut p = lanzar(Orden { con_salida: true, ..o }).unwrap();
        let mut listo = [0; 6];
        p.salida.as_mut().unwrap().read_exact(&mut listo).unwrap();
        let comienzo = Instant::now();
        assert!(trabajo.terminar().esperar(Duration::from_secs(5)));
        assert_eq!(p.esperar(0), Some(128 + libc::SIGKILL as u32));
        assert!(comienzo.elapsed() < Duration::from_secs(3));
    }

    /// El auxiliar de Soloist hace esto: se separa de quien lo abrió y queda en otro grupo.
    #[test]
    fn encuentra_y_cierra_a_los_que_se_separan() {
        let trabajo = Trabajo::nuevo().unwrap();
        let o = orden(&trabajo, "sh", &["-c", "(setsid sleep 1000 &); echo listo; exec sleep 1000"]);
        let mut p = lanzar(Orden { con_salida: true, ..o }).unwrap();
        let mut listo = [0; 6];
        p.salida.as_mut().unwrap().read_exact(&mut listo).unwrap();
        // El separado alcanza a ser otros dos programas, y mientras cambia de uno a otro no se lo ve.
        let limite = Instant::now() + Duration::from_secs(10);
        let mut todos = trabajo.procesos();
        while todos.len() < 2 && Instant::now() < limite {
            thread::sleep(Duration::from_millis(5));
            todos = trabajo.procesos();
        }
        assert_eq!((todos.len(), todos[0]), (2, p.hijo.id));
        let otro = Trabajo::nuevo().unwrap();
        assert!(otro.procesos().is_empty(), "los de otro grupo no se mezclan");
        assert!(trabajo.terminar().esperar(Duration::from_secs(5)));
        assert!(con_marca(&trabajo.marca).is_empty());
    }

    /// La app mide la memoria cada 5 segundos. Si cada vez mirara todos los procesos, en un escritorio con cientos de ellos
    /// gastaría más en eso que en todo lo demás.
    #[test]
    fn recuerda_a_los_que_ya_encontro() {
        let trabajo = Trabajo::nuevo().unwrap();
        let p = lanzar(orden(&trabajo, "sleep", &["1000"])).unwrap();
        let hallados = |ahora| {
            let mut ids = trabajo.procesos_al(ahora);
            ids.sort();
            ids
        };
        let asentado = Instant::now() + ASENTARSE;
        assert_eq!(hallados(asentado), [p.hijo.id]);
        // Aparece otro, y no lo abrió la app.
        let mut otro = Command::new("sleep").arg("1000").env(MARCA, &trabajo.marca).spawn().unwrap();
        let limite = Instant::now() + Duration::from_secs(10);
        while con_marca(&trabajo.marca).len() < 2 && Instant::now() < limite {
            thread::sleep(Duration::from_millis(5));
        }
        let mut todos = [p.hijo.id, otro.id()];
        todos.sort();
        assert_eq!(hallados(asentado + Duration::from_secs(5)), [p.hijo.id], "en cada medida no se buscan");
        assert_eq!(hallados(asentado + CADA_TANTO), todos);
        // Para saber que terminó no hace falta buscar.
        otro.kill().unwrap();
        otro.wait().unwrap();
        assert_eq!(hallados(asentado + CADA_TANTO + Duration::from_secs(5)), [p.hijo.id]);
    }

    /// El motor abre a su auxiliar un momento después de partir.
    #[test]
    fn los_busca_hasta_que_el_programa_termina_de_partir() {
        let trabajo = Trabajo::nuevo().unwrap();
        let p = lanzar(orden(&trabajo, "sleep", &["1000"])).unwrap();
        assert_eq!(trabajo.procesos(), [p.hijo.id]);
        let mut otro = Command::new("sleep").arg("1000").env(MARCA, &trabajo.marca).spawn().unwrap();
        let limite = Instant::now() + Duration::from_secs(10);
        while trabajo.procesos().len() < 2 && Instant::now() < limite {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(trabajo.procesos(), [p.hijo.id, otro.id()]);
        otro.kill().unwrap();
        otro.wait().unwrap();
    }

    /// Mientras un programa cambia por otro, el sistema muestra su entorno vacío y la primera mirada se lo salta.
    #[test]
    fn antes_de_dar_por_terminado_mira_otra_vez() {
        let trabajo = Trabajo::nuevo().unwrap();
        let p = lanzar(orden(&trabajo, "sleep", &["1000"])).unwrap();
        let mut sin_verlo = Salientes::default();
        sin_verlo.marca = trabajo.marca.clone();
        assert!(sin_verlo.esperar(Duration::from_secs(5)));
        assert_eq!(p.esperar(0), Some(128 + libc::SIGKILL as u32));
    }

    #[test]
    fn muere_con_quien_lo_abrio() {
        let trabajo = Arc::new(Trabajo::nuevo().unwrap());
        let t = trabajo.clone();
        let p = thread::spawn(move || lanzar(orden(&t, "sleep", &["1000"])).unwrap()).join().unwrap();
        assert_eq!(p.esperar(5000), Some(128 + libc::SIGKILL as u32));
    }

    #[test]
    fn lo_que_guarda_un_programa_es_solo_para_esta_cuenta() {
        let trabajo = Trabajo::nuevo().unwrap();
        let ruta = std::env::temp_dir().join(format!("sonus-umask-{}", std::process::id()));
        let texto = ruta.to_string_lossy();
        let p = lanzar(orden(&trabajo, "touch", &[&texto])).unwrap();
        assert_eq!(p.esperar(5000), Some(0));
        assert_eq!(fs::metadata(&ruta).unwrap().mode() & 0o777, 0o600);
        fs::remove_file(&ruta).unwrap();
        // El navegador, en cambio, trabaja como siempre.
        let antes = unsafe { libc::umask(0o022) };
        soltar(Command::new("touch").arg(&ruta)).unwrap();
        while !ruta.exists() {
            thread::sleep(Duration::from_millis(5));
        }
        unsafe { libc::umask(antes) };
        assert_eq!(fs::metadata(&ruta).unwrap().mode() & 0o777, 0o644);
        fs::remove_file(&ruta).unwrap();
    }

    #[test]
    fn soltar_no_deja_hijos_y_avisa_si_no_existe() {
        soltar(Command::new("sleep").arg("0.2")).unwrap();
        assert!(soltar(&mut Command::new("/no/existe")).is_err());
    }
}
