//! Prueba 2: un motor que usa la RAM como el de verdad con música, y cada versión de Sonus recuperándola.
use super::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;

#[allow(dead_code)]
#[path = "../versiones/v131.rs"]
mod v131;
#[allow(dead_code)]
#[path = "../versiones/v132.rs"]
mod v132;
#[allow(dead_code)]
#[path = "../versiones/v133.rs"]
mod v133;
#[allow(dead_code)]
#[path = "../versiones/v134.rs"]
mod v134;
#[allow(dead_code)]
#[path = "../versiones/v142.rs"]
mod v142;

static CANCIONES: AtomicU32 = AtomicU32::new(0);
extern "C" fn otra(_: i32) {
    CANCIONES.fetch_add(1, Ordering::Relaxed);
}

const VENTANAS: usize = 560;
/// Páginas que usa de verdad de cada pedazo de 64 KB.
const POR_VENTANA: usize = 7;
const DATOS: usize = 26 * MB + MB / 2;

struct Grupo {
    desde: usize,
    hasta: usize,
    cada: u64,
    toca: u64,
    /// Cuenta desde que empezó la canción.
    sujeto: bool,
    una_vez: bool,
}

impl Grupo {
    fn empieza_cancion(&mut self, ahora: u64) {
        if self.sujeto {
            self.toca = ahora + self.cada;
        }
    }
    fn paso(&mut self, ahora: u64) -> bool {
        if ahora < self.toca {
            return false;
        }
        self.toca = if self.una_vez { u64::MAX } else { self.toca.max(ahora - 100.min(ahora)) + self.cada };
        true
    }
}

fn grupos(texto: &str) -> Vec<Grupo> {
    // «0-40@250,40-150@3500»
    texto
        .split(',')
        .filter(|g| !g.is_empty())
        .enumerate()
        .map(|(i, g)| {
            let sujeto = g.starts_with('!');
            let (r, cada) = g.trim_start_matches('!').split_once('@').unwrap();
            let (a, b) = r.split_once('-').unwrap();
            let una_vez = cada.ends_with("x1");
            let cada = cada.trim_end_matches("x1").parse().unwrap();
            let toca = if sujeto { u64::MAX } else { (i as u64 * 977) % cada };
            Grupo { desde: a.parse().unwrap(), hasta: b.parse().unwrap(), cada, toca, sujeto, una_vez }
        })
        .collect()
}

fn valor<'a>(a: &'a [String], clave: &str, si_no: &'a str) -> &'a str {
    a.iter().find_map(|x| x.strip_prefix(clave)?.strip_prefix('=')).unwrap_or(si_no)
}

