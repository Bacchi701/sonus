//! Motor de mentira para las pruebas: habla como Soloist pero no reproduce nada.
//!
//! Acepta los mismos argumentos, abre un WebSocket local y pasa cada mensaje al simulador de
//! `herramientas/simulador`, que es quien decide qué contestar.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::{env, fs, process, thread};

use sonus::nucleo::websocket::aceptacion;

#[cfg(windows)]
#[allow(dead_code)]
#[path = "../laboratorio/src/imitador.rs"]
mod imitador;

/// Memoria que vuelve a usar entera con cada orden, para comprobar que después la devuelve.
static POR_ORDEN: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn main() {
    let argumentos: Vec<String> = env::args().skip(1).collect();
    let valor = |nombre: &str| {
        argumentos.iter().position(|a| a == nombre).and_then(|i| argumentos.get(i + 1)).cloned()
    };
    // Para probar qué hace la app cuando la versión ya no sirve.
    if let Ok(codigo) = env::var("SONUS_MOTOR_SALIDA") {
        process::exit(codigo.parse().unwrap());
    }
    let datos = valor("-D").expect("falta -D");
    let datos = Path::new(&datos);
    if argumentos[0] == "setup-api-key" {
        let mut clave = String::new();
        io::stdin().read_line(&mut clave).unwrap();
        fs::create_dir_all(datos.join("credentials")).unwrap();
        fs::write(datos.join("credentials").join("api_key"), clave.trim()).unwrap();
        return;
    }
    // El de verdad tampoco comparte sus datos con otra copia, y no los suelta hasta desaparecer.
    let Ok(_solo_mio) = tomar(&datos.join("en-uso")) else {
        eprintln!("otra copia está usando {}", datos.display());
        process::exit(2);
    };
    let megas = |cuales: &str| env::var(cuales).ok().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0) << 20;
    *POR_ORDEN.lock().unwrap() = vec![1; megas("SONUS_LASTRE_POR_ORDEN_MB")];
    // Memoria que se usa de verdad, para comprobar que Windows respeta el límite.
    let lastre = megas("SONUS_LASTRE_MB");
    if lastre > 0 {
        thread::spawn(move || {
            let mut bloque = vec![1_u8; lastre];
            loop {
                bloque.iter_mut().step_by(4096).for_each(|b| *b = b.wrapping_add(1));
                thread::sleep(std::time::Duration::from_millis(50));
            }
        });
    }
    #[cfg(target_os = "linux")]
    if env::var_os("SONUS_RAM_CON_MUSICA").is_some() {
        thread::spawn(ram::como_con_musica);
    }
    #[cfg(windows)]
    if let Ok(modelo) = env::var("SONUS_RAM_CON_MUSICA") {
        imitador::encender(imitador::Modelo::de(&modelo));
    }
    // Por aquí recibe el de verdad al celular que lo va a emparejar. En Windows, abrirlo haría aparecer el aviso del
    // firewall en cada prueba.
    let _para_el_celular = cfg!(unix).then(|| TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap());
    let puerta = TcpListener::bind(valor("-w").expect("falta -w")).unwrap();
    let atiende = puerta.local_addr().unwrap();
    fs::write(datos.join("ws.addr"), atiende.ip().to_string()).unwrap();
    fs::write(datos.join("ws.port"), atiende.port().to_string()).unwrap();
    let base = env::var("SONUS_SIMULACION").expect("falta SONUS_SIMULACION");
    let puente: u16 = base.rsplit(':').next().unwrap().parse::<u16>().unwrap() + 1;
    let presentacion = format!(
        "{{\"nombre\":\"{}\",\"volumen\":{}}}\n",
        valor("-n").unwrap_or_default(),
        valor("-i").unwrap_or("40".into())
    );
    for conexion in puerta.incoming().flatten() {
        let presentacion = presentacion.clone();
        thread::spawn(move || atender(conexion, puente, &presentacion));
    }
}

fn tomar(ruta: &Path) -> io::Result<fs::File> {
    let mut como = fs::OpenOptions::new();
    como.write(true).create(true).truncate(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut como, 0);
    let archivo = como.open(ruta)?;
    #[cfg(unix)]
    archivo.try_lock()?;
    Ok(archivo)
}

