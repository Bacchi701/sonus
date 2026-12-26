//! Duraciones y cantidades escritas para leerlas de un vistazo.

/// `3:42`, `1:02:33`.
pub fn duracion(ms: u32) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Número con separador de miles, como se escribe en español: `12.480`. Los de cuatro cifras van
/// sin separar.
pub fn miles(n: u32) -> String {
    if n < 10_000 {
        return n.to_string();
    }
    let cifras = n.to_string();
    let mut salida = String::with_capacity(cifras.len() + 3);
    for (i, c) in cifras.chars().enumerate() {
        if i > 0 && (cifras.len() - i).is_multiple_of(3) {
            salida.push('.');
        }
        salida.push(c);
    }
    salida
}

/// `1 canción`, `12 canciones`.
pub fn canciones(n: u32) -> String {
    if n == 1 { "1 canción".into() } else { format!("{} canciones", miles(n)) }
}

/// Megabytes con un decimal y coma: `6,1 MB`.
pub fn megas(bytes: u64) -> String {
    let decimas = (bytes * 10 + 512 * 1024) / (1024 * 1024);
    format!("{},{} MB", decimas / 10, decimas % 10)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn formatos() {
        assert_eq!(duracion(0), "0:00");
        assert_eq!(duracion(222_999), "3:42");
        assert_eq!(duracion(3_753_000), "1:02:33");
        assert_eq!(miles(0), "0");
        assert_eq!(miles(9999), "9999");
        assert_eq!(miles(12_480), "12.480");
        assert_eq!(miles(1_234_567), "1.234.567");
        assert_eq!(canciones(1), "1 canción");
        assert_eq!(canciones(10_000), "10.000 canciones");
        assert_eq!(megas(0), "0,0 MB");
        assert_eq!(megas(6 * 1024 * 1024 + 104_858), "6,1 MB");
        assert_eq!(megas(75 * 1024 * 1024), "75,0 MB");
    }
}
