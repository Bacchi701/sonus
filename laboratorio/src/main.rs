//! Laboratorio: qué aparta el núcleo cuando se le pide la memoria de un grupo, y si respeta lo que se estaba usando.
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::process::exit;
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::ptr;

const P: usize = 4096;
const MB: usize = 1 << 20;

mod linea;

pub fn aleatorio(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

#[derive(Clone, Copy)]
pub struct Zona {
    pub base: usize,
    pub paginas: usize,
    pub datos: bool,
}

pub fn mapear(archivo: Option<(&File, usize)>, bytes: usize, exec: bool) -> usize {
    unsafe {
        let (prot, flags, fd, off) = match archivo {
            Some((f, off)) => (
                libc::PROT_READ | if exec { libc::PROT_EXEC } else { 0 },
                libc::MAP_PRIVATE,
                f.as_raw_fd(),
                off as i64,
            ),
            None => (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0),
        };
        let m = libc::mmap(ptr::null_mut(), bytes, prot, flags, fd, off);
        assert_ne!(m, libc::MAP_FAILED, "{}", std::io::Error::last_os_error());
        m as usize
    }
}

pub fn llenar(base: usize, bytes: usize, s: &mut u64, comprimible: bool) {
    let trozo = unsafe { std::slice::from_raw_parts_mut(base as *mut u64, bytes / 8) };
    for (i, o) in trozo.iter_mut().enumerate() {
        *o = if comprimible && i % 4 != 0 { 7 } else { aleatorio(s) };
    }
}

pub fn renglon(texto: &str, clave: &str) -> u64 {
    texto
        .lines()
        .find_map(|l| l.strip_prefix(clave)?.strip_prefix(':')?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

pub fn estado(grupo: &str, clave: &str) -> u64 {
    fs::read_to_string(format!("{grupo}/memory.stat"))
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix(clave)?.strip_prefix(' ')?.trim().parse().ok())
        .unwrap_or(0)
}

/// Cuántas de las páginas pedidas están presentes en la tabla de páginas del proceso.
fn presentes(id: i32, zona: Zona, cuales: impl Iterator<Item = usize>) -> (usize, usize) {
    let mut f = File::open(format!("/proc/{id}/pagemap")).unwrap();
    f.seek(SeekFrom::Start((zona.base / P * 8) as u64)).unwrap();
    let mut b = vec![0_u8; zona.paginas * 8];
    f.read_exact(&mut b).unwrap();
    let (mut si, mut total) = (0, 0);
    for i in cuales {
        let e = u64::from_ne_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
        total += 1;
        si += (e >> 63) as usize;
    }
    (si, total)
}

pub fn fallas(id: i32) -> (u64, u64, u64) {
    let t = fs::read_to_string(format!("/proc/{id}/stat")).unwrap();
    let c: Vec<&str> = t[t.rfind(')').unwrap() + 2..].split(' ').collect();
    (c[7].parse().unwrap(), c[9].parse().unwrap(), c[11].parse::<u64>().unwrap() + c[12].parse::<u64>().unwrap())
}

/// Lo que se ve de un proceso en smaps: de sus copias, lo tocado; de sus datos, lo que no.
pub fn mirar(id: i32) -> (u64, u64) {
    let texto = fs::read_to_string(format!("/proc/{id}/smaps")).unwrap();
    let (mut copias_usadas, mut datos_sin_usar) = (0, 0);
    let (mut del_disco, mut rss, mut tocada) = (false, 0, 0);
    for l in texto.lines() {
        let mut p = l.split_ascii_whitespace();
        let Some(primera) = p.next() else { continue };
        let Some(clave) = primera.strip_suffix(':') else {
            del_disco = p.nth(4).is_some_and(|a| a.starts_with('/'));
            continue;
        };
        let v = p.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0) * 1024;
        match clave {
            "Rss" => rss = v,
            "Referenced" => tocada = v,
            "Anonymous" => {
                datos_sin_usar += v.saturating_sub(tocada);
                if del_disco {
                    copias_usadas += tocada.min(rss - v.min(rss));
                }
            }
            _ => {}
        }
    }
    (copias_usadas, datos_sin_usar)
}

pub fn preparar_grupo(nombre: &str) -> String {
    let grupo = format!("/sys/fs/cgroup/{nombre}");
    let _ = fs::write("/sys/fs/cgroup/cgroup.subtree_control", "+memory");
    fs::create_dir_all(&grupo).unwrap();
    fs::write(format!("{grupo}/cgroup.procs"), "0").unwrap();
    grupo
}

pub fn pedir(grupo: &str, cuanto: u64, de_que: &str) -> (Duration, String) {
    let t = Instant::now();
    let r = File::options()
        .write(true)
        .open(format!("{grupo}/memory.reclaim"))
        .unwrap()
        .write_all(format!("{cuanto} swappiness={de_que}\n").as_bytes());
    (t.elapsed(), r.map_or_else(|e| e.raw_os_error().map_or("?".into(), |n| format!("err{n}")), |_| "ok".into()))
}

/// Prueba 1: un programa que siempre usa las mismas páginas. ¿Las respeta el núcleo?
fn estatica(archivo: &str, pasos: &[String]) {
    let grupo = preparar_grupo(&format!("est-{}", std::process::id()));
    let f = File::open(archivo).unwrap();
    let largo = f.metadata().unwrap().len() as usize;
    // Que las copias se le cuenten a este grupo.
    unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    for d in (0..largo).step_by(128 << 10) {
        unsafe { libc::posix_fadvise(f.as_raw_fd(), d as i64, 128 << 10, libc::POSIX_FADV_WILLNEED) };
    }
    let texto = Zona { base: mapear(Some((&f, 0)), 20 * MB, true), paginas: 20 * MB / P, datos: false };
    let ro = Zona { base: mapear(Some((&f, 20 * MB)), 14 * MB, false), paginas: 14 * MB / P, datos: false };
    let datos = Zona { base: mapear(None, 26 * MB, false), paginas: 26 * MB / P, datos: true };
    let mut s = 88172645463325252_u64;
    // Páginas que usa: al azar, siempre las mismas.
    let mut elegir = |zona: Zona, ventanas: usize, por_ventana: usize| -> Vec<usize> {
        let total = zona.paginas / 16;
        let mut v = std::collections::BTreeSet::new();
        let mut vs = std::collections::BTreeSet::new();
        while vs.len() < ventanas {
            vs.insert(aleatorio(&mut s) as usize % total);
        }
        for w in vs {
            let antes = v.len();
            while v.len() < antes + por_ventana {
                v.insert(w * 16 + aleatorio(&mut s) as usize % 16);
            }
        }
        v.into_iter().collect()
    };
    let usa_texto = elegir(texto, 100, 7);
    let usa_ro = elegir(ro, 50, 7);
    let usa_datos = elegir(datos, 160, 8);
    let mut s2 = 1234567_u64;
    llenar(datos.base, 26 * MB, &mut s2, false);
    let hijo = unsafe { libc::fork() };
    if hijo == 0 {
        // Toca todo una vez y después solo lo suyo.
        let tocar = |z: Zona, i: usize| unsafe {
            let p = (z.base + i * P) as *mut u8;
            let v = ptr::read_volatile(p);
            if z.datos {
                ptr::write_volatile(p, v.wrapping_add(1));
            }
        };
        for z in [texto, ro, datos] {
            (0..z.paginas).for_each(|i| tocar(z, i));
        }
        loop {
            usa_texto.iter().for_each(|i| tocar(texto, *i));
            usa_ro.iter().for_each(|i| tocar(ro, *i));
            usa_datos.iter().for_each(|i| tocar(datos, *i));
            sleep(Duration::from_millis(100));
        }
    }
    // Los datos son solo del hijo.
    unsafe {
        libc::munmap(datos.base as *mut _, 26 * MB);
        libc::munmap(texto.base as *mut _, 20 * MB);
        libc::munmap(ro.base as *mut _, 14 * MB);
    }
    sleep(Duration::from_millis(1500));
    let informe = |que: &str| {
        unsafe { libc::kill(hijo, libc::SIGSTOP) };
        sleep(Duration::from_millis(30));
        let r = |z: Zona, usa: &[usize]| {
            let (u, ut) = presentes(hijo, z, usa.iter().copied());
            let todo: std::collections::BTreeSet<usize> = usa.iter().copied().collect();
            let (n, nt) = presentes(hijo, z, (0..z.paginas).filter(|i| !todo.contains(i)));
            format!("usadas {u:>4}/{ut:<4} sin usar {n:>4}/{nt:<4}")
        };
        let (menor, mayor, _) = fallas(hijo);
        println!(
            "  {que:<22} texto {} | solo lectura {} | datos {} | fallas {menor} {mayor} | file {:.1} mapped {:.1}",
            r(texto, &usa_texto),
            r(ro, &usa_ro),
            r(datos, &usa_datos),
            estado(&grupo, "file") as f64 / MB as f64,
            estado(&grupo, "file_mapped") as f64 / MB as f64,
        );
        unsafe { libc::kill(hijo, libc::SIGCONT) };
    };
    println!("== {}", pasos.join(" "));
    informe("al partir");
    let (mut copias, mut sin_usar) = (0, 0);
    let quieto = pasos.iter().any(|p| p == "quieto");
    // Con el emulador, un pedido tarda segundos y en un equipo de verdad, milésimas: sin esto lo usado se toca de nuevo a mitad de
    // camino.
    let pedir = |g: &str, n: u64, q: &str| {
        if quieto {
            unsafe { libc::kill(hijo, libc::SIGSTOP) };
            sleep(Duration::from_millis(20));
        }
        pedir(g, n, q)
    };
    for p in pasos {
        let mut partes = p.split(':');
        let que = partes.next().unwrap();
        let num = partes.next();
        let n: f64 = num.and_then(|n| n.parse().ok()).unwrap_or(1.0);
        match que {
            "ver" => fs::write(format!("/proc/{hijo}/clear_refs"), num.unwrap_or("1")).unwrap(),
            "esp" => sleep(Duration::from_millis(n as u64)),
            "medir" => {
                let (c, d) = mirar(hijo);
                copias = (estado(&grupo, "file") - estado(&grupo, "shmem")).saturating_sub(c);
                sin_usar = d;
                println!("  usa {:.1} MB de copias; sobran {:.1} de copias y {:.1} de datos", c as f64 / MB as f64, copias as f64 / MB as f64, d as f64 / MB as f64);
            }
            "copias" | "datos" => {
                let (cuanto, de_que) = if que == "copias" { (copias, "0") } else { (sin_usar, "max") };
                let (t, r) = pedir(&grupo, (cuanto as f64 * n) as u64, de_que);
                informe(&format!("{p} {r} {} ms", t.as_millis()));
            }
            // Un pedido chico: cuántos KB y de qué.
            "poco" => {
                let de_que = partes.next().unwrap_or("max");
                let (t, r) = pedir(&grupo, (n * 1024.0) as u64, de_que);
                informe(&format!("{p} {r} {} ms", t.as_millis()));
            }
            "informe" => informe("informe"),
            "quieto" => {}
            _ => panic!("{p}"),
        }
    }
    sleep(Duration::from_millis(1000));
    informe("1 s después");
    unsafe { libc::kill(hijo, libc::SIGKILL) };
    unsafe { libc::waitpid(hijo, ptr::null_mut(), 0) };
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a[0].as_str() {
        "estatica" => estatica(&a[1], &a[2..]),
        "linea" => linea::correr(&a[1..]),
        "motor" => linea::motor(&a[1..]),
        _ => exit(2),
    }
}
