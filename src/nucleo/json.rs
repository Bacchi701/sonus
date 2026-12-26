//! Lector de JSON por recorrido, sin construir un árbol en memoria.
//!
//! Las respuestas de Spotify traen decenas de campos que la app no usa. Leerlas así evita reservar
//! memoria para lo que se descarta: solo se copia el texto que alguien pide.
//!
//! El lector tolera tipos inesperados (un `null` donde se esperaba texto da texto vacío), porque la
//! Web API marca muchos campos como opcionales, pero nunca acepta JSON mal formado.

use std::borrow::Cow;

/// Anidación máxima permitida. Spotify no pasa de una docena de niveles.
const PROFUNDIDAD_MAXIMA: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorJson {
    FinInesperado,
    CaracterInesperado(usize),
    TextoInvalido(usize),
    NumeroInvalido(usize),
    DemasiadoProfundo,
    SobranDatos(usize),
}

impl std::fmt::Display for ErrorJson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FinInesperado => write!(f, "la respuesta llegó cortada"),
            Self::CaracterInesperado(p) => write!(f, "carácter inesperado en la posición {p}"),
            Self::TextoInvalido(p) => write!(f, "texto inválido en la posición {p}"),
            Self::NumeroInvalido(p) => write!(f, "número inválido en la posición {p}"),
            Self::DemasiadoProfundo => write!(f, "demasiados niveles anidados"),
            Self::SobranDatos(p) => write!(f, "sobran datos desde la posición {p}"),
        }
    }
}

impl std::error::Error for ErrorJson {}

pub type Resultado<T> = Result<T, ErrorJson>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    Objeto,
    Lista,
    Texto,
    Numero,
    Logico,
    Nulo,
}

pub struct Lector<'a> {
    datos: &'a [u8],
    pos: usize,
    profundidad: usize,
}

impl<'a> Lector<'a> {
    pub fn nuevo(datos: &'a [u8]) -> Self {
        // Algunos servidores anteponen la marca de orden de bytes de UTF-8.
        let datos = datos.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(datos);
        Self { datos, pos: 0, profundidad: 0 }
    }

    fn espacios(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.datos.get(self.pos) {
            self.pos += 1;
        }
    }

    fn mirar(&mut self) -> Resultado<u8> {
        self.espacios();
        self.datos.get(self.pos).copied().ok_or(ErrorJson::FinInesperado)
    }

    fn exigir(&mut self, esperado: u8) -> Resultado<()> {
        if self.mirar()? == esperado {
            self.pos += 1;
            Ok(())
        } else {
            Err(ErrorJson::CaracterInesperado(self.pos))
        }
    }

    /// Dice qué viene, sin consumirlo.
    pub fn tipo(&mut self) -> Resultado<Tipo> {
        match self.mirar()? {
            b'{' => Ok(Tipo::Objeto),
            b'[' => Ok(Tipo::Lista),
            b'"' => Ok(Tipo::Texto),
            b'-' | b'0'..=b'9' => Ok(Tipo::Numero),
            b't' | b'f' => Ok(Tipo::Logico),
            b'n' => Ok(Tipo::Nulo),
            _ => Err(ErrorJson::CaracterInesperado(self.pos)),
        }
    }

    /// Comprueba que después del valor no quede nada más.
    pub fn terminar(mut self) -> Resultado<()> {
        self.espacios();
        if self.pos == self.datos.len() { Ok(()) } else { Err(ErrorJson::SobranDatos(self.pos)) }
    }

    fn entrar(&mut self) -> Resultado<()> {
        if self.profundidad >= PROFUNDIDAD_MAXIMA {
            return Err(ErrorJson::DemasiadoProfundo);
        }
        self.profundidad += 1;
        Ok(())
    }

