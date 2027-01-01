//! Canciones para agregar al final de una playlist.
//!
//! Spotify no le entrega sus recomendaciones a las apps personales. Mientras la playlist no termina se ofrecen otras
//! canciones de sus mismos artistas, y cuando Spotify sigue solo, las que él eligió.

use super::api::FallaApi;
use super::codificar::mezclar_bits;
use super::listas::ListaPistas;
use super::modelo::{Pagina, Pista};
use super::rutas::POR_PAGINA_CATALOGO;
use super::uri::{Clase, Id, Uri};

/// Las que se muestran a la vez.
pub const A_LA_VISTA: usize = 5;
/// Artistas por los que se pregunta de una vez.
const POR_TANDA: usize = 3;
/// Cuántas veces se insiste sin que nadie toque nada, si lo que llega ya está en la playlist.
const TANDAS: u8 = 3;
/// Hasta dónde se recorren las canciones de un mismo artista.
const TOPE_POR_ARTISTA: u32 = 50;
const EN_MEMORIA: usize = 40;

/// Por qué artista preguntar, y desde qué canción suya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consulta {
    pub artista: Id,
    pub nombre: String,
    pub desde: u32,
}

#[derive(Debug)]
struct Consultado {
    artista: Id,
    /// Desde dónde seguir. `None` si no le quedan.
    sigue: Option<u32>,
}

#[derive(Debug, Default)]
pub struct Sugeridas {
    /// Primero las que faltan por ver y después las que ya pasaron.
    pistas: Vec<Pista>,
    nuevas: usize,
    /// Las eligió Spotify para seguir cuando termina la playlist.
    pub de_spotify: bool,
    en_camino: usize,
    /// Lo que llegó de cada artista. Se muestra junto, para que las filas no salten.
    llegadas: Vec<Vec<Pista>>,
    consultados: Vec<Consultado>,
    tandas: u8,
    /// Ya no queda a quién preguntarle.
    agotada: bool,
    pub falla: Option<FallaApi>,
    agregando: Vec<Uri>,
    agregadas: Vec<Uri>,
}

impl Sugeridas {
    /// Filas que ocupan. Mientras se buscan se guarda el lugar de todas.
    pub fn filas(&self) -> usize {
        if self.por_llegar() { A_LA_VISTA } else { self.nuevas.min(A_LA_VISTA) }
    }

    fn por_llegar(&self) -> bool {
        self.en_camino > 0 || !self.de_spotify && self.falla.is_none() && !self.agotada && self.tandas == 0
    }

    /// Se buscó y no hay ninguna.
    pub fn sin_nada(&self) -> bool {
        self.filas() == 0
    }

    pub fn pista(&self, i: usize) -> Option<&Pista> {
        self.pistas[..self.nuevas].get(i).filter(|_| i < A_LA_VISTA)
    }

    /// Hay otras que mostrar, o se puede volver a intentar.
    pub fn hay_otras(&self) -> bool {
        self.falla.is_some() || self.pistas.len() > A_LA_VISTA || !self.de_spotify && !self.agotada
    }

    pub fn se_agrega(&self, uri: Uri) -> bool {
        self.agregando.contains(&uri)
    }

    /// Por quiénes hay que preguntar ahora. Quedan anotados como preguntados.
    pub fn buscar(&mut self, lista: &ListaPistas, azar: &mut u64) -> Vec<Consulta> {
        let bastan = self.nuevas >= A_LA_VISTA || self.de_spotify;
        if bastan || self.en_camino > 0 || self.falla.is_some() || self.agotada || self.tandas >= TANDAS {
            return Vec::new();
        }
        let elegidos = self.elegir(lista, azar);
        self.tandas += 1;
        self.en_camino = elegidos.len();
        if elegidos.is_empty() {
            self.agotada = true;
            self.dar_la_vuelta();
        }
        elegidos
    }

