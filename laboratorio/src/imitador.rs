//! Usa la RAM como el motor de verdad con música. Las cantidades y los ritmos se midieron con el de Linux, en un equipo con
//! CachyOS: `examples/soloist_simulado.rs` los explica. Lo que toca el de Windows al cambiarle el volumen o el punto de la
//! canción no se ha medido, y por eso hay dos modelos.

use std::hint::black_box;
use std::ops::Range;
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use std::{array, env, fs, io, ptr, thread};

use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MEM_COMMIT, MEM_RESERVE, MapViewOfFile, PAGE_READONLY, PAGE_READWRITE, VirtualAlloc,
};
use windows_sys::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
    TIMER_ALL_ACCESS, WaitForSingleObject,
};

pub const PAGINA: usize = 4096;
/// Páginas de datos, y de esas, las de cada canción. Las de la que suena y las de la siguiente van al final.
pub const DATOS: usize = 6784;
const CANCION: usize = 1400;
/// En cuántos pasos termina de cargar una canción.
const CARGA: usize = 32;
const PASO: Duration = Duration::from_millis(250);
/// Su programa va en pedazos de 64 KB, y de cada uno usa siete páginas.
const PEDAZO: usize = 16;
const USADAS: usize = 7;
/// Cada cuántos pasos usa qué parte de su programa, de cada mil pedazos, y qué páginas de datos.
const USOS: [(usize, Range<usize>, Range<usize>); 3] =
    [(1, 0..79, 0..500), (20, 79..396, 500..1500), (80, 396..429, 1500..2100)];
