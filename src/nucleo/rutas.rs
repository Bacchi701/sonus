//! Direcciones de la Web API. Un solo lugar para revisar qué se le pide a Spotify.

use super::codificar::{formulario, porcentaje};
use super::json::Escritor;
use super::uri::{Clase, Id, Uri};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metodo {
    Get,
    Post,
    Put,
    Delete,
}

impl Metodo {
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peticion {
    pub metodo: Metodo,
    pub ruta: String,
    pub cuerpo: Option<String>,
}

fn get(ruta: String) -> Peticion {
    Peticion { metodo: Metodo::Get, ruta, cuerpo: None }
}

/// Elementos por página. Son los máximos de Spotify, salvo en los álbumes guardados: cada uno trae
/// todas sus canciones y 50 juntos pasarían de un megabyte.
pub const POR_PAGINA_LISTAS: u32 = 50;
pub const POR_PAGINA_ALBUMES: u32 = 20;
pub const POR_PAGINA_ARTISTAS: u32 = 50;
pub const POR_PAGINA_PISTAS: u32 = 50;
pub const POR_PAGINA_CATALOGO: u32 = 10;
/// La búsqueda no entrega nada más allá de aquí.
pub const TOPE_BUSQUEDA: u32 = 1000;

pub fn perfil() -> Peticion {
    get("/v1/me".into())
}

pub fn listas(desde: u32) -> Peticion {
    get(format!("/v1/me/playlists?limit={POR_PAGINA_LISTAS}&offset={desde}"))
}

pub fn albumes(desde: u32) -> Peticion {
    get(format!("/v1/me/albums?limit={POR_PAGINA_ALBUMES}&offset={desde}"))
}

pub fn artistas(despues: Option<&str>) -> Peticion {
    let mut ruta = format!("/v1/me/following?type=artist&limit={POR_PAGINA_ARTISTAS}");
    if let Some(marcador) = despues {
        ruta.push_str("&after=");
        ruta.push_str(&porcentaje(marcador));
    }
    get(ruta)
}

pub fn me_gusta(desde: u32) -> Peticion {
    get(format!("/v1/me/tracks?limit={POR_PAGINA_PISTAS}&offset={desde}"))
}

pub fn pistas_de_lista(id: Id, desde: u32) -> Peticion {
    let id = id.como_texto();
    get(format!(
        "/v1/playlists/{id}/items?limit={POR_PAGINA_PISTAS}&offset={desde}&additional_types=track,episode"
    ))
}

pub fn pistas_de_album(id: Id, desde: u32) -> Peticion {
    get(format!("/v1/albums/{}/tracks?limit={POR_PAGINA_PISTAS}&offset={desde}", id.como_texto()))
}

pub fn albumes_de_artista(id: Id, desde: u32) -> Peticion {
    let id = id.como_texto();
    get(format!(
        "/v1/artists/{id}/albums?include_groups=album,single&limit={POR_PAGINA_CATALOGO}&offset={desde}"
    ))
}

/// Nombre, autor e imagen de algo que se abre sin pasar por la biblioteca. `None` si no aplica.
pub fn encabezado(uri: &Uri) -> Option<Peticion> {
    let id = uri.id.como_texto();
    Some(get(match uri.clase {
        Clase::Album => format!("/v1/albums/{id}"),
        Clase::Artista => format!("/v1/artists/{id}"),
        Clase::Lista => {
            format!(
                "/v1/playlists/{id}?fields=uri,name,images,owner(display_name),items(total),tracks(total)"
            )
        }
        _ => return None,
    }))
}

/// `tipos` usa los nombres de Spotify: `track,artist,album,playlist`.
pub fn buscar(texto: &str, tipos: &str, desde: u32) -> Peticion {
    // Spotify rechaza consultas de más de 250 caracteres.
    let texto: String = texto.chars().take(250).collect();
    let q = formulario(&[("q", &texto), ("type", tipos)]);
    get(format!("/v1/search?{q}&limit={POR_PAGINA_CATALOGO}&offset={desde}"))
}

pub fn cola() -> Peticion {
    get("/v1/me/player/queue".into())
}

pub fn dispositivos() -> Peticion {
    get("/v1/me/player/devices".into())
}

pub fn esta_guardada(uri: &Uri) -> Peticion {
    get(format!("/v1/me/library/contains?uris={}", porcentaje(&uri.to_string())))
}

pub fn guardar(uri: &Uri, guardar: bool) -> Peticion {
    Peticion {
        metodo: if guardar { Metodo::Put } else { Metodo::Delete },
        ruta: format!("/v1/me/library?uris={}", porcentaje(&uri.to_string())),
        cuerpo: None,
    }
}

/// Por dónde empezar una lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desde {
    Comienzo,
    Pista(String),
    /// Solo sirve en álbumes y playlists.
    Posicion(u32),
}

/// Qué poner a sonar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Que {
    /// Una lista, álbum o artista.
    Contexto { uri: String, desde: Desde },
    /// Canciones sueltas, en este orden.
    Sueltas(Vec<String>),
}

