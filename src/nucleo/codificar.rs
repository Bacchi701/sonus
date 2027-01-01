//! Codificaciones de texto que piden las URL, PKCE y WebSocket.

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const BASE64_URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn base64_con(datos: &[u8], alfabeto: &[u8; 64], relleno: bool) -> String {
    let mut salida = String::with_capacity(datos.len().div_ceil(3) * 4);
    for grupo in datos.chunks(3) {
        let n = (grupo[0] as u32) << 16
            | (*grupo.get(1).unwrap_or(&0) as u32) << 8
            | *grupo.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= grupo.len() {
                salida.push(alfabeto[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else if relleno {
                salida.push('=');
            }
        }
    }
    salida
}

pub fn base64(datos: &[u8]) -> String {
    base64_con(datos, BASE64, true)
}

/// Deshace [`base64`], con su relleno. `None` si no está bien formado.
pub fn de_base64(texto: &str) -> Option<Vec<u8>> {
    let limpio = texto.trim_end_matches('=');
    if !texto.len().is_multiple_of(4) || texto.len() - limpio.len() > 2 {
        return None;
    }
    let mut salida = Vec::with_capacity(limpio.len() / 4 * 3 + 2);
    for grupo in limpio.as_bytes().chunks(4) {
        let mut n = 0;
        for b in grupo {
            n = n << 6 | BASE64.iter().position(|a| a == b)? as u32;
        }
        n <<= 6 * (4 - grupo.len());
        salida.extend(&n.to_be_bytes()[1..grupo.len()]);
    }
    Some(salida)
}

/// Variante para URL, sin relleno, la que pide PKCE.
pub fn base64_url(datos: &[u8]) -> String {
    base64_con(datos, BASE64_URL, false)
}

/// Codifica un valor para ponerlo en una URL o en un formulario.
pub fn porcentaje(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len() + 8);
    for b in texto.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => salida.push(b as char),
            _ => {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                salida.push('%');
                salida.push(HEX[(b >> 4) as usize] as char);
                salida.push(HEX[(b & 15) as usize] as char);
            }
        }
    }
    salida
}

/// Deshace [`porcentaje`]. Devuelve `None` si está mal formado o no es UTF-8.
pub fn quitar_porcentaje(texto: &str) -> Option<String> {
    let mut bytes = texto.bytes();
    let mut salida = Vec::with_capacity(texto.len());
    while let Some(b) = bytes.next() {
        salida.push(match b {
            b'%' => {
                let alto = (bytes.next()? as char).to_digit(16)?;
                let bajo = (bytes.next()? as char).to_digit(16)?;
                (alto * 16 + bajo) as u8
            }
            b'+' => b' ',
            _ => b,
        });
    }
    String::from_utf8(salida).ok()
}

/// Arma `clave=valor&clave=valor` codificando los valores.
pub fn formulario(campos: &[(&str, &str)]) -> String {
    let mut salida = String::new();
    for (clave, valor) in campos {
        if !salida.is_empty() {
            salida.push('&');
        }
        salida.push_str(clave);
        salida.push('=');
        salida.push_str(&porcentaje(valor));
    }
    salida
}

/// Busca un parámetro dentro de una consulta `a=1&b=2`.
pub fn parametro(consulta: &str, nombre: &str) -> Option<String> {
    consulta.split('&').find_map(|par| {
        let (clave, valor) = par.split_once('=')?;
        (clave == nombre).then(|| quitar_porcentaje(valor)).flatten()
    })
}

/// Junta argumentos en una línea de órdenes de Windows. Sigue las reglas de `CommandLineToArgvW`, así
/// un nombre con espacios o comillas llega entero y no se convierte en otra opción.
pub fn linea_de_ordenes<'a>(argumentos: impl IntoIterator<Item = &'a str>) -> String {
    let mut salida = String::new();
    for a in argumentos {
        if !salida.is_empty() {
            salida.push(' ');
        }
        if !a.is_empty() && !a.contains([' ', '\t', '\n', '"']) {
            salida.push_str(a);
            continue;
        }
        salida.push('"');
        let mut barras = 0;
        for c in a.chars() {
            match c {
                '\\' => barras += 1,
                '"' => {
                    // Las barras que preceden a una comilla se duplican, y la comilla se escapa.
                    salida.extend(std::iter::repeat_n('\\', barras + 1));
                    barras = 0;
                }
                _ => barras = 0,
            }
            salida.push(c);
        }
        salida.extend(std::iter::repeat_n('\\', barras));
        salida.push('"');
    }
    salida
}

