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
use std::hash::{DefaultHasher, Hash, Hasher};

/// Las que se muestran a la vez.
pub const A_LA_VISTA: usize = 5;
/// Artistas por los que se pregunta de una vez.
const POR_TANDA: usize = 3;
/// Cuántas veces se insiste sin que nadie toque nada, si lo que llega ya está en la playlist.
const TANDAS: u8 = 3;
/// Hasta dónde se recorren las canciones de un mismo artista.
const TOPE_POR_ARTISTA: u32 = 200;
const EN_MEMORIA: usize = 60;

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

#[derive(Debug)]
struct Ofrecida {
    pista: Pista,
    /// La eligió Spotify para seguir cuando termina la playlist.
    de_spotify: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origen {
    Artistas,
    Spotify,
    Ambos,
}

#[derive(Debug, Default)]
pub struct Sugeridas {
    /// Las que faltan por ver. Las primeras son las que están a la vista.
    pistas: Vec<Ofrecida>,
    /// Las que ya se ofrecieron, para no repetirlas. De cada una se guarda solo lo que hace falta para reconocerla.
    vistas: Vec<Sena>,
    agregadas: Vec<Sena>,
    /// Spotify ya siguió solo alguna vez.
    siguio: bool,
    en_camino: usize,
    /// Lo que llegó de cada artista. Se muestra junto, para que las filas no salten.
    llegadas: Vec<Vec<Pista>>,
    consultados: Vec<Consultado>,
    tandas: u8,
    /// Ya no queda a quién preguntarle.
    agotada: bool,
    pub falla: Option<FallaApi>,
    agregando: Vec<Uri>,
}

impl Sugeridas {
    /// Filas que ocupan. Mientras se buscan se guarda el lugar de todas.
    pub fn filas(&self) -> usize {
        if self.por_llegar() { A_LA_VISTA } else { self.pistas.len().min(A_LA_VISTA) }
    }

    fn por_llegar(&self) -> bool {
        self.en_camino > 0 || self.falla.is_none() && !self.agotada && self.tandas == 0
    }

    /// Se buscó y no hay ninguna.
    pub fn sin_nada(&self) -> bool {
        self.filas() == 0
    }

    pub fn pista(&self, i: usize) -> Option<&Pista> {
        self.pistas.get(i).filter(|_| i < A_LA_VISTA).map(|o| &o.pista)
    }

    /// De dónde salieron las que están a la vista.
    pub fn origen(&self) -> Origen {
        let a_la_vista = self.pistas.iter().take(A_LA_VISTA);
        match a_la_vista.fold((false, false), |(si, no), o| (si || o.de_spotify, no || !o.de_spotify)) {
            (true, true) => Origen::Ambos,
            (true, false) => Origen::Spotify,
            _ => Origen::Artistas,
        }
    }

    /// Qué hace el botón que las cambia. `None` si no serviría de nada.
    pub fn boton(&self) -> Option<&'static str> {
        if self.falla.is_some() {
            Some("Reintentar")
        } else if !self.ya_se_vieron_todas() {
            Some("Ver otras")
        } else {
            (!self.vistas.is_empty()).then_some("Volver a empezar")
        }
    }

    pub fn ya_se_vieron_todas(&self) -> bool {
        self.agotada && self.pistas.len() <= A_LA_VISTA
    }

    pub fn se_agrega(&self, uri: Uri) -> bool {
        self.agregando.contains(&uri)
    }