    /// Recorre un objeto. La función recibe cada clave y **debe** consumir su valor, aunque sea con
    /// [`Lector::saltar`]. Si lo que viene no es un objeto, lo salta y no llama a la función.
    pub fn objeto<F>(&mut self, mut cada: F) -> Resultado<()>
    where
        F: FnMut(&mut Self, &str) -> Resultado<()>,
    {
        if self.tipo()? != Tipo::Objeto {
            return self.saltar();
        }
        self.entrar()?;
        self.pos += 1;
        if self.mirar()? == b'}' {
            self.pos += 1;
            self.profundidad -= 1;
            return Ok(());
        }
        loop {
            if self.mirar()? != b'"' {
                return Err(ErrorJson::CaracterInesperado(self.pos));
            }
            let clave = self.cadena()?;
            self.exigir(b':')?;
            cada(self, &clave)?;
            match self.mirar()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    self.profundidad -= 1;
                    return Ok(());
                }
                _ => return Err(ErrorJson::CaracterInesperado(self.pos)),
            }
        }
    }

    /// Recorre una lista. La función debe consumir exactamente un valor en cada llamada. Si lo que
    /// viene no es una lista, lo salta y no llama a la función.
    pub fn lista<F>(&mut self, mut cada: F) -> Resultado<()>
    where
        F: FnMut(&mut Self) -> Resultado<()>,
    {
        if self.tipo()? != Tipo::Lista {
            return self.saltar();
        }
        self.entrar()?;
        self.pos += 1;
        if self.mirar()? == b']' {
            self.pos += 1;
            self.profundidad -= 1;
            return Ok(());
        }
        loop {
            cada(self)?;
            match self.mirar()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    self.profundidad -= 1;
                    return Ok(());
                }
                _ => return Err(ErrorJson::CaracterInesperado(self.pos)),
            }
        }
    }

    /// Texto, o vacío si el valor es de otro tipo.
    pub fn texto(&mut self) -> Resultado<Cow<'a, str>> {
        if self.tipo()? == Tipo::Texto {
            self.cadena()
        } else {
            self.saltar()?;
            Ok(Cow::Borrowed(""))
        }
    }

    /// Número con decimales, o `None` si el valor es de otro tipo.
    pub fn numero(&mut self) -> Resultado<Option<f64>> {
        if self.tipo()? != Tipo::Numero {
            self.saltar()?;
            return Ok(None);
        }
        let inicio = self.pos;
        self.saltar_numero()?;
        std::str::from_utf8(&self.datos[inicio..self.pos])
            .ok()
            .and_then(|t| t.parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or(ErrorJson::NumeroInvalido(inicio))
    }

    /// Número redondeado hacia abajo y limitado a `u32`. Vale 0 si el valor es de otro tipo.
    pub fn natural(&mut self) -> Resultado<u32> {
        Ok(self.numero()?.map_or(0, |n| n as u32))
    }

    /// Verdadero solo si el valor es `true`.
    pub fn logico(&mut self) -> Resultado<bool> {
        if self.tipo()? != Tipo::Logico {
            self.saltar()?;
            return Ok(false);
        }
        let verdadero = self.datos[self.pos] == b't';
        self.palabra(if verdadero { b"true" } else { b"false" })?;
        Ok(verdadero)
    }

    /// Descarta el valor que viene, comprobando que esté bien formado.
    pub fn saltar(&mut self) -> Resultado<()> {
        match self.tipo()? {
            Tipo::Objeto => self.objeto(|l, _| l.saltar()),
            Tipo::Lista => self.lista(|l| l.saltar()),
            Tipo::Texto => self.cadena().map(|_| ()),
            Tipo::Numero => self.saltar_numero(),
            Tipo::Logico => {
                let palabra: &[u8] = if self.datos[self.pos] == b't' { b"true" } else { b"false" };
                self.palabra(palabra)
            }
            Tipo::Nulo => self.palabra(b"null"),
        }
    }

    fn palabra(&mut self, esperada: &[u8]) -> Resultado<()> {
        if self.datos[self.pos..].starts_with(esperada) {
            self.pos += esperada.len();
            Ok(())
        } else {
            Err(ErrorJson::CaracterInesperado(self.pos))
        }
    }

    fn cifras(&mut self) -> usize {
        let inicio = self.pos;
        while matches!(self.datos.get(self.pos), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        self.pos - inicio
    }

    fn saltar_numero(&mut self) -> Resultado<()> {
        let inicio = self.pos;
        let malo = ErrorJson::NumeroInvalido(inicio);
        if self.datos.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        let empieza_en_cero = self.datos.get(self.pos) == Some(&b'0');
        match self.cifras() {
            0 => return Err(malo),
            1 => {}
            _ if empieza_en_cero => return Err(malo),
            _ => {}
        }
        if self.datos.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            if self.cifras() == 0 {
                return Err(malo);
            }
        }
        if matches!(self.datos.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.datos.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if self.cifras() == 0 {
                return Err(malo);
            }
        }
        Ok(())
    }

    /// Lee una cadena estando sobre la comilla inicial. No copia si no trae escapes.
    fn cadena(&mut self) -> Resultado<Cow<'a, str>> {
        self.pos += 1;
        let inicio = self.pos;
        loop {
            match self.datos.get(self.pos) {
                None => return Err(ErrorJson::FinInesperado),
                Some(b'"') => {
                    let trozo = &self.datos[inicio..self.pos];
                    self.pos += 1;
                    return std::str::from_utf8(trozo)
                        .map(Cow::Borrowed)
                        .map_err(|e| ErrorJson::TextoInvalido(inicio + e.valid_up_to()));
                }
                Some(b'\\') => return self.cadena_con_escapes(inicio).map(Cow::Owned),
                Some(0..=0x1F) => return Err(ErrorJson::TextoInvalido(self.pos)),
                Some(_) => self.pos += 1,
            }
        }
    }

    fn cadena_con_escapes(&mut self, inicio: usize) -> Resultado<String> {
        let mut salida = String::new();
        let mut desde = inicio;
        loop {
            let byte = *self.datos.get(self.pos).ok_or(ErrorJson::FinInesperado)?;
            match byte {
                b'"' | b'\\' => {
                    let trozo = std::str::from_utf8(&self.datos[desde..self.pos])
                        .map_err(|e| ErrorJson::TextoInvalido(desde + e.valid_up_to()))?;
                    salida.push_str(trozo);
                    self.pos += 1;
                    if byte == b'"' {
                        return Ok(salida);
                    }
                    salida.push(self.escape()?);
                    desde = self.pos;
                }
                0..=0x1F => return Err(ErrorJson::TextoInvalido(self.pos)),
                _ => self.pos += 1,
            }
        }
    }

    fn escape(&mut self) -> Resultado<char> {
        let letra = *self.datos.get(self.pos).ok_or(ErrorJson::FinInesperado)?;
        self.pos += 1;
        Ok(match letra {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{C}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => return self.escape_unicode(),
            _ => return Err(ErrorJson::TextoInvalido(self.pos - 1)),
        })
    }

    fn cuatro_hex(&mut self) -> Resultado<u32> {
        let trozo = self.datos.get(self.pos..self.pos + 4).ok_or(ErrorJson::FinInesperado)?;
        let mut valor = 0;
        for &b in trozo {
            let cifra = (b as char).to_digit(16).ok_or(ErrorJson::TextoInvalido(self.pos))?;
            valor = valor * 16 + cifra;
        }
        self.pos += 4;
        Ok(valor)
    }

    /// Los caracteres fuera del plano básico llegan como dos mitades. Una mitad suelta se reemplaza
    /// por el signo de carácter desconocido en vez de tirar la respuesta entera.
    fn escape_unicode(&mut self) -> Resultado<char> {
        let alta = self.cuatro_hex()?;
        if (0xD800..0xDC00).contains(&alta) && self.datos[self.pos..].starts_with(b"\\u") {
            let vuelta = self.pos;
            self.pos += 2;
            let baja = self.cuatro_hex()?;
            if (0xDC00..0xE000).contains(&baja) {
                let codigo = 0x10000 + ((alta - 0xD800) << 10) + (baja - 0xDC00);
                return Ok(char::from_u32(codigo).unwrap_or('\u{FFFD}'));
            }
            self.pos = vuelta;
        }
        Ok(char::from_u32(alta).unwrap_or('\u{FFFD}'))
    }
}

