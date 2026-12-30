//! Prueba 2: el mismo rato de música, con las mismas cosas que toca una persona, bajo cada forma de devolver la memoria.

use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use std::{env, thread};

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
};
use windows_sys::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};

use crate::{memoria, nt};

const MB: f64 = 1024.0 * 1024.0;

/// Qué hace Sonus con la memoria del motor. Los tiempos van en segundos y las cantidades en MB.
struct Politica {
    nombre: &'static str,
    tope: usize,
    /// Tanto después de que empieza una canción.
    empezar: Option<f64>,
    /// Tanto después de lo último que se tocó.
    tocar: Option<f64>,
    /// Si creció tanto desde lo que ocupaba, y pasó tanto desde la vez anterior. Lo mira cada 5 segundos.
    vigia: Option<(f64, f64)>,
    /// En vez de vaciarlo entero le pone un tope así por un momento, y Windows elige qué sacar.
    bajar: Option<usize>,
}

const HOY: Politica = Politica { nombre: "hoy", tope: 56, empezar: Some(20.0), tocar: None, vigia: None, bajar: None };

const POLITICAS: [Politica; 14] = [
    Politica { nombre: "nada", empezar: None, ..HOY },
    HOY,
    Politica { nombre: "toque3", tocar: Some(3.0), ..HOY },
    Politica { nombre: "toque5", tocar: Some(5.0), ..HOY },
    Politica { nombre: "toque10", tocar: Some(10.0), ..HOY },
    Politica { nombre: "vigia30", vigia: Some((8.0, 30.0)), ..HOY },
    Politica { nombre: "vigia120", vigia: Some((8.0, 120.0)), ..HOY },
    Politica { nombre: "vigia10", vigia: Some((8.0, 10.0)), ..HOY },
    Politica { nombre: "tope32", tope: 32, ..HOY },
    Politica { nombre: "tope24", tope: 24, ..HOY },
    Politica { nombre: "tope16", tope: 16, ..HOY },
    Politica { nombre: "tope12", tope: 12, ..HOY },
    Politica { nombre: "toque5tope24", tope: 24, tocar: Some(5.0), ..HOY },
    Politica { nombre: "toque5bajar12", tocar: Some(5.0), bajar: Some(12), ..HOY },
];

/// Lo que toca la persona y en qué segundo. La rueda del volumen son varios seguidos.
const GUION: [(f64, &str); 10] = [
    (0.0, "cancion"),
    (45.0, "volumen"),
    (75.0, "adelantar"),
    (105.0, "volumen"),
    (105.3, "volumen"),
    (105.6, "volumen"),
    (106.0, "volumen"),
    (135.0, "cancion"),
    (180.0, "volumen"),
    (182.0, "volumen"),
];
/// Los momentos en que se mira qué pasó después de tocar.
const TOQUES: [(f64, &str); 5] =
    [(45.0, "volumen"), (75.0, "adelantar"), (106.0, "volumen"), (135.0, "cancion"), (182.0, "volumen")];
const TERMINA: f64 = 212.0;

pub struct Motor {
    pub id: u32,
    entrada: ChildStdin,
    pub dice: Receiver<String>,
}

impl Motor {
    pub fn abrir(argumentos: &[&str]) -> Self {
        let mut hijo = Command::new(env::current_exe().unwrap())
            .args(argumentos)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (decir, dice) = channel();
        let salida = BufReader::new(hijo.stdout.take().unwrap());
        thread::spawn(move || salida.lines().map_while(Result::ok).try_for_each(|l| decir.send(l)));
        let motor = Self { id: hijo.id(), entrada: hijo.stdin.take().unwrap(), dice };
        assert!(motor.dice.recv_timeout(Duration::from_secs(20)).unwrap().starts_with("listo"));
        motor
    }

    pub fn pedir(&mut self, que: &str) {
        writeln!(self.entrada, "{que}").unwrap();
    }
}

fn ciclos(id: u32) -> u64 {
    let mut c = 0;
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, 0, id);
        QueryProcessCycleTime(p, &mut c);
        windows_sys::Win32::Foundation::CloseHandle(p);
    }
    c
}

fn mis_ciclos() -> u64 {
    let mut c = 0;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
    c
}

/// Cuántos ciclos cuenta por milisegundo de trabajo.
fn por_ms() -> f64 {
    let (antes, inicio) = (mis_ciclos(), Instant::now());
    while inicio.elapsed() < Duration::from_millis(200) {
        std::hint::spin_loop();
    }
    (mis_ciclos() - antes) as f64 / 200.0
}

fn mediana(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
}