/// El motor: `motor prog=… datos=… cambio=340 cancion=2048 descarga=10000 bajando=0-120@1000`.
pub fn motor(a: &[String]) {
    unsafe {
        libc::signal(libc::SIGUSR1, otra as *const () as usize);
        // Como lo enciende Sonus.
        assert_eq!(libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0), 0);
    }
    let f = File::open("/proc/self/exe").unwrap();
    let largo = f.metadata().unwrap().len() as usize;
    assert!(largo >= VENTANAS * 16 * P, "programa chico: {largo}");
    // Dos tercios de código y el resto de solo lectura.
    let codigo = VENTANAS * 2 / 3;
    let t = mapear(Some((&f, 0)), codigo * 16 * P, true);
    let r = mapear(Some((&f, codigo * 16 * P)), (VENTANAS - codigo) * 16 * P, false);
    // Los pedazos que usa están repartidos por todo el programa.
    let mut s = 0x9E3779B97F4A7C15_u64;
    let mut orden: Vec<usize> = (0..VENTANAS).collect();
    for i in (1..VENTANAS).rev() {
        orden.swap(i, aleatorio(&mut s) as usize % (i + 1));
    }
    let usadas: Vec<[usize; POR_VENTANA]> = orden
        .iter()
        .map(|v| {
            let mut p: Vec<usize> = (0..16).collect();
            for i in (1..16).rev() {
                p.swap(i, aleatorio(&mut s) as usize % (i + 1));
            }
            let base = if *v < codigo { t + v * 16 * P } else { r + (v - codigo) * 16 * P };
            std::array::from_fn(|i| base + p[i] * P)
        })
        .collect();
    let leer = |v: usize| {
        for p in usadas[v] {
            unsafe { ptr::read_volatile(p as *const u8) };
        }
    };
    // Como crece un montón de la biblioteca de C: de a poco, y por eso sin páginas grandes.
    let datos = unsafe {
        let m = libc::mmap(ptr::null_mut(), 64 * MB, libc::PROT_NONE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE, -1, 0);
        assert_ne!(m, libc::MAP_FAILED);
        for d in (0..DATOS).step_by(128 << 10) {
            let trozo = (128 << 10).min(DATOS - d);
            assert_eq!(libc::mprotect(m.byte_add(d), trozo, libc::PROT_READ | libc::PROT_WRITE), 0);
            for p in (0..trozo).step_by(P) {
                ptr::write_volatile(m.byte_add(d + p) as *mut u8, 1);
            }
        }
        m as usize
    };
    let paginas = DATOS / P;
    let mut donde: Vec<usize> = (0..paginas).collect();
    let cancion: usize = valor(a, "cancion", "2048").parse().unwrap();
    // La canción va al final, seguida; lo demás, salteado.
    let resto = paginas - 2 * cancion;
    for i in (1..resto).rev() {
        donde.swap(i, aleatorio(&mut s) as usize % (i + 1));
    }
    llenar(datos, resto * P, &mut s, true);
    llenar(datos + resto * P, 2 * cancion * P, &mut s, false);
    let escribir = |i: usize| unsafe {
        let p = (datos + donde[i] * P) as *mut u8;
        ptr::write_volatile(p, ptr::read_volatile(p).wrapping_add(1));
    };
    // Para saber qué clase de datos quedó en la RAM: usados seguido, cada tanto, de vez en cuando, nunca, y las dos canciones.
    let mut clases = vec![b'n'; paginas];
    for (i, d) in donde.iter().enumerate() {
        clases[*d] = match i {
            0..500 => b'b',
            500..1500 => b'c',
            1500..2100 => b'v',
            i if i >= resto + cancion => b'y',
            i if i >= resto => b'x',
            _ => b'n',
        };
    }
    fs::write("/tmp/clases", [format!("{datos}\n").into_bytes(), clases].concat()).unwrap();
    let mut prog = grupos(valor(a, "prog", ""));
    let mut dat = grupos(valor(a, "datos", ""));
    let mut bajando = grupos(valor(a, "bajando", ""));
    let cambio: usize = valor(a, "cambio", "340").parse().unwrap();
    let descarga: u64 = valor(a, "descarga", "10000").parse().unwrap();
    let inicio = Instant::now();
    let (mut van, mut empezo, mut bajadas, mut leidas, mut cual) = (0, 0_u64, cancion, 0, 0);
    loop {
        let ahora = inicio.elapsed().as_millis() as u64;
        let c = CANCIONES.load(Ordering::Relaxed);
        if c != van {
            (van, empezo, bajadas, leidas, cual) = (c, ahora, 0, 0, cual ^ 1);
            for v in 0..cambio {
                leer(v);
            }
            prog.iter_mut().chain(&mut dat).chain(&mut bajando).for_each(|g| g.empieza_cancion(ahora));
        }
        for g in &mut prog {
            if g.paso(ahora) {
                (g.desde..g.hasta).for_each(leer);
            }
        }
        for g in &mut dat {
            if g.paso(ahora) {
                (g.desde..g.hasta).for_each(escribir);
            }
        }
        if van > 0 {
            let base = datos + (resto + cual * cancion) * P;
            let deben = (cancion as u64 * (ahora - empezo).min(descarga) / descarga) as usize;
            while bajadas < deben {
                llenar(base + bajadas * P, P, &mut s, false);
                bajadas += 1;
            }
            if bajadas < cancion {
                for g in &mut bajando {
                    if g.paso(ahora) {
                        (g.desde..g.hasta).for_each(leer);
                    }
                }
            }
            // 40 KB por segundo.
            let suenan = (((ahora - empezo) / 100) as usize).min(bajadas.saturating_sub(1));
            while leidas < suenan {
                unsafe { ptr::read_volatile((base + leidas * P) as *const u8) };
                leidas += 1;
            }
        }
        sleep(Duration::from_millis(50));
    }
}

fn leido_del_disco() -> u64 {
    let t = fs::read_to_string("/proc/vmstat").unwrap();
    t.lines().find_map(|l| l.strip_prefix("pgpgin ")?.parse::<u64>().ok()).unwrap() / 1024
}

fn reloj(cual: libc::clockid_t) -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(cual, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 / 1e9
}

/// Lo que trabajó el equipo entero, en segundos de un núcleo.
fn trabajado() -> f64 {
    let t = fs::read_to_string("/proc/stat").unwrap();
    let n: Vec<u64> = t.lines().next().unwrap().split_ascii_whitespace().skip(1).map(|x| x.parse().unwrap()).collect();
    (n[0] + n[1] + n[2] + n[5] + n[6]) as f64 / 100.0
}

