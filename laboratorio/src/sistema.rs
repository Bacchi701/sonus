//! Prueba 3: dónde queda la memoria que se devuelve, cuánto tarda Windows en poder dársela a otro, si la escribe en el disco,
//! y cuánto cuesta traerla de vuelta según cuánto rato pasó.

use std::io;
use std::ops::Range;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::GetCurrentProcessId;

use crate::comparar::Motor;
use crate::imitador::{DATOS, PAGINA, escribir, llenar, pedir_ram};
use crate::{memoria, nt};

const MB: f64 = 1024.0 * 1024.0;

/// Tiene los datos del motor y no hace nada hasta que se le pide usarlos todos.
pub fn quieto() {
    let datos = pedir_ram(DATOS);
    let mut semilla = std::process::id() as u64 | 1;
    llenar(datos, 0..DATOS, &mut semilla);
    println!("listo");
    for linea in io::stdin().lines().map_while(Result::ok) {
        if linea.trim() != "todo" {
            break;
        }
        let inicio = Instant::now();
        escribir(datos, 0..DATOS);
        println!("{}", inicio.elapsed().as_micros());
    }
}

fn mostrar(cuando: f64, etiqueta: &str, ids: &[u32], disco: (u32, u32)) {
    let l = nt::listas();
    let paginas = |n: usize| (n * PAGINA) as f64 / MB;
    let todos = nt::procesos();
    let comprime = todos.iter().find(|p| p.nombre == "MemCompression").map(|p| (p.total as f64 / MB, p.uso));
    let sistema = todos.iter().find(|p| p.nombre == "System").map(|p| p.uso).unwrap_or_default();
    let ahora = nt::disco();
    println!(
        "{cuando:6.0} s {etiqueta:22} motores {:6.1} MB | modificadas de programas {:6.1}, de archivos {:6.1} | en espera {:7.1} | libres {:7.1} | \
         comprimida {} | escritas {} | leídas {} | sistema {sistema:.0} ms",
        memoria::de_procesos(ids).privada as f64 / MB,
        paginas(l.modificadas_de_programas),
        paginas(l.modificadas.saturating_sub(l.modificadas_de_programas)),
        paginas(l.en_espera.iter().sum()),
        paginas(l.libres + l.en_cero),
        comprime.map_or("no hay".into(), |(mb, ms)| format!("{mb:.1} MB, {ms:.0} ms")),
        ahora.1 - disco.1,
        ahora.0 - disco.0,
    );
}

/// Usa todos los datos de uno y cuenta qué costó.
fn usar(m: &mut Motor, que: &str) {
    let ver = |id: u32| nt::procesos().into_iter().find(|p| p.id == id).unwrap_or_default();
    let antes = ver(m.id);
    m.pedir("todo");
    let us: f64 = m.dice.recv_timeout(Duration::from_secs(120)).unwrap().parse().unwrap();
    let despues = ver(m.id);
    println!(
        "   >> volver a usar los 26,5 MB {que}: {:.1} ms, {} fallas, {} del disco (tenía {:.1} MB)",
        us / 1000.0,
        despues.fallas - antes.fallas,
        despues.duras - antes.duras,
        antes.privada as f64 / MB,
    );
}

pub fn sistema() {
    nt::privilegio("SeProfileSingleProcessPrivilege");
    const EDADES: [f64; 7] = [2.0, 30.0, 60.0, 120.0, 240.0, 420.0, 660.0];
    let mut motores: Vec<Motor> = (0..EDADES.len() + 1).map(|_| Motor::abrir(&["quieto"])).collect();
    let ids: Vec<u32> = motores.iter().map(|m| m.id).collect();
    thread::sleep(Duration::from_secs(5));
    let disco = nt::disco();
    mostrar(0.0, "todo en uso", &ids, disco);
    usar(motores.last_mut().unwrap(), "sin haberlos sacado");
    thread::sleep(Duration::from_secs(5));
    mostrar(0.0, "antes de sacarlos", &ids, disco);
    let inicio = Instant::now();
    memoria::adelgazar_procesos(&ids);
    println!("sacar {} motores tardó {:.1} ms", ids.len(), inicio.elapsed().as_secs_f64() * 1000.0);
    mostrar(0.0, "recién sacados", &ids, disco);
    let (mut edades, mut proxima) = (EDADES.iter().zip(motores.iter_mut()).peekable(), 10.0);
    while edades.peek().is_some() {
        let t = inicio.elapsed().as_secs_f64();
        while let Some((edad, m)) = edades.next_if(|(e, _)| t >= **e) {
            usar(m, &format!("a los {edad} s"));
        }
        if t >= proxima {
            mostrar(t, "", &ids, disco);
            proxima += if proxima < 60.0 { 10.0 } else { 30.0 };
        }
        thread::sleep(Duration::from_millis(200));
    }
    mostrar(inicio.elapsed().as_secs_f64(), "al final", &ids, disco);
}

/// Un equipo al que otro programa le pide casi toda la RAM. Compara un motor al que se le sacó la memoria con uno al que no.
pub fn apretado() {
    nt::privilegio("SeProfileSingleProcessPrivilege");
    let mut motores: Vec<Motor> = (0..4).map(|_| Motor::abrir(&["quieto"])).collect();
    let ids: Vec<u32> = motores.iter().map(|m| m.id).collect();
    thread::sleep(Duration::from_secs(3));
    let disco = nt::disco();
    mostrar(0.0, "todo en uso", &ids, disco);
    memoria::adelgazar_procesos(&ids[..2]);
    let queda = || {
        let l = nt::listas();
        ((l.libres + l.en_cero + l.en_espera.iter().sum::<usize>()) * PAGINA) as f64 / MB
    };
    // Lo pide de a 64 MB hasta que no quede casi nada para nadie, y no lo suelta.
    let mut trozos: Vec<Range<usize>> = Vec::new();
    let mut semilla = unsafe { GetCurrentProcessId() } as u64 | 1;
    let inicio = Instant::now();
    while queda() > 300.0 && inicio.elapsed() < Duration::from_secs(120) {
        let paginas = (64 << 20) / PAGINA;
        let d = pedir_ram(paginas);
        llenar(d, 0..paginas, &mut semilla);
        trozos.push(d..d + paginas * PAGINA);
    }
    println!("pidió {} MB en {:.0} s", trozos.len() * 64, inicio.elapsed().as_secs_f64());
    for _ in 0..6 {
        // Los sigue usando, como un programa de verdad.
        trozos.iter().for_each(|t| escribir(t.start, 0..(64 << 20) / PAGINA));
        thread::sleep(Duration::from_secs(5));
        mostrar(inicio.elapsed().as_secs_f64(), "apretado", &ids, disco);
    }
    for (i, m) in motores.iter_mut().enumerate() {
        usar(m, if i < 2 { "sacados antes" } else { "que nadie sacó" });
    }
}
