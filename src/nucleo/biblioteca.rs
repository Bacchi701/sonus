//! La columna de la izquierda: playlists, álbumes guardados y artistas seguidos.
//!
//! Se guarda una copia en disco para mostrarla al instante. Al abrir la ventana se pide solo la
//! primera página: si no cambió nada, no se pide el resto.

use super::json::{Escritor, Lector, Resultado, Tipo};
use super::modelo::{Ficha, Imagenes, Pagina};
use super::rutas::{self, Peticion};
use super::uri::Uri;

/// Cuánto se confía en lo ya revisado antes de volver a preguntar.
const VIGENCIA_MS: u64 = 15 * 60_000;
/// Cuánto vale más lo que se cambió aquí que lo que cuente Spotify.
const RECIENTE_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seccion {
    Listas,
    Albumes,
    Artistas,
}

impl Seccion {
    pub const TODAS: [Self; 3] = [Self::Listas, Self::Albumes, Self::Artistas];

    pub fn nombre(self) -> &'static str {
        match self {
            Self::Listas => "Listas",
            Self::Albumes => "Álbumes",
            Self::Artistas => "Artistas",
        }
    }

    pub fn archivo(self) -> &'static str {
        match self {
            Self::Listas => "listas.json",
            Self::Albumes => "albumes.json",
            Self::Artistas => "artistas.json",
        }
    }
}

#[derive(Debug, Default)]
pub struct Estante {
    pub fichas: Vec<Ficha>,
    /// Lo que va llegando mientras se vuelve a cargar todo.
    nuevas: Vec<Ficha>,
    /// Cuántas dice Spotify que hay. Puede contar listas que no muestra a otras apps.
    total: Option<u32>,
    revisado: Option<u64>,
    en_camino: bool,
    /// Se cambió algo desde aquí, y puede estar más allá de la primera página.
    vencido: bool,
    /// Lo que viene en camino se lee hasta el final aunque el comienzo sea el mismo.
    entero: bool,
    pub fallo: bool,
}

#[derive(Debug, PartialEq)]
pub enum Paso {
    Pedir(u32, Peticion),
    /// Terminó y cambió: conviene guardar la copia en disco.
    Guardar,
    Nada,
}

impl Estante {
    pub fn cargando(&self) -> bool {
        self.en_camino
    }

    pub fn a_json(&self) -> String {
        let fichas: Vec<String> = self
            .fichas
            .iter()
            .map(|f| {
                let e = Escritor::nuevo()
                    .texto("u", &f.uri.to_string())
                    .texto("n", &f.nombre)
                    .texto("d", &f.detalle)
                    .texto("f", &f.imagenes.fila)
                    .texto("g", &f.imagenes.grande)
                    .numero("t", f.total as i64);
                // Solo las playlists tienen dueño.
                if f.dueno.is_empty() { e } else { e.texto("o", &f.dueno).logico("c", f.compartida) }.fin()
            })
            .collect();
        format!("[{}]", fichas.join(","))
    }

    fn leer(datos: &[u8]) -> Resultado<Vec<Ficha>> {
        let mut l = Lector::nuevo(datos);
        let mut fichas = Vec::new();
        if l.tipo()? != Tipo::Lista {
            return Ok(fichas);
        }
        l.lista(|l| {
            let mut uri = None;
            let mut nombre = Box::default();
            let mut detalle = Box::default();
            let mut imagenes = Imagenes::default();
            let mut total = 0;
            let mut dueno = Box::default();
            let mut compartida = false;
            l.objeto(|l, clave| {
                match clave {
                    "u" => uri = Uri::leer(&l.texto()?),
                    "n" => nombre = l.texto()?.into(),
                    "d" => detalle = l.texto()?.into(),
                    "f" => imagenes.fila = l.texto()?.into(),
                    "g" => imagenes.grande = l.texto()?.into(),
                    "t" => total = l.natural()?,
                    "o" => dueno = l.texto()?.into(),
                    "c" => compartida = l.logico()?,
                    _ => l.saltar()?,
                }
                Ok(())
            })?;
            if let Some(uri) = uri {
                fichas.push(Ficha { uri, nombre, detalle, imagenes, total, dueno, compartida });
            }
            Ok(())
        })?;
        Ok(fichas)
    }
}

