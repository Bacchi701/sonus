//! Deja la app instalada como cualquier otra: en el menú de aplicaciones y con su icono.
//!
//! No hay un instalador aparte. El mismo ejecutable, abierto desde cualquier otra carpeta, se copia a
//! `~/.local/bin/sonus` y sigue desde esa copia. Abrir uno más nuevo la actualiza. Todo queda en la carpeta
//! personal, así que no hace falta ser administrador y es igual en todas las distribuciones.

use std::fs;
use std::hint::black_box;
use std::io::{self, ErrorKind};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::archivos::{self, misma};
use super::pantalla::Testigo;
use super::sistema::{self, ID, carpeta_xdg, casa, para_exec};
use super::{pregunta, unica};
use crate::nucleo::app::NOMBRE;
use crate::nucleo::iconos;
use crate::nucleo::instalacion::{
    ACTUALIZADA, DESINSTALAR, INSTALADA, PREGUNTA, SIN_PREGUNTAR, aviso_de_restos, numeros,
};

/// Para pedirle desde el menú de aplicaciones que termine.
pub const SALIR: &str = "--salir";

/// Va en una línea propia dentro del ejecutable. Dice que es de Sonus y su versión sin tener que abrirlo.
static MARCA: &str = concat!("\nsonus-version:", env!("CARGO_PKG_VERSION"), "\n");
const SELLO: &[u8] = b"sonus-version:";

/// De aquí para abajo manda el gestor de paquetes.
const DEL_SISTEMA: [&str; 6] = ["/usr", "/opt", "/nix", "/gnu", "/app", "/snap"];

/// Los iconos chicos se dibujan píxel a píxel. Para los demás está el SVG.
const LADOS: [i32; 5] = [16, 22, 24, 32, 48];

/// Dónde va cada parte.
struct Lugares {
    programa: PathBuf,
    /// Lo que lee el menú de aplicaciones.
    ficha: PathBuf,
    iconos: PathBuf,
}

impl Lugares {
    fn de_la_persona() -> Self {
        let datos = carpeta_xdg("XDG_DATA_HOME", ".local/share");
        Self {
            programa: casa().join(".local/bin").join(ID),
            ficha: datos.join("applications").join(format!("{ID}.desktop")),
            iconos: datos.join("icons/hicolor"),
        }
    }

    fn icono(&self, lado: i32) -> PathBuf {
        self.iconos.join(format!("{lado}x{lado}/apps/{ID}.png"))
    }

    /// Con la pantalla agrandada, Plasma mira las carpetas «@2» antes que la de tamaño libre.
    fn iconos_svg(&self) -> Vec<PathBuf> {
        let mut carpetas = vec!["scalable".to_string()];
        carpetas.extend(LADOS.map(|lado| format!("{lado}x{lado}@2")));
        carpetas.iter().map(|c| self.iconos.join(c).join(format!("apps/{ID}.svg"))).collect()
    }
}

/// Si esta no es la copia instalada, la instala o la actualiza y sigue desde ella: en ese caso no vuelve.
pub fn ceder(en_bandeja: bool) -> bool {
    // La versión de pruebas se usa desde donde se compila, salvo que se pida lo contrario.
    #[cfg(feature = "simulacion")]
    if std::env::var_os("SONUS_INSTALAR").is_none() {
        return false;
    }
    let (Ok(esta), l) = (std::env::current_exe(), Lugares::de_la_persona()) else { return false };
    let administrador = unsafe { libc::geteuid() } == 0;
    // Donde no hay escritorio no se va a poder usar, así que tampoco se instala.
    if misma(&esta, &l.programa) || lo_puso_el_sistema(&esta) || administrador || Testigo::nuevo().is_none() {
        return false;
    }
    let argumento = match instalar(&esta, &l) {
        Ok(argumento) => argumento,
        Err(e) => {
            // Sin instalar funciona igual, así que se sigue desde aquí.
            archivos::anotar(&format!("no se pudo instalar: {e}"));
            return false;
        }
    };
    let argumento = if en_bandeja { Some("--bandeja") } else { argumento };
    // Sigue el mismo proceso. El escritorio vigila al que abrió, y si terminara podría creer que la app se cerró.
    let e = Command::new(&l.programa).args(argumento).current_dir(casa()).exec();
    archivos::anotar(&format!("no se pudo abrir la copia instalada: {e}"));
    false
}

fn lo_puso_el_sistema(programa: &Path) -> bool {
    DEL_SISTEMA.iter().any(|c| programa.starts_with(c))
}

