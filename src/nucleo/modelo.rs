//! Datos de la Web API en la forma compacta que usa la app.
//!
//! Se guarda lo justo para pintar una fila y poder reproducirla. Un detalle de una respuesta que
//! cambie de nombre o llegue nulo deja un campo vacío, nunca tumba la lista completa.

use super::json::{ErrorJson, Lector, Resultado, Tipo};
use super::tiempo;
use super::uri::{Clase, Id, Uri};

/// Imagen que se usa en las filas: la más chica que alcance para 40 puntos en pantallas densas.
const ANCHO_FILA: u32 = 60;
/// Imagen del encabezado y de lo que suena.
const ANCHO_GRANDE: u32 = 300;

/// Uno de los artistas de una canción.
#[derive(Debug, Clone, PartialEq)]
pub struct Autor {
    pub id: Id,
    pub nombre: Box<str>,
}

/// Una canción o un episodio dentro de una lista.
#[derive(Debug, Clone, PartialEq)]
pub struct Pista {
    pub uri: Option<Uri>,
    pub titulo: Box<str>,
    pub artistas: Box<str>,
    pub album: Box<str>,
    pub album_id: Option<Id>,
    /// El primero.
    pub artista_id: Option<Id>,
    /// Todos, solo si son varios. En `artistas` no se pueden separar: hay nombres que llevan coma.
    pub autores: Box<[Autor]>,
    pub duracion_ms: u32,
    pub explicita: bool,
    /// Falso si Spotify avisa que no se puede reproducir, o si es un archivo local.
    pub disponible: bool,
    /// Carátula chica. Las canciones de un álbum abierto no la traen.
    pub imagen: Box<str>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Imagenes {
    pub fila: Box<str>,
    pub grande: Box<str>,
}

/// Una playlist, un álbum o un artista en una lista.
#[derive(Debug, Clone, PartialEq)]
pub struct Ficha {
    pub uri: Uri,
    pub nombre: Box<str>,
    pub detalle: Box<str>,
    pub imagenes: Imagenes,
    pub total: u32,
    /// Identificador de quien creó la playlist. Vacío en lo demás.
    pub dueno: Box<str>,
    /// La playlist la pueden cambiar varias personas.
    pub compartida: bool,
}

impl Ficha {
    /// Es una playlist que creó esta persona. Solo ella puede cambiarle el nombre.
    pub fn es_de(&self, usuario: &str) -> bool {
        self.uri.clase == Clase::Lista && !usuario.is_empty() && *self.dueno == *usuario
    }