/// Una playlist que se cambió desde aquí hace poco. Lo que llegue en ese rato pudo salir antes del cambio, y mostrarlo
/// sería volver atrás.
#[derive(Debug)]
struct Reciente {
    lista: Uri,
    /// Cómo se llama ahora. `None` si se sacó.
    nombre: Option<Box<str>>,
    hasta: u64,
}

#[derive(Debug)]
pub struct Biblioteca {
    estantes: [Estante; 3],
    recientes: Vec<Reciente>,
    pub seccion: Seccion,
    pub desplazamiento: [i32; 3],
    pub elegida: Option<usize>,
}

impl Default for Biblioteca {
    fn default() -> Self {
        Self {
            estantes: Default::default(),
            recientes: Vec::new(),
            seccion: Seccion::Listas,
            desplazamiento: [0; 3],
            elegida: None,
        }
    }
}

fn peticion(s: Seccion, desde: u32, marcador: Option<&str>) -> Peticion {
    match s {
        Seccion::Listas => rutas::listas(desde),
        Seccion::Albumes => rutas::albumes(desde),
        Seccion::Artistas => rutas::artistas(marcador),
    }
}

impl Biblioteca {
    /// Suelta lo que solo servía para la ventana.
    pub fn soltar(&mut self) {
        let recientes = std::mem::take(&mut self.recientes);
        *self = Self { recientes, seccion: self.seccion, ..Self::default() };
    }

    pub fn estante(&self, s: Seccion) -> &Estante {
        &self.estantes[s as usize]
    }

    pub fn actual(&self) -> &Estante {
        self.estante(self.seccion)
    }

    /// Filas visibles de la sección. La primera de «Listas» es «Canciones que te gustan».
    pub fn filas(&self) -> usize {
        self.actual().fichas.len() + usize::from(self.seccion == Seccion::Listas)
    }

    /// `None` es la fila de «Canciones que te gustan».
    pub fn ficha(&self, fila: usize) -> Option<&Ficha> {
        match self.seccion {
            Seccion::Listas => self.actual().fichas.get(fila.checked_sub(1)?),
            _ => self.actual().fichas.get(fila),
        }
    }

    pub fn cargar_copia(&mut self, s: Seccion, datos: &[u8]) {
        let e = &mut self.estantes[s as usize];
        if e.fichas.is_empty() {
            e.fichas = Estante::leer(datos).unwrap_or_default();
        }
    }

    /// Primera petición para poner al día una sección, si hace falta.
    pub fn actualizar(&mut self, s: Seccion, ahora: u64, forzar: bool) -> Option<Peticion> {
        let e = &mut self.estantes[s as usize];
        let vigente = !e.vencido && e.revisado.is_some_and(|r| ahora.saturating_sub(r) < VIGENCIA_MS);
        if e.en_camino || vigente && !forzar {
            return None;
        }
        e.en_camino = true;
        e.entero = std::mem::take(&mut e.vencido);
        e.fallo = false;
        e.nuevas.clear();
        Some(peticion(s, 0, None))
    }

    /// Algo de esta sección cambió en Spotify: hay que volver a leerla entera.
    pub fn vencer(&mut self, s: Seccion) {
        self.estantes[s as usize].vencido = true;
    }

    /// Lo que viene en camino no va a llegar, y todo hay que leerlo de nuevo.
    pub fn olvidar_revision(&mut self) {
        for e in &mut self.estantes {
            e.en_camino = false;
            e.nuevas = Vec::new();
            e.vencido = true;
        }
    }

    /// Dónde está una playlist, contando desde cero.
    pub fn lista(&self, uri: Uri) -> Option<(usize, &Ficha)> {
        self.estante(Seccion::Listas).fichas.iter().enumerate().find(|(_, f)| f.uri == uri)
    }

    /// Le cambia el nombre a una playlist sin esperar a leerlas de nuevo.
    pub fn renombrar(&mut self, lista: Uri, nombre: &str, ahora: u64) {
        self.anotar_reciente(lista, Some(nombre.into()), ahora);
        let e = &mut self.estantes[Seccion::Listas as usize];
        for f in e.fichas.iter_mut().chain(&mut e.nuevas).filter(|f| f.uri == lista) {
            f.nombre = nombre.into();
        }
    }

