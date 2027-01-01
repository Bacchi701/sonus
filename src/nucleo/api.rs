//! Preguntas a la Web API y cómo se entiende cada respuesta.

use super::biblioteca::Seccion;
use super::json::Resultado;
use super::modelo::{self, Dispositivo, Ficha, Pagina, Pista, Resultados};
use super::uri::{Id, Uri};

/// Grupos de resultados del buscador, con el nombre que les da Spotify.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grupo {
    Pistas,
    Artistas,
    Albumes,
    Listas,
}

impl Grupo {
    pub const TODOS: [Self; 4] = [Self::Pistas, Self::Artistas, Self::Albumes, Self::Listas];

    pub fn tipo(self) -> &'static str {
        match self {
            Self::Pistas => "track",
            Self::Artistas => "artist",
            Self::Albumes => "album",
            Self::Listas => "playlist",
        }
    }

    pub fn nombre(self) -> &'static str {
        match self {
            Self::Pistas => "Canciones",
            Self::Artistas => "Artistas",
            Self::Albumes => "Álbumes",
            Self::Listas => "Playlists",
        }
    }
}

/// Un cambio en una playlist, con lo que hace falta para contarlo y para mandarlo otra vez.
#[derive(Debug, Clone, PartialEq)]
pub struct Cambio {
    pub que: EnLista,
    /// Ya se le pidió a la persona el permiso que faltaba.
    pub con_permiso: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cancion {
    pub uri: Uri,
    pub titulo: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EnLista {
    /// Crear una playlist para poner ahí esta canción.
    Crear {
        nombre: String,
        cancion: Cancion,
    },
    Agregar {
        lista: Uri,
        nombre: String,
        cancion: Cancion,
        recien_creada: bool,
    },
    Quitar {
        lista: Uri,
        nombre: String,
        cancion: Cancion,
    },
    Renombrar {
        lista: Uri,
        nombre: String,
        antes: String,
    },
    /// Sacarla de la biblioteca, que es como Spotify borra las propias. Lleva dónde estaba, por si hay que devolverla.
    Eliminar {
        ficha: Box<Ficha>,
        lugar: usize,
    },
}

/// Para qué se hizo una petición. `vuelta` identifica la pantalla que la pidió: si al llegar la
/// respuesta ya se está en otra, se descarta.
#[derive(Debug, Clone, PartialEq)]
pub enum Asunto {
    /// `cuenta` es a la biblioteca lo que `vuelta` al panel: lo pedido antes de desconectar o de entrar con otra
    /// se descarta.
    Estante {
        seccion: Seccion,
        desde: u32,
        cuenta: u32,
    },
    Encabezado {
        vuelta: u32,
    },
    Pistas {
        vuelta: u32,
        desde: u32,
    },
    PistasDeAlbum {
        vuelta: u32,
        desde: u32,
    },
    Catalogo {
        vuelta: u32,
    },
    Busqueda {
        vuelta: u32,
        grupo: Option<Grupo>,
    },
    Cola {
        vuelta: u32,
    },
    /// Canciones de un artista, para ofrecerlas al final de una playlist.
    Sugeridas {
        vuelta: u32,
        artista: Id,
        desde: u32,
    },
    Guardada {
        uri: Uri,
        cuenta: u32,
    },
    Guardar {
        uri: Uri,
        valor: bool,
        cuenta: u32,
    },
    /// Si están en «Canciones que te gustan» las que se ven.
    Guardadas {
        uris: Vec<Uri>,
        cuenta: u32,
    },
    Usuario {
        cuenta: u32,
    },
    Cambio {
        cambio: Box<Cambio>,
        cuenta: u32,
    },
    Dispositivos,
    Reproducir,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Datos {
    Ficha(Box<Ficha>),
    Fichas(Pagina<Ficha>),
    Pistas(Pagina<Pista>),
    Resultados(Box<Resultados>),
    Cola(Vec<Pista>),
    Dispositivos(Vec<Dispositivo>),
    Guardada(bool),
    Guardadas(Vec<bool>),
    Usuario(String),
    Hecho,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FallaApi {
    SinInternet,
    /// El permiso venció o fue retirado: hay que volver a entrar.
    SinPermiso,
    /// Se entró de nuevo antes de que esto saliera, quizás con otra cuenta: no se envió.
    OtraSesion,
    /// Demasiadas peticiones. Segundos que pide esperar.
    Espera(u32),
    NoExiste,
    Rechazada(u16, String),
    Ilegible,
}

impl FallaApi {
    /// La persona dio permiso cuando Sonus todavía no pedía lo que ahora hace falta.
    pub fn falta_autorizar(&self) -> bool {
        matches!(self, Self::Rechazada(403, motivo) if motivo.to_lowercase().contains("scope"))
    }

    pub fn mensaje(&self) -> String {
        match self {
            Self::SinInternet => "Sin conexión con Spotify. Revisa tu internet.".into(),
            Self::SinPermiso => {
                "Tu permiso de Spotify venció. Vuelve a entrar para ver tu biblioteca.".into()
            }
            Self::OtraSesion => {
                "Entraste de nuevo a Spotify antes de que se enviara. Vuelve a intentarlo.".into()
            }
            Self::Espera(s) if *s < 90 => format!("Spotify pide esperar {s} segundos."),
            Self::Espera(s) if *s < 5400 => format!("Spotify pide esperar {} minutos.", s.div_ceil(60)),
            Self::Espera(s) => {
                format!("Se alcanzó el límite de Spotify. Vuelve en {} horas.", s.div_ceil(3600))
            }
            Self::NoExiste => "Spotify no lo encontró, o no se lo muestra a otras apps.".into(),
            Self::Rechazada(estado, motivo) if motivo.is_empty() => {
                format!("Spotify respondió con un error {estado}.")
            }
            Self::Rechazada(estado, motivo) => format!("Spotify respondió con un error {estado}: {motivo}"),
            Self::Ilegible => "Spotify respondió algo que no se entiende.".into(),
        }
    }
}

pub type Respuesta = Result<Datos, FallaApi>;

pub fn interpretar(asunto: &Asunto, estado: u16, cuerpo: &[u8], reintentar: Option<u32>) -> Respuesta {
    match estado {
        200..=299 => leer(asunto, cuerpo).map_err(|_| FallaApi::Ilegible),
        401 => Err(FallaApi::SinPermiso),
        404 => Err(FallaApi::NoExiste),
        429 => Err(FallaApi::Espera(reintentar.unwrap_or(30).clamp(1, 7 * 86_400))),
        _ => Err(FallaApi::Rechazada(estado, modelo::falla(cuerpo).mensaje)),
    }
}

fn leer(asunto: &Asunto, cuerpo: &[u8]) -> Resultado<Datos> {
    Ok(match asunto {
        Asunto::Estante { seccion: Seccion::Albumes, .. } => {
            Datos::Fichas(modelo::albumes_guardados(cuerpo)?)
        }
        Asunto::Estante { seccion: Seccion::Artistas, .. } => {
            Datos::Fichas(modelo::artistas_seguidos(cuerpo)?)
        }
        Asunto::Estante { seccion: Seccion::Listas, .. } | Asunto::Catalogo { .. } => {
            Datos::Fichas(modelo::fichas(cuerpo)?)
        }
        Asunto::Encabezado { .. } => Datos::Ficha(Box::new(modelo::una_ficha(cuerpo)?)),
        Asunto::Pistas { .. } => Datos::Pistas(modelo::pistas_envueltas(cuerpo)?),
        Asunto::PistasDeAlbum { .. } => Datos::Pistas(modelo::pistas_de_album(cuerpo)?),
        Asunto::Busqueda { .. } | Asunto::Sugeridas { .. } => {
            Datos::Resultados(Box::new(modelo::resultados(cuerpo)?))
        }
        Asunto::Cola { .. } => Datos::Cola(modelo::cola(cuerpo)?),
        Asunto::Dispositivos => Datos::Dispositivos(modelo::dispositivos(cuerpo)?),
        Asunto::Guardada { .. } => Datos::Guardada(modelo::guardadas(cuerpo)?.first() == Some(&true)),
        Asunto::Guardadas { .. } => Datos::Guardadas(modelo::guardadas(cuerpo)?),
        Asunto::Usuario { .. } => Datos::Usuario(modelo::usuario(cuerpo)?),
        Asunto::Cambio { cambio, .. } if matches!(cambio.que, EnLista::Crear { .. }) => {
            Datos::Ficha(Box::new(modelo::una_ficha(cuerpo)?))
        }
        // Estas responden vacío, o con un cuerpo que no importa.
        Asunto::Guardar { .. } | Asunto::Cambio { .. } | Asunto::Reproducir => Datos::Hecho,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn cada_estado_tiene_su_mensaje() {
        let a = Asunto::Estante { seccion: Seccion::Listas, desde: 0, cuenta: 0 };
        assert_eq!(interpretar(&a, 401, b"", None), Err(FallaApi::SinPermiso));
        assert_eq!(interpretar(&a, 429, b"", Some(3600)), Err(FallaApi::Espera(3600)));
        assert_eq!(interpretar(&a, 200, b"<html>", None), Err(FallaApi::Ilegible));
        assert!(matches!(interpretar(&a, 200, br#"{"items":[],"total":0}"#, None), Ok(Datos::Fichas(_))));
        assert_eq!(interpretar(&Asunto::Reproducir, 204, b"", None), Ok(Datos::Hecho));
        let e =
            interpretar(&a, 403, br#"{"error":{"status":403,"message":"Insufficient client scope"}}"#, None);
        let e = e.unwrap_err();
        assert!(e.falta_autorizar());
        assert_eq!(e.mensaje(), "Spotify respondió con un error 403: Insufficient client scope");
        // Que la playlist sea de otra persona no se arregla con otro permiso.
        assert!(!FallaApi::Rechazada(403, "You cannot modify this playlist".into()).falta_autorizar());
        assert!(!FallaApi::Rechazada(400, "Invalid scope".into()).falta_autorizar());
        assert_eq!(FallaApi::Espera(45).mensaje(), "Spotify pide esperar 45 segundos.");
        assert_eq!(FallaApi::Espera(600).mensaje(), "Spotify pide esperar 10 minutos.");
        assert_eq!(
            FallaApi::Espera(80_000).mensaje(),
            "Se alcanzó el límite de Spotify. Vuelve en 23 horas."
        );
    }
}
