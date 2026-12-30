use std::sync::atomic::AtomicU32;
pub static VUELTA: AtomicU32 = AtomicU32::new(0);

/// De cada clase de datos, cuántas páginas hay en la RAM.
pub fn clases(id: u32) -> String {
    use std::os::unix::fs::FileExt;
    let Ok(texto) = fs::read("/tmp/clases") else { return String::new() };
    let corte = texto.iter().position(|b| *b == b'\n').unwrap();
    let base: u64 = std::str::from_utf8(&texto[..corte]).unwrap().parse().unwrap();
    let clases = &texto[corte + 1..];
    let mut b = vec![0_u8; clases.len() * 8];
    let Ok(f) = File::open(format!("/proc/{id}/pagemap")) else { return String::new() };
    f.read_exact_at(&mut b, base / 4096 * 8).unwrap();
    "bcvnxy".bytes().map(|c| {
        let si = clases.iter().enumerate().filter(|(i, k)| **k == c && b[i * 8 + 7] >> 7 == 1).count();
        format!(" {}{si}", c as char)
    }).collect()
}

/// Las generaciones de este grupo, de la más nueva a la más vieja: segundos que tiene cada una y páginas de datos y de copias.
fn generaciones() -> String {
    let texto = fs::read_to_string("/sys/kernel/debug/lru_gen").unwrap_or_default();
    let mio = format!("/linea-{}", std::process::id());
    let mut dentro = false;
    let mut filas = vec![];
    for l in texto.lines() {
        if l.starts_with("memcg") {
            dentro = l.trim_end().ends_with(&mio);
        } else if dentro && !l.trim_start().starts_with("node") {
            let p: Vec<&str> = l.split_ascii_whitespace().collect();
            if let [seq, ms, datos, copias, ..] = p[..] {
                filas.push(format!("{seq}:{:.1}s {datos}/{copias}", ms.parse::<f64>().unwrap_or(0.0) / 1000.0));
            }
        }
    }
    filas.reverse();
    filas.join("  ")
}

/// Pasos separados por comas: «mira», «esp3000», «poco», «todo» (datos y después copias), «todo4» (las copias, solo si sobran 4 MB
/// abiertas), «datos», «copias».
pub fn plan(motor: Vec<u32>, pasos: String) {
    let vuelta = VUELTA.fetch_add(1, Ordering::Relaxed) + 1;
    thread::Builder::new().stack_size(64 * 1024).spawn(move || {
        let procesos: Vec<_> = motor.into_iter().chain([std::process::id()]).collect();
        let Some(grupo) = grupo() else { return };
        let pedido = || File::options().write(true).open(grupo.join("memory.reclaim")).unwrap();
        let pedir = |cuanto: u64, de_que: &str| {
            let t = Instant::now();
            let r = (&pedido()).write_all(format!("{cuanto} swappiness={de_que}\n").as_bytes());
            if std::env::var_os("LAB_VER").is_some() {
                let tardo = t.elapsed().as_secs_f64() * 1000.0;
                println!("    pedido {:.1} MB de {de_que}: {r:?} en {tardo:.1} ms; quedan{}", cuanto as f64 / 1048576.0, clases(procesos[0]));
                println!("      gen {}", generaciones());
            }
        };
        for paso in pasos.split(',') {
            if VUELTA.load(Ordering::Relaxed) != vuelta {
                return;
            }
            if let Some(ms) = paso.strip_prefix("esp") {
                // De a poco, por si empieza otra canción.
                let hasta = Instant::now() + Duration::from_millis(ms.parse().unwrap());
                while Instant::now() < hasta && VUELTA.load(Ordering::Relaxed) == vuelta {
                    thread::sleep(Duration::from_millis(50).min(hasta - Instant::now()));
                }
                continue;
            }
            if paso == "mira" {
                procesos.iter().for_each(|id| empezar_a_mirar(*id));
                continue;
            }
            if paso == "poco0" {
                pedir(4096, "0");
                continue;
            }
            if paso == "poco" {
                pedir(4096, "max");
                pedir(4096, "0");
                continue;
            }
            // «parte30»: pedir ese tanto por ciento de los datos que no se han usado desde que se empezó a mirar.
            if let Some(tanto) = paso.strip_prefix("parte") {
                let datos: u64 = procesos.iter().filter_map(|id| mirar(*id)).map(|v| v.datos_sin_usar).sum();
                if std::env::var_os("LAB_VER").is_some() {
                    println!("    sin usar {:.1} MB; había{}", datos as f64 / 1048576.0, clases(procesos[0]));
                    println!("      gen {}", generaciones());
                }
                if datos >= SOBRANTE_MINIMO {
                    pedir(datos * tanto.parse::<u64>().unwrap() / 100, "max");
                }
                continue;
            }
            // «ins500»: insistir con los datos sin mirar de nuevo, hasta que no sobren, esperando eso entre una vez y otra.
            if let Some(ms) = paso.strip_prefix("ins") {
                for _ in 0..3 {
                    thread::sleep(Duration::from_millis(ms.parse().unwrap()));
                    let datos: u64 = procesos.iter().filter_map(|id| mirar(*id)).map(|v| v.datos_sin_usar).sum();
                    if std::env::var_os("LAB_VER").is_some() {
                        println!("    insiste: sin usar {:.1} MB; había{}", datos as f64 / 1048576.0, clases(procesos[0]));
                    }
                    if datos < SOBRANTE_MINIMO {
                        break;
                    }
                    pedir(datos, "max");
                }
                continue;
            }
            let (que, minimo) = paso.split_at(paso.find(|c: char| c.is_ascii_digit()).unwrap_or(paso.len()));
            let (mut copias_usadas, mut datos) = (0, 0);
            for id in &procesos {
                let Some(visto) = mirar(*id) else { continue };
                if std::env::var_os("LAB_VER").is_some() {
                    let r = fs::read_to_string(format!("/proc/{id}/smaps_rollup")).unwrap_or_default();
                    let mb = |c| renglon(&r, c).unwrap_or(0) as f64 / 1048576.0;
                    println!(
                        "    {}: datos {:.1}, sin usar {:.1}; programa {:.1}, usado {:.1}",
                        if *id == std::process::id() { "propio" } else { "motor" },
                        mb("Pss_Anon"), visto.datos_sin_usar as f64 / 1048576.0, mb("Pss_File"), visto.copias_usadas as f64 / 1048576.0
                    );
                }
                copias_usadas += visto.copias_usadas;
                datos += visto.datos_sin_usar;
            }
            if std::env::var_os("LAB_VER").is_some() {
                println!("    había{}", clases(procesos[0]));
                println!("      gen {}", generaciones());
            }
            let estado = fs::read_to_string(grupo.join("memory.stat")).unwrap_or_default();
            let valor = |c: &str| estado.lines().find_map(|l| l.strip_prefix(c)?.strip_prefix(' ')?.parse::<u64>().ok()).unwrap_or(0);
            let abiertas = valor("file_mapped").saturating_sub(valor("shmem")).saturating_sub(copias_usadas);
            let copias = sobrante(&estado, copias_usadas)
                .filter(|_| abiertas >= minimo.parse::<u64>().unwrap_or(1) * 1024 * 1024);
            if que != "copias" && datos >= SOBRANTE_MINIMO {
                pedir(datos, "max");
            }
            if que != "datos" && let Some(c) = copias {
                pedir(c, "0");
                procesos.iter().for_each(|id| traer_copia(Path::new(&format!("/proc/{id}/exe"))));
            }
        }
        adelgazar();
    }).unwrap();
}
