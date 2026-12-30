//! Cuánta memoria ocupa cada proceso y cómo devolver la que ya no se usa.
//!
//! La cifra que cuenta es la columna Memoria del Monitor del sistema de Plasma, que los demás monitores llaman
//! PSS: lo que ocupa el proceso, con cada página compartida repartida entre los programas que la usan.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Cómo se le quita al motor lo que no usa, en dos vueltas. De cada una: cuánto se espera antes de empezar a mirarlo y, desde ahí,
/// cada cuánto se pide y qué parte de lo que no ha tocado, en tanto por ciento.
///
/// El motor repite lo suyo cada unos 5 segundos. Si se mira menos que eso, parece que le sobra lo que todavía usa: se le quita,
/// vuelve enseguida, y vuelve ocupando más, porque el sistema trae cada página de su programa con las vecinas.
///
/// La primera vuelta le saca pronto lo que usó para empezar la canción, y la segunda, lo de la canción anterior. Se pide por partes
/// porque quien elige qué soltar es el núcleo, y solo respeta de verdad lo que ha visto usarse dos veces: una por pedido.
const VUELTAS: [(Duration, &[(Duration, u64)]); 2] = [
    (Duration::from_millis(1500), &[(Duration::from_secs(3), 30), (Duration::from_secs(3), 100)]),
    (
        Duration::from_secs(2),
        &[(Duration::from_secs(6), 30), (Duration::from_secs(5), 50), (Duration::from_secs(5), 100)],
    ),
];
/// Un pedido tan chico no suelta nada que importe, pero hace que el núcleo anote qué se ha usado hasta ahí.
const POCO: u64 = 4096;
/// Por menos datos que estos no vale la pena molestar.
const DATOS_MINIMO: u64 = 1024 * 1024;
/// Ni por menos copias que estas: para que sigan a mano hay que leer de nuevo el programa entero.
const COPIAS_MINIMO: u64 = 4 * 1024 * 1024;
/// Cuánto tiene que crecer el motor para volver a recuperar lo que no usa.
const CRECIDA: u64 = 8 * 1024 * 1024;
/// Lo menos que pasa entre una vez y la siguiente.
const ENTRE_RECUPERACIONES: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Medida {
    /// Lo que muestra el Monitor del sistema.
    pub privada: u64,
    /// Contando enteras las páginas que se comparten con otros programas.
    pub total: u64,
    /// La memoria que el proceso pidió, esté en la RAM o en el intercambio.
    pub reservada: u64,
}

impl std::ops::AddAssign for Medida {
    fn add_assign(&mut self, otra: Self) {
        self.privada += otra.privada;
        self.total += otra.total;
        self.reservada += otra.reservada;
    }
}

/// Un renglón de `/proc/<id>/smaps_rollup`, en bytes.
fn renglon(texto: &str, clave: &str) -> Option<u64> {
    let linea = texto.lines().find_map(|l| l.strip_prefix(clave)?.strip_prefix(':'))?;
    Some(linea.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()? * 1024)
}

/// Entiende `/proc/<id>/smaps_rollup`.
fn leer(texto: &str) -> Option<Medida> {
    Some(Medida {
        privada: renglon(texto, "Pss")?,
        total: renglon(texto, "Rss")?,
        reservada: renglon(texto, "Anonymous")? + renglon(texto, "Swap").unwrap_or(0),
    })
}

fn medir(quien: &str) -> Option<Medida> {
    leer(&fs::read_to_string(format!("/proc/{quien}/smaps_rollup")).ok()?)
}

pub fn propia() -> Medida {
    medir("self").unwrap_or_default()
}

/// Suma de los procesos indicados. Los que ya terminaron no cuentan.
pub fn de_procesos(ids: &[u32]) -> Medida {
    let mut suma = Medida::default();
    for m in ids.iter().filter_map(|id| medir(&id.to_string())) {
        suma += m;
    }
    suma
}

/// Suelta de la RAM las partes de este programa que no se estén usando. Son copias de lo que está en el disco,
/// así que las que hagan falta vuelven solas al tocarlas.
pub fn adelgazar() {
    let Ok(mapas) = File::open("/proc/self/smaps") else { return };
    for (desde, hasta) in iguales_al_disco(BufReader::new(mapas).lines().map_while(Result::ok)) {
        unsafe { libc::madvise(desde as *mut libc::c_void, hasta - desde, libc::MADV_DONTNEED) };
    }
}

/// Zonas que se pueden soltar: vienen de un archivo, no se pueden escribir y nunca cambiaron. Lo último importa,
/// porque al arrancar el programa se corrige una parte de sí mismo que después queda de solo lectura.
fn iguales_al_disco(lineas: impl Iterator<Item = String>) -> Vec<(usize, usize)> {
    let mut lista = Vec::new();
    let mut candidata = false;
    for l in lineas {
        let mut partes = l.split_ascii_whitespace();
        let Some(primera) = partes.next() else { continue };
        if let Some(clave) = primera.strip_suffix(':') {
            // Las que cambiaron se cuentan como anónimas, estén en la RAM o en el intercambio.
            let tiene = partes.next().is_some_and(|n| n != "0");
            if candidata && tiene && matches!(clave, "Anonymous" | "Swap") {
                lista.pop();
                candidata = false;
            }
            continue;
        }
        candidata = false;
        let permisos = partes.next().unwrap_or_default();
        let de_archivo = partes.nth(3).is_some_and(|a| a.starts_with('/'));
        if !matches!(permisos.get(..2), Some("r-")) || !de_archivo {
            continue;
        }
        let limites = primera.split_once('-').map(|(a, b)| {
            (usize::from_str_radix(a, 16).unwrap_or(0), usize::from_str_radix(b, 16).unwrap_or(0))
        });
        if let Some(l) = limites.filter(|(desde, hasta)| desde < hasta) {
            lista.push(l);
            candidata = true;
        }
    }
    lista
}

