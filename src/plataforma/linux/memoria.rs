//! Cuánta memoria ocupa cada proceso y cómo devolver la que ya no se usa.
//!
//! La cifra que cuenta es la columna Memoria del Monitor del sistema de Plasma, que los demás monitores llaman
//! PSS: lo que ocupa el proceso, con cada página compartida repartida entre los programas que la usan.

use std::fs::{self, File};
use std::io::{BufRead, BufReader};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Medida {
    /// Lo que muestra el Monitor del sistema.
    pub privada: u64,
    /// Contando enteras las páginas que se comparten con otros programas.
    pub total: u64,
    /// La memoria que el proceso pidió, esté en la RAM o en el intercambio.
    pub reservada: u64,
}

impl std::ops::AddAssign for Medida {
    fn add_assign(&mut self, otra: Self) {
        self.privada += otra.privada;
        self.total += otra.total;
        self.reservada += otra.reservada;
    }
}

/// Entiende `/proc/<id>/smaps_rollup`.
fn leer(texto: &str) -> Option<Medida> {
    let valor = |clave: &str| {
        let linea = texto.lines().find_map(|l| l.strip_prefix(clave)?.strip_prefix(':'))?;
        Some(linea.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()? * 1024)
    };
    Some(Medida {
        privada: valor("Pss")?,
        total: valor("Rss")?,
        reservada: valor("Anonymous")? + valor("Swap").unwrap_or(0),
    })
}

fn medir(quien: &str) -> Option<Medida> {
    leer(&fs::read_to_string(format!("/proc/{quien}/smaps_rollup")).ok()?)
}

pub fn propia() -> Medida {
    medir("self").unwrap_or_default()
}

/// Suma de los procesos indicados. Los que ya terminaron no cuentan.
pub fn de_procesos(ids: &[u32]) -> Medida {
    let mut suma = Medida::default();
    for m in ids.iter().filter_map(|id| medir(&id.to_string())) {
        suma += m;
    }
    suma
}

/// Suelta de la RAM las partes de este programa que no se estén usando. Son copias de lo que está en el disco,
/// así que las que hagan falta vuelven solas al tocarlas.
pub fn adelgazar() {
    let Ok(mapas) = File::open("/proc/self/smaps") else { return };
    for (desde, hasta) in iguales_al_disco(BufReader::new(mapas).lines().map_while(Result::ok)) {
        unsafe { libc::madvise(desde as *mut libc::c_void, hasta - desde, libc::MADV_DONTNEED) };
    }
}

/// Zonas que se pueden soltar: vienen de un archivo, no se pueden escribir y nunca cambiaron. Lo último importa,
/// porque al arrancar el programa se corrige una parte de sí mismo que después queda de solo lectura.
fn iguales_al_disco(lineas: impl Iterator<Item = String>) -> Vec<(usize, usize)> {
    let mut lista = Vec::new();
    let mut candidata = false;
    for l in lineas {
        let mut partes = l.split_ascii_whitespace();
        let Some(primera) = partes.next() else { continue };
        if let Some(clave) = primera.strip_suffix(':') {
            // Las que cambiaron se cuentan como anónimas, estén en la RAM o en el intercambio.
            let tiene = partes.next().is_some_and(|n| n != "0");
            if candidata && tiene && matches!(clave, "Anonymous" | "Swap") {
                lista.pop();
                candidata = false;
            }
            continue;
        }
        candidata = false;
        let permisos = partes.next().unwrap_or_default();
        let de_archivo = partes.nth(3).is_some_and(|a| a.starts_with('/'));
        if !matches!(permisos.get(..2), Some("r-")) || !de_archivo {
            continue;
        }
        let limites = primera.split_once('-').map(|(a, b)| {
            (usize::from_str_radix(a, 16).unwrap_or(0), usize::from_str_radix(b, 16).unwrap_or(0))
        });
        if let Some(l) = limites.filter(|(desde, hasta)| desde < hasta) {
            lista.push(l);
            candidata = true;
        }
    }
    lista
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn entiende_lo_que_dice_el_sistema() {
        let texto = "559c5a0f0000-7ffd3b5f1000 ---p 00000000 00:00 0    [rollup]\n\
                     Rss:                2464 kB\nPss:                 321 kB\nPss_Dirty:            90 kB\n\
                     Anonymous:           100 kB\nSwap:                  8 kB\nSwapPss:               8 kB\n";
        let kb = 1024;
        assert_eq!(leer(texto), Some(Medida { privada: 321 * kb, total: 2464 * kb, reservada: 108 * kb }));
        assert_eq!(leer(""), None);
    }

    #[test]
    fn solo_suelta_lo_que_esta_igual_en_el_disco() {
        let texto = "1000-3000 r-xp 00001000 08:01 131 /usr/bin/sonus\nRss: 8 kB\nAnonymous: 0 kB\nSwap: 0 kB\n\
                     3000-4000 r--p 00003000 08:01 131 /usr/bin/sonus\nRss: 4 kB\nAnonymous: 4 kB\nSwap: 0 kB\n\
                     4000-5000 r--p 00004000 08:01 131 /usr/bin/sonus\nRss: 0 kB\nAnonymous: 0 kB\nSwap: 4 kB\n\
                     5000-6000 rw-p 00005000 08:01 131 /usr/bin/sonus\nAnonymous: 0 kB\nSwap: 0 kB\n\
                     6000-7000 rw-p 00000000 00:00 0 [heap]\nAnonymous: 0 kB\nSwap: 0 kB\n\
                     7000-8000 r--p 00000000 08:01 9 /usr/share/fonts/Con espacio.ttf\nAnonymous: 0 kB\nSwap: 0 kB\n\
                     8000-9000 r-xp 00000000 00:00 0 [vdso]\nAnonymous: 0 kB\nVmFlags: rd ex\n\
                     9000-a000 ---p 00000000 00:00 0\nAnonymous: 0 kB\n";
        let zonas = iguales_al_disco(texto.lines().map(str::to_string));
        assert_eq!(zonas, [(0x1000, 0x3000), (0x7000, 0x8000)]);
    }

    /// Esta lista vive en la parte que el programa corrige al arrancar.
    static CORREGIDA: [&str; 4] = ["uno", "dos", "tres", "cuatro"];

    #[test]
    fn despues_de_adelgazar_todo_sigue_en_su_lugar() {
        adelgazar();
        assert_eq!(std::hint::black_box(CORREGIDA).concat(), "unodostrescuatro");
        let antes = propia().total;
        let mapas = File::open("/proc/self/smaps").unwrap();
        assert!(!iguales_al_disco(BufReader::new(mapas).lines().map_while(Result::ok)).is_empty());
        assert!(antes > 0);
    }

    #[test]
    fn se_mide_a_si_misma() {
        let antes = propia();
        assert!(antes.privada > 0 && antes.privada <= antes.total);
        let mb = 1024 * 1024;
        let bloque = std::hint::black_box(vec![1_u8; 24 * mb]);
        let con = propia();
        assert!(con.privada >= antes.privada + 20 * mb as u64, "{antes:?} {con:?}");
        assert!(con.reservada >= antes.reservada + 20 * mb as u64);
        assert!(de_procesos(&[std::process::id(), u32::MAX]).total > 20 * mb as u64);
        drop(bloque);
        assert!(propia().privada < con.privada - 20 * mb as u64);
    }
}