fn atender(mut app: TcpStream, puente: u16, presentacion: &str) -> io::Result<()> {
    let mut lector = BufReader::new(app.try_clone()?);
    let mut clave = String::new();
    loop {
        let mut linea = String::new();
        if lector.read_line(&mut linea)? == 0 {
            return Ok(());
        }
        if linea.trim().is_empty() {
            break;
        }
        if let Some((nombre, valor)) = linea.split_once(':')
            && nombre.eq_ignore_ascii_case("sec-websocket-key")
        {
            clave = valor.trim().into();
        }
    }
    write!(
        app,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        aceptacion(&clave)
    )?;
    let mut simulador = TcpStream::connect((Ipv4Addr::LOCALHOST, puente))?;
    simulador.write_all(presentacion.as_bytes())?;
    let del_simulador = BufReader::new(simulador.try_clone()?);
    let salida = Arc::new(Mutex::new(app));
    let hacia_la_app = salida.clone();
    thread::spawn(move || {
        for linea in del_simulador.lines().map_while(Result::ok) {
            // Lo que el de verdad escribe en su registro.
            if let Some(texto) = linea.strip_prefix(r#"{"type": "registro", "texto": ""#) {
                println!("{}", texto.trim_end_matches("\"}"));
                continue;
            }
            #[cfg(target_os = "linux")]
            if linea.starts_with(r#"{"type": "track_changed""#) {
                ram::CANCIONES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            #[cfg(windows)]
            if linea.starts_with(r#"{"type": "track_changed""#) {
                imitador::pedir(imitador::Accion::Cancion);
            }
            #[cfg(windows)]
            if linea.contains(r#""status": "buffering""#) && env::var_os("LAB_SEGUIDO").is_some() {
                continue;
            }
            if hacia_la_app.lock().unwrap().write_all(&trama(1, linea.as_bytes())).is_err() {
                break;
            }
        }
        // Sin simulador no hay motor.
        process::exit(3);
    });
    loop {
        let (tipo, datos) = leer_trama(&mut lector)?;
        match tipo {
            1 => {
                POR_ORDEN.lock().unwrap().iter_mut().step_by(4096).for_each(|b| *b = b.wrapping_add(1));
                #[cfg(windows)]
                match String::from_utf8_lossy(&datos) {
                    t if t.contains("set_volume") => imitador::pedir(imitador::Accion::Volumen),
                    t if t.contains("\"seek\"") => imitador::pedir(imitador::Accion::Adelantar),
                    _ => {}
                }
                simulador.write_all(&datos)?;
                simulador.write_all(b"\n")?;
            }
            8 => return salida.lock().unwrap().write_all(&trama(8, &datos)),
            9 => salida.lock().unwrap().write_all(&trama(10, &datos))?,
            _ => {}
        }
    }
}

fn trama(tipo: u8, datos: &[u8]) -> Vec<u8> {
    let mut t = vec![0x80 | tipo];
    match datos.len() {
        n @ 0..=125 => t.push(n as u8),
        n @ 126..=0xFFFF => {
            t.push(126);
            t.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            t.push(127);
            t.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    t.extend_from_slice(datos);
    t
}

fn leer_trama(lector: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut cabeza = [0; 2];
    lector.read_exact(&mut cabeza)?;
    let largo = match cabeza[1] & 0x7F {
        126 => {
            let mut b = [0; 2];
            lector.read_exact(&mut b)?;
            u16::from_be_bytes(b) as usize
        }
        n @ 0..=125 => n as usize,
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    let mut mascara = [0; 4];
    lector.read_exact(&mut mascara)?;
    let mut datos = vec![0; largo];
    lector.read_exact(&mut datos)?;
    datos.iter_mut().zip(mascara.iter().cycle()).for_each(|(d, m)| *d ^= m);
    Ok((cabeza[0] & 0x0F, datos))
}

/// Usa la RAM como el motor de verdad con música, según se midió en un equipo con CachyOS. Guarda 26 MB de datos y tiene un
/// programa de 35. Con cada canción pasa por más de la mitad de su programa. Mientras suena usa una parte todo el tiempo, otra
/// cada 5 segundos y otra cada 20: por eso no basta con mirarlo un momento para saber qué le sobra.
#[cfg(target_os = "linux")]
mod ram {
    use std::hint::black_box;
    use std::ops::Range;
    use std::os::fd::AsRawFd;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};
    use std::{array, fs, ptr, thread};

    /// Cuántas van.
    pub static CANCIONES: AtomicU32 = AtomicU32::new(0);

    const PAGINA: usize = 4096;
    /// De a tantas le trae el núcleo a un programa las páginas de un archivo que ya están en la RAM, y él usa solo algunas.
    const PEDAZO: usize = 16;
    const USADAS: usize = 7;
    /// Pedazos de su programa, repartidos por todo el archivo.
    const PEDAZOS: usize = 560;
    const PARA_CAMBIAR: usize = 340;
    /// Páginas de datos, y de esas, las de cada canción. Las de la que suena y las de la siguiente van al final.
    const DATOS: usize = 6784;
    const CANCION: usize = 1400;
    /// En cuántos pasos termina de cargar una canción.
    const CARGA: usize = 32;
    const PASO: Duration = Duration::from_millis(250);
    /// Cada cuántos pasos usa qué pedazos de su programa y qué páginas de datos.
    const USOS: [(usize, Range<usize>, Range<usize>); 3] =
        [(1, 0..44, 0..500), (20, 44..222, 500..1500), (80, 222..240, 1500..2100)];

    /// Donde empieza un pedazo: si no, cada uno quedaría repartido entre dos.
    fn mapear(largo: usize, permisos: i32, archivo: Option<&fs::File>) -> usize {
        const ENTERO: usize = PEDAZO * PAGINA;
        let (propio, anonimo) = (libc::MAP_PRIVATE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS);
        let (forma, fd) = archivo.map_or((anonimo, -1), |a| (propio, a.as_raw_fd()));
        unsafe {
            let libre = libc::mmap(ptr::null_mut(), largo + ENTERO, libc::PROT_NONE, anonimo, -1, 0);
            assert_ne!(libre, libc::MAP_FAILED);
            let desde = (libre as usize).next_multiple_of(ENTERO);
            let donde = libc::mmap(desde as *mut _, largo, permisos, forma | libc::MAP_FIXED, fd, 0);
            assert_eq!(donde as usize, desde);
            desde
        }
    }

    pub fn como_con_musica() {
        // Quien prueba le agregó al archivo lo que le falta para medir como el de verdad.
        let archivo = fs::File::open("/proc/self/exe").unwrap();
        let largo = archivo.metadata().unwrap().len() as usize;
        assert!(largo >= PEDAZOS * PEDAZO * PAGINA, "el programa es muy chico: {largo}");
        let programa = mapear(largo, libc::PROT_READ | libc::PROT_EXEC, Some(&archivo));
        let datos = mapear(DATOS * PAGINA, libc::PROT_READ | libc::PROT_WRITE, None);
        let pasar_por = |pedazos: Range<usize>| {
            for i in pedazos {
                let usadas: [usize; USADAS] = array::from_fn(|n| (i + n * 7) % PEDAZO);
                for n in usadas {
                    let donde = programa + (i * 337 % PEDAZOS * PEDAZO + n) * PAGINA;
                    black_box(unsafe { ptr::read_volatile(donde as *const u8) });
                }
            }
        };
        // La música viene comprimida: no se puede comprimir más.
        let mut semilla = 1_u64;
        let mut llenar = |paginas: Range<usize>| {
            for donde in (datos + paginas.start * PAGINA..datos + paginas.end * PAGINA).step_by(8) {
                semilla ^= semilla << 13;
                semilla ^= semilla >> 7;
                semilla ^= semilla << 17;
                unsafe { ptr::write_volatile(donde as *mut u64, semilla) };
            }
        };
        llenar(0..DATOS);
        let (mut van, mut paso) = (0, 0);
        loop {
            let ahora = CANCIONES.load(Ordering::Relaxed);
            if ahora != van {
                let inicio = Instant::now();
                pasar_por(0..PARA_CAMBIAR);
                println!("canción {ahora}: pasó por su programa en {} µs", inicio.elapsed().as_micros());
                (van, paso) = (ahora, 0);
            }
            if van > 0 {
                paso += 1;
                for (cada, pedazos, paginas) in USOS {
                    if paso % cada == 0 {
                        pasar_por(pedazos);
                        for i in paginas {
                            let donde = (datos + i * PAGINA) as *mut u8;
                            unsafe { ptr::write_volatile(donde, ptr::read_volatile(donde).wrapping_add(1)) };
                        }
                    }
                }
                if paso <= CARGA {
                    let desde = DATOS - CANCION * (1 + van as usize % 2);
                    llenar(desde + (paso - 1) * CANCION / CARGA..desde + paso * CANCION / CARGA);
                }
            }
            thread::sleep(PASO);
        }
    }
}