    /// Es una playlist y esta persona puede cambiar sus canciones.
    pub fn se_puede_cambiar(&self, usuario: &str) -> bool {
        self.uri.clase == Clase::Lista && self.compartida || self.es_de(usuario)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pagina<T> {
    pub elementos: Vec<T>,
    /// Cuántos venían, contando los que Spotify manda vacíos porque no los muestra a otras apps. La
    /// página siguiente empieza después de todos ellos.
    pub recibidos: u32,
    pub total: u32,
    /// Para las listas que avanzan con marcador en vez de posición (artistas seguidos).
    pub siguiente: Option<Box<str>>,
}

impl<T> Default for Pagina<T> {
    fn default() -> Self {
        Self { elementos: Vec::new(), recibidos: 0, total: 0, siguiente: None }
    }
}

#[cfg(test)]
impl<T> Pagina<T> {
    pub fn de(elementos: Vec<T>, total: u32) -> Self {
        Self { recibidos: elementos.len() as u32, elementos, total, siguiente: None }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Resultados {
    pub pistas: Pagina<Pista>,
    pub artistas: Pagina<Ficha>,
    pub albumes: Pagina<Ficha>,
    pub listas: Pagina<Ficha>,
}

fn caja(l: &mut Lector) -> Resultado<Box<str>> {
    Ok(l.texto()?.into())
}

/// Las imágenes vienen de mayor a menor. Las que sube una persona a su playlist no traen tamaño.
fn imagenes(l: &mut Lector) -> Resultado<Imagenes> {
    let mut todas: Vec<(u32, Box<str>)> = Vec::new();
    l.lista(|l| {
        let mut una = (0, Box::default());
        l.objeto(|l, clave| {
            match clave {
                "url" => una.1 = caja(l)?,
                "width" => una.0 = l.natural()?,
                _ => l.saltar()?,
            }
            Ok(())
        })?;
        if !una.1.is_empty() {
            todas.push(una);
        }
        Ok(())
    })?;
    let elegir = |ancho: u32| -> Box<str> {
        todas
            .iter()
            .filter(|(a, _)| *a >= ancho)
            .min_by_key(|(a, _)| *a)
            .or_else(|| todas.iter().max_by_key(|(a, _)| *a))
            .map(|(_, u)| u.clone())
            .unwrap_or_default()
    };
    Ok(Imagenes { fila: elegir(ANCHO_FILA), grande: elegir(ANCHO_GRANDE) })
}

/// Nombres separados por coma, y cada uno con su identificador.
fn artistas(l: &mut Lector) -> Resultado<(String, Vec<Autor>)> {
    let mut nombres = String::new();
    let mut autores = Vec::new();
    l.lista(|l| {
        let mut nombre: Box<str> = Box::default();
        let mut id = None;
        l.objeto(|l, clave| {
            match clave {
                "name" => nombre = caja(l)?,
                "id" => id = Id::leer(&l.texto()?),
                _ => l.saltar()?,
            }
            Ok(())
        })?;
        if !nombre.is_empty() {
            if !nombres.is_empty() {
                nombres.push_str(", ");
            }
            nombres.push_str(&nombre);
        }
        autores.extend(id.map(|id| Autor { id, nombre }));
        Ok(())
    })?;
    Ok((nombres, autores))
}

/// Lee una canción o un episodio. `None` si viene nulo, como pasa con lo que Spotify retiró.
fn pista(l: &mut Lector) -> Resultado<Option<Pista>> {
    if l.tipo()? != Tipo::Objeto {
        l.saltar()?;
        return Ok(None);
    }
    let mut p = Pista {
        uri: None,
        titulo: Box::default(),
        artistas: Box::default(),
        album: Box::default(),
        album_id: None,
        artista_id: None,
        autores: Box::default(),
        duracion_ms: 0,
        explicita: false,
        disponible: true,
        imagen: Box::default(),
    };
    let mut programa: Box<str> = Box::default();
    l.objeto(|l, clave| {
        match clave {
            "uri" => p.uri = Uri::leer(&l.texto()?),
            "name" => p.titulo = caja(l)?,
            "duration_ms" => p.duracion_ms = l.natural()?,
            "explicit" => p.explicita = l.logico()?,
            "is_playable" => p.disponible &= l.logico()?,
            "is_local" => p.disponible &= !l.logico()?,
            "restrictions" => p.disponible &= l.tipo()? != Tipo::Objeto || !restringida(l)?,
            "artists" => {
                let (nombres, autores) = artistas(l)?;
                p.artistas = nombres.into();
                p.artista_id = autores.first().map(|a| a.id);
                if autores.len() > 1 {
                    p.autores = autores.into();
                }
            }
            "album" => l.objeto(|l, clave| {
                match clave {
                    "name" => p.album = caja(l)?,
                    "id" => p.album_id = Id::leer(&l.texto()?),
                    "images" => p.imagen = imagenes(l)?.fila,
                    _ => l.saltar()?,
                }
                Ok(())
            })?,
            // Los episodios traen la suya.
            "images" => p.imagen = imagenes(l)?.fila,
            "show" => l.objeto(|l, clave| {
                if clave == "name" {
                    programa = caja(l)?;
                    Ok(())
                } else {
                    l.saltar()
                }
            })?,
            _ => l.saltar()?,
        }
        Ok(())
    })?;
    if p.artistas.is_empty() {
        p.artistas = programa;
    }
    p.disponible &= p.uri.is_some();
    Ok(Some(p))
}

/// `restrictions` puede venir nulo o vacío: solo cuenta si trae un motivo.
fn restringida(l: &mut Lector) -> Resultado<bool> {
    let mut motivo = false;
    l.objeto(|l, clave| {
        if clave == "reason" {
            motivo = !l.texto()?.is_empty();
            Ok(())
        } else {
            l.saltar()
        }
    })?;
    Ok(motivo)
}

/// Lee una playlist, un álbum o un artista. El detalle se arma según lo que sea.
fn ficha(l: &mut Lector) -> Resultado<Option<Ficha>> {
    if l.tipo()? != Tipo::Objeto {
        l.saltar()?;
        return Ok(None);
    }
    let mut uri = None;
    let mut nombre: Box<str> = Box::default();
    let mut fotos = Imagenes::default();
    let mut autores = String::new();
    let mut anio = String::new();
    let mut dueno = String::new();
    let mut dueno_id: Box<str> = Box::default();
    let mut compartida = false;
    let mut total = None;
    l.objeto(|l, clave| {
        match clave {
            "uri" => uri = Uri::leer(&l.texto()?),
            "name" => nombre = caja(l)?,
            "images" => fotos = imagenes(l)?,
            "artists" => autores = artistas(l)?.0,
            "release_date" => anio = l.texto()?.chars().take(4).collect(),
            "total_tracks" => total = Some(l.natural()?),
            // Las playlists traen aquí cuántas canciones tienen. Antes se llamaba `tracks`.
            "items" | "tracks" => l.objeto(|l, clave| {
                if clave == "total" {
                    total = Some(l.natural()?);
                    Ok(())
                } else {
                    l.saltar()
                }
            })?,
            "owner" => l.objeto(|l, clave| {
                match clave {
                    "display_name" => dueno = l.texto()?.into_owned(),
                    "id" => dueno_id = caja(l)?,
                    _ => l.saltar()?,
                }
                Ok(())
            })?,
            "collaborative" => compartida = l.logico()?,
            _ => l.saltar()?,
        }
        Ok(())
    })?;
    let Some(uri) = uri else { return Ok(None) };
    let detalle = match uri.clase {
        Clase::Album => {
            if anio.is_empty() {
                autores
            } else {
                format!("{autores}, {anio}")
            }
        }
        // De las listas que arma Spotify no se sabe cuántas canciones tienen.
        Clase::Lista => match total.filter(|n| *n > 0 || dueno != "Spotify") {
            Some(n) if dueno.is_empty() => tiempo::canciones(n),
            Some(n) => format!("De {dueno}, {}", tiempo::canciones(n)),
            None if dueno.is_empty() => "Playlist".into(),
            None => format!("De {dueno}"),
        },
        _ => "Artista".into(),
    };
    Ok(Some(Ficha {
        uri,
        nombre,
        detalle: detalle.into(),
        imagenes: fotos,
        total: total.unwrap_or(0),
        dueno: dueno_id,
        compartida,
    }))
}

/// Lee una página. `cada` recibe un elemento de `items` y devuelve `None` para descartarlo.
fn pagina<T>(
    l: &mut Lector,
    mut cada: impl FnMut(&mut Lector) -> Resultado<Option<T>>,
) -> Resultado<Pagina<T>> {
    let mut p = Pagina::default();
    l.objeto(|l, clave| {
        match clave {
            "items" => l.lista(|l| {
                p.elementos.extend(cada(l)?);
                p.recibidos += 1;
                Ok(())
            })?,
            "total" => p.total = l.natural()?,
            "cursors" => l.objeto(|l, clave| {
                if clave == "after" {
                    let despues = caja(l)?;
                    p.siguiente = (!despues.is_empty()).then_some(despues);
                    Ok(())
                } else {
                    l.saltar()
                }
            })?,
            _ => l.saltar()?,
        }
        Ok(())
    })?;
    Ok(p)
}

fn completo<T>(datos: &[u8], leer: impl FnOnce(&mut Lector) -> Resultado<T>) -> Resultado<T> {
    let mut l = Lector::nuevo(datos);
    let valor = leer(&mut l)?;
    l.terminar()?;
    Ok(valor)
}

/// Lee un elemento envuelto, como `{"added_at": …, "track": {…}}`.
fn envuelto<T>(
    l: &mut Lector,
    claves: &[&str],
    mut leer: impl FnMut(&mut Lector) -> Resultado<Option<T>>,
) -> Resultado<Option<T>> {
    let mut dentro = None;
    l.objeto(|l, clave| {
        if claves.contains(&clave) {
            // Durante la transición de la API pueden venir el nombre viejo y el nuevo a la vez.
            if let Some(valor) = leer(l)? {
                dentro = Some(valor);
            }
            Ok(())
        } else {
            l.saltar()
        }
    })?;
    Ok(dentro)
}

/// Fila que ocupa el lugar de algo que Spotify retiró, para que las posiciones sigan calzando.
fn hueco() -> Pista {
    Pista {
        uri: None,
        titulo: "Canción no disponible".into(),
        artistas: Box::default(),
        album: Box::default(),
        album_id: None,
        artista_id: None,
        autores: Box::default(),
        duracion_ms: 0,
        explicita: false,
        disponible: false,
        imagen: Box::default(),
    }
}

/// `/me/playlists`, `/artists/{id}/albums`.
pub fn fichas(datos: &[u8]) -> Resultado<Pagina<Ficha>> {
    completo(datos, |l| pagina(l, ficha))
}

/// `/albums/{id}`, `/artists/{id}`, `/playlists/{id}`: solo lo que va en el encabezado.
pub fn una_ficha(datos: &[u8]) -> Resultado<Ficha> {
    completo(datos, ficha)?.ok_or(ErrorJson::FinInesperado)
}

/// `/me`: el identificador de la cuenta, el mismo que traen las playlists en su dueño.
pub fn usuario(datos: &[u8]) -> Resultado<String> {
    completo(datos, |l| {
        let mut id = String::new();
        l.objeto(|l, clave| {
            if clave == "id" {
                id = l.texto()?.into_owned();
                Ok(())
            } else {
                l.saltar()
            }
        })?;
        Ok(id)
    })
}

/// `/me/albums`: cada álbum viene envuelto con la fecha en que se guardó.
pub fn albumes_guardados(datos: &[u8]) -> Resultado<Pagina<Ficha>> {
    completo(datos, |l| pagina(l, |l| envuelto(l, &["album"], ficha)))
}

/// `/me/following?type=artist`.
pub fn artistas_seguidos(datos: &[u8]) -> Resultado<Pagina<Ficha>> {
    completo(datos, |l| {
        let mut p = Pagina::default();
        l.objeto(|l, clave| {
            if clave == "artists" {
                p = pagina(l, ficha)?;
                Ok(())
            } else {
                l.saltar()
            }
        })?;
        Ok(p)
    })
}

/// `/me/tracks` y `/playlists/{id}/items`.
pub fn pistas_envueltas(datos: &[u8]) -> Resultado<Pagina<Pista>> {
    completo(datos, |l| {
        pagina(l, |l| Ok(Some(envuelto(l, &["item", "track"], pista)?.unwrap_or_else(hueco))))
    })
}

/// `/albums/{id}/tracks`.
pub fn pistas_de_album(datos: &[u8]) -> Resultado<Pagina<Pista>> {
    completo(datos, |l| pagina(l, |l| Ok(Some(pista(l)?.unwrap_or_else(hueco)))))
}

/// `/search`.
pub fn resultados(datos: &[u8]) -> Resultado<Resultados> {
    completo(datos, |l| {
        let mut r = Resultados::default();
        l.objeto(|l, clave| {
            match clave {
                "tracks" => r.pistas = pagina(l, pista)?,
                "artists" => r.artistas = pagina(l, ficha)?,
                "albums" => r.albumes = pagina(l, ficha)?,
                "playlists" => r.listas = pagina(l, ficha)?,
                _ => l.saltar()?,
            }
            Ok(())
        })?;
        Ok(r)
    })
}

/// `/me/player/queue`: lo que viene después de lo que suena.
pub fn cola(datos: &[u8]) -> Resultado<Vec<Pista>> {
    completo(datos, |l| {
        let mut siguientes = Vec::new();
        l.objeto(|l, clave| {
            if clave != "queue" {
                return l.saltar();
            }
            l.lista(|l| {
                siguientes.extend(pista(l)?);
                Ok(())
            })
        })?;
        Ok(siguientes)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dispositivo {
    pub id: String,
    pub nombre: String,
    /// La cuenta suena ahí.
    pub activo: bool,
}

/// `/me/player/devices`.
pub fn dispositivos(datos: &[u8]) -> Resultado<Vec<Dispositivo>> {
    completo(datos, |l| {
        let mut todos = Vec::new();
        l.objeto(|l, clave| {
            if clave != "devices" {
                return l.saltar();
            }
            l.lista(|l| {
                let mut d = Dispositivo { id: String::new(), nombre: String::new(), activo: false };
                l.objeto(|l, clave| {
                    match clave {
                        "id" => d.id = l.texto()?.into_owned(),
                        "name" => d.nombre = l.texto()?.into_owned(),
                        "is_active" => d.activo = l.logico()?,
                        _ => l.saltar()?,
                    }
                    Ok(())
                })?;
                if !d.id.is_empty() {
                    todos.push(d);
                }
                Ok(())
            })
        })?;
        Ok(todos)
    })
}

/// `/me/library/contains`.
pub fn guardadas(datos: &[u8]) -> Resultado<Vec<bool>> {
    completo(datos, |l| {
        let mut todas = Vec::new();
        l.lista(|l| {
            todas.push(l.logico()?);
            Ok(())
        })?;
        Ok(todas)
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Permiso {
    pub acceso: String,
    /// Vacío si Spotify no mandó uno nuevo: sigue valiendo el anterior.
    pub renovacion: String,
    pub segundos: u32,
}

/// Respuesta de `accounts.spotify.com/api/token`.
pub fn permiso(datos: &[u8]) -> Resultado<Permiso> {
    completo(datos, |l| {
        let mut p = Permiso::default();
        l.objeto(|l, clave| {
            match clave {
                "access_token" => p.acceso = l.texto()?.into_owned(),
                "refresh_token" => p.renovacion = l.texto()?.into_owned(),
                "expires_in" => p.segundos = l.natural()?,
                _ => l.saltar()?,
            }
            Ok(())
        })?;
        Ok(p)
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Falla {
    pub codigo: String,
    pub mensaje: String,
}

/// Lee un error de Spotify. La Web API y el servicio de cuentas usan formas distintas.
pub fn falla(datos: &[u8]) -> Falla {
    let mut f = Falla::default();
    let mut l = Lector::nuevo(datos);
    let _ = l.objeto(|l, clave| {
        match clave {
            "error" if l.tipo()? == Tipo::Texto => f.codigo = l.texto()?.into_owned(),
            "error" => l.objeto(|l, clave| {
                match clave {
                    "reason" => f.codigo = l.texto()?.into_owned(),
                    "message" => f.mensaje = l.texto()?.into_owned(),
                    _ => l.saltar()?,
                }
                Ok(())
            })?,
            "error_description" => f.mensaje = l.texto()?.into_owned(),
            "reason" => f.codigo = l.texto()?.into_owned(),
            _ => l.saltar()?,
        }
        Ok(())
    });
    f
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const LISTAS: &str = r#"{"href":"x","limit":50,"next":null,"offset":0,"previous":null,"total":3,"items":[
      {"collaborative":false,"id":"3cEYpjA9oz9GiPac4AsH4n","name":"Para manejar","uri":"spotify:playlist:3cEYpjA9oz9GiPac4AsH4n",
       "owner":{"display_name":"Violeta","id":"b"},"images":[{"url":"https://m/640","height":640,"width":640},{"url":"https://m/300","height":300,"width":300},{"url":"https://m/60","height":60,"width":60}],
       "items":{"href":"y","total":120},"snapshot_id":"z"},
      {"name":"Foto propia","uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M","owner":{"display_name":null},"images":[{"url":"https://u/unica","height":null,"width":null}],"tracks":{"total":1}},
      null]}"#;

    #[test]
    fn lee_las_playlists() {
        let p = fichas(LISTAS.as_bytes()).unwrap();
        assert_eq!((p.total, p.recibidos), (3, 3));
        assert_eq!(p.elementos.len(), 2);
        let f = &p.elementos[0];
        assert_eq!(&*f.nombre, "Para manejar");
        assert_eq!(&*f.detalle, "De Violeta, 120 canciones");
        assert_eq!(&*f.imagenes.fila, "https://m/60");
        assert_eq!(&*f.imagenes.grande, "https://m/300");
        assert_eq!(&*p.elementos[1].detalle, "1 canción");
        assert_eq!(&*p.elementos[1].imagenes.fila, "https://u/unica");
    }

    #[test]
    fn no_inventa_cuantas_canciones_tiene_una_lista_de_spotify() {
        for items in ["", r#","items":null"#, r#","items":{"total":0}"#] {
            let lista = format!(
                r#"{{"name":"Mezcla","uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M","owner":{{"display_name":"Spotify"}}{items}}}"#
            );
            assert_eq!(&*una_ficha(lista.as_bytes()).unwrap().detalle, "De Spotify");
        }
        let mia = r#"{"name":"Por ordenar","uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M","owner":{"display_name":"Violeta"},"items":{"total":0}}"#;
        assert_eq!(&*una_ficha(mia.as_bytes()).unwrap().detalle, "De Violeta, 0 canciones");
    }

    const PISTA: &str = r#"{"name":"Gracias a la Vida","uri":"spotify:track:2JRo0gjbX4GrCqBYdRohoo","duration_ms":272000,"explicit":false,
      "type":"track","is_local":false,"artists":[{"name":"Violeta Parra","id":"0TnOYISbd1XYRBk9myaseg"},{"name":"Otra","id":"4tZwfgrHOc3mvqYlEYSvVi"}],
      "album":{"name":"Las Últimas Composiciones","id":"4aawyAB9vmqN3uQ7FjRGTy","images":[{"url":"https://i/640","width":640}]}}"#;

    #[test]
    fn lee_canciones_con_el_nombre_viejo_y_el_nuevo() {
        for clave in ["item", "track"] {
            let texto = format!(
                r#"{{"total":4,"items":[{{"added_at":"2024-01-01T00:00:00Z","{clave}":{PISTA}}},{{"{clave}":null}},
                {{"is_local":true,"{clave}":{{"name":"Local","uri":"spotify:local:a:b:c:100","is_local":true}}}},
                {{"{clave}":{{"name":"Bloqueada","uri":"spotify:track:2JRo0gjbX4GrCqBYdRohoo","is_playable":false,"restrictions":{{"reason":"market"}}}}}}]}}"#
            );
            let p = pistas_envueltas(texto.as_bytes()).unwrap();
            assert_eq!(p.elementos.len(), 4, "lo retirado deja un hueco para no correr las posiciones");
            let c = &p.elementos[0];
            assert_eq!(&*c.titulo, "Gracias a la Vida");
            assert_eq!(&*c.artistas, "Violeta Parra, Otra");
            assert_eq!(&*c.album, "Las Últimas Composiciones");
            assert_eq!(c.artista_id.unwrap().como_texto(), "0TnOYISbd1XYRBk9myaseg");
            assert_eq!(c.autores.iter().map(|a| &*a.nombre).collect::<Vec<_>>(), ["Violeta Parra", "Otra"]);
            assert_eq!(c.autores[1].id.como_texto(), "4tZwfgrHOc3mvqYlEYSvVi");
            assert_eq!(c.duracion_ms, 272_000);
            assert!(c.disponible);
            assert_eq!(
                p.elementos.iter().map(|p| p.disponible).collect::<Vec<_>>(),
                [true, false, false, false]
            );
        }
    }

    #[test]
    fn el_nombre_nuevo_y_el_viejo_juntos_no_se_estorban() {
        for texto in [
            format!(r#"{{"items":[{{"item":{PISTA},"track":null}}],"total":1}}"#),
            format!(r#"{{"items":[{{"track":null,"item":{PISTA}}}],"total":1}}"#),
        ] {
            assert!(pistas_envueltas(texto.as_bytes()).unwrap().elementos[0].disponible);
        }
    }

    #[test]
    fn con_un_solo_artista_no_se_repite() {
        let una = r#"{"items":[{"track":{"name":"A","uri":"spotify:track:2JRo0gjbX4GrCqBYdRohoo",
            "artists":[{"id":"0TnOYISbd1XYRBk9myaseg","name":"Emerson, Lake & Palmer"}]}}],"total":1}"#;
        let p = &pistas_envueltas(una.as_bytes()).unwrap().elementos[0];
        assert_eq!((&*p.artistas, p.autores.len()), ("Emerson, Lake & Palmer", 0));
        assert!(p.artista_id.is_some());
    }

    #[test]
    fn se_sabe_que_playlists_se_pueden_cambiar() {
        let de = |dueno: &str, compartida: bool| {
            let texto = format!(
                r#"{{"name":"A","uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M","collaborative":{compartida},
                "owner":{{"id":"{dueno}","display_name":"Alguien"}},"items":{{"total":3}}}}"#
            );
            una_ficha(texto.as_bytes()).unwrap()
        };
        assert!(de("violeta", false).se_puede_cambiar("violeta"));
        assert!(!de("otra", false).se_puede_cambiar("violeta"));
        assert!(de("otra", true).se_puede_cambiar("violeta"));
        assert!(de("violeta", false).es_de("violeta") && !de("otra", true).es_de("violeta"));
        // Mientras no se sabe quién es, no se ofrece lo que quizás no puede.
        assert!(!de("violeta", false).se_puede_cambiar("") && !de("", false).se_puede_cambiar(""));
        assert!(!de("", false).es_de(""));
        let album = r#"{"name":"A","uri":"spotify:album:4aawyAB9vmqN3uQ7FjRGTy"}"#;
        assert!(!una_ficha(album.as_bytes()).unwrap().se_puede_cambiar(""));
        assert_eq!(usuario(br#"{"display_name":"V","id":"violeta","images":[]}"#).unwrap(), "violeta");
    }

    #[test]
    fn lee_albumes_artistas_y_busqueda() {
        let album = r#"{"album_type":"album","total_tracks":14,"name":"Alturas","uri":"spotify:album:4aawyAB9vmqN3uQ7FjRGTy",
            "release_date":"1981-12","artists":[{"name":"Los Jaivas"}],"images":[],"tracks":{"total":14,"items":[{"name":"no se usa"}]}}"#;
        let p = albumes_guardados(
            format!(r#"{{"total":1,"items":[{{"added_at":"x","album":{album}}}]}}"#).as_bytes(),
        );
        let p = p.unwrap();
        assert_eq!(&*p.elementos[0].detalle, "Los Jaivas, 1981");
        assert_eq!(p.elementos[0].total, 14);

        let artista = r#"{"name":"Mon Laferte","uri":"spotify:artist:4boI7bJtmB1L3b1cuL75Zr","images":[{"url":"https://a/320","width":320},{"url":"https://a/160","width":160}]}"#;
        let p = artistas_seguidos(
            format!(r#"{{"artists":{{"items":[{artista}],"cursors":{{"after":"abc"}},"total":20}}}}"#)
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(p.siguiente.as_deref(), Some("abc"));
        assert_eq!(&*p.elementos[0].imagenes.fila, "https://a/160");
        assert_eq!(&*p.elementos[0].imagenes.grande, "https://a/320");
        assert_eq!(&*p.elementos[0].detalle, "Artista");

        let r = resultados(
            format!(r#"{{"tracks":{{"total":900,"items":[{PISTA}]}},"artists":{{"total":1,"items":[{artista}]}},"albums":{{"total":1,"items":[{album}]}},"playlists":{{"total":2,"items":[null]}}}}"#)
                .as_bytes(),
        )
        .unwrap();
        assert_eq!((r.pistas.total, r.pistas.elementos.len()), (900, 1));
        assert_eq!(
            (r.artistas.elementos.len(), r.albumes.elementos.len(), r.listas.elementos.len()),
            (1, 1, 0)
        );
    }

    #[test]
    fn lee_cola_dispositivos_y_guardadas() {
        let c = cola(format!(r#"{{"currently_playing":{PISTA},"queue":[{PISTA},null,{PISTA}]}}"#).as_bytes())
            .unwrap();
        assert_eq!(c.len(), 2);
        let d = dispositivos(br#"{"devices":[{"id":null,"name":"Web"},{"id":"abc","is_active":true,"name":"Sonus","type":"Speaker"}]}"#);
        assert_eq!(d.unwrap(), [Dispositivo { id: "abc".into(), nombre: "Sonus".into(), activo: true }]);
        assert_eq!(guardadas(b"[true,false]").unwrap(), [true, false]);
    }

    #[test]
    fn lee_permisos_y_errores() {
        let p = permiso(br#"{"access_token":"A","token_type":"Bearer","scope":"s","expires_in":3600,"refresh_token":"R"}"#);
        assert_eq!(p.unwrap(), Permiso { acceso: "A".into(), renovacion: "R".into(), segundos: 3600 });
        assert_eq!(
            falla(br#"{"error":"invalid_grant","error_description":"Refresh token expired"}"#),
            Falla { codigo: "invalid_grant".into(), mensaje: "Refresh token expired".into() }
        );
        assert_eq!(
            falla(br#"{"error":{"status":429,"message":"Too many","reason":"QUOTA_EXCEEDED"}}"#),
            Falla { codigo: "QUOTA_EXCEEDED".into(), mensaje: "Too many".into() }
        );
        assert_eq!(falla(b"<html>"), Falla::default());
        assert_eq!(falla(b""), Falla::default());
    }

    #[test]
    fn una_respuesta_cortada_es_un_error() {
        assert!(fichas(&LISTAS.as_bytes()[..200]).is_err());
        assert!(fichas(b"").is_err());
    }
}