// ---- La memoria del motor ---------------------------------------------------------------------
//
// Un programa no puede soltar memoria de otro. Pero el escritorio pone cada programa que abre en un grupo (un cgroup),
// con todo lo que ese programa lance, y a la persona dueña del grupo el núcleo le acepta que recupere su memoria.

/// Hace que el sistema recupere lo que el motor y la app tienen en la RAM sin usarlo. Son copias de lo que está en el disco,
/// como el programa del motor, que se carga casi entero al partir. Y son datos, como la canción que todavía no suena.
///
/// Toma unos 25 segundos. Si se pide de nuevo mientras tanto, porque empezó otra canción, se parte otra vez.
pub fn recuperar(motor: Vec<u32>) {
    if motor.is_empty() || !TURNO.pedir(motor) {
        return;
    }
    let tarea = || {
        while let Some(motor) = TURNO.tomar() {
            let procesos: Vec<_> = motor.into_iter().chain([std::process::id()]).collect();
            if let Some(grupo) = grupo() {
                let cabe = libre_comprimido(&fs::read_to_string("/proc/swaps").unwrap_or_default());
                recuperar_en(&grupo, &procesos, cabe, &mut |cuanto| TURNO.esperar(cuanto));
            }
        }
    };
    if thread::Builder::new().name("memoria".into()).stack_size(64 * 1024).spawn(tarea).is_err() {
        while TURNO.tomar().is_some() {}
    }
}

/// Si se está en eso.
pub fn recuperando() -> bool {
    TURNO.ocupado()
}

static TURNO: Turno = Turno::nuevo();

/// Un solo hilo mira y pide. Lo que llega mientras tanto reemplaza a lo que hacía.
struct Turno {
    encargo: Mutex<Encargo>,
    llego: Condvar,
}

struct Encargo {
    /// Los procesos del motor, hasta que el hilo los toma.
    motor: Option<Vec<u32>>,
    ocupado: bool,
}

impl Turno {
    const fn nuevo() -> Self {
        Self { encargo: Mutex::new(Encargo { motor: None, ocupado: false }), llego: Condvar::new() }
    }

    /// Contesta si hay que partir el hilo.
    fn pedir(&self, motor: Vec<u32>) -> bool {
        let mut encargo = self.encargo.lock().unwrap();
        encargo.motor = Some(motor);
        self.llego.notify_one();
        !std::mem::replace(&mut encargo.ocupado, true)
    }

    /// El último encargo. Si no hay, el hilo termina.
    fn tomar(&self) -> Option<Vec<u32>> {
        let mut encargo = self.encargo.lock().unwrap();
        encargo.ocupado = encargo.motor.is_some();
        encargo.motor.take()
    }

    /// Contesta si pasó todo ese tiempo sin que llegara otro.
    fn esperar(&self, cuanto: Duration) -> bool {
        let encargo = self.encargo.lock().unwrap();
        self.llego.wait_timeout_while(encargo, cuanto, |e| e.motor.is_none()).unwrap().0.motor.is_none()
    }

    fn ocupado(&self) -> bool {
        self.encargo.lock().unwrap().ocupado
    }
}

/// Decide cuándo recuperar mientras el motor funciona. En Windows el sistema le pone un tope; aquí se mira si creció.
#[derive(Debug, Default)]
pub struct Vigia {
    /// Lo menos que ha ocupado el motor. Si crece y no hay cómo bajarlo, se parte de nuevo desde donde quedó.
    piso: Option<u64>,
    /// Lo que ocupaba en la medida anterior.
    anterior: u64,
    ultima: Option<Instant>,
    /// Veces seguidas que se recuperó sin que bajara.
    intentos: u8,
}

impl Vigia {
    /// Recibe cada medida del motor, y si ya se lo está recuperando.
    pub fn conviene(&mut self, motor: u64, recuperando: bool, ahora: Instant) -> bool {
        if motor == 0 {
            *self = Self::default();
            return false;
        }
        // Apenas se le quita lo que no usa baja más de la cuenta, hasta que trae de vuelta lo que sí. Vale lo que se mantiene.
        let motor = motor.max(std::mem::replace(&mut self.anterior, motor));
        let piso = *self.piso.insert(self.piso.map_or(motor, |p| p.min(motor)));
        if motor < piso + CRECIDA {
            self.intentos = 0;
            return false;
        }
        if recuperando || self.ultima.is_some_and(|u| ahora.duration_since(u) < ENTRE_RECUPERACIONES) {
            return false;
        }
        // La primera pudo pillarlo a medio crecer, y lo que tocaba en ese momento se quedó. Si con la segunda tampoco
        // baja, es lo que necesita.
        if self.intentos == 2 {
            (self.piso, self.intentos) = (Some(motor), 0);
            return false;
        }
        (self.ultima, self.intentos) = (Some(ahora), self.intentos + 1);
        true
    }
}

/// `cabe` es cuántos datos se pueden apartar. `esperar` contesta si hay que seguir.
fn recuperar_en(grupo: &Path, procesos: &[u32], cabe: u64, esperar: &mut dyn FnMut(Duration) -> bool) {
    let Ok(pedido) = File::options().write(true).open(grupo.join("memory.reclaim")) else { return };
    // Los núcleos anteriores al 6.9 no entienden el pedido, y ahí todo queda como estaba.
    let pedir =
        |cuanto: u64, de_que: &str| (&pedido).write_all(format!("{cuanto} swappiness={de_que}\n").as_bytes());
    for (antes, partes) in VUELTAS {
        if !esta_solo(grupo, procesos) || !esperar(antes) {
            return;
        }
        procesos.iter().for_each(|id| empezar_a_mirar(*id));
        for (vistazo, parte) in partes {
            if !esperar(*vistazo) || !esta_solo(grupo, procesos) {
                return;
            }
            let mut visto = Visto::default();
            for uno in procesos.iter().filter_map(|id| mirar(*id)) {
                visto.copias_usadas += uno.copias_usadas;
                visto.datos_sin_usar += uno.datos_sin_usar;
            }
            let datos = visto.datos_sin_usar.min(cabe);
            if datos >= DATOS_MINIMO {
                pedir_datos(datos * parte / 100, pedir);
            } else if *parte < 100 {
                let _ = pedir(POCO, "0");
            }
            if *parte == 100 {
                devolver_copias(grupo, procesos, visto.copias_usadas, pedir);
            }
        }
        // Para hacer esto volvieron a la RAM algunas partes de este programa.
        adelgazar();
    }
}

