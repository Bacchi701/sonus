//! El paquete de Soloist para Linux: un tar.gz con el programa y sus licencias.
//!
//! Spotify no lo firma ni publica una suma para compararlo. Lo que asegura que es el suyo es la conexión cifrada
//! con su servidor, y la suma que trae el propio paquete dice si llegó entero.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use flate2::read::MultiGzDecoder;

use super::archivos;

pub const RUTA: &str = "/soloist_release_x86_64.tar.gz";
pub const ARCHIVO: &str = "soloist.tar.gz";
pub const PROGRAMA: &str = "soloist";
const LICENCIAS: &str = "THIRD_PARTY_LICENSES.txt";
/// Más que esto ya no es un reproductor sin ventana.
const TOPE: u64 = 300 * 1024 * 1024;

/// Saca el programa de lo descargado. Lo demás que venga no se toca.
pub fn abrir(paquete: &Path, nuevo: &Path) -> Result<(), String> {
    let sacado = File::open(paquete).and_then(|f| sacar(MultiGzDecoder::new(f), nuevo));
    let _ = fs::remove_file(paquete);
    let hay = nuevo.join(PROGRAMA).is_file();
    if sacado.is_ok() && hay {
        return Ok(());
    }
    archivos::anotar(&format!("extraer: {sacado:?}, programa: {hay}"));
    Err("No se pudo abrir el archivo descargado. Vuelve a intentarlo.".into())
}

fn sacar(mut tar: impl Read, nuevo: &Path) -> io::Result<()> {
    let mal = || io::Error::from(ErrorKind::InvalidData);
    let mut cabecera = [0_u8; 512];
    let mut total = 0;
    loop {
        tar.read_exact(&mut cabecera)?;
        if cabecera == [0; 512] {
            // Hay que llegar al final, porque ahí viene la suma que dice si está completo.
            io::copy(&mut (&mut tar).take(TOPE), &mut io::sink())?;
            return Ok(());
        }
        let letra = |(i, b): (usize, &u8)| if (148..156).contains(&i) { 32 } else { *b as u64 };
        let suma: u64 = cabecera.iter().enumerate().map(letra).sum();
        let largo = octal(&cabecera[124..136]).ok_or_else(mal)?;
        total += largo;
        if octal(&cabecera[148..156]) != Some(suma) || total > TOPE {
            return Err(mal());
        }
        let nombre = cabecera[..100].split(|b| *b == 0).next().unwrap_or_default();
        let nombre = nombre.strip_prefix(b"./").unwrap_or(nombre);
        let buscado = [(PROGRAMA, 0o700), (LICENCIAS, 0o600)].into_iter().find(|b| b.0.as_bytes() == nombre);
        let mut contenido = (&mut tar).take(largo);
        let copiado = match buscado.filter(|_| matches!(cabecera[156], b'0' | 0)) {
            Some((nombre, modo)) => {
                let mut opciones = OpenOptions::new();
                let mut destino =
                    opciones.write(true).create_new(true).mode(modo).open(nuevo.join(nombre))?;
                let n = io::copy(&mut contenido, &mut destino)?;
                destino.sync_all()?;
                n
            }
            None => io::copy(&mut contenido, &mut io::sink())?,
        };
        if copiado != largo {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        let relleno = largo.next_multiple_of(512) - largo;
        io::copy(&mut (&mut tar).take(relleno), &mut io::sink())?;
    }
}

fn octal(campo: &[u8]) -> Option<u64> {
    let texto = std::str::from_utf8(campo).ok()?;
    u64::from_str_radix(texto.trim_matches(['\0', ' ']), 8).ok()
}

/// Dice qué hacer cuando el sistema no puede abrir el programa. `None` si no se sabe.
pub fn explicar(queja: &str) -> Option<String> {
    let distribucion = fs::read_to_string("/etc/os-release").unwrap_or_default();
    explicar_en(queja, &distribucion)
}

fn explicar_en(queja: &str, distribucion: &str) -> Option<String> {
    if let Some(resto) = queja.split_once("error while loading shared libraries: ") {
        let falta = resto.1.split(':').next().unwrap_or_default();
        let como = match orden_para(falta, distribucion) {
            Some(orden) => format!("Instálala con “{orden}” y vuelve a intentarlo."),
            None => "Instálala con el programa de paquetes de tu sistema y vuelve a intentarlo.".into(),
        };
        return Some(format!("Al motor de Spotify le falta una biblioteca del sistema: {falta}. {como}"));
    }
    if queja.contains("GLIBC_") {
        return Some(
            "El motor de Spotify pide un sistema más nuevo, con glibc 2.38 o posterior. Hay que actualizar la \
             distribución."
                .into(),
        );
    }
    let numero = |n: i32| queja.contains(&format!("(os error {n})"));
    if numero(libc::ENOENT) {
        // El archivo está, y lo que no se encuentra es el cargador de glibc.
        return Some(
            "El motor de Spotify solo abre en distribuciones con glibc, y esta usa otra cosa.".into(),
        );
    }
    if numero(libc::EACCES) {
        return Some("Tu sistema no deja abrir programas guardados en tu carpeta personal.".into());
    }
    None
}

/// Cómo se instala esa biblioteca en esta distribución, según lo que dice de sí misma.
fn orden_para(biblioteca: &str, distribucion: &str) -> Option<&'static str> {
    if biblioteca != "libatomic.so.1" {
        return None;
    }
    let valor = |clave: &str| {
        let linea = distribucion.lines().find_map(|l| l.strip_prefix(clave)?.strip_prefix('='))?;
        Some(linea.trim_matches(['"', '\'']).to_string())
    };
    let familia = [valor("ID"), valor("ID_LIKE")].map(Option::unwrap_or_default).join(" ");
    familia.split_whitespace().find_map(|f| match f {
        "debian" | "ubuntu" => Some("sudo apt install libatomic1"),
        "fedora" | "rhel" | "centos" => Some("sudo dnf install libatomic"),
        "suse" | "opensuse" | "opensuse-tumbleweed" | "opensuse-leap" => {
            Some("sudo zypper install libatomic1")
        }
        "arch" => Some("sudo pacman -S libatomic"),
        _ => None,
    })
}

