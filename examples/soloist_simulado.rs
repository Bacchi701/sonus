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
    // Memoria que se usa de verdad, para comprobar que Windows respeta el límite.
    let lastre: usize = env::var("SONUS_LASTRE_MB").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    if lastre > 0 {
        thread::spawn(move || {
            let mut bloque = vec![1_u8; lastre << 20];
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

/// Usa la RAM como el motor de verdad con música, según se midió en un equipo con CachyOS: guarda 24 MB de datos y toca una
/// pequeña parte, y con cada canción pasa por casi todo su programa, que mide 35, aunque para sonar le baste un pedazo.
#[cfg(target_os = "linux")]
mod ram {
    use std::hint::black_box;
    use std::os::fd::AsRawFd;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};
    use std::{fs, ptr, slice, thread};

    /// Cuántas van.
    pub static CANCIONES: AtomicU32 = AtomicU32::new(0);

    const PAGINA: usize = 4096;
    /// De a tanto le trae el núcleo a un programa las páginas de un archivo que ya están en la RAM.
    const PEDAZO: usize = 16 * PAGINA;
    /// Los pedazos de su programa que toca para sonar y para cambiar de canción.
    const PARA_SONAR: usize = 90;
    const PARA_CAMBIAR: usize = 350;

    const DATOS: usize = 24 << 20;
    /// Lo que ocupa una canción, lo que toca todo el tiempo mientras suena y lo que avanza por segundo.
    const CANCION: usize = 8 << 20;
    const FIJOS: usize = 2 << 20;
    const AVANCE: usize = 256 << 10;

    pub fn como_con_musica() {
        // Quien prueba le agregó al archivo lo que le falta para medir como el de verdad.
        let archivo = fs::File::open("/proc/self/exe").unwrap();
        let largo = archivo.metadata().unwrap().len() as usize;
        assert!(largo >= PARA_CAMBIAR * PEDAZO, "el programa es muy chico: {largo}");
        let programa: &[u8] = unsafe {
            let donde = libc::mmap(
                ptr::null_mut(),
                largo,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                archivo.as_raw_fd(),
                0,
            );
            assert_ne!(donde, libc::MAP_FAILED);
            slice::from_raw_parts(donde.cast(), largo)
        };
        let salto = largo / PEDAZO / PARA_CAMBIAR * PEDAZO;
        let pasar_por = |pedazos: usize| {
            for i in 0..pedazos {
                black_box(unsafe { ptr::read_volatile(&programa[i * salto + i % 16 * PAGINA]) });
            }
        };
        // La música viene comprimida: no se puede comprimir más.
        let mut semilla = 1_u64;
        let mut llenar = |trozo: &mut [u8]| {
            for ocho in trozo.as_chunks_mut::<8>().0 {
                semilla ^= semilla << 13;
                semilla ^= semilla >> 7;
                semilla ^= semilla << 17;
                *ocho = semilla.to_ne_bytes();
            }
        };
        let mut datos = vec![0_u8; DATOS];
        llenar(&mut datos);
        let (mut van, mut suena, mut donde) = (0, 0, 0);
        loop {
            let ahora = CANCIONES.load(Ordering::Relaxed);
            if ahora != van {
                let inicio = Instant::now();
                pasar_por(PARA_CAMBIAR);
                println!("canción {ahora}: pasó por su programa en {} µs", inicio.elapsed().as_micros());
                suena = FIJOS + (ahora as usize * CANCION) % (DATOS - CANCION - FIJOS + 1);
                llenar(&mut datos[suena..suena + CANCION]);
                (van, donde) = (ahora, 0);
            }
            if van > 0 {
                pasar_por(PARA_SONAR);
                let avanza = suena + donde..suena + donde + AVANCE;
                for zona in [0..FIJOS, avanza] {
                    datos[zona].iter_mut().step_by(PAGINA).for_each(|b| *b = b.wrapping_add(1));
                }
                donde = (donde + AVANCE) % CANCION;
            }
            thread::sleep(Duration::from_secs(1));
        }
    }
}
