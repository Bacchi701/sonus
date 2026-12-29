//! Cuánta memoria ocupa cada proceso y cómo devolver la que ya no se usa.
//!
//! La cifra que cuenta es la columna Memoria del Monitor del sistema de Plasma, que los demás monitores llaman
//! PSS: lo que ocupa el proceso, con cada página compartida repartida entre los programas que la usan.

use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// Cuánto se mira qué usan los programas antes de decidir qué les sobra.
const VISTAZO: Duration = Duration::from_secs(5);
/// Por menos que esto no vale la pena molestar.
const SOBRANTE_MINIMO: u64 = 1024 * 1024;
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

/// Hace que el sistema recupere lo que el motor y la app tienen en la RAM sin usarlo. Es sobre todo el programa del
/// motor, que se carga casi entero al partir y después usa solo una parte. Lo que haga falta vuelve a leerse del disco.
pub fn recuperar(motor: Vec<u32>) {
    static MIRANDO: AtomicBool = AtomicBool::new(false);
    if motor.is_empty() || MIRANDO.swap(true, Ordering::Relaxed) {
        return;
    }
    let tarea = move || {
        let procesos: Vec<_> = motor.into_iter().chain([std::process::id()]).collect();
        if let Some(grupo) = grupo() {
            recuperar_en(&grupo, &procesos, VISTAZO);
        }
        // Para hacer esto volvieron a la RAM algunas partes de este programa.
        adelgazar();
        MIRANDO.store(false, Ordering::Relaxed);
    };
    if thread::Builder::new().name("memoria".into()).stack_size(64 * 1024).spawn(tarea).is_err() {
        MIRANDO.store(false, Ordering::Relaxed);
    }
}

/// Decide cuándo recuperar mientras el motor funciona. En Windows el sistema le pone un tope; aquí se mira si creció.
#[derive(Debug, Default)]
pub struct Vigia {
    /// Lo menos que ha ocupado el motor. Si crece y no hay cómo bajarlo, se parte de nuevo desde donde quedó.
    piso: Option<u64>,
    ultima: Option<Instant>,
    /// Veces seguidas que se recuperó sin que bajara.
    intentos: u8,
}