#[cfg(test)]
mod pruebas {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    fn bloque(nombre: &str, clase: u8, contenido: &[u8]) -> Vec<u8> {
        let mut c = [0_u8; 512];
        c[..nombre.len()].copy_from_slice(nombre.as_bytes());
        c[124..135].copy_from_slice(format!("{:011o}", contenido.len()).as_bytes());
        c[148..156].copy_from_slice(b"        ");
        c[156] = clase;
        let suma: u32 = c.iter().map(|b| *b as u32).sum();
        c[148..155].copy_from_slice(format!("{suma:06o}\0").as_bytes());
        let mut todo = c.to_vec();
        todo.extend(contenido);
        todo.resize(todo.len().next_multiple_of(512), 0);
        todo
    }

    fn comprimir(tar: &[u8]) -> Vec<u8> {
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(tar).unwrap();
        gz.finish().unwrap()
    }

    fn carpeta(nombre: &str) -> PathBuf {
        let c = std::env::temp_dir().join(format!("sonus-{nombre}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&c);
        fs::create_dir_all(&c).unwrap();
        c
    }

    fn paquete() -> Vec<u8> {
        [
            bloque("./", b'5', b""),
            bloque("CHANGELOG.md", b'0', b"cambios"),
            bloque("../fuera", b'0', b"no debe salir"),
            bloque("soloist", b'2', b""),
            bloque("./soloist", b'0', &[7; 1500]),
            bloque("THIRD_PARTY_LICENSES.txt", 0, b"licencias"),
            vec![0; 1024],
        ]
        .concat()
    }

    #[test]
    fn saca_solo_el_programa_y_sus_licencias() {
        let c = carpeta("paquete");
        let gz = c.join(ARCHIVO);
        fs::write(&gz, comprimir(&paquete())).unwrap();
        let nuevo = c.join("nuevo");
        fs::create_dir(&nuevo).unwrap();
        abrir(&gz, &nuevo).unwrap();
        assert_eq!(fs::read(nuevo.join(PROGRAMA)).unwrap(), [7; 1500]);
        assert_eq!(fs::metadata(nuevo.join(PROGRAMA)).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::read(nuevo.join(LICENCIAS)).unwrap(), b"licencias");
        assert_eq!(fs::read_dir(&nuevo).unwrap().count(), 2);
        assert_eq!(fs::read_dir(&c).unwrap().count(), 1, "la descarga se borra y nada sale de la carpeta");
        fs::remove_dir_all(c).unwrap();
    }

    #[test]
    fn nota_un_paquete_cortado_o_cambiado() {
        let c = carpeta("cortado");
        let bueno = comprimir(&paquete());
        let mut cambiado = bueno.clone();
        let suma = cambiado.len() - 8;
        cambiado[suma] ^= 1;
        let mut tar = paquete();
        tar[512 * 3 + 124] = b'7';
        let casos = [
            ("cortado", bueno[..bueno.len() - 20].to_vec()),
            ("con otra suma", cambiado),
            ("con la cabecera rota", comprimir(&tar)),
            ("sin el programa", comprimir(&[bloque("otro", b'0', b"x"), vec![0; 1024]].concat())),
            ("que no es un paquete", b"<html>".to_vec()),
        ];
        for (i, (caso, datos)) in casos.into_iter().enumerate() {
            let (gz, nuevo) = (c.join(ARCHIVO), c.join(i.to_string()));
            fs::write(&gz, datos).unwrap();
            fs::create_dir(&nuevo).unwrap();
            assert!(abrir(&gz, &nuevo).is_err(), "{caso}");
        }
        fs::remove_dir_all(c).unwrap();
    }

    #[test]
    fn dice_que_instalar_en_cada_distribucion() {
        let queja = "/home/a/.local/share/sonus/soloist/nuevo/soloist: error while loading shared libraries: \
                     libatomic.so.1: cannot open shared object file: No such file or directory\n";
        let casos = [
            ("NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n", "sudo apt install libatomic1"),
            ("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n", "sudo apt install libatomic1"),
            ("ID=fedora\n", "sudo dnf install libatomic”"),
            ("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n", "sudo zypper install libatomic1"),
            ("ID=cachyos\nID_LIKE=arch\n", "sudo pacman -S libatomic”"),
            ("ID=otra\n", "con el programa de paquetes de tu sistema"),
            ("", "libatomic.so.1"),
        ];
        for (distribucion, esperado) in casos {
            let texto = explicar_en(queja, distribucion).unwrap();
            assert!(texto.contains(esperado), "{distribucion:?}: {texto}");
        }
    }

    #[test]
    fn explica_los_demas_tropiezos() {
        let vieja = "./soloist: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.38' not found (required by ./soloist)";
        assert!(explicar_en(vieja, "").unwrap().contains("glibc 2.38"));
        assert!(explicar_en("No such file or directory (os error 2)", "").unwrap().contains("glibc"));
        assert!(explicar_en("Permission denied (os error 13)", "").unwrap().contains("carpeta personal"));
        assert_eq!(explicar_en("soloist 2.1.1.16", ""), None);
    }
}