    /// Cada canción de la playlist vale por su artista: los que más se repiten salen más.
    fn elegir(&mut self, lista: &ListaPistas, azar: &mut u64) -> Vec<Consulta> {
        let mut candidatos: Vec<(Id, &str)> = lista.cargadas().filter_map(primero).collect();
        let mut elegidos: Vec<Consulta> = Vec::new();
        let mut otra_vez: Vec<Consulta> = Vec::new();
        while elegidos.len() < POR_TANDA && !candidatos.is_empty() {
            *azar = mezclar_bits(azar.wrapping_add(0x9E37_79B9_7F4A_7C15));
            let (artista, nombre) = candidatos.swap_remove((*azar % candidatos.len() as u64) as usize);
            if elegidos.iter().chain(&otra_vez).any(|c| c.artista == artista) {
                continue;
            }
            let consulta = |desde| Consulta { artista, nombre: nombre.into(), desde };
            match self.consultados.iter().find(|c| c.artista == artista) {
                None => elegidos.push(consulta(0)),
                Some(c) => otra_vez.extend(c.sigue.map(consulta)),
            }
        }
        // Por los mismos se sigue solo cuando no quedan otros.
        otra_vez.truncate(POR_TANDA - elegidos.len());
        elegidos.extend(otra_vez);
        for c in &elegidos {
            self.consultados.retain(|a| a.artista != c.artista);
            self.consultados.push(Consultado { artista: c.artista, sigue: None });
        }
        elegidos
    }

    pub fn llegaron(
        &mut self,
        artista: Id,
        desde: u32,
        respuesta: Result<Pagina<Pista>, FallaApi>,
        lista: &ListaPistas,
    ) {
        if self.de_spotify || self.en_camino == 0 {
            return;
        }
        self.en_camino -= 1;
        match respuesta {
            Ok(pagina) => {
                let sigue = desde + POR_PAGINA_CATALOGO;
                let quedan = pagina.recibidos == POR_PAGINA_CATALOGO && sigue < TOPE_POR_ARTISTA;
                if let Some(c) = self.consultados.iter_mut().find(|c| c.artista == artista) {
                    c.sigue = quedan.then_some(sigue);
                }
                // El buscador también devuelve a quienes se llaman parecido.
                let suyas = pagina.elementos.into_iter().filter(|p| es_de(p, artista));
                self.llegadas.push(suyas.collect());
            }
            Err(falla) => {
                // Por este se puede preguntar otra vez.
                self.consultados.retain(|c| c.artista != artista);
                self.falla = Some(falla);
            }
        }
        if self.en_camino == 0 {
            let tanda = intercalar(std::mem::take(&mut self.llegadas));
            self.sumar(tanda, lista);
            if self.nuevas > 0 {
                self.falla = None;
            }
        }
    }

    /// Spotify ya decidió con qué sigue. Devuelve si cambió lo que se ve.
    pub fn sigue_spotify(&mut self, pistas: Vec<Pista>, lista: &ListaPistas) -> bool {
        let antes = self.nuevas;
        if !self.de_spotify {
            // Alguna puede ser de las que ya se ofrecían: esas no cuentan como repetidas.
            let de_antes = std::mem::take(&mut self.pistas);
            if !pistas.iter().any(|p| self.sirve(p, lista)) {
                self.pistas = de_antes;
                return false;
            }
            self.llegadas.clear();
            (self.nuevas, self.en_camino, self.falla, self.de_spotify) = (0, 0, None, true);
            self.sumar(pistas, lista);
            return true;
        }
        self.sumar(pistas, lista);
        self.nuevas != antes
    }

    fn sumar(&mut self, pistas: Vec<Pista>, lista: &ListaPistas) {
        for p in pistas {
            if self.sirve(&p, lista) {
                self.pistas.insert(self.nuevas, p);
                self.nuevas += 1;
            }
        }
        self.pistas.truncate(EN_MEMORIA);
        self.nuevas = self.nuevas.min(self.pistas.len());
    }

    fn sirve(&self, p: &Pista, lista: &ListaPistas) -> bool {
        let Some(uri) = p.uri.filter(|u| u.clase == Clase::Pista && p.disponible) else { return false };
        !self.agregadas.contains(&uri)
            && !self.pistas.iter().chain(lista.cargadas()).any(|o| es_la_misma(o, p))
    }

    /// Cambia las que están a la vista. Si no alcanzan, hay que buscar más.
    pub fn otras(&mut self) {
        if self.en_camino > 0 {
            return;
        }
        (self.falla, self.tandas) = (None, 0);
        let pasan = self.nuevas.min(A_LA_VISTA);
        self.pistas.rotate_left(pasan);
        self.nuevas -= pasan;
        if self.de_spotify || self.agotada {
            self.dar_la_vuelta();
        }
    }

    /// No hay de dónde sacar más: las que ya pasaron vuelven.
    fn dar_la_vuelta(&mut self) {
        if self.nuevas < A_LA_VISTA {
            self.nuevas = self.pistas.len();
        }
    }