    /// Quita una playlist de la columna y dice dónde estaba, por si hay que devolverla.
    pub fn sacar(&mut self, lista: Uri, ahora: u64) -> Option<(usize, Ficha)> {
        let lugar = self.lista(lista)?.0;
        self.anotar_reciente(lista, None, ahora);
        let e = &mut self.estantes[Seccion::Listas as usize];
        e.nuevas.retain(|f| f.uri != lista);
        e.total = e.total.map(|n| n.saturating_sub(1));
        // A lo que falta leer se le corrió la cuenta: puede saltarse una.
        e.vencido |= e.en_camino;
        Some((lugar, e.fichas.remove(lugar)))
    }

    /// Muestra una playlist recién creada, o la que no se pudo sacar.
    pub fn poner(&mut self, lugar: usize, ficha: Ficha) {
        self.recientes.retain(|r| r.lista != ficha.uri);
        let e = &self.estantes[Seccion::Listas as usize];
        // Con la ventana cerrada no hay dónde: al abrirla se leen todas.
        let cargada = e.total.is_some() || !e.fichas.is_empty();
        if cargada && self.lista(ficha.uri).is_none() {
            let e = &mut self.estantes[Seccion::Listas as usize];
            e.total = e.total.map(|n| n + 1);
            e.fichas.insert(lugar.min(e.fichas.len()), ficha);
        }
    }

    fn anotar_reciente(&mut self, lista: Uri, nombre: Option<Box<str>>, ahora: u64) {
        self.recientes.retain(|r| r.lista != lista && r.hasta > ahora);
        self.recientes.push(Reciente { lista, nombre, hasta: ahora + RECIENTE_MS });
    }

    pub fn recibir(&mut self, s: Seccion, desde: u32, mut pagina: Pagina<Ficha>, ahora: u64) -> Paso {
        for r in self.recientes.iter().filter(|r| r.hasta > ahora) {
            match &r.nombre {
                Some(nombre) => {
                    let suya = pagina.elementos.iter_mut().filter(|f| f.uri == r.lista);
                    suya.for_each(|f| f.nombre = nombre.clone());
                }
                None => pagina.elementos.retain(|f| f.uri != r.lista),
            }
        }
        let e = &mut self.estantes[s as usize];
        let primera = desde == 0;
        let conocido = e.total.unwrap_or(e.fichas.len() as u32);
        if primera && !e.entero && pagina.total == conocido && e.fichas.starts_with(&pagina.elementos) {
            e.en_camino = false;
            e.revisado = Some(ahora);
            return Paso::Nada;
        }
        if primera {
            e.nuevas.clear();
        }
        e.nuevas.extend(pagina.elementos);
        // Los artistas avanzan con marcador; el resto, con posición. Spotify puede entregar menos
        // elementos que los pedidos, así que la posición siguiente se calcula con lo recibido.
        let siguiente = desde + pagina.recibidos;
        let quedan = pagina.recibidos > 0
            && match s {
                Seccion::Artistas => pagina.siguiente.is_some(),
                _ => siguiente < pagina.total,
            };
        if quedan {
            // Mientras no había copia, se va mostrando lo que llega.
            if e.fichas.len() < e.nuevas.len() {
                e.fichas = e.nuevas.clone();
            }
            return Paso::Pedir(siguiente, peticion(s, siguiente, pagina.siguiente.as_deref()));
        }
        e.en_camino = false;
        e.revisado = Some(ahora);
        e.total = Some(pagina.total);
        e.fichas = std::mem::take(&mut e.nuevas);
        e.fichas.shrink_to_fit();
        Paso::Guardar
    }

    pub fn fallo(&mut self, s: Seccion) {
        let e = &mut self.estantes[s as usize];
        e.en_camino = false;
        e.vencido |= e.entero;
        e.fallo = true;
        e.nuevas = Vec::new();
    }

