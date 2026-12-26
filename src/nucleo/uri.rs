//! Identificadores de Spotify guardados sin reservar memoria.

/// Un identificador de Spotify: siempre 22 letras o cifras.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Id([u8; 22]);

impl Id {
    pub fn leer(texto: &str) -> Option<Self> {
        let bytes: [u8; 22] = texto.as_bytes().try_into().ok()?;
        bytes.iter().all(u8::is_ascii_alphanumeric).then_some(Self(bytes))
    }

    pub fn como_texto(&self) -> &str {
        // Solo se construye con letras y cifras ASCII.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

impl std::fmt::Debug for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.como_texto())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Clase {
    Pista,
    Episodio,
    Album,
    Artista,
    Lista,
    Programa,
}

impl Clase {
    fn nombre(self) -> &'static str {
        match self {
            Self::Pista => "track",
            Self::Episodio => "episode",
            Self::Album => "album",
            Self::Artista => "artist",
            Self::Lista => "playlist",
            Self::Programa => "show",
        }
    }

    fn leer(texto: &str) -> Option<Self> {
        [Self::Pista, Self::Episodio, Self::Album, Self::Artista, Self::Lista, Self::Programa]
            .into_iter()
            .find(|c| c.nombre() == texto)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Uri {
    pub clase: Clase,
    pub id: Id,
}

/// Playlist con la que Spotify representa «Canciones que te gustan». Soloist no sabe abrir la forma
/// `spotify:user:…:collection`, pero sí esta.
pub const ME_GUSTA: &str = "spotify:playlist:37i9dQZF1F5p3rmiWPIYgZ";

impl Uri {
    pub fn nueva(clase: Clase, id: Id) -> Self {
        Self { clase, id }
    }

    /// Lee `spotify:track:…`. Los archivos locales y otras formas raras dan `None`.
    pub fn leer(texto: &str) -> Option<Self> {
        let mut partes = texto.split(':');
        if partes.next()? != "spotify" {
            return None;
        }
        let clase = Clase::leer(partes.next()?)?;
        let id = Id::leer(partes.next()?)?;
        partes.next().is_none().then_some(Self { clase, id })
    }

    /// Dirección pública, la que exige Spotify para enlazar de vuelta a su servicio.
    pub fn enlace(&self) -> String {
        format!("https://open.spotify.com/{}/{}", self.clase.nombre(), self.id.como_texto())
    }
}

impl std::fmt::Display for Uri {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "spotify:{}:{}", self.clase.nombre(), self.id.como_texto())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        for texto in ["spotify:track:2JRo0gjbX4GrCqBYdRohoo", "spotify:playlist:37i9dQZF1F5p3rmiWPIYgZ"] {
            assert_eq!(Uri::leer(texto).unwrap().to_string(), texto);
        }
        assert_eq!(
            Uri::leer("spotify:album:4aawyAB9vmqN3uQ7FjRGTy").unwrap().enlace(),
            "https://open.spotify.com/album/4aawyAB9vmqN3uQ7FjRGTy"
        );
    }

    #[test]
    fn rechaza_lo_que_no_es_un_identificador() {
        for texto in [
            "",
            "spotify:track:corto",
            "spotify:local:Artista:Album:Titulo:200",
            "spotify:user:alguien:collection",
            "spotify:track:2JRo0gjbX4GrCqBYdRoho/",
            "spotify:track:2JRo0gjbX4GrCqBYdRohoo:x",
            "http:track:2JRo0gjbX4GrCqBYdRohoo",
            "spotify:track:ñJRo0gjbX4GrCqBYdRoho",
        ] {
            assert_eq!(Uri::leer(texto), None, "{texto}");
        }
    }
}