fn instalar(esta: &Path, l: &Lugares) -> io::Result<Option<&'static str>> {
    let datos = fs::read(esta)?;
    let novedad = match cual_hay(&l.programa, &datos)? {
        // Abrir otra vez el archivo descargado, o uno antiguo, solo muestra la que ya está.
        Instalada::AlDia => return Ok(None),
        Instalada::Anterior => ACTUALIZADA,
        Instalada::No => INSTALADA,
    };
    let unica = unica::cerrar_la_abierta();
    poner(&datos, l)?;
    sistema::mudar_inicio(&l.programa);
    drop(unica);
    Ok(Some(novedad))
}

#[derive(Debug, PartialEq, Eq)]
enum Instalada {
    No,
    Anterior,
    /// Es esta misma, o una más nueva.
    AlDia,
}

fn cual_hay(programa: &Path, datos: &[u8]) -> io::Result<Instalada> {
    let hay = match fs::read(programa) {
        Ok(hay) => hay,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Instalada::No),
        Err(e) => return Err(e),
    };
    let ajeno = || io::Error::other(format!("{} es de otro programa", programa.display()));
    let version = version_de(&hay).ok_or_else(ajeno)?;
    let mas_nueva = Some(version) > version_de(black_box(MARCA).as_bytes());
    Ok(if mas_nueva || hay == datos { Instalada::AlDia } else { Instalada::Anterior })
}

/// `None` si no es un ejecutable de Sonus.
fn version_de(programa: &[u8]) -> Option<[u32; 3]> {
    programa.split(|b| *b == b'\n').find_map(|linea| {
        let version = str::from_utf8(linea.strip_prefix(SELLO)?).ok()?;
        let son_numeros = version.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        son_numeros.then(|| numeros(version))
    })
}

fn poner(datos: &[u8], l: &Lugares) -> io::Result<()> {
    escribir(&l.programa, datos, 0o755)?;
    // Con el programa en su lugar ya se puede usar. Lo demás es para encontrarlo.
    let lo_demas = || {
        for lado in LADOS {
            escribir(&l.icono(lado), &png(lado), 0o644)?;
        }
        for icono in l.iconos_svg() {
            escribir(&icono, iconos::placa_svg().as_bytes(), 0o644)?;
        }
        escribir(&l.ficha, ficha(&l.programa).as_bytes(), 0o644)
    };
    lo_demas().or_else(|e: io::Error| {
        archivos::anotar(&format!("no se pudo agregar al menú de aplicaciones: {e}"));
        Ok(())
    })
}

/// Las carpetas que falten son como las de cualquier programa, no privadas como las de la app.
fn escribir(ruta: &Path, datos: &[u8], modo: u32) -> io::Result<()> {
    fs::create_dir_all(ruta.parent().unwrap_or(ruta))?;
    archivos::guardar(ruta, datos)?;
    fs::set_permissions(ruta, fs::Permissions::from_mode(modo))
}

/// La ficha del menú de aplicaciones, con lo que ofrece el clic derecho.
fn ficha(programa: &Path) -> String {
    let exec = para_exec(programa);
    let ruta = programa.display().to_string().replace('\\', r"\\");
    format!(
        "[Desktop Entry]
Type=Application
Version=1.5
Name={NOMBRE}
GenericName=Reproductor de música
Comment=Tu música de Spotify, sin el peso
Exec={exec}
TryExec={ruta}
Icon={ID}
Terminal=false
Categories=AudioVideo;Audio;Player;Music;
Keywords=música;canciones;spotify;music;
StartupNotify=true
StartupWMClass={ID}
SingleMainWindow=true
Actions=salir;desinstalar;

[Desktop Action salir]
Name=Salir
Exec={exec} {SALIR}

[Desktop Action desinstalar]
Name=Desinstalar {NOMBRE}
Exec={exec} {DESINSTALAR}
"
    )
}

