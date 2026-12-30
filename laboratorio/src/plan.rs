use std::sync::atomic::AtomicU32;
pub static VUELTA: AtomicU32 = AtomicU32::new(0);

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
                println!("    pedido {:.1} MB de {de_que}: {r:?} en {:.1} ms", cuanto as f64 / 1048576.0, t.elapsed().as_secs_f64() * 1000.0);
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
            if paso == "poco" {
                pedir(4096, "max");
                pedir(4096, "0");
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