pub fn comparar(politica: &str, modelo: &str) {
    let p = POLITICAS.iter().find(|p| p.nombre == politica).expect("política");
    let por_ms = por_ms();
    let mut motor = Motor::abrir(&["motor", modelo]);
    assert!(memoria::limitar(motor.id, p.tope << 20));
    let id = motor.id;
    let recortar = || {
        if let Some(mb) = p.bajar {
            memoria::limitar(id, mb << 20);
            memoria::limitar(id, p.tope << 20);
        } else {
            memoria::adelgazar_procesos(&[id]);
        }
    };
    let ver = |id: u32| nt::procesos().into_iter().find(|q| q.id == id).unwrap_or_default();
    thread::sleep(Duration::from_secs(3));

    // Cada medida: segundo, MB privados. Y lo que gastó recortar.
    let mut medidas: Vec<(f64, f64)> = Vec::new();
    let (mut recortes, mut costo) = (0, 0_u64);
    let (mut guion, mut toca_empezar, mut toca_tocar) = (GUION.iter().peekable(), None::<f64>, None::<f64>);
    let (mut piso, mut anterior, mut ultimo, mut proxima_medida) = (f64::MAX, 0.0_f64, f64::MIN, 5.0);
    let mut ordenes: Vec<&str> = Vec::new();
    let (antes, disco) = (ver(motor.id), nt::disco());
    let (ciclos_antes, inicio) = (ciclos(motor.id), Instant::now());
    let mut cuadro = 0_u32;
    loop {
        let t = inicio.elapsed().as_secs_f64();
        if t >= TERMINA {
            break;
        }
        while let Some((_, que)) = guion.next_if(|(cuando, _)| t >= *cuando) {
            motor.pedir(que);
            ordenes.push(que);
            toca_tocar = p.tocar.map(|d| t + d).or(toca_tocar);
            if *que == "cancion" {
                toca_empezar = p.empezar.map(|d| t + d);
            }
        }
        let mb = memoria::de_procesos(&[motor.id]).privada as f64 / MB;
        medidas.push((t, mb));
        let vence = |plazo: &mut Option<f64>| plazo.is_some_and(|v| t >= v).then(|| plazo.take()).is_some();
        let mut conviene = vence(&mut toca_empezar) | vence(&mut toca_tocar);
        if t >= proxima_medida {
            proxima_medida += 5.0;
            if let Some((crecida, cada)) = p.vigia {
                // Como `Vigia` en Linux: vale lo que se mantiene de una medida a otra.
                let mantiene = mb.max(std::mem::replace(&mut anterior, mb));
                piso = piso.min(mantiene);
                conviene |= mantiene >= piso + crecida && t - ultimo >= cada;
            }
        }
        if conviene {
            let antes = mis_ciclos();
            recortar();
            costo += mis_ciclos() - antes;
            recortes += 1;
            ultimo = t;
        }
        cuadro += 1;
        thread::sleep((inicio + Duration::from_millis(100) * cuadro).saturating_duration_since(Instant::now()));
    }
    let gasto = (ciclos(motor.id) - ciclos_antes) as f64 / por_ms;
    let (despues, disco_despues) = (ver(motor.id), nt::disco());
    motor.pedir("cuenta");
    let dichos: Vec<String> = std::iter::from_fn(|| motor.dice.recv_timeout(Duration::from_secs(1)).ok()).collect();
    let demoras: Vec<String> = dichos
        .iter()
        .filter_map(|l| l.strip_prefix("accion "))
        .map(|l| format!("{:.1}", l.split(' ').next_back().unwrap().parse::<f64>().unwrap() / 1000.0))
        .collect();
    let sonido = dichos.iter().find_map(|l| l.strip_prefix("sonido ")).unwrap_or("?");

    let en = |desde: f64, hasta: f64| medidas.iter().filter(move |(t, _)| (desde..hasta).contains(t)).map(|m| m.1);
    let promedio = medidas.iter().map(|m| m.1).sum::<f64>() / medidas.len() as f64;
    let pico = medidas.iter().map(|m| m.1).fold(0.0, f64::max);
    println!(
        "== {} {modelo}: promedio {promedio:.1} MB, pico {pico:.1}; recortes {recortes} que costaron {:.2} ms; motor {gasto:.0} ms, fallas {}, \
         del disco {}; sonido (tarde µs, demora µs, >1 ms, >5 ms, veces) {sonido}; acciones en ms: {}; equipo: leídas {} y escritas {} páginas",
        p.nombre,
        costo as f64 / por_ms,
        despues.fallas - antes.fallas,
        despues.duras - antes.duras,
        demoras.join(" "),
        disco_despues.0 - disco.0,
        disco_despues.1 - disco.1,
    );
    for (cuando, que) in TOQUES {
        println!(
            "   {que:9} a los {cuando:3}: antes {:5.1}, salta a {:5.1}, a los 6 s {:5.1}, a los 12 s {:5.1}, a los 25 s {:5.1}",
            mediana(en(cuando - 4.0, cuando - 0.1).collect()),
            en(cuando, cuando + 3.0).fold(0.0, f64::max),
            mediana(en(cuando + 5.5, cuando + 6.5).collect()),
            mediana(en(cuando + 11.5, cuando + 12.5).collect()),
            mediana(en(cuando + 24.0, cuando + 26.0).collect()),
        );
    }
    let serie: Vec<String> = (0..TERMINA as u32).map(|s| format!("{:.1}", en(s as f64, s as f64 + 1.0).fold(0.0, f64::max))).collect();
    println!("   serie {}", serie.join(" "));
    motor.pedir("fin");
}