const PARA_CAMBIAR: usize = 607;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Accion {
    Volumen,
    Adelantar,
    Cancion,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Modelo {
    /// Con cualquier cosa que se le pida pasa por todos sus datos.
    Todo,
    /// Usa lo de siempre, y al adelantar o cambiar de canción, además, lo que carga.
    Poco,
}

impl Modelo {
    pub fn de(nombre: &str) -> Self {
        if nombre == "todo" { Self::Todo } else { Self::Poco }
    }
}

static AVISAR: OnceLock<Sender<Accion>> = OnceLock::new();

pub fn pedir(accion: Accion) {
    if let Some(a) = AVISAR.get() {
        let _ = a.send(accion);
    }
}

/// Lo que le pasó al hilo que pone la música: lo más tarde que despertó y lo más que tardó en usar lo suyo, en nanosegundos;
/// cuántas veces fue más de un milisegundo y más de cinco, y cuántas despertó.
static SONIDO: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

pub fn encender(modelo: Modelo) {
    let (avisar, recibir) = channel();
    if AVISAR.set(avisar).is_ok() {
        thread::spawn(move || funcionar(modelo, recibir));
    }
}

/// Para el laboratorio: recibe las órdenes por la entrada.
pub fn por_consola(modelo: &str) {
    encender(Modelo::de(modelo));
    for linea in io::stdin().lines().map_while(Result::ok) {
        match linea.trim() {
            "volumen" => pedir(Accion::Volumen),
            "adelantar" => pedir(Accion::Adelantar),
            "cancion" => pedir(Accion::Cancion),
            "cuenta" => {
                let [tarde, demora, uno, cinco, veces] = array::from_fn(|i| SONIDO[i].swap(0, Relaxed));
                println!("sonido {} {} {uno} {cinco} {veces}", tarde / 1000, demora / 1000);
            }
            _ => break,
        }
    }
}

pub fn pedir_ram(paginas: usize) -> usize {
    let p = unsafe { VirtualAlloc(null(), paginas * PAGINA, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
    assert!(!p.is_null());
    p as usize
}

/// Los datos del motor de verdad, comprimidos, quedan en el 46 %. Sin esto Windows los guardaría en nada.
pub fn llenar(datos: usize, paginas: Range<usize>, semilla: &mut u64) {
    for i in paginas {
        for donde in (datos + i * PAGINA..datos + i * PAGINA + 1880).step_by(8) {
            *semilla ^= *semilla << 13;
            *semilla ^= *semilla >> 7;
            *semilla ^= *semilla << 17;
            unsafe { ptr::write_volatile(donde as *mut u64, *semilla) };
        }
    }
}

pub fn escribir(datos: usize, paginas: Range<usize>) {
    for i in paginas {
        let donde = (datos + i * PAGINA) as *mut u8;
        unsafe { ptr::write_volatile(donde, ptr::read_volatile(donde).wrapping_add(1)) };
    }
}

struct Programa {
    donde: usize,
    pedazos: usize,
}

impl Programa {
    fn abrir() -> Option<Self> {
        let archivo = fs::File::open(env::var_os("LAB_PROGRAMA")?).unwrap();
        let largo = archivo.metadata().unwrap().len() as usize;
        unsafe {
            let mapa = CreateFileMappingW(archivo.as_raw_handle(), null(), PAGE_READONLY, 0, 0, null());
            assert!(!mapa.is_null());
            let vista = MapViewOfFile(mapa, FILE_MAP_READ, 0, 0, 0);
            assert!(!vista.Value.is_null());
            Some(Self { donde: vista.Value as usize, pedazos: largo / (PEDAZO * PAGINA) })
        }
    }

    /// Los que usa cada vez están repartidos por todo el archivo.
    fn pasar(&self, de_mil: Range<usize>) {
        for i in de_mil.start * self.pedazos / 1000..de_mil.end * self.pedazos / 1000 {
            let pedazo = i * 337 % self.pedazos;
            for n in 0..USADAS {
                let donde = self.donde + (pedazo * PEDAZO + (i + n * 7) % PEDAZO) * PAGINA;
                black_box(unsafe { ptr::read_volatile(donde as *const u8) });
            }
        }
    }
}

fn funcionar(modelo: Modelo, recibir: Receiver<Accion>) {
    let programa = Programa::abrir();
    let datos = pedir_ram(DATOS);
    let mut semilla = 1_u64;
    llenar(datos, 0..DATOS, &mut semilla);
    thread::spawn(move || sonido(datos));
    let pasar = |de_mil: Range<usize>| {
        if let Some(p) = &programa {
            p.pasar(de_mil);
        }
    };
    println!("listo {}", datos);
    let (mut van, mut paso, mut toca) = (0, 0, Instant::now());
    // Lo que falta por cargar, y hacia dónde.
    let mut cargando: Range<usize> = 0..0;
    let mut por_paso = 1;
    loop {
        match recibir.recv_timeout(toca.saturating_duration_since(Instant::now())) {
            Ok(accion) => {
                let inicio = Instant::now();
                if modelo == Modelo::Todo {
                    escribir(datos, 0..DATOS);
                } else {
                    escribir(datos, 0..2100);
                }
                pasar(0..if accion == Accion::Volumen { 429 } else { PARA_CAMBIAR });
                println!("accion {accion:?} {}", inicio.elapsed().as_micros());
                if accion == Accion::Cancion {
                    (van, paso) = (van + 1, 0);
                    let desde = DATOS - CANCION * (1 + van % 2);
                    (cargando, por_paso) = (desde..desde + CANCION, CANCION / CARGA);
                } else if accion == Accion::Adelantar {
                    // Pide de nuevo la misma, desde otro punto.
                    let desde = DATOS - CANCION * (1 + van % 2);
                    (cargando, por_paso) = (desde..desde + CANCION, CANCION / 8);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                toca = (toca + PASO).max(Instant::now());
                if van == 0 {
                    continue;
                }
                paso += 1;
                for (cada, de_mil, paginas) in USOS {
                    if paso % cada == 0 {
                        pasar(de_mil);
                        escribir(datos, paginas);
                    }
                }
                let hasta = (cargando.start + por_paso).min(cargando.end);
                llenar(datos, cargando.start..hasta, &mut semilla);
                cargando.start = hasta;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Como suena un programa por WASAPI: con prioridad de audio, despierta cada 10 ms y entrega otro pedazo.
fn sonido(datos: usize) {
    const CADA: Duration = Duration::from_millis(10);
    unsafe {
        let mut tarea = 0;
        let nombre: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
        AvSetMmThreadCharacteristicsW(nombre.as_ptr(), &mut tarea);
        let reloj = CreateWaitableTimerExW(null(), null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
        assert!(!reloj.is_null());
        let mut toca = Instant::now() + CADA;
        loop {
            let falta = toca.saturating_duration_since(Instant::now()).as_nanos() as i64 / 100;
            SetWaitableTimer(reloj, &-falta.max(1), 0, None, null_mut(), 0);
            WaitForSingleObject(reloj, INFINITE);
            let inicio = Instant::now();
            escribir(datos, 0..24);
            let demora = inicio.elapsed();
            let tarde = inicio.saturating_duration_since(toca);
            SONIDO[0].fetch_max(tarde.as_nanos() as u64, Relaxed);
            SONIDO[1].fetch_max(demora.as_nanos() as u64, Relaxed);
            let suma = tarde + demora;
            SONIDO[2].fetch_add((suma > Duration::from_millis(1)) as u64, Relaxed);
            SONIDO[3].fetch_add((suma > Duration::from_millis(5)) as u64, Relaxed);
            SONIDO[4].fetch_add(1, Relaxed);
            toca = if suma > CADA { Instant::now() + CADA } else { toca + CADA };
        }
    }
}