/// `linea <version> <motor> <cambios en s, con comas> <hasta s> [argumentos del motor…]`
pub fn correr(a: &[String]) {
    let (version, programa) = (a[0].as_str(), a[1].as_str());
    let cambios: Vec<u64> = a[2].split(',').map(|c| c.parse().unwrap()).collect();
    let hasta: u64 = a[3].parse().unwrap();
    // Que lo que ocupa esta prueba no se confunda con lo que ocupa el motor.
    unsafe { libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0) };
    let _grupo = preparar_grupo(&format!("linea-{}", std::process::id()));
    v132::leer_de_nuevo(std::path::Path::new(programa));
    let mut hijo = std::process::Command::new(programa).arg("motor").args(&a[4..]).spawn().unwrap();
    let id = hijo.id();
    sleep(Duration::from_millis(1500));
    let (leido_antes, trabajo_antes, propio_antes) = (leido_del_disco(), trabajado(), reloj(libc::CLOCK_PROCESS_CPUTIME_ID));
    let (avisa, recibe) = mpsc::channel::<(Vec<(f64, f64, f64, f64, u64, u64, String)>, f64)>();
    let inicio = Instant::now();
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(move || {
        let mut v = vec![];
        loop {
            let t = inicio.elapsed().as_secs_f64();
            if t > hasta as f64 {
                let _ = avisa.send((v, reloj(libc::CLOCK_THREAD_CPUTIME_ID)));
                return;
            }
            let r = fs::read_to_string(format!("/proc/{id}/smaps_rollup")).unwrap_or_default();
            let mb = |c| renglon(&r, c) as f64 / 1024.0;
            let (menor, mayor, _) = fallas(id as i32);
            v.push((t, mb("Pss_Anon"), mb("Pss_File"), mb("Swap"), menor, mayor, v133::clases(id)));
            sleep(Duration::from_millis(500));
        }
    });
    // Lo que hace Sonus con cada canción.
    let mut pendientes: Vec<(u64, u32)> = vec![];
    for c in &cambios {
        pendientes.push((c * 1000, 0));
        let pasos: &[(u64, u32)] = match version {
            "nada" => &[],
            "v131" => &[(20_000, 131)],
            "v132" => &[(3000, 132), (20_000, 132)],
            "v134" => &[(0, 134)],
            "v142" => &[(0, 142)],
            _ => &[(0, 133)],
        };
        pendientes.extend(pasos.iter().map(|(d, q)| (c * 1000 + d, *q)));
    }
    pendientes.sort();
    for (cuando, que) in pendientes {
        let van = inicio.elapsed().as_millis() as u64;
        sleep(Duration::from_millis(cuando.saturating_sub(van)));
        match que {
            0 => unsafe {
                libc::kill(id as i32, libc::SIGUSR1);
            },
            131 => v131::recuperar(vec![id]),
            132 => v132::recuperar(vec![id]),
            133 => v133::plan(vec![id], version.to_string()),
            134 => v134::recuperar(vec![id]),
            142 => v142::recuperar(vec![id]),
            _ => unreachable!(),
        }
    }
    let (v, midiendo) = recibe.recv().unwrap();
    let propio = reloj(libc::CLOCK_PROCESS_CPUTIME_ID) - propio_antes - midiendo;
    let trabajo = trabajado() - trabajo_antes - midiendo;
    let (_, _, tics) = fallas(id as i32);
    let leido = leido_del_disco() - leido_antes;
    let _ = hijo.kill();
    let _ = hijo.wait();
    println!("== {version} | {}", a[4..].join(" "));
    println!("     s | mayor: datos programa suma | menor suma | apartado | fallas menores, mayores");
    let mut antes = (v[0].4, v[0].5);
    let mut i = 0;
    while i < v.len() {
        let tramo = (v[i].0 / 5.0) as u64;
        let fila: Vec<_> = v[i..].iter().take_while(|x| (x.0 / 5.0) as u64 == tramo).collect();
        let max = |f: &dyn Fn(&(f64, f64, f64, f64, u64, u64, String)) -> f64| fila.iter().map(|x| f(x)).fold(0.0, f64::max);
        let min = fila.iter().map(|x| x.1 + x.2).fold(999.0, f64::min);
        let ult = fila.last().unwrap();
        println!(
            "  {:>4} {}| {:>5.1} {:>5.1} {:>5.1} | {:>5.1} | {:>5.1} | {:>5} {:>5} |{}",
            tramo * 5,
            if cambios.iter().any(|c| c / 5 == tramo) { "*" } else { " " },
            max(&|x| x.1),
            max(&|x| x.2),
            max(&|x| x.1 + x.2),
            min,
            max(&|x| x.3),
            ult.4 - antes.0,
            ult.5 - antes.1,
            ult.6
        );
        antes = (ult.4, ult.5);
        i += fila.len();
    }
    for (que, cual) in [("con copias", true), ("solo datos", false)] {
        let mut sumas: Vec<f64> = v.iter().map(|x| x.1 + if cual { x.2 } else { 0.0 }).collect();
        sumas.sort_by(f64::total_cmp);
        println!(
            "  motor {que}: media {:.1}, menor {:.1}, mitad {:.1}, 90 % {:.1}, mayor {:.1}",
            sumas.iter().sum::<f64>() / sumas.len() as f64,
            sumas[0],
            sumas[sumas.len() / 2],
            sumas[sumas.len() * 9 / 10],
            sumas[sumas.len() - 1],
        );
    }
    println!(
        "  fallas mayores {}; procesador: motor {:.2} s, Sonus {propio:.2} s, todo {trabajo:.2} s; disco {leido} MB",
        antes.1 - v[0].5,
        tics as f64 / 100.0
    );
}