/// SHA-1, solo para el apretón de manos de WebSocket, que lo exige. No se usa para seguridad.
pub fn sha1(datos: &[u8]) -> [u8; 20] {
    let mut h = [0x67452301_u32, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut mensaje = datos.to_vec();
    mensaje.push(0x80);
    while mensaje.len() % 64 != 56 {
        mensaje.push(0);
    }
    mensaje.extend_from_slice(&((datos.len() as u64) * 8).to_be_bytes());

    for bloque in mensaje.as_chunks::<64>().0 {
        let mut w = [0_u32; 80];
        for (i, palabra) in bloque.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([palabra[0], palabra[1], palabra[2], palabra[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &palabra) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5A827999),
                20..40 => (b ^ c ^ d, 0x6ED9EBA1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(palabra);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (acumulado, valor) in h.iter_mut().zip([a, b, c, d, e]) {
            *acumulado = acumulado.wrapping_add(valor);
        }
    }
    let mut salida = [0; 20];
    for (trozo, valor) in salida.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        trozo.copy_from_slice(&valor.to_be_bytes());
    }
    salida
}

/// Huella FNV-1a de 64 bits, para nombrar archivos de caché y comparar textos.
pub fn huella(datos: &[u8]) -> u64 {
    datos.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01B3))
}

/// Desordena un número. Alcanza para elegir una canción al azar.
pub fn mezclar_bits(n: u64) -> u64 {
    let n = (n ^ (n >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let n = (n ^ (n >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    n ^ (n >> 31)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn cita_los_argumentos_como_windows_los_lee() {
        assert_eq!(linea_de_ordenes(["a.exe", "-n", "Sonus"]), "a.exe -n Sonus");
        assert_eq!(linea_de_ordenes([r"C:\Mis cosas\a.exe", ""]), r#""C:\Mis cosas\a.exe" """#);
        assert_eq!(linea_de_ordenes([r"C:\Mis cosas\"]), r#""C:\Mis cosas\\""#);
        assert_eq!(linea_de_ordenes([r#"di "hola""#]), r#""di \"hola\"""#);
        assert_eq!(linea_de_ordenes([r#"a\" -x"#]), r#""a\\\" -x""#);
    }

    fn hex(datos: &[u8]) -> String {
        datos.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn base64_segun_rfc_4648() {
        for (texto, esperado) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(texto.as_bytes()), esperado);
            assert_eq!(de_base64(esperado).unwrap(), texto.as_bytes());
        }
        let todos: Vec<u8> = (0..=255).collect();
        assert_eq!(de_base64(&base64(&todos)).unwrap(), todos);
        for mala in ["Zg", "Zg=", "Z===", "====", "Zm9v\n", "Zm-v", "Zg==Zg=="] {
            assert_eq!(de_base64(mala), None, "{mala:?}");
        }
        assert_eq!(base64_url(&[0xFB, 0xFF, 0xFE]), "-__-");
        assert_eq!(base64_url(b"f"), "Zg");
    }

    #[test]
    fn sha1_segun_fips_180() {
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(&sha1(&[b'a'; 1_000_000])), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }

    #[test]
    fn porcentaje_ida_y_vuelta() {
        let texto = "Violeta Parra & «Gracias» 100% +ñ/🎵";
        assert_eq!(quitar_porcentaje(&porcentaje(texto)).as_deref(), Some(texto));
        assert_eq!(porcentaje("spotify:track:1"), "spotify%3Atrack%3A1");
        assert_eq!(quitar_porcentaje("a+b%20c").as_deref(), Some("a b c"));
        assert_eq!(quitar_porcentaje("%4"), None);
        assert_eq!(quitar_porcentaje("%zz"), None);
        assert_eq!(quitar_porcentaje("%ff"), None);
    }

    #[test]
    fn parametros_y_formularios() {
        assert_eq!(formulario(&[("a", "1 2"), ("b", "x&y")]), "a=1%202&b=x%26y");
        assert_eq!(parametro("code=AQ%2Fz&state=s1", "code").as_deref(), Some("AQ/z"));
        assert_eq!(parametro("code=AQ&state=s1", "state").as_deref(), Some("s1"));
        assert_eq!(parametro("xcode=1", "code"), None);
    }
}
