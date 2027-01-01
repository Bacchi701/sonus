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

/// Canciones de un artista. El nombre va entre comillas, para que lo tome completo.
pub fn canciones_de(artista: &str, desde: u32) -> Peticion {
    buscar(&format!("artist:\"{}\"", artista.replace('"', " ")), "track", desde)
}

pub fn cola() -> Peticion {
    get("/v1/me/player/queue".into())
}

pub fn dispositivos() -> Peticion {
    get("/v1/me/player/devices".into())
}

/// Quién es la persona. Sirve para saber cuáles playlists son suyas.
pub fn usuario() -> Peticion {
    get("/v1/me".into())
}

/// Lo que se puede preguntar de una vez en `estan_guardadas`.
pub const POR_CONSULTA_GUARDADAS: usize = 40;

pub fn estan_guardadas(uris: &[Uri]) -> Peticion {
    let uris: Vec<String> = uris.iter().map(Uri::to_string).collect();
    get(format!("/v1/me/library/contains?uris={}", porcentaje(&uris.join(","))))
}

/// Como lo va a guardar Spotify, que no acepta nombres más largos.
pub fn nombre_de_lista(escrito: &str) -> String {
    let nombre: String = escrito.trim().chars().take(100).collect();
    nombre.trim_end().into()
}

/// La crea privada, como cualquier cosa que se arma para uno.
pub fn crear_lista(nombre: &str) -> Peticion {
    Peticion {
        metodo: Metodo::Post,
        ruta: "/v1/me/playlists".into(),
        cuerpo: Some(Escritor::nuevo().texto("name", nombre).logico("public", false).fin()),
    }
}

pub fn renombrar_lista(lista: &Uri, nombre: &str) -> Peticion {
    Peticion {
        metodo: Metodo::Put,
        ruta: format!("/v1/playlists/{}", lista.id.como_texto()),
        cuerpo: Some(Escritor::nuevo().texto("name", nombre).fin()),
    }
}

pub fn agregar_a_lista(lista: &Uri, pista: &Uri) -> Peticion {
    Peticion {
        metodo: Metodo::Post,
        ruta: format!("/v1/playlists/{}/items", lista.id.como_texto()),
        cuerpo: Some(Escritor::nuevo().textos("uris", [pista.to_string().as_str()]).fin()),
    }
}

/// Si la canción está repetida, salen todas las copias.
pub fn quitar_de_lista(lista: &Uri, pista: &Uri) -> Peticion {
    let una = Escritor::nuevo().texto("uri", &pista.to_string()).fin();
    Peticion {
        metodo: Metodo::Delete,
        ruta: format!("/v1/playlists/{}/items", lista.id.como_texto()),
        cuerpo: Some(Escritor::nuevo().crudo("items", &format!("[{una}]")).fin()),
    }
}

/// Guarda algo en la biblioteca o lo saca de ella. Spotify borra las playlists propias sacándolas.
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
    "playlist-modify-private",     // crear, cambiar y borrar sus playlists
    "playlist-modify-public",      // lo mismo en las que son públicas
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
    fn cambios_en_una_playlist() {
        let (lista, pista) = (Uri::leer(LISTA).unwrap(), Uri::leer(PISTA).unwrap());
        let p = agregar_a_lista(&lista, &pista);
        assert_eq!((p.metodo, p.ruta.as_str()), (Metodo::Post, "/v1/playlists/3cEYpjA9oz9GiPac4AsH4n/items"));
        assert_eq!(p.cuerpo.unwrap(), format!(r#"{{"uris":["{PISTA}"]}}"#));
        let q = quitar_de_lista(&lista, &pista);
        assert_eq!((q.metodo, q.ruta), (Metodo::Delete, p.ruta));
        assert_eq!(q.cuerpo.unwrap(), format!(r#"{{"items":[{{"uri":"{PISTA}"}}]}}"#));
        let c = crear_lista("Un \"asado\"");
        assert_eq!((c.metodo, c.ruta.as_str()), (Metodo::Post, "/v1/me/playlists"));
        assert_eq!(c.cuerpo.unwrap(), r#"{"name":"Un \"asado\"","public":false}"#);
        // Sin decir si es pública, para que siga como estaba.
        let r = renombrar_lista(&lista, "Ñandú");
        assert_eq!((r.metodo, r.ruta.as_str()), (Metodo::Put, "/v1/playlists/3cEYpjA9oz9GiPac4AsH4n"));
        assert_eq!(r.cuerpo.unwrap(), r#"{"name":"Ñandú"}"#);
        let e = guardar(&lista, false);
        assert_eq!(e.ruta, "/v1/me/library?uris=spotify%3Aplaylist%3A3cEYpjA9oz9GiPac4AsH4n");
    }

    #[test]
    fn un_nombre_queda_como_lo_guarda_spotify() {
        assert_eq!(nombre_de_lista("  Para el asado \n"), "Para el asado");
        assert_eq!(nombre_de_lista(&"ñ".repeat(300)).chars().count(), 100);
        assert_eq!(nombre_de_lista(&format!("{} b", "a".repeat(99))), "a".repeat(99));
        assert_eq!(nombre_de_lista(" \t "), "");
    }

    #[test]
    fn se_pregunta_por_varias_guardadas_a_la_vez() {
        let pista = Uri::leer(PISTA).unwrap();
        assert_eq!(
            estan_guardadas(&[pista, pista]).ruta,
            "/v1/me/library/contains?uris=spotify%3Atrack%3A2JRo0gjbX4GrCqBYdRohoo%2Cspotify%3Atrack%3A2JRo0gjbX4GrCqBYdRohoo"
        );
    }

    #[test]
    fn no_se_piden_permisos_de_mas() {
        assert_eq!(PERMISOS.len(), 9);
        let de_mas = ["email", "user-read-private", "follow-modify", "streaming", "ugc"];
        assert!(!PERMISOS.iter().any(|p| de_mas.iter().any(|d| p.contains(d))));
    }
}