    pub fn se_pidio_agregar(&mut self, uri: Uri) {
        self.agregando.push(uri);
    }

    pub fn no_se_agrego(&mut self, uri: Uri) {
        self.agregando.retain(|u| *u != uri);
    }

    /// Ya está en la playlist: otra ocupa su lugar.
    pub fn se_agrego(&mut self, uri: Uri) {
        self.no_se_agrego(uri);
        self.agregadas.push(uri);
        let Some(i) = self.pistas.iter().position(|p| p.uri == Some(uri)) else { return };
        self.pistas.remove(i);
        self.nuevas -= (i < self.nuevas) as usize;
        self.tandas = 0;
        if self.de_spotify || self.agotada {
            self.dar_la_vuelta();
        }
        if self.pistas.is_empty() {
            // Se agregaron todas las de Spotify.
            self.de_spotify = false;
        }
    }
}

/// El artista principal de una canción.
fn primero(p: &Pista) -> Option<(Id, &str)> {
    let nombre = p.autores.first().map_or(&*p.artistas, |a| &*a.nombre);
    p.artista_id.filter(|_| !nombre.is_empty()).map(|id| (id, nombre))
}

fn es_de(p: &Pista, artista: Id) -> bool {
    p.artista_id == Some(artista) || p.autores.iter().any(|a| a.id == artista)
}

/// Una de cada artista, por turnos.
fn intercalar(grupos: Vec<Vec<Pista>>) -> Vec<Pista> {
    let mut grupos: Vec<_> = grupos.into_iter().map(Vec::into_iter).collect();
    let mut salida = Vec::new();
    loop {
        let antes = salida.len();
        salida.extend(grupos.iter_mut().filter_map(Iterator::next));
        if salida.len() == antes {
            return salida;
        }
    }
}

/// La misma grabación, u otra versión: Spotify suele tener varias de una canción conocida.
fn es_la_misma(a: &Pista, b: &Pista) -> bool {
    if a.uri == b.uri {
        return a.uri.is_some();
    }
    let mismo = if a.artista_id.is_some() { a.artista_id == b.artista_id } else { a.artistas == b.artistas };
    let letras = |t: &str| sin_version(t).chars().flat_map(char::to_lowercase).collect::<Vec<_>>();
    mismo && letras(&a.titulo) == letras(&b.titulo)
}

/// «Viento sur - Remasterizada 2011» y «Viento sur (en vivo)» son «Viento sur».
fn sin_version(titulo: &str) -> &str {
    let fin = [" - ", " (", " ["].iter().filter_map(|c| titulo.find(c)).filter(|i| *i > 0).min();
    &titulo[..fin.unwrap_or(titulo.len())]
}

#[cfg(test)]
pub mod pruebas {
    use super::*;
    use crate::nucleo::listas::pruebas::pista;

    pub fn id(n: usize) -> Id {
        Id::leer(&format!("{n:022}")).unwrap()
    }

    /// La canción `n`, del artista `n / 100`.
    pub fn suya(n: usize) -> Pista {
        let artista = n / 100;
        Pista {
            artista_id: Some(id(artista)),
            artistas: format!("Artista {artista}").into(),
            disponible: true,
            ..pista(n)
        }
    }

    /// Una playlist con la primera canción de cada uno de estos artistas.
    pub fn lista(artistas: std::ops::Range<usize>) -> Pagina<Pista> {
        let n = artistas.len() as u32;
        Pagina::de(artistas.map(|a| suya(a * 100)).collect(), n)
    }

    /// Lo que contesta el buscador: diez del artista, y la primera ya está en la playlist.
    pub fn del_buscador(artista: Id, desde: u32) -> Pagina<Pista> {
        let n: usize = artista.como_texto().parse().unwrap();
        let desde = n * 100 + desde as usize;
        Pagina::de((desde..desde + 10).map(suya).collect(), 90)
    }

    fn con(pagina: Pagina<Pista>) -> ListaPistas {
        let mut l = ListaPistas::default();
        l.recibir(0, pagina);
        l
    }

    fn contestar(s: &mut Sugeridas, consultas: Vec<Consulta>, l: &ListaPistas) {
        for c in consultas {
            s.llegaron(c.artista, c.desde, Ok(del_buscador(c.artista, c.desde)), l);
        }
    }