pub fn reproducir(dispositivo: &str, que: &Que, posicion_ms: u32) -> Peticion {
    let mut cuerpo = match que {
        Que::Contexto { uri, desde } => {
            let cuerpo = Escritor::nuevo().texto("context_uri", uri);
            match desde {
                Desde::Comienzo => cuerpo,
                Desde::Pista(uri) => cuerpo.crudo("offset", &Escritor::nuevo().texto("uri", uri).fin()),
                Desde::Posicion(n) => {
                    cuerpo.crudo("offset", &Escritor::nuevo().numero("position", *n as i64).fin())
                }
            }
        }
        Que::Sueltas(uris) => Escritor::nuevo().textos("uris", uris.iter().map(String::as_str)),
    };
    if posicion_ms > 0 {
        cuerpo = cuerpo.numero("position_ms", posicion_ms as i64);
    }
    Peticion {
        metodo: Metodo::Put,
        ruta: format!("/v1/me/player/play?device_id={}", porcentaje(dispositivo)),
        cuerpo: Some(cuerpo.fin()),
    }
}

/// Permisos que se piden al iniciar sesión, y para qué se usa cada uno.
pub const PERMISOS: &[&str] = &[
    "playlist-read-private",       // ver las playlists privadas
    "playlist-read-collaborative", // ver las compartidas con otras personas
    "user-library-read",           // canciones y álbumes guardados
    "user-library-modify",         // botón de guardar
    "user-follow-read",            // artistas que sigue
    "user-read-playback-state",    // encontrar el motor entre los dispositivos y ver la cola
    "user-modify-playback-state",  // empezar una lista en una canción concreta
];

#[cfg(test)]
mod pruebas {
    use super::*;

    const LISTA: &str = "spotify:playlist:3cEYpjA9oz9GiPac4AsH4n";
    const PISTA: &str = "spotify:track:2JRo0gjbX4GrCqBYdRohoo";

    #[test]
    fn rutas_segun_la_referencia() {
        let id = Id::leer("3cEYpjA9oz9GiPac4AsH4n").unwrap();
        assert_eq!(listas(50).ruta, "/v1/me/playlists?limit=50&offset=50");
        assert_eq!(artistas(Some("a b")).ruta, "/v1/me/following?type=artist&limit=50&after=a%20b");
        assert_eq!(
            pistas_de_lista(id, 100).ruta,
            "/v1/playlists/3cEYpjA9oz9GiPac4AsH4n/items?limit=50&offset=100&additional_types=track,episode"
        );
        assert_eq!(
            buscar("los jaivas & más", "track,artist", 10).ruta,
            "/v1/search?q=los%20jaivas%20%26%20m%C3%A1s&type=track%2Cartist&limit=10&offset=10"
        );
        let g = guardar(&Uri::leer(PISTA).unwrap(), false);
        assert_eq!(
            (g.metodo, g.ruta.as_str()),
            (Metodo::Delete, "/v1/me/library?uris=spotify%3Atrack%3A2JRo0gjbX4GrCqBYdRohoo")
        );
    }

    #[test]
    fn la_busqueda_respeta_el_largo_maximo() {
        let larga = "ñ".repeat(400);
        assert_eq!(buscar(&larga, "track", 0).ruta.matches("%C3%B1").count(), 250);
    }

    #[test]
    fn cuerpos_de_reproducir() {
        let p = reproducir(
            "abc",
            &Que::Contexto { uri: LISTA.into(), desde: Desde::Pista(PISTA.into()) },
            12_000,
        );
        assert_eq!(p.ruta, "/v1/me/player/play?device_id=abc");
        assert_eq!(
            p.cuerpo.unwrap(),
            format!(r#"{{"context_uri":"{LISTA}","offset":{{"uri":"{PISTA}"}},"position_ms":12000}}"#)
        );
        let p = reproducir("abc", &Que::Sueltas(vec![PISTA.into(), PISTA.into()]), 0);
        assert_eq!(p.cuerpo.unwrap(), format!(r#"{{"uris":["{PISTA}","{PISTA}"]}}"#));
        let p = reproducir("abc", &Que::Contexto { uri: LISTA.into(), desde: Desde::Comienzo }, 0);
        assert_eq!(p.cuerpo.unwrap(), format!(r#"{{"context_uri":"{LISTA}"}}"#));
        let p = reproducir("abc", &Que::Contexto { uri: LISTA.into(), desde: Desde::Posicion(7) }, 0);
        assert_eq!(p.cuerpo.unwrap(), format!(r#"{{"context_uri":"{LISTA}","offset":{{"position":7}}}}"#));
    }

    #[test]
    fn no_se_piden_permisos_de_mas() {
        assert_eq!(PERMISOS.len(), 7);
        assert!(!PERMISOS.iter().any(|p| p.contains("email") || p.contains("playlist-modify")));
    }
}