/// Un PNG con los píxeles sin comprimir: son tan pocos que no vale la pena.
fn png(lado: i32) -> Vec<u8> {
    let fila = |f: &[u32]| {
        let pixeles = f.iter().flat_map(|p| p.rotate_left(8).to_be_bytes());
        // Cada fila parte diciendo que no lleva filtro.
        std::iter::once(0).chain(pixeles).collect::<Vec<u8>>()
    };
    let filas: Vec<u8> = iconos::placa(lado).chunks(lado as usize).flat_map(fila).collect();
    let (a, b) = filas.iter().fold((1, 0), |(a, b), v| {
        let a = (a + u32::from(*v)) % 65_521;
        (a, (b + a) % 65_521)
    });
    let largo = filas.len() as u16;
    let bloque = [&[0x78, 1, 1][..], &largo.to_le_bytes(), &(!largo).to_le_bytes(), &filas];
    let datos = [&bloque.concat()[..], &(b << 16 | a).to_be_bytes()].concat();

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let medidas = [&lado.to_be_bytes()[..], &lado.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    for (tipo, datos) in [(b"IHDR", medidas), (b"IDAT", datos), (b"IEND", Vec::new())] {
        let mut suma = flate2::Crc::new();
        suma.update(tipo);
        suma.update(&datos);
        png.extend((datos.len() as u32).to_be_bytes());
        png.extend(tipo);
        png.extend(&datos);
        png.extend(suma.sum().to_be_bytes());
    }
    png
}

// ---- Desinstalar --------------------------------------------------------------------------------

/// Lo que abre el menú de aplicaciones al elegir «Desinstalar Sonus».
pub fn desinstalar(argumento: Option<&str>) {
    let callada = argumento == Some(SIN_PREGUNTAR);
    if !callada && !confirma() {
        return;
    }
    let unica = unica::cerrar_la_abierta();
    sistema::iniciar_con_la_sesion(false);
    let quedan = [archivos::borrar_todo(), quitar(&Lugares::de_la_persona())].concat();
    drop(unica);
    if !quedan.is_empty() && !callada {
        let aviso = aviso_de_restos(&quedan);
        if pregunta::preguntar(&aviso, &["Cerrar"]).is_none() {
            eprintln!("{aviso}");
        }
    }
}

fn confirma() -> bool {
    if let Some(cual) = pregunta::preguntar(PREGUNTA, &["Cancelar", "Desinstalar"]) {
        return cual == 1;
    }
    // Sin escritorio, queda la terminal.
    eprint!("{PREGUNTA}\n\nEscribe «sí» para desinstalar: ");
    let mut respuesta = String::new();
    let leida = io::stdin().read_line(&mut respuesta).is_ok();
    leida && matches!(respuesta.trim().to_lowercase().as_str(), "s" | "si" | "sí")
}

/// Quita lo que puso `poner`. Devuelve lo que no se pudo borrar.
fn quitar(l: &Lugares) -> Vec<PathBuf> {
    let mut nuestro = vec![l.ficha.clone()];
    nuestro.extend(LADOS.map(|lado| l.icono(lado)));
    nuestro.extend(l.iconos_svg());
    if fs::read(&l.programa).is_ok_and(|p| version_de(&p).is_some()) {
        nuestro.push(l.programa.clone());
    }
    nuestro.retain(|r| fs::remove_file(r).is_err_and(|e| e.kind() != ErrorKind::NotFound));
    nuestro
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::nucleo::instalacion::VERSION;

    fn lugares(nombre: &str) -> (PathBuf, Lugares) {
        let raiz = std::env::temp_dir().join(format!("sonus instalado-{nombre}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&raiz);
        let l = Lugares {
            programa: raiz.join(".local/bin/sonus"),
            ficha: raiz.join("applications/sonus.desktop"),
            iconos: raiz.join("icons/hicolor"),
        };
        (raiz, l)
    }

    /// Un ejecutable de mentira.
    fn programa(version: &str) -> Vec<u8> {
        format!("\u{7f}ELF...\0sonus-version:\0...\nsonus-version:{version}\n...").into_bytes()
    }

    #[test]
    fn el_programa_lleva_su_version_adentro() {
        assert_eq!(version_de(&programa("1.10.2")), Some([1, 10, 2]));
        for ajeno in [&b"#!/bin/sh\necho hola\n"[..], b"", b"\nsonus-version:\n", b"\nsonus-version:1.x.3\n"]
        {
            assert_eq!(version_de(ajeno), None);
        }
        // Este mismo ejecutable también la lleva.
        let yo = fs::read(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(version_de(&yo), Some(numeros(VERSION)));
    }

    #[test]
    fn solo_reemplaza_una_version_anterior_de_sonus() {
        let (raiz, l) = lugares("reemplaza");
        let nueva = programa(VERSION);
        let hay = |datos: &[u8]| cual_hay(&l.programa, datos);
        assert_eq!(hay(&nueva).unwrap(), Instalada::No);
        fs::create_dir_all(l.programa.parent().unwrap()).unwrap();
        for (version, esperada) in [("1.0.0", Instalada::Anterior), ("99.0.0", Instalada::AlDia)] {
            fs::write(&l.programa, programa(version)).unwrap();
            assert_eq!(hay(&nueva).unwrap(), esperada, "{version}");
        }
        fs::write(&l.programa, &nueva).unwrap();
        assert_eq!(hay(&nueva).unwrap(), Instalada::AlDia, "es la misma");
        // La misma versión vuelta a compilar sí se cambia.
        assert_eq!(hay(&[&nueva[..], b"otra"].concat()).unwrap(), Instalada::Anterior);
        // Un programa ajeno con el mismo nombre no se toca.
        fs::write(&l.programa, "#!/bin/sh\n").unwrap();
        assert!(hay(&nueva).is_err());
        fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn deja_el_programa_su_ficha_y_sus_iconos_y_despues_los_quita() {
        let (raiz, l) = lugares("pone");
        let datos = programa(VERSION);
        poner(&datos, &l).unwrap();
        assert_eq!(fs::read(&l.programa).unwrap(), datos);
        let modo = |r: &Path| fs::metadata(r).unwrap().permissions().mode() & 0o777;
        assert_eq!(modo(&l.programa), 0o755);
        assert_eq!(modo(&l.ficha), 0o644);
        assert_eq!(fs::read_to_string(&l.ficha).unwrap(), ficha(&l.programa));
        let svg = ["scalable", "16x16@2", "22x22@2", "24x24@2", "32x32@2", "48x48@2"]
            .map(|carpeta| l.iconos.join(carpeta).join("apps/sonus.svg"));
        for icono in &svg {
            assert_eq!(fs::read_to_string(icono).unwrap(), iconos::placa_svg(), "{}", icono.display());
        }
        for lado in [16, 22, 24, 32, 48] {
            let icono = l.iconos.join(format!("{lado}x{lado}/apps/sonus.png"));
            assert_eq!(fs::read(&icono).unwrap(), png(lado), "{lado}");
        }
        // Lo de los demás programas queda como estaba.
        let ajeno = l.iconos.join("48x48/apps/otra.png");
        fs::write(&ajeno, "x").unwrap();
        poner(&datos, &l).unwrap();
        assert_eq!(quitar(&l), Vec::<PathBuf>::new());
        assert!(!l.programa.exists() && !l.ficha.exists() && svg.iter().all(|icono| !icono.exists()));
        assert_eq!(fs::read_dir(ajeno.parent().unwrap()).unwrap().count(), 1);
        assert!(ajeno.exists());
        // Quitarla dos veces no es un error.
        assert_eq!(quitar(&l), Vec::<PathBuf>::new());
        fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn al_quitarla_no_borra_un_programa_ajeno() {
        let (raiz, l) = lugares("ajeno");
        fs::create_dir_all(l.programa.parent().unwrap()).unwrap();
        fs::write(&l.programa, "#!/bin/sh\n").unwrap();
        assert_eq!(quitar(&l), Vec::<PathBuf>::new());
        assert!(l.programa.exists());
        fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn los_iconos_se_leen_igual_a_como_se_dibujan() {
        use zune_png::PngDecoder;
        use zune_png::zune_core::bytestream::ZCursor;
        use zune_png::zune_core::colorspace::ColorSpace;
        for lado in [16, 48] {
            let datos = png(lado);
            let mut lector = PngDecoder::new(ZCursor::new(&datos));
            let pixeles = lector.decode().unwrap().u8().unwrap();
            assert_eq!(lector.dimensions(), Some((lado as usize, lado as usize)));
            assert_eq!(lector.colorspace(), Some(ColorSpace::RGBA));
            let leidos: Vec<u32> = pixeles
                .as_chunks()
                .0
                .iter()
                .map(|[r, g, b, a]| u32::from_be_bytes([*a, *r, *g, *b]))
                .collect();
            assert_eq!(leidos, iconos::placa(lado), "{lado}");
        }
    }

    #[test]
    fn la_ficha_dice_como_abrirla_y_como_terminarla() {
        let f = ficha(Path::new("/home/Ana María/.local/bin/sonus"));
        let lineas: Vec<&str> = f.lines().collect();
        assert_eq!(lineas[0], "[Desktop Entry]");
        for linea in [
            "Type=Application",
            "Name=Sonus",
            "Exec=\"/home/Ana María/.local/bin/sonus\"",
            "TryExec=/home/Ana María/.local/bin/sonus",
            "Icon=sonus",
            // Con esto el escritorio junta la ventana con esta ficha, también en X11.
            "StartupWMClass=sonus",
            "StartupNotify=true",
            "Terminal=false",
            "Actions=salir;desinstalar;",
            "[Desktop Action salir]",
            "Exec=\"/home/Ana María/.local/bin/sonus\" --salir",
            "[Desktop Action desinstalar]",
            "Exec=\"/home/Ana María/.local/bin/sonus\" --desinstalar",
        ] {
            assert_eq!(lineas.iter().filter(|l| **l == linea).count(), 1, "{linea}");
        }
    }

    #[test]
    fn lo_que_puso_un_gestor_de_paquetes_no_se_copia() {
        for ruta in ["/usr/bin/sonus", "/opt/sonus/sonus", "/nix/store/abc-sonus/bin/sonus", "/app/bin/sonus"]
        {
            assert!(lo_puso_el_sistema(Path::new(ruta)), "{ruta}");
        }
        for ruta in ["/home/ana/Descargas/Sonus", "/tmp/Sonus", "/run/media/ana/USB/Sonus", "/usrlocal/Sonus"]
        {
            assert!(!lo_puso_el_sistema(Path::new(ruta)), "{ruta}");
        }
    }
}