/// Pide las copias de lo que está en el disco que nadie tocó mientras se miraba.
fn devolver_copias(grupo: &Path, procesos: &[u32], usadas: u64, pedir: impl Fn(u64, &str) -> io::Result<()>) {
    let estado = fs::read_to_string(grupo.join("memory.stat")).unwrap_or_default();
    let Some(copias) = sobrante(&estado, usadas) else { return };
    if pedir(copias, "0").is_err_and(|e| e.raw_os_error() == Some(libc::EINVAL)) {
        return;
    }
    // Windows deja a mano lo que le quita a un programa. Linux bota las copias, y lo primero que hiciera el motor después
    // tendría que esperar al disco: la próxima canción, por ejemplo. La que se trae no se le cuenta a nadie, y el sistema la
    // suelta si le falta RAM.
    procesos.iter().for_each(|id| traer_copia(Path::new(&format!("/proc/{id}/exe"))));
}

/// Los núcleos que no entienden «max» contestan que el pedido está mal. Con 200, lo más que aceptan, parten por los datos solo si
/// no quedan copias del disco que soltar.
fn pedir_datos(cuanto: u64, pedir: impl Fn(u64, &str) -> io::Result<()>) {
    if pedir(cuanto, "max").is_err_and(|e| e.raw_os_error() == Some(libc::EINVAL)) {
        let _ = pedir(cuanto, "200");
    }
}

/// Cuántos datos puede guardar el sistema comprimidos en la RAM, según `/proc/swaps`. Ninguno si los manda a un disco: lo que
/// hiciera falta para seguir sonando tendría que esperarlo.
fn libre_comprimido(lugares: &str) -> u64 {
    let entender = |l: &str| {
        let mut partes = l.split_ascii_whitespace();
        let (lugar, _tipo) = (partes.next()?, partes.next()?);
        let mut numero = || partes.next()?.parse::<i64>().ok();
        let (total, usado, prioridad) = (numero()?, numero()?, numero()?);
        let libre = if lugar.starts_with("/dev/zram") { (total - usado).max(0) as u64 * 1024 } else { 0 };
        Some((prioridad, libre))
    };
    // El núcleo llena primero el de más prioridad.
    lugares.lines().skip(1).filter_map(entender).max().map_or(0, |(_, libre)| libre)
}

fn grupo() -> Option<PathBuf> {
    carpeta_del_grupo(&fs::read_to_string("/proc/self/cgroup").ok()?)
}

/// Entiende `/proc/self/cgroup`. El renglón del cero es el del árbol común a todos los recursos.
fn carpeta_del_grupo(texto: &str) -> Option<PathBuf> {
    Some(Path::new("/sys/fs/cgroup").join(texto.lines().find_map(|l| l.strip_prefix("0::/"))?))
}

/// Si en el grupo no hay otros programas. Los habría, por ejemplo, si la app se abrió desde una consola.
fn esta_solo(grupo: &Path, procesos: &[u32]) -> bool {
    fs::read_to_string(grupo.join("cgroup.procs"))
        .is_ok_and(|lista| lista.lines().all(|l| l.parse().is_ok_and(|id| procesos.contains(&id))))
}

/// Olvida qué partes de su memoria tocó un proceso, para saber cuáles toca desde ahora.
fn empezar_a_mirar(id: u32) {
    let _ = fs::write(format!("/proc/{id}/clear_refs"), "1");
}

/// Lo que se vio de la memoria de un proceso desde que se lo empezó a mirar.
#[derive(Debug, Default, PartialEq, Eq)]
struct Visto {
    /// De lo que leyó del disco, lo que tocó.
    copias_usadas: u64,
    /// De sus datos, lo que no tocó.
    datos_sin_usar: u64,
}

fn mirar(id: u32) -> Option<Visto> {
    let mapas = File::open(format!("/proc/{id}/smaps")).ok()?;
    Some(entender(BufReader::new(mapas).lines().map_while(Result::ok)))
}

/// Entiende `/proc/<id>/smaps`.
fn entender(lineas: impl Iterator<Item = String>) -> Visto {
    let (mut visto, mut del_disco, mut residente, mut tocada) = (Visto::default(), false, 0, 0);
    for l in lineas {
        let mut partes = l.split_ascii_whitespace();
        let Some(primera) = partes.next() else { continue };
        let Some(clave) = primera.strip_suffix(':') else {
            let archivo = partes.nth(4).unwrap_or_default();
            del_disco =
                archivo.starts_with('/') && !["/memfd:", "/dev/"].iter().any(|a| archivo.starts_with(a));
            continue;
        };
        let valor = partes.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0) * 1024;
        match clave {
            "Rss" => residente = valor,
            "Referenced" => tocada = valor,
            // Lo que el programa cambió de un archivo ya no es una copia, es un dato. No se sabe cuál de los dos tocó, así que
            // en ambos se supone que fue ese.
            "Anonymous" => {
                visto.datos_sin_usar += valor.saturating_sub(tocada);
                if del_disco {
                    visto.copias_usadas += tocada.min(residente.saturating_sub(valor));
                }
            }
            _ => {}
        }
    }
    visto
}

