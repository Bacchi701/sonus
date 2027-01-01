//! El panel principal: qué se está mirando y qué filas tiene.

use super::api::{FallaApi, Grupo};
use super::consumo::Situacion;
use super::distribucion::Medidas;
use super::listas::{ListaFichas, ListaPistas};
use super::modelo::{Ficha, Pista, Resultados};
use super::rutas::TOPE_BUSQUEDA;
use super::sugeridas::Sugeridas;
use super::uri::{Clase, Uri};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destino {
    MeGusta,
    /// Una playlist, un álbum o un artista.
    Ficha(Uri),
    Busqueda,
    Cola,
    Consumo,
    Ajustes,
    Asistente,
}

impl Destino {
    /// Lo que se recuerda para volver a abrirlo otro día. Las pantallas de paso no se recuerdan.
    pub fn a_texto(self) -> Option<String> {
        match self {
            Self::MeGusta => Some("me-gusta".into()),
            Self::Ficha(uri) => Some(uri.to_string()),
            _ => None,
        }
    }

    pub fn leer(texto: &str) -> Self {
        match Uri::leer(texto) {
            Some(uri) if matches!(uri.clase, Clase::Lista | Clase::Album | Clase::Artista) => {
                Self::Ficha(uri)
            }
            _ => Self::MeGusta,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ajuste {
    InicioConWindows,
    TeclasMultimedia,
    IgualarVolumen,
    Tema,
    Cuenta,
    Clave,
    Motor,
    Desconectar,
}

impl Ajuste {
    pub const TODOS: [Self; 8] = [
        Self::InicioConWindows,
        Self::TeclasMultimedia,
        Self::IgualarVolumen,
        Self::Tema,
        Self::Cuenta,
        Self::Clave,
        Self::Motor,
        Self::Desconectar,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fila {
    /// Carátula, nombre y botones de la lista abierta.
    Cabecera,
    /// Nombre de una pantalla sin carátula.
    Rotulo,
    Pista(usize),
    /// Lo que va al final de una playlist: el título, cada canción para agregar y el aviso de que no hay.
    Sugeridas,
    Sugerida(usize),
    SinSugeridas,
    Ficha(usize),
    /// Lo que calza en la propia biblioteca.
    Propias,
    Propia(usize),
    Grupo(Grupo),
    Resultado(Grupo, usize),
    VerMas(Grupo),
    Cargando,
    Vacio,
    Falla,
    Medidor(Situacion),
    Ahora,
    Ajuste(Ajuste),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Encabezado {
    pub titulo: String,
    pub detalle: String,
    pub imagen: String,
}

#[derive(Debug, Default)]
pub struct Busqueda {
    pub texto: String,
    pub propias: Vec<Ficha>,
    pub hallados: Resultados,
    visibles: [usize; 4],
    pub cargando: bool,
    /// Falso hasta que llega la primera respuesta.
    pub respondida: bool,
}

/// Resultados de cada grupo que se muestran al principio.
const AL_PRINCIPIO: [usize; 4] = [6, 3, 4, 4];

impl Busqueda {
    pub fn nueva(texto: &str, propias: Vec<Ficha>) -> Self {
        Self { texto: texto.into(), propias, visibles: AL_PRINCIPIO, ..Default::default() }
    }

    fn cargados(&self, g: Grupo) -> usize {
        match g {
            Grupo::Pistas => self.hallados.pistas.elementos.len(),
            Grupo::Artistas => self.hallados.artistas.elementos.len(),
            Grupo::Albumes => self.hallados.albumes.elementos.len(),
            Grupo::Listas => self.hallados.listas.elementos.len(),
        }
    }

    /// Desde dónde pedir los que siguen, si quedan.
    fn sigue(&self, g: Grupo) -> Option<u32> {
        let (recibidos, total) = match g {
            Grupo::Pistas => (self.hallados.pistas.recibidos, self.hallados.pistas.total),
            Grupo::Artistas => (self.hallados.artistas.recibidos, self.hallados.artistas.total),
            Grupo::Albumes => (self.hallados.albumes.recibidos, self.hallados.albumes.total),
            Grupo::Listas => (self.hallados.listas.recibidos, self.hallados.listas.total),
        };
        (recibidos < total.min(TOPE_BUSQUEDA)).then_some(recibidos)
    }

    pub fn visibles(&self, g: Grupo) -> usize {
        self.visibles[g as usize].min(self.cargados(g))
    }

    pub fn hay_mas(&self, g: Grupo) -> bool {
        self.visibles(g) > 0 && (self.visibles(g) < self.cargados(g) || self.sigue(g).is_some())
    }

    /// Muestra diez más. Devuelve desde dónde pedir si no alcanzan las que ya llegaron.
    pub fn ver_mas(&mut self, g: Grupo) -> Option<u32> {
        let visibles = self.visibles(g) + 10;
        self.visibles[g as usize] = visibles;
        self.sigue(g).filter(|_| visibles > self.cargados(g))
    }

    pub fn recibir(&mut self, grupo: Option<Grupo>, r: Resultados) {
        self.cargando = false;
        let Some(grupo) = grupo else {
            self.hallados = r;
            self.respondida = true;
            return;
        };
        // Una página vacía significa que no hay más, aunque el total prometa otra cosa.
        macro_rules! agregar {
            ($campo:ident) => {{
                let nuevos = r.$campo;
                let mio = &mut self.hallados.$campo;
                mio.total = if nuevos.recibidos == 0 { mio.recibidos } else { nuevos.total };
                mio.recibidos += nuevos.recibidos;
                mio.elementos.extend(nuevos.elementos);
            }};
        }
        match grupo {
            Grupo::Pistas => agregar!(pistas),
            Grupo::Artistas => agregar!(artistas),
            Grupo::Albumes => agregar!(albumes),
            Grupo::Listas => agregar!(listas),
        }
    }

    fn filas(&self) -> Vec<Fila> {
        let mut filas = Vec::new();
        if !self.propias.is_empty() {
            filas.push(Fila::Propias);
            filas.extend((0..self.propias.len()).map(Fila::Propia));
        }
        for g in Grupo::TODOS {
            let n = self.visibles(g);
            if n > 0 {
                filas.push(Fila::Grupo(g));
                filas.extend((0..n).map(|i| Fila::Resultado(g, i)));
                if self.hay_mas(g) {
                    filas.push(Fila::VerMas(g));
                }
            }
        }
        if !self.respondida {
            filas.push(Fila::Cargando);
        } else if filas.is_empty() {
            filas.push(Fila::Vacio);
        }
        filas
    }
}

#[derive(Debug)]
pub enum Contenido {
    Pistas(ListaPistas),
    Catalogo(ListaFichas),
    Busqueda(Box<Busqueda>),
    Cola(Option<Vec<Pista>>),
    Fijo,
}

#[derive(Debug)]
pub struct Panel {
    pub destino: Destino,
    /// Distingue esta pantalla de las anteriores, para descartar respuestas tardías.
    pub vuelta: u32,
    pub encabezado: Encabezado,
    pub contenido: Contenido,
    pub desplazamiento: i32,
    pub elegida: Option<usize>,
    pub falla: Option<FallaApi>,
    /// Solo en las playlists que esta persona puede cambiar.
    pub sugeridas: Option<Box<Sugeridas>>,
}

impl Panel {
    pub fn nuevo(destino: Destino, vuelta: u32) -> Self {
        let contenido = match destino {
            Destino::MeGusta => Contenido::Pistas(ListaPistas::default()),
            Destino::Ficha(uri) if uri.clase == Clase::Artista => Contenido::Catalogo(ListaFichas::default()),
            Destino::Ficha(_) => Contenido::Pistas(ListaPistas::default()),
            Destino::Busqueda => Contenido::Busqueda(Box::default()),
            Destino::Cola => Contenido::Cola(None),
            Destino::Consumo | Destino::Ajustes | Destino::Asistente => Contenido::Fijo,
        };
        let titulo = match destino {
            Destino::MeGusta => "Canciones que te gustan",
            Destino::Busqueda => "Resultados",
            Destino::Cola => "A continuación",
            Destino::Consumo => "Consumo de memoria",
            Destino::Ajustes => "Ajustes",
            Destino::Ficha(_) | Destino::Asistente => "",
        };
        Self {
            destino,
            vuelta,
            encabezado: Encabezado { titulo: titulo.into(), ..Default::default() },
            contenido,
            desplazamiento: 0,
            elegida: None,
            falla: None,
            sugeridas: None,
        }
    }

    /// Spotify no deja que otras apps lean las listas que arma él mismo, pero sí que las reproduzcan.
    pub fn solo_se_escucha(&self) -> bool {
        matches!(self.destino, Destino::Ficha(u) if u.clase == Clase::Lista)
            && matches!(self.falla, Some(FallaApi::NoExiste | FallaApi::Rechazada(403, _)))
    }

    /// Filas parejas después de la primera. Evita recorrer listas de miles de canciones.
    fn parejas(&self) -> Option<usize> {
        match &self.contenido {
            Contenido::Pistas(l) => l.total.filter(|n| *n > 0),
            Contenido::Catalogo(l) => Some(l.fichas.len()).filter(|n| *n > 0),
            Contenido::Cola(Some(c)) => Some(c.len()).filter(|n| *n > 0),
            _ => None,
        }
    }

    fn sueltas(&self) -> Vec<Fila> {
        let estado = |hay_datos: bool| {
            if self.falla.is_some() {
                Fila::Falla
            } else if hay_datos {
                Fila::Vacio
            } else {
                Fila::Cargando
            }
        };
        match &self.contenido {
            Contenido::Pistas(l) => vec![Fila::Cabecera, estado(l.total.is_some())],
            Contenido::Catalogo(l) => vec![Fila::Cabecera, estado(l.total.is_some())],
            Contenido::Cola(c) => vec![Fila::Rotulo, estado(c.is_some())],
            Contenido::Busqueda(b) => {
                let mut filas = b.filas();
                if self.falla.is_some() {
                    filas.retain(|f| !matches!(f, Fila::Cargando | Fila::Vacio));
                    filas.push(Fila::Falla);
                }
                filas
            }
            Contenido::Fijo => match self.destino {
                Destino::Consumo => {
                    let mut filas = vec![Fila::Rotulo];
                    filas.extend(Situacion::TODAS.map(Fila::Medidor));
                    filas.push(Fila::Ahora);
                    filas
                }
                Destino::Ajustes => {
                    let mut filas = vec![Fila::Rotulo];
                    filas.extend(Ajuste::TODOS.map(Fila::Ajuste));
                    filas
                }
                _ => Vec::new(),
            },
        }
    }

    pub fn cuenta(&self) -> usize {
        self.parejas().map_or_else(|| self.sueltas().len(), |n| n + 1 + self.al_final())
    }

    /// Filas que van después de las canciones.
    fn al_final(&self) -> usize {
        let n = self.sugeridas.as_ref().filter(|_| self.parejas().is_some());
        n.map_or(0, |s| 1 + s.filas().max(1))
    }

    /// Qué lugar ocupa el título de las canciones para agregar.
    pub fn donde_sugiere(&self) -> Option<usize> {
        self.parejas().filter(|_| self.sugeridas.is_some()).map(|n| n + 1)
    }

    fn fila_del_final(&self, i: usize) -> Option<Fila> {
        let s = self.sugeridas.as_ref()?;
        match i {
            0 => Some(Fila::Sugeridas),
            1 if s.sin_nada() => Some(Fila::SinSugeridas),
            _ => (i <= s.filas()).then_some(Fila::Sugerida(i - 1)),
        }
    }

    pub fn fila(&self, i: usize) -> Option<Fila> {
        match self.parejas() {
            Some(n) if i > n => self.fila_del_final(i - n - 1),
            Some(_) => Some(match &self.contenido {
                Contenido::Cola(_) if i == 0 => Fila::Rotulo,
                _ if i == 0 => Fila::Cabecera,
                Contenido::Catalogo(_) => Fila::Ficha(i - 1),
                _ => Fila::Pista(i - 1),
            }),
            None => self.sueltas().get(i).copied(),
        }
    }

    /// Alto de cada fila, en puntos.
    pub fn alto(fila: Fila, m: &Medidas) -> i32 {
        match fila {
            Fila::Cabecera if m.encabezado_grande() => 168,
            Fila::Cabecera => 120,
            Fila::Rotulo => 76,
            Fila::Pista(_) | Fila::Resultado(Grupo::Pistas, _) => 52,
            Fila::Sugeridas => 84,
            Fila::Sugerida(_) | Fila::SinSugeridas => 52,
            Fila::Ficha(_) | Fila::Propia(_) | Fila::Resultado(..) => 56,
            Fila::Propias | Fila::Grupo(_) => 48,
            Fila::VerMas(_) => 40,
            Fila::Cargando | Fila::Vacio | Fila::Falla => 120,
            Fila::Medidor(_) => 104,
            Fila::Ahora => 96,
            Fila::Ajuste(_) => 60,
        }
    }

    /// Distancia desde el comienzo del contenido hasta la fila `i`, en píxeles.
    pub fn arriba(&self, i: usize, m: &Medidas) -> i32 {
        if let Some(n) = self.parejas() {
            if i == 0 {
                return 0;
            }
            let primera = self.fila(0).map_or(0, |f| m.p(Self::alto(f, m)));
            let alto = self.fila(1).map_or(0, |f| m.p(Self::alto(f, m)));
            let despues: i32 = (n + 1..i).filter_map(|i| self.fila(i)).map(|f| m.p(Self::alto(f, m))).sum();
            return primera + alto * (i.min(n + 1) as i32 - 1) + despues;
        }
        self.sueltas().iter().take(i).map(|f| m.p(Self::alto(*f, m))).sum()
    }

    pub fn alto_total(&self, m: &Medidas) -> i32 {
        // Un respiro al final para que la última fila no quede pegada al borde.
        self.arriba(self.cuenta(), m) + m.p(12)
    }

    /// Fila que ocupa la altura `y`, contada desde el comienzo del contenido.
    pub fn en(&self, y: i32, m: &Medidas) -> usize {
        if let Some(n) = self.parejas() {
            let primera = self.arriba(1, m);
            let alto = (self.arriba(2, m) - primera).max(1);
            let i = if y < primera { 0 } else { 1 + ((y - primera) / alto) as usize };
            return if i <= n || self.sugeridas.is_none() {
                i
            } else {
                (n + 1..self.cuenta()).find(|i| y < self.arriba(i + 1, m)).unwrap_or(self.cuenta())
            };
        }
        let mut arriba = 0;
        let filas = self.sueltas();
        for (i, f) in filas.iter().enumerate() {
            arriba += m.p(Self::alto(*f, m));
            if y < arriba {
                return i;
            }
        }
        filas.len()
    }

    /// Filas que se pueden elegir con el teclado o el ratón.
    pub fn elegible(&self, i: usize) -> bool {
        matches!(
            self.fila(i),
            Some(
                Fila::Pista(_)
                    | Fila::Sugerida(_)
                    | Fila::Ficha(_)
                    | Fila::Propia(_)
                    | Fila::Resultado(..)
                    | Fila::VerMas(_)
                    | Fila::Ajuste(_)
            )
        )
    }

    pub fn pista(&self, fila: Fila) -> Option<&Pista> {
        match (fila, &self.contenido) {
            (Fila::Pista(i), Contenido::Pistas(l)) => l.pista(i),
            (Fila::Pista(i), Contenido::Cola(Some(c))) => c.get(i),
            (Fila::Sugerida(i), _) => self.sugeridas.as_ref()?.pista(i),
            (Fila::Resultado(Grupo::Pistas, i), Contenido::Busqueda(b)) => b.hallados.pistas.elementos.get(i),
            _ => None,
        }
    }

    pub fn ficha(&self, fila: Fila) -> Option<&Ficha> {
        match (fila, &self.contenido) {
            (Fila::Ficha(i), Contenido::Catalogo(l)) => l.fichas.get(i),
            (Fila::Propia(i), Contenido::Busqueda(b)) => b.propias.get(i),
            (Fila::Resultado(g, i), Contenido::Busqueda(b)) => match g {
                Grupo::Pistas => None,
                Grupo::Artistas => b.hallados.artistas.elementos.get(i),
                Grupo::Albumes => b.hallados.albumes.elementos.get(i),
                Grupo::Listas => b.hallados.listas.elementos.get(i),
            },
            _ => None,
        }
    }

    /// Dirección de lo abierto, si es algo que Spotify puede reproducir entero.
    pub fn uri(&self) -> Option<Uri> {
        match self.destino {
            Destino::MeGusta => Uri::leer(super::uri::ME_GUSTA),
            Destino::Ficha(uri) => Some(uri),
            _ => None,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::super::listas::pruebas::{pagina, pista};
    use super::super::modelo::Pagina;
    use super::*;

    const M: Medidas = Medidas { an: 700, al: 500, escala: 1.25 };

    #[test]
    fn las_filas_de_una_lista_larga() {
        let mut p = Panel::nuevo(Destino::MeGusta, 1);
        assert_eq!((p.cuenta(), p.fila(1)), (2, Some(Fila::Cargando)));
        let Contenido::Pistas(l) = &mut p.contenido else { panic!() };
        l.recibir(0, pagina(0, 5000));
        assert_eq!(p.cuenta(), 5001);
        assert_eq!(p.fila(0), Some(Fila::Cabecera));
        assert_eq!(p.fila(5000), Some(Fila::Pista(4999)));
        assert_eq!(p.fila(5001), None);
        for i in [0, 1, 2, 77, 4999] {
            assert_eq!(p.en(p.arriba(i, &M), &M), i);
            assert_eq!(p.en(p.arriba(i + 1, &M) - 1, &M), i);
        }
        assert!(p.elegible(1) && !p.elegible(0));
        assert_eq!(p.pista(Fila::Pista(7)), Some(&pista(7)));
    }

    #[test]
    fn las_sugeridas_van_despues_de_la_ultima() {
        use super::super::sugeridas::pruebas::{del_buscador, lista};
        let mut p = Panel::nuevo(Destino::MeGusta, 1);
        p.sugeridas = Some(Box::default());
        assert_eq!((p.cuenta(), p.donde_sugiere()), (2, None), "con la lista vacía no hay de dónde sacarlas");
        let Contenido::Pistas(l) = &mut p.contenido else { panic!() };
        l.recibir(0, lista(1..41));
        let s = p.sugeridas.as_mut().unwrap();
        let revisar = |p: &Panel, final_: &[Fila]| {
            assert_eq!(p.cuenta(), 41 + final_.len());
            assert_eq!(p.donde_sugiere(), Some(41));
            for (i, f) in final_.iter().enumerate() {
                assert_eq!(p.fila(41 + i), Some(*f));
            }
            assert_eq!(p.fila(p.cuenta()), None);
            for i in 0..p.cuenta() {
                assert_eq!(p.en(p.arriba(i, &M), &M), i);
                assert_eq!(p.en(p.arriba(i + 1, &M) - 1, &M), i);
            }
            assert_eq!(p.en(p.alto_total(&M), &M), p.cuenta());
        };
        let consultas = s.buscar(l, &mut 7);
        let cinco = [Fila::Sugeridas].into_iter().chain((0..5).map(Fila::Sugerida)).collect::<Vec<_>>();
        revisar(&p, &cinco);
        assert!(p.elegible(42) && !p.elegible(41) && p.pista(Fila::Sugerida(0)).is_none());
        for c in consultas {
            let (Contenido::Pistas(l), Some(s)) = (&p.contenido, &mut p.sugeridas) else { panic!() };
            s.llegaron(c.artista, c.desde, Ok(del_buscador(c.artista, c.desde)), l);
        }
        revisar(&p, &cinco);
        assert!(p.pista(Fila::Sugerida(4)).is_some());
        // Si no hay ninguna, se dice.
        p.sugeridas = Some(Box::default());
        let (Contenido::Pistas(l), Some(s)) = (&p.contenido, &mut p.sugeridas) else { panic!() };
        for c in s.buscar(l, &mut 7) {
            s.llegaron(c.artista, 0, Err(FallaApi::SinInternet), l);
        }
        revisar(&p, &[Fila::Sugeridas, Fila::SinSugeridas]);
    }

    #[test]
    fn lista_que_spotify_no_muestra() {
        let ver = |uri: &str, falla| {
            let mut p = Panel::nuevo(Destino::Ficha(Uri::leer(uri).unwrap()), 1);
            p.falla = Some(falla);
            p.solo_se_escucha()
        };
        let (lista, album) =
            ("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M", "spotify:album:4aawyAB9vmqN3uQ7FjRGTy");
        assert!(ver(lista, FallaApi::NoExiste));
        assert!(ver(lista, FallaApi::Rechazada(403, "Forbidden".into())));
        assert!(!ver(lista, FallaApi::SinInternet));
        assert!(!ver(album, FallaApi::NoExiste));
    }

    #[test]
    fn vacia_y_con_falla() {
        let mut p = Panel::nuevo(Destino::Cola, 1);
        p.contenido = Contenido::Cola(Some(vec![]));
        assert_eq!(p.fila(1), Some(Fila::Vacio));
        p.falla = Some(FallaApi::SinInternet);
        assert_eq!(p.fila(1), Some(Fila::Falla));
        assert_eq!(p.en(10_000, &M), p.cuenta());
    }

    #[test]
    fn los_resultados_se_despliegan_de_a_poco() {
        let mut b = Busqueda::nueva("algo", vec![]);
        assert_eq!(b.filas(), [Fila::Cargando]);
        let diez = |desde: usize| Pagina::de((desde..desde + 10).map(pista).collect(), 25);
        b.recibir(None, Resultados { pistas: diez(0), ..Default::default() });
        assert_eq!(b.filas().len(), 1 + 6 + 1);
        assert_eq!(b.ver_mas(Grupo::Pistas), Some(10), "pide 10 más para llegar a 16");
        assert_eq!(b.visibles(Grupo::Pistas), 10);
        b.recibir(Some(Grupo::Pistas), Resultados { pistas: diez(10), ..Default::default() });
        assert_eq!(b.visibles(Grupo::Pistas), 16);
        assert_eq!(b.ver_mas(Grupo::Pistas), Some(20));
        b.recibir(Some(Grupo::Pistas), Resultados::default());
        assert!(!b.hay_mas(Grupo::Pistas), "una página vacía cierra el grupo");
        let sin_nada = Busqueda { respondida: true, ..Default::default() };
        assert_eq!(sin_nada.filas(), [Fila::Vacio]);
    }

    #[test]
    fn recuerda_solo_lo_que_se_puede_reabrir() {
        let uri = Uri::leer("spotify:album:4aawyAB9vmqN3uQ7FjRGTy").unwrap();
        assert_eq!(Destino::leer(&Destino::Ficha(uri).a_texto().unwrap()), Destino::Ficha(uri));
        assert_eq!(Destino::Consumo.a_texto(), None);
        assert_eq!(Destino::leer("spotify:track:4aawyAB9vmqN3uQ7FjRGTy"), Destino::MeGusta);
        assert_eq!(Destino::leer(""), Destino::MeGusta);
    }
}