/// Escribe `texto` como cadena JSON, con comillas incluidas.
pub fn escribir_texto(salida: &mut String, texto: &str) {
    salida.push('"');
    for c in texto.chars() {
        match c {
            '"' => salida.push_str("\\\""),
            '\\' => salida.push_str("\\\\"),
            '\n' => salida.push_str("\\n"),
            '\r' => salida.push_str("\\r"),
            '\t' => salida.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(salida, "\\u{:04x}", c as u32);
            }
            c => salida.push(c),
        }
    }
    salida.push('"');
}

/// Arma un objeto JSON pequeño campo a campo.
pub struct Escritor {
    salida: String,
}

impl Default for Escritor {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl Escritor {
    pub fn nuevo() -> Self {
        Self { salida: String::from("{") }
    }

    fn clave(&mut self, clave: &str) {
        if self.salida.len() > 1 {
            self.salida.push(',');
        }
        escribir_texto(&mut self.salida, clave);
        self.salida.push(':');
    }

    pub fn texto(mut self, clave: &str, valor: &str) -> Self {
        self.clave(clave);
        escribir_texto(&mut self.salida, valor);
        self
    }

    pub fn numero(mut self, clave: &str, valor: i64) -> Self {
        use std::fmt::Write;
        self.clave(clave);
        let _ = write!(self.salida, "{valor}");
        self
    }