/// Cuánto pedirle al núcleo según `memory.stat`: lo leído del disco, menos todo lo que se está usando.
fn sobrante(estado: &str, usado: u64) -> Option<u64> {
    let valor = |clave: &str| {
        estado.lines().find_map(|l| l.strip_prefix(clave)?.strip_prefix(' ')?.trim().parse::<u64>().ok())
    };
    // Las imágenes que se comparten con el escritorio cuentan como archivos, pero no están en el disco.
    let imagenes = valor("shmem")?;
    let sin_usar = |clave| Some(valor(clave)?.saturating_sub(imagenes).saturating_sub(usado));
    // Lo que ningún programa tiene abierto no se le cuenta a ninguno, así que por eso solo no vale la pena.
    if sin_usar("file_mapped")? < COPIAS_MINIMO {
        return None;
    }
    sin_usar("file")
}

/// Trae a la RAM el programa del motor, para que no parta leyéndolo a saltos. Si el sistema ya guardaba una copia la suelta
/// antes: al leerse de nuevo se le cuenta a este grupo, que es la única manera de poder recuperarla después. Lo que se leyó
/// antes de abrir la app se le cuenta a otro.
pub fn leer_de_nuevo(programa: &Path) {
    if grupo().is_some_and(|g| esta_solo(&g, &[std::process::id()])) {
        soltar_copia(programa);
    }
    traer_copia(programa);
}