impl Vigia {
    /// Recibe cada medida del motor.
    pub fn conviene(&mut self, motor: u64, ahora: Instant) -> bool {
        if motor == 0 {
            *self = Self::default();
            return false;
        }
        let piso = *self.piso.insert(self.piso.map_or(motor, |p| p.min(motor)));
        if motor < piso + CRECIDA {
            self.intentos = 0;
            return false;
        }
        if self.ultima.is_some_and(|u| ahora.duration_since(u) < ENTRE_RECUPERACIONES) {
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

fn recuperar_en(grupo: &Path, procesos: &[u32], vistazo: Duration) {
    if !esta_solo(grupo, procesos) {
        return;
    }
    procesos.iter().for_each(|id| empezar_a_mirar(*id));
    thread::sleep(vistazo);
    let usado = procesos.iter().filter_map(|id| usada(*id)).sum();
    let estado = fs::read_to_string(grupo.join("memory.stat")).unwrap_or_default();
    if let Some(cuanto) = sobrante(&estado, usado) {
        // El cero es para que solo suelte copias de lo que está en el disco: nada va a dar al intercambio. Los núcleos
        // anteriores al 6.9 no lo entienden, y ahí todo queda como estaba.
        let _ = fs::write(grupo.join("memory.reclaim"), format!("{cuanto} swappiness=0"));
        // Windows deja a mano lo que le quita a un programa. Linux lo bota, y lo primero que hiciera el motor después
        // tendría que esperar al disco: la próxima canción, por ejemplo. La copia que se trae no se le cuenta a nadie, y el
        // sistema la suelta si le falta RAM.
        procesos.iter().for_each(|id| traer_copia(Path::new(&format!("/proc/{id}/exe"))));
    }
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

/// Cuánto de lo que leyó del disco tocó un proceso desde que se lo empezó a mirar.
fn usada(id: u32) -> Option<u64> {
    let mapas = File::open(format!("/proc/{id}/smaps")).ok()?;
    Some(usadas_del_disco(BufReader::new(mapas).lines().map_while(Result::ok)))
}

/// Entiende `/proc/<id>/smaps`. Los datos del programa no cuentan, porque no son algo que se vaya a recuperar: sumarlos
/// podría hacer creer que no sobra nada.
fn usadas_del_disco(lineas: impl Iterator<Item = String>) -> u64 {
    let (mut suma, mut del_disco, mut residente, mut tocada) = (0, false, 0, 0);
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
            // Lo que el programa cambió ya no es una copia. De las demás, a lo más se usaron todas las que tocó.
            "Anonymous" if del_disco => suma += tocada.min(residente.saturating_sub(valor)),
            _ => {}
        }
    }
    suma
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
    if sin_usar("file_mapped")? < SOBRANTE_MINIMO {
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
        assert_eq!(sobra(21, 21, 20 * mb + 1), None, "por tan poco no vale la pena");
        assert_eq!(sobra(21, 21, 30 * mb), None);
        assert_eq!(sobrante("", 0), None);
        // Las copias que quedaron a mano no se le cuentan a ningún programa: por ellas no se vuelve a empezar. Pero si hay
        // algo más que soltar se piden también, porque el núcleo parte por lo que nadie tiene abierto.
        assert_eq!(sobra(40, 2, 2 * mb), None);
        assert_eq!(sobra(40, 24, 2 * mb), Some(38 * mb));
    }

    #[test]
    fn los_datos_en_uso_no_cuentan_como_copias_del_disco() {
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
Referenced:        18432 kB
Anonymous:         18432 kB
7f1000000000-7f1000400000 rw-s 00000000 00:01 77                         /memfd:sonus (deleted)
Rss:                4096 kB
Referenced:         4096 kB
Anonymous:             0 kB
";
        assert_eq!(usadas_del_disco(mapas.lines().map(String::from)), (3072 + 256) * 1024);
    }

    #[test]
    fn se_recupera_cuando_el_motor_crece_y_no_a_cada_rato() {
        const MB: u64 = 1024 * 1024;
        let inicio = Instant::now();
        let a_los = |s| inicio + Duration::from_secs(s);
        let mut v = Vigia::default();
        assert!(!v.conviene(0, a_los(0)), "todavía no hay motor");
        assert!(!v.conviene(30 * MB, a_los(5)));
        assert!(!v.conviene(24 * MB, a_los(10)), "bajó: desde aquí se cuenta");
        assert!(!v.conviene(31 * MB, a_los(15)));
        assert!(v.conviene(32 * MB, a_los(20)));
        assert!(!v.conviene(33 * MB, a_los(25)), "la recuperación recién empieza");
        assert!(!v.conviene(23 * MB, a_los(35)));
        assert!(!v.conviene(40 * MB, a_los(100)), "acaba de hacerlo");
        assert!(v.conviene(40 * MB, a_los(141)));
        // Otro motor empieza de nuevo.
        assert!(!v.conviene(0, a_los(600)));
        assert!(!v.conviene(12 * MB, a_los(605)));
        assert!(v.conviene(20 * MB, a_los(610)));
    }

    #[test]
    fn si_el_motor_sigue_crecido_se_prueba_una_vez_mas() {
        const MB: u64 = 1024 * 1024;
        let inicio = Instant::now();
        // La medida se toma cada cinco segundos.
        let veces = |v: &mut Vigia, mb: u64, desde: u64, hasta: u64| {
            let mide = |s: &u64| v.conviene(mb * MB, inicio + Duration::from_secs(*s));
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
        recuperar_en(&carpeta, &[otro.id()], Duration::from_millis(20));
        let pedido = fs::read_to_string(carpeta.join("memory.reclaim")).unwrap();
        let cuanto = pedido.strip_suffix(" swappiness=0").and_then(|n| n.parse::<u64>().ok());
        let usado = LEIDO - cuanto.unwrap_or_else(|| panic!("{pedido:?}"));
        // Las copias de `sh` las pueden estar usando también las demás pruebas.
        assert!(usado < 4 << 20, "{usado}");
        assert!(antes > 4 << 20 && tocado() < antes / 2, "se empezó a mirar de nuevo: {antes}");
        fs::remove_dir_all(carpeta).unwrap();
    }

    #[test]
    fn no_toca_un_grupo_donde_hay_otros_programas() {
        let yo = std::process::id();
        // Por ejemplo, si se abrió desde una consola.
        let carpeta = grupo_de_mentira("ajeno", &[yo, 1]);
        let inicio = Instant::now();
        recuperar_en(&carpeta, &[yo], Duration::from_secs(2));
        assert!(inicio.elapsed() < Duration::from_secs(1), "ni siquiera se queda mirando");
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
        recuperar_en(&carpeta, &[otro.id()], Duration::ZERO);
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