    /// Por quiénes hay que preguntar ahora. Quedan anotados como preguntados.
    pub fn buscar(&mut self, lista: &ListaPistas, azar: &mut u64) -> Vec<Consulta> {
        let bastan = self.pistas.len() >= A_LA_VISTA;
        if bastan || self.en_camino > 0 || self.falla.is_some() || self.agotada || self.tandas >= TANDAS {
            return Vec::new();
        }
        let elegidos = self.elegir(lista, azar);
        self.tandas += 1;
        self.en_camino = elegidos.len();
        self.agotada = elegidos.is_empty();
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
        if self.en_camino == 0 {
            return;
        }
        self.en_camino -= 1;
        match respuesta {
            Ok(pagina) => {
                let sigue = desde + POR_PAGINA_CATALOGO;
                // Una página puede venir incompleta sin ser la última.
                let quedan = pagina.recibidos > 0 && sigue < TOPE_POR_ARTISTA;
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
            for p in tanda {
                self.sumar(self.pistas.len(), p, false, lista);
            }
            if !self.pistas.is_empty() {
                self.falla = None;
            }
        }
    }

    /// Spotify ya decidió con qué sigue. Devuelve si cambió lo que se ve.
    pub fn sigue_spotify(&mut self, pistas: Vec<Pista>, lista: &ListaPistas) -> bool {
        let huellas =
            |s: &Self| s.pistas.iter().take(A_LA_VISTA).map(|o| huella(&o.pista)).collect::<Vec<_>>();
        let antes = (huellas(self), self.origen());
        // La primera vez van adelante. Después detrás de lo que se ve, para no moverlo.
        let ultima = self.pistas.iter().rposition(|o| o.de_spotify).map_or(0, |i| i + 1);
        let mut donde = if self.siguio { ultima.max(self.pistas.len().min(A_LA_VISTA)) } else { 0 };
        for p in pistas {
            let esta = huella(&p);
            if let Some(i) = self.pistas.iter().position(|o| o.pista.uri == p.uri || huella(&o.pista) == esta)
            {
                // Ya se iba a ofrecer: pasa a estar entre las suyas, salvo que ya esté a la vista.
                if self.pistas[i].de_spotify || i < donde {
                    continue;
                }
                self.pistas.remove(i);
            }
            let sumada = self.sumar(donde, p, true, lista);
            donde += sumada as usize;
            self.siguio |= sumada;
        }
        if !self.pistas.is_empty() {
            self.falla = None;
        }
        (huellas(self), self.origen()) != antes
    }

    fn sumar(&mut self, donde: usize, pista: Pista, de_spotify: bool, lista: &ListaPistas) -> bool {
        let sirve = self.sirve(&pista, lista);
        if sirve {
            self.pistas.insert(donde, Ofrecida { pista, de_spotify });
            self.pistas.truncate(EN_MEMORIA);
        }
        sirve
    }

    fn sirve(&self, p: &Pista, lista: &ListaPistas) -> bool {
        let esta = huella(p);
        p.disponible
            && p.uri.is_some_and(|u| u.clase == Clase::Pista)
            && !self.vistas.iter().chain(&self.agregadas).any(|s| s.es(p))
            && !self.pistas.iter().any(|o| o.pista.uri == p.uri || huella(&o.pista) == esta)
            && !lista.cargadas().any(|o| o.uri == p.uri || huella(o) == esta)
    }

    /// Cambia las que están a la vista. Si no alcanzan, hay que buscar más.
    pub fn otras(&mut self) {
        if self.en_camino > 0 {
            return;
        }
        self.tandas = 0;
        if self.falla.take().is_some() {
            return;
        }
        if self.ya_se_vieron_todas() {
            self.pistas.clear();
            self.vistas.clear();
            self.consultados.clear();
            self.agotada = false;
            return;
        }
        let pasan = self.pistas.len().min(A_LA_VISTA);
        self.vistas.extend(self.pistas.drain(..pasan).map(|o| Sena::de(&o.pista)));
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
        let Some(i) = self.pistas.iter().position(|o| o.pista.uri == Some(uri)) else { return };
        self.agregadas.push(Sena::de(&self.pistas.remove(i).pista));
        // Puede ser de un artista que no estaba.
        (self.tandas, self.agotada) = (0, false);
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

/// Lo que alcanza para reconocer una canción. El buscador y el motor no siempre la describen igual.
#[derive(Debug)]
struct Sena {
    uri: Option<Uri>,
    huella: u64,
}

impl Sena {
    fn de(p: &Pista) -> Self {
        Self { uri: p.uri, huella: huella(p) }
    }

    fn es(&self, p: &Pista) -> bool {
        self.uri == p.uri || self.huella == huella(p)
    }
}

/// Igual para todas las versiones de una canción: Spotify suele tener varias de las conocidas.
fn huella(p: &Pista) -> u64 {
    let mut h = DefaultHasher::new();
    match p.artista_id {
        Some(id) => id.como_texto().hash(&mut h),
        None => p.artistas.hash(&mut h),
    }
    sin_version(&p.titulo).chars().flat_map(char::to_lowercase).for_each(|c| c.hash(&mut h));
    h.finish()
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
        assert!(s.sigue_spotify(dos, &l) && s.origen() == Origen::Ambos);
        assert_eq!(a_la_vista(&s)[..2], titulos.iter().map(|t| &**t).collect::<Vec<_>>());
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

    /// Pulsa «Ver otras» hasta que no quede ninguna. Devuelve cuántas mostró, y falla si repite una.
    fn ver_todas(s: &mut Sugeridas, l: &ListaPistas, da: impl Fn(Id, u32) -> Pagina<Pista>) -> usize {
        let (mut vistas, mut azar) = (std::collections::HashSet::new(), 7);
        loop {
            loop {
                let consultas = s.buscar(l, &mut azar);
                if consultas.is_empty() {
                    break;
                }
                for c in consultas {
                    s.llegaron(c.artista, c.desde, Ok(da(c.artista, c.desde)), l);
                }
            }
            for t in a_la_vista(s) {
                assert!(
                    vistas.insert(sin_version(t).to_string()),
                    "se repite «{t}» después de {}",
                    vistas.len()
                );
            }
            if s.boton() != Some("Ver otras") {
                return vistas.len();
            }
            s.otras();
        }
    }

    #[test]
    fn ver_otras_no_repite_hasta_que_no_quedan() {
        for artistas in [1, 3, 8] {
            let l = con(lista(1..artistas + 1));
            // De las cien que se le conocen a cada uno en estas pruebas, una ya está en la playlist.
            let cien = |a, desde| if desde < 100 { del_buscador(a, desde) } else { Pagina::default() };
            assert_eq!(ver_todas(&mut Sugeridas::default(), &l, cien), artistas * 99);
            // Una página incompleta no es la última.
            let de_nueve = |a, desde| {
                let mut p = cien(a, desde);
                p.recibidos -= (p.elementos.pop().is_some()) as u32;
                p
            };
            assert_eq!(ver_todas(&mut Sugeridas::default(), &l, de_nueve), artistas * 89);
            // Una versión de otra que se vio hace mucho tampoco es nueva.
            let con_versiones = |a, desde| {
                let mut p = cien(a, desde);
                for (e, i) in p.elementos.iter_mut().zip(desde as usize..).filter(|(_, i)| *i >= 50) {
                    let n: usize = a.como_texto().parse().unwrap();
                    e.titulo = format!("{} - En vivo", suya(n * 100 + i - 50).titulo).into();
                }
                p
            };
            assert_eq!(ver_todas(&mut Sugeridas::default(), &l, con_versiones), artistas * 49);
        }
    }

    #[test]
    fn despues_de_las_de_spotify_siguen_las_de_los_artistas() {
        let l = con(lista(1..4));
        let mut s = Sugeridas::default();
        let suyas = || (9001..9012).map(suya).collect::<Vec<_>>();
        assert!(s.sigue_spotify(suyas(), &l));
        let mut origenes = Vec::new();
        for _ in 0..4 {
            let consultas = s.buscar(&l, &mut 7);
            contestar(&mut s, consultas, &l);
            assert_eq!(a_la_vista(&s).len(), 5);
            origenes.push(s.origen());
            s.otras();
            assert!(!s.sigue_spotify(suyas(), &l), "las que ya se vieron no vuelven");
        }
        assert_eq!(origenes, [Origen::Spotify, Origen::Spotify, Origen::Ambos, Origen::Artistas]);
    }

    #[test]
    fn cuando_no_quedan_se_puede_volver_a_empezar() {
        let l = con(lista(1..2));
        let mut s = Sugeridas::default();
        let diez = |a, desde| if desde < 10 { del_buscador(a, desde) } else { Pagina::default() };
        assert_eq!(ver_todas(&mut s, &l, diez), 9);
        assert_eq!(s.boton(), Some("Volver a empezar"));
        s.otras();
        assert_eq!((s.boton(), s.filas()), (Some("Ver otras"), 5));
        assert_eq!(ver_todas(&mut s, &l, diez), 9);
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
        assert!(s.sin_nada() && s.boton().is_some());
    }

    #[test]
    fn sin_artistas_no_hay_por_quien_preguntar() {
        let l = con(Pagina::de(vec![pista(1)], 1));
        let mut s = Sugeridas::default();
        assert!(s.buscar(&l, &mut 7).is_empty());
        assert!(s.sin_nada() && !s.boton().is_some());
    }

    #[test]
    fn una_falla_se_cuenta_y_se_puede_reintentar() {
        let l = con(lista(1..30));
        let mut s = Sugeridas::default();
        for c in s.buscar(&l, &mut 7) {
            s.llegaron(c.artista, c.desde, Err(FallaApi::SinInternet), &l);
        }
        assert!(s.sin_nada() && s.boton().is_some());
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
        let (esta, sexta) = (s.pista(1).unwrap().uri.unwrap(), s.pistas[5].pista.uri);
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
        assert_eq!(
            (a_la_vista(&s).len(), s.origen()),
            (5, Origen::Ambos),
            "se completan con las de los artistas"
        );
        // Las que siguen llegando no mueven lo que se está mirando.
        let antes: Vec<String> = a_la_vista(&s).into_iter().map(String::from).collect();
        assert!(!s.sigue_spotify((9002..9009).map(suya).collect(), &l));
        assert_eq!(a_la_vista(&s), antes);
        s.otras();
        assert_eq!(s.origen(), Origen::Spotify);
        assert_eq!(a_la_vista(&s), (9004..9009).map(|n| format!("Canción {n}")).collect::<Vec<_>>());
        for n in 9004..9009 {
            s.se_agrego(suya(n).uri.unwrap());
        }
        assert_eq!((a_la_vista(&s).len(), s.origen()), (5, Origen::Artistas));
    }

    #[test]
    fn otra_version_es_la_misma_cancion() {
        let titulada = |n, t: &str| Pista { titulo: t.into(), ..suya(n) };
        let original = titulada(100, "Viento Sur");
        for t in ["Viento sur - Remasterizada 2011", "VIENTO SUR (en vivo)", "Viento Sur [demo]"] {
            assert!(huella(&original) == huella(&titulada(101, t)), "{t}");
        }
        assert!(huella(&original) != huella(&titulada(101, "Viento Surazo")));
        assert!(huella(&original) != huella(&titulada(201, "Viento Sur")), "es de otro artista");
        assert_eq!(sin_version("(Intro)"), "(Intro)");
        assert_eq!(sin_version(" (Intro)"), " (Intro)");
    }
}