    /// Lo que calza con la búsqueda en las tres secciones: primero lo que empieza igual.
    pub fn buscar(&self, texto: &str, maximo: usize) -> Vec<Ficha> {
        let palabras: Vec<String> = simplificar(texto).split_whitespace().map(Into::into).collect();
        if palabras.is_empty() {
            return Vec::new();
        }
        let mut halladas: Vec<(u8, &Ficha)> = Vec::new();
        for ficha in self.estantes.iter().flat_map(|e| &e.fichas) {
            let nombre = simplificar(&ficha.nombre);
            let completo = format!("{nombre} {}", simplificar(&ficha.detalle));
            if palabras.iter().all(|p| empieza_palabra(&completo, p)) {
                halladas.push((u8::from(!nombre.starts_with(&palabras[0])), ficha));
            }
        }
        halladas.sort_by_key(|(orden, _)| *orden);
        halladas.into_iter().take(maximo).map(|(_, f)| f.clone()).collect()
    }
}

/// Verdadero si alguna palabra de `texto` empieza por `parte`.
fn empieza_palabra(texto: &str, parte: &str) -> bool {
    texto.split(|c: char| !c.is_alphanumeric()).any(|palabra| palabra.starts_with(parte))
}

/// Minúsculas y sin tildes, para que «cancion» encuentre «Canción».
pub fn simplificar(texto: &str) -> String {
    texto
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn ficha(n: usize, nombre: &str) -> Ficha {
        Ficha {
            uri: Uri::leer(&format!("spotify:playlist:{n:022}")).unwrap(),
            nombre: nombre.into(),
            detalle: "De Violeta, 12 canciones".into(),
            imagenes: Imagenes {
                fila: "https://i.scdn.co/image/f".into(),
                grande: "https://i.scdn.co/image/g".into(),
            },
            total: 12,
            dueno: "violeta".into(),
            compartida: n % 2 == 1,
        }
    }

    fn pagina(desde: usize, hasta: usize, total: u32) -> Pagina<Ficha> {
        Pagina::de((desde..hasta).map(|n| ficha(n, &format!("Lista {n}"))).collect(), total)
    }

    #[test]
    fn carga_todo_la_primera_vez_y_despues_solo_revisa() {
        let mut b = Biblioteca::default();
        assert!(b.actualizar(Seccion::Listas, 0, false).unwrap().ruta.ends_with("offset=0"));
        assert!(b.actualizar(Seccion::Listas, 0, true).is_none(), "ya va en camino");
        let Paso::Pedir(50, p) = b.recibir(Seccion::Listas, 0, pagina(0, 50, 70), 10) else { panic!() };
        assert!(p.ruta.ends_with("offset=50"));
        assert_eq!(b.actual().fichas.len(), 50, "se muestra lo que va llegando");
        assert_eq!(b.recibir(Seccion::Listas, 50, pagina(50, 70, 70), 20), Paso::Guardar);
        assert_eq!(b.filas(), 71);
        assert_eq!(b.ficha(0), None);
        assert_eq!(b.ficha(1).unwrap().nombre.as_ref(), "Lista 0");

        assert!(b.actualizar(Seccion::Listas, 30, false).is_none(), "recién revisada");
        assert!(b.actualizar(Seccion::Listas, 20 + VIGENCIA_MS, false).is_some());
        assert_eq!(b.recibir(Seccion::Listas, 0, pagina(0, 50, 70), 40), Paso::Nada);
        assert_eq!(b.actual().fichas.len(), 70);
        assert!(!b.actual().cargando());
    }

    #[test]
    fn un_cambio_hecho_aqui_se_busca_en_todas_las_paginas() {
        let mut b = Biblioteca::default();
        let leer = |b: &mut Biblioteca, segunda| {
            b.recibir(Seccion::Listas, 0, pagina(0, 50, 70), 0);
            b.recibir(Seccion::Listas, 50, segunda, 0)
        };
        b.actualizar(Seccion::Listas, 0, false);
        leer(&mut b, pagina(50, 70, 70));
        let mut otra = pagina(50, 70, 70);
        otra.elementos[3].total += 1;
        b.vencer(Seccion::Listas);
        assert!(b.actualizar(Seccion::Listas, 1, false).is_some(), "aunque esté recién revisada");
        // Mientras llega se hace otro cambio: esta lectura puede ser de antes.
        b.vencer(Seccion::Listas);
        assert_eq!(leer(&mut b, otra), Paso::Guardar);
        assert_eq!(b.estante(Seccion::Listas).fichas[53].total, 13);
        assert!(b.actualizar(Seccion::Listas, 2, false).is_some());
        b.fallo(Seccion::Listas);
        assert!(b.actualizar(Seccion::Listas, 3, false).is_some(), "todavía falta leerla");
        leer(&mut b, pagina(50, 70, 70));
        assert!(b.actualizar(Seccion::Listas, 4, false).is_none());
    }

    #[test]
    fn lo_que_se_cambia_aqui_se_ve_al_tiro_y_no_vuelve_atras() {
        let uri = |n| ficha(n, "").uri;
        let nombre = |b: &Biblioteca, n| {
            b.actual().fichas.iter().find(|f| f.uri == uri(n)).map(|f| f.nombre.to_string())
        };
        let mut b = Biblioteca::default();
        b.actualizar(Seccion::Listas, 0, false);
        b.recibir(Seccion::Listas, 0, pagina(0, 50, 70), 0);
        // Con una página ya leída y la otra en camino.
        b.renombrar(uri(3), "Otra", 0);
        assert_eq!(b.sacar(uri(4), 0).map(|(lugar, f)| (lugar, f.uri)), Some((4, uri(4))));
        assert!(b.sacar(uri(4), 0).is_none() && b.sacar(uri(99), 0).is_none());
        assert_eq!((nombre(&b, 3).as_deref(), b.actual().fichas.len()), (Some("Otra"), 49));
        b.renombrar(uri(60), "Del final", 0);
        b.recibir(Seccion::Listas, 50, pagina(50, 70, 70), 10);
        assert_eq!((nombre(&b, 3).as_deref(), nombre(&b, 4)), (Some("Otra"), None));
        assert_eq!((nombre(&b, 60).as_deref(), b.actual().fichas.len()), (Some("Del final"), 69));

        // Una lectura que salió antes del cambio, o un Spotify que todavía no se entera.
        b.actualizar(Seccion::Listas, 20, true);
        assert!(matches!(b.recibir(Seccion::Listas, 0, pagina(0, 50, 70), 20), Paso::Pedir(50, _)));
        b.recibir(Seccion::Listas, 50, pagina(50, 70, 70), 20);
        assert_eq!((nombre(&b, 3).as_deref(), nombre(&b, 4)), (Some("Otra"), None));
        // Pasado un rato manda Spotify: pudo cambiar desde otro equipo.
        let tarde = 20 + RECIENTE_MS;
        b.actualizar(Seccion::Listas, tarde, true);
        b.recibir(Seccion::Listas, 0, pagina(0, 50, 70), tarde);
        b.recibir(Seccion::Listas, 50, pagina(50, 70, 70), tarde);
        assert_eq!((nombre(&b, 3).as_deref(), nombre(&b, 4).as_deref()), (Some("Lista 3"), Some("Lista 4")));
    }

    #[test]
    fn la_que_no_se_pudo_borrar_vuelve_a_su_lugar() {
        let mut b = Biblioteca::default();
        b.actualizar(Seccion::Listas, 0, false);
        b.recibir(Seccion::Listas, 0, pagina(0, 5, 5), 0);
        let antes = b.actual().fichas.clone();
        let (lugar, sacada) = b.sacar(antes[2].uri, 0).unwrap();
        // Spotify ya dice que son cuatro: no hay que leerlo todo de nuevo.
        b.actualizar(Seccion::Listas, 0, true);
        let mut cuatro = pagina(0, 5, 4);
        cuatro.elementos.remove(2);
        assert_eq!(b.recibir(Seccion::Listas, 0, cuatro, 1), Paso::Nada);
        b.poner(lugar, sacada.clone());
        b.poner(lugar, sacada);
        assert_eq!(b.actual().fichas, antes);
        b.actualizar(Seccion::Listas, 0, true);
        assert_eq!(b.recibir(Seccion::Listas, 0, pagina(0, 5, 5), 2), Paso::Nada, "nada la esconde");
    }

    #[test]
    fn si_cambio_algo_se_vuelve_a_cargar_sin_vaciar_la_pantalla() {
        let mut b = Biblioteca::default();
        b.actualizar(Seccion::Albumes, 0, false);
        b.recibir(Seccion::Albumes, 0, pagina(0, 20, 20), 0);
        b.actualizar(Seccion::Albumes, 0, true);
        // Agregó uno: ahora son 21 y el primero es otro.
        assert!(matches!(b.recibir(Seccion::Albumes, 0, pagina(100, 120, 21), 1), Paso::Pedir(20, _)));
        assert_eq!(b.estante(Seccion::Albumes).fichas.len(), 20);
        assert_eq!(b.recibir(Seccion::Albumes, 20, pagina(0, 1, 21), 2), Paso::Guardar);
        assert_eq!(b.estante(Seccion::Albumes).fichas.len(), 21);
    }

    #[test]
    fn las_listas_que_spotify_esconde_no_desordenan_las_paginas() {
        // De 50 pedidas, 5 llegan vacías: la segunda página empieza en la 50, no en la 45.
        let con_huecos = |desde, hasta| Pagina { recibidos: 50, ..pagina(desde, hasta, 60) };
        let mut b = Biblioteca::default();
        b.actualizar(Seccion::Listas, 0, false);
        assert!(matches!(b.recibir(Seccion::Listas, 0, con_huecos(0, 45), 0), Paso::Pedir(50, _)));
        assert_eq!(b.recibir(Seccion::Listas, 50, pagina(50, 60, 60), 0), Paso::Guardar);
        assert_eq!(b.actual().fichas.len(), 55);
        // Si nada cambió, alcanza con mirar la primera página.
        b.actualizar(Seccion::Listas, 0, true);
        assert_eq!(b.recibir(Seccion::Listas, 0, con_huecos(0, 45), 1), Paso::Nada);
        // Una página entera de listas escondidas no corta la carga.
        b.actualizar(Seccion::Listas, 0, true);
        let vacia = Pagina { recibidos: 50, ..pagina(0, 0, 90) };
        assert!(matches!(b.recibir(Seccion::Listas, 0, vacia, 2), Paso::Pedir(50, _)));
    }

    #[test]
    fn los_artistas_avanzan_con_marcador() {
        let mut b = Biblioteca::default();
        b.actualizar(Seccion::Artistas, 0, false);
        let mut p = pagina(0, 50, 60);
        p.siguiente = Some("abc".into());
        let Paso::Pedir(50, sig) = b.recibir(Seccion::Artistas, 0, p, 0) else { panic!() };
        assert!(sig.ruta.ends_with("&after=abc"));
        assert_eq!(b.recibir(Seccion::Artistas, 50, pagina(50, 60, 60), 0), Paso::Guardar);
    }

    #[test]
    fn una_pagina_vacia_no_deja_pidiendo_sin_fin() {
        let mut b = Biblioteca::default();
        b.actualizar(Seccion::Listas, 0, false);
        assert_eq!(b.recibir(Seccion::Listas, 0, pagina(0, 0, 500), 0), Paso::Guardar);
        b.actualizar(Seccion::Listas, 0, true);
        b.fallo(Seccion::Listas);
        assert!(b.actual().fallo && !b.actual().cargando());
    }

    #[test]
    fn la_copia_en_disco_va_y_vuelve() {
        let mut b = Biblioteca::default();
        b.actualizar(Seccion::Listas, 0, false);
        b.recibir(Seccion::Listas, 0, pagina(0, 5, 5), 0);
        let texto = b.actual().a_json();
        let mut otra = Biblioteca::default();
        otra.cargar_copia(Seccion::Listas, texto.as_bytes());
        assert_eq!(otra.actual().fichas, b.actual().fichas);
        otra.cargar_copia(Seccion::Albumes, b"{roto");
        assert!(otra.estante(Seccion::Albumes).fichas.is_empty());
    }

    #[test]
    fn busca_sin_tildes_y_por_comienzo_de_palabra() {
        let mut b = Biblioteca::default();
        b.actualizar(Seccion::Listas, 0, false);
        let fichas =
            vec![ficha(1, "Para la mañana"), ficha(2, "Canción de autor"), ficha(3, "Mañanas de campo")];
        b.recibir(Seccion::Listas, 0, Pagina::de(fichas, 3), 0);
        let nombres = |t: &str| b.buscar(t, 5).iter().map(|f| f.nombre.to_string()).collect::<Vec<_>>();
        assert_eq!(nombres("manana"), ["Mañanas de campo", "Para la mañana"]);
        assert_eq!(nombres("cancion AUT"), ["Canción de autor"]);
        assert!(nombres("anana").is_empty(), "no calza a mitad de palabra");
        assert!(nombres("  ").is_empty());
    }
}