fn soltar_copia(ruta: &Path) {
    if let Ok(f) = File::open(ruta) {
        unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
}

/// Le pide al sistema una copia en la RAM de un archivo entero. No espera a que la termine, y lo que ya tenía no lo lee otra
/// vez.
fn traer_copia(ruta: &Path) {
    /// De un pedido más grande el núcleo puede leer solo el comienzo.
    const TROZO: i64 = 128 * 1024;
    let Ok(f) = File::open(ruta) else { return };
    let largo = f.metadata().map_or(0, |m| m.len() as i64);
    for desde in (0..largo).step_by(TROZO as usize) {
        unsafe { libc::posix_fadvise(f.as_raw_fd(), desde, TROZO, libc::POSIX_FADV_WILLNEED) };
    }
}

#[cfg(test)]
mod pruebas {
    use std::process::{Child, Command, Stdio};
    use std::ptr;

    use super::*;

    #[test]
    fn entiende_lo_que_dice_el_sistema() {
        let texto = "559c5a0f0000-7ffd3b5f1000 ---p 00000000 00:00 0    [rollup]\n\
                     Rss:                2464 kB\nPss:                 321 kB\nPss_Dirty:            90 kB\n\
                     Anonymous:           100 kB\nSwap:                  8 kB\nSwapPss:               8 kB\n";
        let kb = 1024;
        assert_eq!(leer(texto), Some(Medida { privada: 321 * kb, total: 2464 * kb, reservada: 108 * kb }));
        assert_eq!(leer(""), None);
    }

    #[test]
    fn solo_suelta_lo_que_esta_igual_en_el_disco() {
        let texto = "1000-3000 r-xp 00001000 08:01 131 /usr/bin/sonus\nRss: 8 kB\nAnonymous: 0 kB\nSwap: 0 kB\n\
                     3000-4000 r--p 00003000 08:01 131 /usr/bin/sonus\nRss: 4 kB\nAnonymous: 4 kB\nSwap: 0 kB\n\
                     4000-5000 r--p 00004000 08:01 131 /usr/bin/sonus\nRss: 0 kB\nAnonymous: 0 kB\nSwap: 4 kB\n\
                     5000-6000 rw-p 00005000 08:01 131 /usr/bin/sonus\nAnonymous: 0 kB\nSwap: 0 kB\n\
                     6000-7000 rw-p 00000000 00:00 0 [heap]\nAnonymous: 0 kB\nSwap: 0 kB\n\
                     7000-8000 r--p 00000000 08:01 9 /usr/share/fonts/Con espacio.ttf\nAnonymous: 0 kB\nSwap: 0 kB\n\
                     8000-9000 r-xp 00000000 00:00 0 [vdso]\nAnonymous: 0 kB\nVmFlags: rd ex\n\
                     9000-a000 ---p 00000000 00:00 0\nAnonymous: 0 kB\n";
        let zonas = iguales_al_disco(texto.lines().map(str::to_string));
        assert_eq!(zonas, [(0x1000, 0x3000), (0x7000, 0x8000)]);
    }

    /// Esta lista vive en la parte que el programa corrige al arrancar.
    static CORREGIDA: [&str; 4] = ["uno", "dos", "tres", "cuatro"];

    #[test]
    fn despues_de_adelgazar_todo_sigue_en_su_lugar() {
        adelgazar();
        assert_eq!(std::hint::black_box(CORREGIDA).concat(), "unodostrescuatro");
        let antes = propia().total;
        let mapas = File::open("/proc/self/smaps").unwrap();
        assert!(!iguales_al_disco(BufReader::new(mapas).lines().map_while(Result::ok)).is_empty());
        assert!(antes > 0);
    }

    #[test]
    fn encuentra_el_grupo_en_que_la_puso_el_escritorio() {
        let propio = "/user.slice/user-1000.slice/user@1000.service/app.slice/app-sonus@4f.service";
        let ruta = Path::new("/sys/fs/cgroup").join(&propio[1..]);
        assert_eq!(carpeta_del_grupo(&format!("0::{propio}\n")), Some(ruta.clone()));
        // Las distribuciones de antes tenían además un árbol por cada recurso.
        assert_eq!(carpeta_del_grupo(&format!("9:memory:/otro\n0::{propio}\n")), Some(ruta));
        assert_eq!(carpeta_del_grupo("9:memory:/otro\n"), None);
    }

    #[test]
    fn solo_sobra_lo_que_esta_tambien_en_el_disco_y_nadie_toca() {
        let mb = 1024 * 1024;
        // Además de sus datos, el grupo tiene 3 MB en imágenes que comparte con el escritorio.
        let sobra = |leido: u64, abierto: u64, usado: u64| {
            let (leido, abierto) = ((leido + 3) * mb, (abierto + 3) * mb);
            let estado = format!("anon {}\nfile {leido}\nshmem {}\nfile_mapped {abierto}\n", 9 * mb, 3 * mb);
            sobrante(&estado, usado)
        };
        assert_eq!(sobra(21, 21, 2 * mb), Some(19 * mb));
        assert_eq!(sobra(21, 21, 17 * mb), Some(4 * mb));
        assert_eq!(
            sobra(21, 21, 17 * mb + 1),
            None,
            "por tan poco no vale la pena leer de nuevo el programa entero"
        );
        assert_eq!(sobra(21, 21, 30 * mb), None);
        assert_eq!(sobrante("", 0), None);
        // Las copias que quedaron a mano no se le cuentan a ningún programa: por ellas no se vuelve a empezar. Pero si hay
        // algo más que soltar se piden también, porque el núcleo parte por lo que nadie tiene abierto.
        assert_eq!(sobra(40, 2, 2 * mb), None);
        assert_eq!(sobra(40, 24, 2 * mb), Some(38 * mb));
    }

    #[test]
    fn distingue_las_copias_del_disco_de_los_datos_y_lo_que_se_usa_de_cada_uno() {
        // El programa del motor, con una parte corregida al partir; sus datos; y una imagen que comparte.
        let mapas = "\
55e0a0000000-55e0a2000000 r-xp 00000000 00:1f 42                         /home/x/mi música/soloist
Rss:               20480 kB
Referenced:         3072 kB
Anonymous:             0 kB
55e0a2000000-55e0a2100000 r--p 02000000 00:1f 42                         /home/x/mi música/soloist
Rss:                1024 kB
Referenced:         1024 kB
Anonymous:           768 kB
7f0000000000-7f0004000000 rw-p 00000000 00:00 0                          [heap]
Rss:               18432 kB
Referenced:         4096 kB
Anonymous:         18432 kB
7f0010000000-7f0010800000 rw-p 00000000 00:00 0
Rss:                2048 kB
Referenced:            0 kB
Anonymous:          2048 kB
7f1000000000-7f1000400000 rw-s 00000000 00:01 77                         /memfd:sonus (deleted)
Rss:                4096 kB
Referenced:         4096 kB
Anonymous:             0 kB
";
        let visto = entender(mapas.lines().map(String::from));
        assert_eq!(
            visto,
            Visto { copias_usadas: (3072 + 256) * 1024, datos_sin_usar: (14336 + 2048) * 1024 }
        );
    }

    #[test]
    fn los_datos_se_apartan_solo_donde_quedan_comprimidos_en_la_ram() {
        let cabe = |lugares: &str| {
            libre_comprimido(&format!("Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n{lugares}"))
        };
        // Así viene CachyOS.
        assert_eq!(
            cabe("/dev/zram0                              partition\t32546812\t1024\t\t100\n"),
            32545788 * 1024
        );
        // En un disco, lo que hiciera falta para seguir sonando tendría que esperarlo.
        assert_eq!(cabe("/dev/nvme0n1p3                          partition\t8388604\t\t0\t\t-2\n"), 0);
        assert_eq!(cabe(""), 0);
        // Con varios, el núcleo parte por el de más prioridad.
        let disco = |prioridad| {
            format!("/swapfile                               file\t\t8388604\t\t0\t\t{prioridad}\n")
        };
        let zram = "/dev/zram0                              partition\t4194300\t\t0\t\t5\n";
        assert_eq!(cabe(&(disco(-2) + zram)), 4194300 * 1024);
        assert_eq!(cabe(&(zram.to_string() + &disco(10))), 0);
    }

    #[test]
    fn se_recupera_cuando_el_motor_crece_y_no_a_cada_rato() {
        const MB: u64 = 1024 * 1024;
        let inicio = Instant::now();
        let a_los = |s| inicio + Duration::from_secs(s);
        let mut v = Vigia::default();
        let mut conviene = |mb: u64, s: u64| v.conviene(mb * MB, false, a_los(s));
        assert!(!conviene(0, 0), "todavía no hay motor");
        assert!(!conviene(30, 5));
        assert!(!conviene(24, 10));
        assert!(!conviene(24, 15), "bajó: desde aquí se cuenta");
        assert!(!conviene(31, 20));
        assert!(conviene(32, 25));
        assert!(!conviene(33, 30), "la recuperación recién empieza");
        assert!(!conviene(23, 40));
        assert!(!conviene(40, 100), "acaba de hacerlo");
        assert!(conviene(40, 146));
        // Otro motor empieza de nuevo.
        assert!(!conviene(0, 600));
        assert!(!conviene(12, 605));
        assert!(conviene(20, 610));
    }

    #[test]
    fn lo_que_crece_mientras_se_lo_recupera_se_recupera_al_terminar() {
        const MB: u64 = 1024 * 1024;
        let inicio = Instant::now();
        let mut v = Vigia::default();
        // Los primeros 28 segundos después de abrir la ventana ya se está en eso, y ahí crece.
        for (mb, s) in [(28, 3), (28, 8), (1, 13), (1, 18), (38, 23)] {
            assert!(!v.conviene(mb * MB, true, inicio + Duration::from_secs(s)), "ya se está en eso");
        }
        assert!(v.conviene(38 * MB, false, inicio + Duration::from_secs(28)));
    }

    #[test]
    fn bajar_por_un_instante_no_es_bajar() {
        const MB: u64 = 1024 * 1024;
        let inicio = Instant::now();
        let mut s = 0;
        let mut veces = |v: &mut Vigia, medidas: &[u64]| {
            let mide = |mb: &&u64| {
                s += 5;
                v.conviene(**mb * MB, false, inicio + Duration::from_secs(s))
            };
            medidas.iter().filter(mide).count()
        };
        // Apenas se le quita lo que no usa, no ha traído de vuelta ni lo que sí. Dura menos que lo que pasa entre dos medidas.
        let mut v = Vigia::default();
        assert_eq!(veces(&mut v, &[22, 22, 8, 22, 22, 9, 22]), 0, "eso es lo que ocupa");
        // Tampoco sirve para creer que ya no hace falta insistir: con dos veces basta.
        let mut v = Vigia::default();
        assert_eq!(veces(&mut v, &[7, 7]), 0);
        assert_eq!(veces(&mut v, &[30, 8, 30, 30, 30, 30].repeat(30)), 2);
    }

    #[test]
    fn si_el_motor_sigue_crecido_se_prueba_una_vez_mas() {
        const MB: u64 = 1024 * 1024;
        let inicio = Instant::now();
        // La medida se toma cada cinco segundos.
        let veces = |v: &mut Vigia, mb: u64, desde: u64, hasta: u64| {
            let mide = |s: &u64| v.conviene(mb * MB, false, inicio + Duration::from_secs(*s));
            (desde..hasta).step_by(5).filter(mide).collect::<Vec<_>>()
        };
        let mut v = Vigia::default();
        assert!(veces(&mut v, 7, 0, 60).is_empty());
        // Se lo pilló a medio crecer: lo que tocó mientras se lo miraba quedó como si lo usara.
        assert_eq!(veces(&mut v, 20, 60, 65), [60]);
        assert_eq!(veces(&mut v, 38, 65, 185), [180], "ahora que no lo toca, vuelve");
        assert!(veces(&mut v, 7, 185, 400).is_empty());
        // Con dos veces seguidas sin que baje, eso es lo que necesita: no se lo molesta más.
        assert_eq!(veces(&mut v, 30, 400, 1200), [400, 520]);
        assert!(veces(&mut v, 37, 1200, 1500).is_empty());
        assert_eq!(veces(&mut v, 38, 1500, 1505), [1500], "creció desde ahí");
    }

    /// Un programa que ya usó más de 4 MB y no los va a tocar más.
    struct Dormido(Child);

    impl Dormido {
        fn nuevo(consola: &Path) -> Self {
            let guion = "x=$(head -c 4194304 /dev/zero | tr '\\0' x); echo ${#x}; read y";
            let (entrada, salida) = (Stdio::piped(), Stdio::piped());
            let mut otro =
                Command::new(consola).args(["-c", guion]).stdin(entrada).stdout(salida).spawn().unwrap();
            let mut linea = String::new();
            BufReader::new(otro.stdout.take().unwrap()).read_line(&mut linea).unwrap();
            assert_eq!(linea, "4194304\n");
            // Antes de quedarse esperando suelta lo que ocupó para contarlos.
            while !fs::read_to_string(format!("/proc/{}/stat", otro.id())).unwrap().contains(") S ") {
                thread::sleep(Duration::from_millis(1));
            }
            Self(otro)
        }

        fn id(&self) -> u32 {
            self.0.id()
        }
    }

    impl Drop for Dormido {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Lo que el grupo de mentira dice que leyó del disco.
    const LEIDO: u64 = 1 << 32;

    /// Un grupo de mentira, con los archivos que pone el sistema en uno de verdad.
    fn grupo_de_mentira(nombre: &str, procesos: &[u32]) -> PathBuf {
        let carpeta = std::env::temp_dir().join(format!("sonus-grupo-{nombre}-{}", std::process::id()));
        fs::create_dir_all(&carpeta).unwrap();
        let lista: String = procesos.iter().map(|id| format!("{id}\n")).collect();
        fs::write(carpeta.join("cgroup.procs"), lista).unwrap();
        let estado = format!("file {LEIDO}\nshmem 0\nfile_mapped {LEIDO}\n");
        fs::write(carpeta.join("memory.stat"), estado).unwrap();
        fs::write(carpeta.join("memory.reclaim"), "").unwrap();
        carpeta
    }

    #[test]
    fn le_pide_al_nucleo_lo_que_no_se_uso_en_un_rato() {
        let otro = Dormido::nuevo(Path::new("sh"));
        let carpeta = grupo_de_mentira("propio", &[otro.id()]);
        let tocado = || {
            let texto = fs::read_to_string(format!("/proc/{}/smaps_rollup", otro.id())).unwrap();
            renglon(&texto, "Referenced").unwrap()
        };
        let antes = tocado();
        let pedidos = pedidos(&carpeta, &otro, u64::MAX);
        assert!(antes > 4 << 20 && tocado() < antes / 2, "se empezó a mirar de nuevo: {antes}");
        // De los datos se pide de a poco: una parte, la mitad de lo que quede y al final todo. Aquí no se le quita nada de verdad,
        // así que siempre quedan los mismos.
        let todo = pedidos[1].0;
        assert!((4 << 20..6 << 20).contains(&todo), "{todo}");
        let datos = |tanto: u64| (todo * tanto / 100, "max".to_string());
        // Las copias de `sh` las pueden estar usando también las demás pruebas.
        let copias = |p: &(u64, String)| LEIDO - p.0 < 4 << 20 && p.1 == "0";
        assert_eq!(pedidos[..2], [datos(30), datos(100)]);
        assert_eq!(pedidos[3..6], [datos(30), datos(50), datos(100)]);
        assert!(pedidos.len() == 7 && copias(&pedidos[2]) && copias(&pedidos[6]), "{pedidos:?}");
        fs::remove_dir_all(carpeta).unwrap();
    }

    #[test]
    fn no_aparta_mas_datos_de_los_que_caben() {
        let otro = Dormido::nuevo(Path::new("sh"));
        let carpeta = grupo_de_mentira("estrecho", &[otro.id()]);
        let datos = |cabe: u64| -> Vec<u64> {
            let pedidos = pedidos(&carpeta, &otro, cabe).into_iter();
            pedidos.filter_map(|(cuanto, de_que)| (de_que == "max").then_some(cuanto)).collect()
        };
        assert_eq!(datos(3 << 20).iter().max(), Some(&(3 << 20)));
        assert!(datos(1 << 10).is_empty(), "por tan poco no vale la pena");
        assert!(datos(0).is_empty(), "aquí los datos irían a dar al disco");
        // Las copias se devuelven igual. A mitad de camino se pide apenas un poco, para que el núcleo anote lo que se usó.
        let pedidas = pedidos(&carpeta, &otro, 0);
        let poco = |p: &(u64, String)| *p == (POCO, "0".to_string());
        assert_eq!(
            pedidas.iter().map(poco).collect::<Vec<_>>(),
            [true, false, true, true, false],
            "{pedidas:?}"
        );
        // Y los datos, aunque no sobren copias del disco.
        fs::write(carpeta.join("memory.stat"), "file 0\nshmem 0\nfile_mapped 0\n").unwrap();
        assert_eq!(datos(3 << 20).iter().max(), Some(&(3 << 20)));
        fs::remove_dir_all(carpeta).unwrap();
    }

    fn pedidos(carpeta: &Path, otro: &Dormido, cabe: u64) -> Vec<(u64, String)> {
        fs::write(carpeta.join("memory.reclaim"), "").unwrap();
        recuperar_en(carpeta, &[otro.id()], cabe, &mut |_| true);
        todo_lo_pedido(carpeta)
    }

    /// Lo que se le pidió al núcleo: cuánto, y si son copias del disco (0) o datos (max).
    fn todo_lo_pedido(carpeta: &Path) -> Vec<(u64, String)> {
        let pedido = fs::read_to_string(carpeta.join("memory.reclaim")).unwrap();
        let entender = |l: &str| {
            let (cuanto, de_que) = l.split_once(" swappiness=")?;
            Some((cuanto.parse().ok()?, de_que.to_string()))
        };
        pedido.lines().map(|l| entender(l).unwrap_or_else(|| panic!("{pedido:?}"))).collect()
    }

    /// Lo que repite el motor de verdad, lo repite cada unos 5 segundos.
    const CADA: f32 = 5.0;

    #[test]
    fn mira_el_tiempo_que_el_motor_tarda_en_repetir_lo_suyo() {
        let otro = Dormido::nuevo(Path::new("sh"));
        let carpeta = grupo_de_mentira("rato", &[otro.id()]);
        // Cada cosa que hace, en orden: esperar tantos segundos, o pedir tantos bytes de algo.
        let (mut hechos, mut leidos) = (vec![], 0);
        let mut anotar = |espera: Option<Duration>| {
            let pedidos = todo_lo_pedido(&carpeta);
            hechos.extend(pedidos[leidos..].iter().map(|(cuanto, de_que)| (0.0, *cuanto, de_que.clone())));
            leidos = pedidos.len();
            hechos.extend(espera.map(|e| (e.as_secs_f32(), 0, String::new())));
        };
        recuperar_en(&carpeta, &[otro.id()], u64::MAX, &mut |cuanto| {
            anotar(Some(cuanto));
            true
        });
        anotar(None);
        assert!(hechos.iter().map(|h| h.0).sum::<f32>() < 30.0, "{hechos:?}");
        // La primera espera de cada vuelta es antes de empezar a mirar. Las vueltas terminan pidiendo copias.
        let vueltas: Vec<_> = hechos.split_inclusive(|(_, cuanto, _)| *cuanto > 1 << 30).collect();
        assert_eq!(vueltas.len(), 2);
        for vuelta in &vueltas {
            assert!(vuelta[1..].iter().map(|h| h.0).sum::<f32>() > CADA, "{vuelta:?}");
            // Lo primero se pide antes de tiempo, y por eso es poco.
            let partes: Vec<_> = vuelta.iter().filter(|h| h.2 == "max").collect();
            assert!(partes[0].1 < partes.last().unwrap().1 / 3, "{vuelta:?}");
        }
        // Lo último de la canción se pide con calma: entre un pedido y otro el motor alcanza a usar todo lo suyo.
        assert!(vueltas[1][1..].iter().all(|h| h.0 == 0.0 || h.0 >= CADA), "{:?}", vueltas[1]);
        fs::remove_dir_all(carpeta).unwrap();
    }

    #[test]
    fn si_empieza_otra_cancion_deja_de_mirar_esta() {
        let otro = Dormido::nuevo(Path::new("sh"));
        let carpeta = grupo_de_mentira("otra-cancion", &[otro.id()]);
        let mut esperas = 0;
        recuperar_en(&carpeta, &[otro.id()], u64::MAX, &mut |_| {
            esperas += 1;
            true
        });
        for hasta in 0..esperas {
            let (mut van, mut pedidos) = (0, 0);
            recuperar_en(&carpeta, &[otro.id()], u64::MAX, &mut |_| {
                van += 1;
                pedidos = todo_lo_pedido(&carpeta).len();
                van <= hasta
            });
            assert_eq!(van, hasta + 1, "no vuelve a esperar");
            assert_eq!(todo_lo_pedido(&carpeta).len(), pedidos, "ni pide nada más");
        }
        fs::remove_dir_all(carpeta).unwrap();
    }

    #[test]
    fn un_solo_hilo_atiende_siempre_el_ultimo_pedido() {
        let turno = Turno::nuevo();
        assert!(!turno.ocupado());
        assert!(turno.pedir(vec![1]), "hay que partir un hilo");
        assert!(turno.ocupado());
        assert!(!turno.pedir(vec![2]), "ese mismo lo atiende");
        assert_eq!(turno.tomar(), Some(vec![2]));
        assert!(turno.esperar(Duration::from_millis(1)), "nadie pidió nada más");
        thread::scope(|s| {
            let espera = s.spawn(|| {
                let inicio = Instant::now();
                (turno.esperar(Duration::from_secs(20)), inicio.elapsed())
            });
            thread::sleep(Duration::from_millis(20));
            assert!(!turno.pedir(vec![3]));
            let (completa, cuanto) = espera.join().unwrap();
            assert!(!completa && cuanto < Duration::from_secs(5), "deja de esperar enseguida: {cuanto:?}");
        });
        assert!(!turno.esperar(Duration::ZERO), "hasta que lo tome");
        assert_eq!(turno.tomar(), Some(vec![3]));
        assert_eq!(turno.tomar(), None);
        assert!(!turno.ocupado(), "el hilo termina");
        assert!(turno.pedir(vec![4]));
    }

    #[test]
    fn a_los_nucleos_que_no_entienden_solo_datos_se_les_pide_como_antes() {
        let pedidos = |contesta: i32| {
            let hechos = std::cell::RefCell::new(vec![]);
            pedir_datos(4096, |cuanto, de_que| {
                hechos.borrow_mut().push((cuanto, de_que.to_string()));
                if de_que == "max" { Err(io::Error::from_raw_os_error(contesta)) } else { Ok(()) }
            });
            hechos.into_inner()
        };
        let (max, de_antes) = ((4096, "max".to_string()), (4096, "200".to_string()));
        assert_eq!(pedidos(libc::EINVAL), [max.clone(), de_antes]);
        // Así contesta cuando encontró menos de lo que se le pidió. Eso ya está hecho.
        assert_eq!(pedidos(libc::EAGAIN), [max]);
    }

    #[test]
    fn no_toca_un_grupo_donde_hay_otros_programas() {
        let yo = std::process::id();
        // Por ejemplo, si se abrió desde una consola.
        let carpeta = grupo_de_mentira("ajeno", &[yo, 1]);
        let mut esperas = 0;
        recuperar_en(&carpeta, &[yo], u64::MAX, &mut |_| {
            esperas += 1;
            true
        });
        assert_eq!(esperas, 0, "ni siquiera se queda mirando");
        assert_eq!(fs::read_to_string(carpeta.join("memory.reclaim")).unwrap(), "");
        fs::remove_dir_all(carpeta).unwrap();
    }

    /// Una consola del porte del motor, que ningún otro programa está usando.
    struct Programa(PathBuf);

    impl Programa {
        fn nuevo(nombre: &str) -> Self {
            // En la carpeta temporal no sirve: en muchas distribuciones vive en la RAM.
            let ruta = Path::new("/var/tmp").join(format!("sonus-{nombre}-{}", std::process::id()));
            // Lo escribe otro proceso, porque el sistema no deja ejecutar un archivo que alguien tiene abierto para escribir.
            let guion =
                "{ cat /bin/sh; head -c 8388608 /dev/zero; } >\"$0\" && chmod +x \"$0\" && sync \"$0\"";
            assert!(Command::new("sh").args(["-c", guion]).arg(&ruta).status().unwrap().success());
            Self(ruta)
        }

        fn paginas(&self) -> usize {
            fs::metadata(&self.0).unwrap().len().div_ceil(4096) as usize
        }

        /// Si llega entero a la RAM en un rato: el sistema lo lee por su cuenta.
        fn llega_a_la_ram(&self) -> bool {
            let limite = Instant::now() + Duration::from_secs(10);
            while en_la_ram(&self.0) < self.paginas() {
                if Instant::now() > limite {
                    return false;
                }
                thread::sleep(Duration::from_millis(10));
            }
            true
        }
    }

    impl Drop for Programa {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn suelta_la_copia_que_el_sistema_guarda_de_un_archivo() {
        let programa = Programa::nuevo("copia");
        assert_eq!(en_la_ram(&programa.0), programa.paginas());
        soltar_copia(&programa.0);
        assert_eq!(en_la_ram(&programa.0), 0);
    }

    #[test]
    fn el_motor_se_lee_entero_antes_de_partir() {
        let programa = Programa::nuevo("por-partir");
        soltar_copia(&programa.0);
        leer_de_nuevo(&programa.0);
        assert!(programa.llega_a_la_ram(), "{} de {}", en_la_ram(&programa.0), programa.paginas());
    }

    #[test]
    fn lo_que_recupera_queda_a_mano_sin_ir_al_disco() {
        let programa = Programa::nuevo("recuperado");
        let otro = Dormido::nuevo(&programa.0);
        // Es lo que hace el núcleo cuando se le pide la memoria del grupo.
        soltar_copia(&programa.0);
        assert!(en_la_ram(&programa.0) < programa.paginas() / 2);
        let carpeta = grupo_de_mentira("a-mano", &[otro.id()]);
        recuperar_en(&carpeta, &[otro.id()], 0, &mut |_| true);
        assert!(programa.llega_a_la_ram(), "{} de {}", en_la_ram(&programa.0), programa.paginas());
        fs::remove_dir_all(carpeta).unwrap();
    }

    /// Páginas de un archivo que están en la RAM, las use quien las use.
    fn en_la_ram(ruta: &Path) -> usize {
        let f = File::open(ruta).unwrap();
        let largo = f.metadata().unwrap().len() as usize;
        let mut paginas = vec![0_u8; largo.div_ceil(4096)];
        unsafe {
            let m = libc::mmap(ptr::null_mut(), largo, libc::PROT_READ, libc::MAP_SHARED, f.as_raw_fd(), 0);
            assert_ne!(m, libc::MAP_FAILED);
            assert_eq!(libc::mincore(m, largo, paginas.as_mut_ptr()), 0);
            libc::munmap(m, largo);
        }
        paginas.iter().filter(|p| **p & 1 != 0).count()
    }

    #[test]
    fn se_mide_a_si_misma() {
        let antes = propia();
        assert!(antes.privada > 0 && antes.privada <= antes.total);
        let mb = 1024 * 1024;
        let bloque = std::hint::black_box(vec![1_u8; 24 * mb]);
        let con = propia();
        assert!(con.privada >= antes.privada + 20 * mb as u64, "{antes:?} {con:?}");
        assert!(con.reservada >= antes.reservada + 20 * mb as u64);
        assert!(de_procesos(&[std::process::id(), u32::MAX]).total > 20 * mb as u64);
        drop(bloque);
        assert!(propia().privada < con.privada - 20 * mb as u64);
    }
}