    fn a_la_vista(s: &Sugeridas) -> Vec<&str> {
        (0..s.filas()).filter_map(|i| s.pista(i)).map(|p| &*p.titulo).collect()
    }

    #[test]
    fn spotify_puede_elegir_las_que_ya_se_ofrecian() {
        let l = con(lista(1..30));
        let mut s = Sugeridas::default();
        let consultas = s.buscar(&l, &mut 7);
        contestar(&mut s, consultas, &l);
        let dos: Vec<Pista> = (0..2).map(|i| s.pista(i).unwrap().clone()).collect();
        let titulos: Vec<_> = dos.iter().map(|p| p.titulo.clone()).collect();
        assert!(s.sigue_spotify(dos, &l) && s.de_spotify);
        assert_eq!(a_la_vista(&s), titulos.iter().map(|t| &**t).collect::<Vec<_>>());
    }

    #[test]
    fn pregunta_por_pocos_artistas_y_los_mezcla() {
        let l = con(lista(1..30));
        let mut s = Sugeridas::default();
        assert_eq!((s.filas(), s.pista(0)), (5, None), "el lugar se guarda desde antes");
        let consultas = s.buscar(&l, &mut 7);
        assert_eq!(consultas.len(), 3);
        assert!(s.buscar(&l, &mut 7).is_empty(), "una vez");
        let (tres, primera) = (consultas.clone(), consultas[0].artista);
        s.llegaron(primera, 0, Ok(del_buscador(primera, 0)), &l);
        assert_eq!(s.pista(0), None, "se muestran cuando están todas");
        contestar(&mut s, consultas[1..].to_vec(), &l);
        for (i, c) in tres.iter().enumerate() {
            assert_eq!(s.pista(i).unwrap().artista_id, Some(c.artista));
            assert_eq!(&*s.pista(i).unwrap().artistas, c.nombre);
        }
        assert!((0..5).all(|i| !l.cargadas().any(|p| Some(p) == s.pista(i))), "ninguna que ya esté");
        assert!(s.buscar(&l, &mut 7).is_empty(), "ya bastan");
    }

    #[test]
    fn ver_otras_gasta_primero_lo_que_ya_llego() {
        let l = con(lista(1..30));
        let mut s = Sugeridas::default();
        let consultas = s.buscar(&l, &mut 7);
        contestar(&mut s, consultas, &l);
        let mut vistas = Vec::new();
        for _ in 0..5 {
            assert!(s.buscar(&l, &mut 7).is_empty());
            vistas.extend(a_la_vista(&s).into_iter().map(String::from));
            s.otras();
        }
        // Eran 27. Quedan dos y hacen falta más, de otros artistas.
        let consultas = s.buscar(&l, &mut 7);
        assert_eq!((consultas.len(), a_la_vista(&s).len(), s.filas()), (3, 2, 5));
        assert!(consultas.iter().all(|c| c.desde == 0));
        contestar(&mut s, consultas, &l);
        vistas.extend(a_la_vista(&s).into_iter().map(String::from));
        let total = vistas.len();
        vistas.sort();
        vistas.dedup();
        assert_eq!((vistas.len(), total), (30, 30), "ninguna se repite");
        assert!(s.pistas.len() <= EN_MEMORIA);
    }

    #[test]
    fn con_un_solo_artista_sigue_con_las_demas_suyas_y_despues_da_la_vuelta() {
        let l = con(lista(1..2));
        let mut s = Sugeridas::default();
        let mut desde = Vec::new();
        for _ in 0..20 {
            let consultas = s.buscar(&l, &mut 7);
            desde.extend(consultas.iter().map(|c| c.desde));
            contestar(&mut s, consultas, &l);
            assert_eq!(a_la_vista(&s).len(), 5);
            s.otras();
        }
        assert_eq!(desde, [0, 10, 20, 30, 40]);
    }

    #[test]
    fn si_todo_lo_que_llega_ya_esta_no_insiste_para_siempre() {
        let l = con(lista(1..40));
        let mut s = Sugeridas::default();
        let mut veces = 0;
        loop {
            let consultas = s.buscar(&l, &mut 7);
            if consultas.is_empty() {
                break;
            }
            veces += 1;
            for c in consultas {
                let n: usize = c.artista.como_texto().parse().unwrap();
                s.llegaron(c.artista, 0, Ok(Pagina::de(vec![suya(n * 100)], 1)), &l);
            }
        }
        assert_eq!(veces, 3);
        assert!(s.sin_nada() && s.hay_otras());
    }