    pub fn logico(mut self, clave: &str, valor: bool) -> Self {
        self.clave(clave);
        self.salida.push_str(if valor { "true" } else { "false" });
        self
    }

    /// Inserta un valor que ya es JSON.
    pub fn crudo(mut self, clave: &str, valor: &str) -> Self {
        self.clave(clave);
        self.salida.push_str(valor);
        self
    }

    pub fn textos<'t>(mut self, clave: &str, valores: impl IntoIterator<Item = &'t str>) -> Self {
        self.clave(clave);
        self.salida.push('[');
        for (i, valor) in valores.into_iter().enumerate() {
            if i > 0 {
                self.salida.push(',');
            }
            escribir_texto(&mut self.salida, valor);
        }
        self.salida.push(']');
        self
    }

    pub fn fin(mut self) -> String {
        self.salida.push('}');
        self.salida
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::Value;

    /// Reconstruye el árbol completo para compararlo con `serde_json`.
    fn arbol(l: &mut Lector) -> Resultado<Value> {
        Ok(match l.tipo()? {
            Tipo::Objeto => {
                let mut mapa = serde_json::Map::new();
                l.objeto(|l, clave| {
                    let clave = clave.to_owned();
                    let valor = arbol(l)?;
                    mapa.insert(clave, valor);
                    Ok(())
                })?;
                Value::Object(mapa)
            }
            Tipo::Lista => {
                let mut lista = Vec::new();
                l.lista(|l| {
                    lista.push(arbol(l)?);
                    Ok(())
                })?;
                Value::Array(lista)
            }
            Tipo::Texto => Value::String(l.texto()?.into_owned()),
            Tipo::Numero => serde_json::json!(l.numero()?),
            Tipo::Logico => Value::Bool(l.logico()?),
            Tipo::Nulo => {
                l.saltar()?;
                Value::Null
            }
        })
    }

    fn leer(datos: &[u8]) -> Resultado<Value> {
        let mut l = Lector::nuevo(datos);
        let valor = arbol(&mut l)?;
        l.terminar()?;
        Ok(valor)
    }

    /// `serde_json` distingue enteros de decimales; aquí todo número es `f64`.
    fn sin_enteros(v: Value) -> Value {
        match v {
            Value::Number(n) => serde_json::json!(n.as_f64()),
            Value::Array(l) => Value::Array(l.into_iter().map(sin_enteros).collect()),
            Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, sin_enteros(v))).collect()),
            otro => otro,
        }
    }

    const EJEMPLO: &str = r#" {"items":[{"name":"Canci\u00f3n \"x\"","duration_ms":212000,"ok":true,"n":null,
        "emoji":"\ud83c\udfb5 música","v":-1.5e3,"vacio":{},"lista":[],"sub":[[1,2],[3]]}],"next":null,"total":4} "#;

    #[test]
    fn lee_lo_mismo_que_serde() {
        for texto in [EJEMPLO, "[]", "{}", "0", "-0.5", "1e2", "\"a\\/b\"", "[1,[2,[3]]]", "true", " null "] {
            let esperado = sin_enteros(serde_json::from_str(texto).unwrap());
            assert_eq!(leer(texto.as_bytes()).unwrap(), esperado, "{texto}");
        }
    }

    #[test]
    fn rechaza_lo_que_serde_rechaza() {
        for texto in [
            "",
            "{",
            "[1,]",
            "{\"a\"}",
            "{\"a\":}",
            "{,}",
            "01",
            "-",
            "1.",
            "1e",
            "tru",
            "\"a",
            "\"\\x\"",
            "\"\\u12\"",
            "[1 2]",
            "{} {}",
            "nul",
            "\"\n\"",
            "{a:1}",
        ] {
            assert!(serde_json::from_str::<Value>(texto).is_err(), "serde acepta {texto:?}");
            assert!(leer(texto.as_bytes()).is_err(), "se aceptó {texto:?}");
        }
    }

    /// Altera el ejemplo de miles de maneras: nunca debe romperse, y si serde lo acepta, aquí tiene
    /// que salir igual.
    #[test]
    fn aguanta_datos_alterados() {
        let base = EJEMPLO.as_bytes();
        let mut semilla = 0x9E37_79B9_7F4A_7C15_u64;
        let mut azar = move || {
            semilla ^= semilla << 13;
            semilla ^= semilla >> 7;
            semilla ^= semilla << 17;
            semilla as usize
        };
        let relleno = b"{}[]\",:\\u0e-+.tfn \xC3\xFF\x00";
        for _ in 0..60_000 {
            let mut datos = base.to_vec();
            for _ in 0..1 + azar() % 4 {
                let i = azar() % datos.len();
                match azar() % 3 {
                    0 => datos[i] = relleno[azar() % relleno.len()],
                    1 => datos.truncate(i.max(1)),
                    _ => {
                        datos.remove(i);
                        if datos.is_empty() {
                            datos.push(b' ');
                        }
                    }
                }
            }
            let nuestro = leer(&datos);
            match serde_json::from_slice::<Value>(&datos) {
                Ok(v) => {
                    assert_eq!(nuestro.unwrap(), sin_enteros(v), "{:?}", String::from_utf8_lossy(&datos))
                }
                Err(_) => {
                    // La única diferencia permitida: una mitad suelta de carácter se reemplaza.
                    if nuestro.is_ok() {
                        assert!(
                            datos.windows(2).any(|p| p == b"\\u"),
                            "{:?}",
                            String::from_utf8_lossy(&datos)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn corta_la_anidacion_excesiva() {
        let texto = "[".repeat(100_000);
        assert_eq!(leer(texto.as_bytes()), Err(ErrorJson::DemasiadoProfundo));
    }

    #[test]
    fn los_tipos_cambiados_no_rompen() {
        let mut l = Lector::nuevo(br#"{"nombre":null,"ms":"x","ok":3,"lista":{"a":1},"obj":[1]}"#);
        l.objeto(|l, clave| {
            match clave {
                "nombre" => assert_eq!(l.texto()?, ""),
                "ms" => assert_eq!(l.natural()?, 0),
                "ok" => assert!(!l.logico()?),
                "lista" => l.lista(|_| panic!("no es una lista"))?,
                "obj" => l.objeto(|_, _| panic!("no es un objeto"))?,
                _ => unreachable!(),
            }
            Ok(())
        })
        .unwrap();
        l.terminar().unwrap();
    }

    #[test]
    fn no_copia_texto_sin_escapes() {
        let mut l = Lector::nuevo("\"añañuca\"".as_bytes());
        assert!(matches!(l.texto().unwrap(), Cow::Borrowed("añañuca")));
    }

    #[test]
    fn lo_escrito_se_vuelve_a_leer() {
        let raro = "comillas \" barra \\ salto \n tab \t nulo \u{1} emoji 🎵";
        let texto = Escritor::nuevo()
            .texto("t", raro)
            .numero("n", -7)
            .logico("s", true)
            .crudo("c", "[1]")
            .textos("u", ["a", "b\""])
            .fin();
        let v: Value = serde_json::from_str(&texto).unwrap();
        assert_eq!(v["t"], raro);
        assert_eq!(v["n"], -7);
        assert_eq!(v["s"], true);
        assert_eq!(v["c"][0], 1);
        assert_eq!(v["u"][1], "b\"");
    }
}