    #[test]
    fn sin_artistas_no_hay_por_quien_preguntar() {
        let l = con(Pagina::de(vec![pista(1)], 1));
        let mut s = Sugeridas::default();
        assert!(s.buscar(&l, &mut 7).is_empty());
        assert!(s.sin_nada() && !s.hay_otras());
    }

    #[test]
    fn una_falla_se_cuenta_y_se_puede_reintentar() {
        let l = con(lista(1..30));
        let mut s = Sugeridas::default();
        for c in s.buscar(&l, &mut 7) {
            s.llegaron(c.artista, c.desde, Err(FallaApi::SinInternet), &l);
        }
        assert!(s.sin_nada() && s.hay_otras());
        assert_eq!(s.falla, Some(FallaApi::SinInternet));
        assert!(s.buscar(&l, &mut 7).is_empty(), "no insiste sola");
        s.otras();
        let mut consultas = s.buscar(&l, &mut 7);
        assert_eq!(consultas.len(), 3);
        // Con que conteste uno alcanza.
        let falla = consultas.pop().unwrap();
        s.llegaron(falla.artista, 0, Err(FallaApi::SinInternet), &l);
        contestar(&mut s, consultas, &l);
        assert_eq!((a_la_vista(&s).len(), &s.falla), (5, &None));
    }

    #[test]
    fn la_que_se_agrega_deja_su_lugar_a_otra() {
        let l = con(lista(1..30));
        let mut s = Sugeridas::default();
        let consultas = s.buscar(&l, &mut 7);
        contestar(&mut s, consultas, &l);
        let (esta, sexta) = (s.pista(1).unwrap().uri.unwrap(), s.pistas[5].uri);
        s.se_pidio_agregar(esta);
        assert!(s.se_agrega(esta));
        s.no_se_agrego(esta);
        assert!(!s.se_agrega(esta) && s.pista(1).unwrap().uri == Some(esta), "si falla, sigue ahí");
        s.se_agrego(esta);
        assert_eq!((s.filas(), s.pista(4).unwrap().uri), (5, sexta));
        assert!((0..5).all(|i| s.pista(i).unwrap().uri != Some(esta)));
    }

    #[test]
    fn las_de_spotify_reemplazan_a_las_otras_y_se_van_sumando() {
        let l = con(lista(1..30));
        let mut s = Sugeridas::default();
        let consultas = s.buscar(&l, &mut 7);
        assert!(!s.sigue_spotify(vec![suya(100)], &l), "la que ya está no cuenta");
        assert!(s.sigue_spotify((9001..9004).map(suya).collect(), &l));
        assert_eq!(a_la_vista(&s), ["Canción 9001", "Canción 9002", "Canción 9003"]);
        contestar(&mut s, consultas, &l);
        assert_eq!(s.filas(), 3, "lo que venía del buscador ya no hace falta");
        assert!(s.buscar(&l, &mut 7).is_empty());
        // La que empezó a sonar no se va, y las nuevas quedan detrás.
        assert!(s.sigue_spotify((9002..9009).map(suya).collect(), &l));
        assert!(!s.sigue_spotify((9002..9009).map(suya).collect(), &l));
        assert_eq!(a_la_vista(&s)[..2], ["Canción 9001", "Canción 9002"]);
        s.otras();
        assert_eq!(a_la_vista(&s)[..3], ["Canción 9006", "Canción 9007", "Canción 9008"]);
        for n in 9001..9009 {
            s.se_agrego(suya(n).uri.unwrap());
        }
        assert!(!s.de_spotify && !s.buscar(&l, &mut 7).is_empty(), "vuelve a buscar");
    }

    #[test]
    fn otra_version_es_la_misma_cancion() {
        let titulada = |n, t: &str| Pista { titulo: t.into(), ..suya(n) };
        let original = titulada(100, "Viento Sur");
        for t in ["Viento sur - Remasterizada 2011", "VIENTO SUR (en vivo)", "Viento Sur [demo]"] {
            assert!(es_la_misma(&original, &titulada(101, t)), "{t}");
        }
        assert!(!es_la_misma(&original, &titulada(101, "Viento Surazo")));
        assert!(!es_la_misma(&original, &titulada(201, "Viento Sur")), "es de otro artista");
        assert_eq!(sin_version("(Intro)"), "(Intro)");
        assert_eq!(sin_version(" (Intro)"), " (Intro)");
    }
}
