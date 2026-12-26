//! Protocolo de Soloist: qué se le manda y qué responde.
//!
//! Sigue la referencia oficial del WebSocket de Soloist. Cada mensaje se lee de una pasada y los
//! campos desconocidos se ignoran, así una versión nueva con más datos no rompe nada.

use super::json::{Escritor, Lector, Resultado};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Marcha {
    #[default]
    Detenida,
    Sonando,
    Pausada,
    Cargando,
}

impl Marcha {
    fn leer(texto: &str) -> Self {
        match texto {
            "playing" => Self::Sonando,
            "paused" => Self::Pausada,
            "buffering" => Self::Cargando,
            _ => Self::Detenida,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repetir {
    #[default]
    No,
    Lista,
    Pista,
}

impl Repetir {
    pub fn leer(texto: &str) -> Self {
        match texto {
            "context" => Self::Lista,
            "track" => Self::Pista,
            _ => Self::No,
        }
    }

    pub fn como_texto(self) -> &'static str {
        match self {
            Self::No => "off",
            Self::Lista => "context",
            Self::Pista => "track",
        }
    }

    /// El orden en que se recorre con el botón.
    pub fn siguiente(self) -> Self {
        match self {
            Self::No => Self::Lista,
            Self::Lista => Self::Pista,
            Self::Pista => Self::No,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Opciones {
    pub aleatorio: bool,
    pub repetir: Repetir,
}

/// Dónde iba la canción en un instante dado.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Ancla {
    pub posicion_ms: u32,
    /// Hora del reloj, en milisegundos desde 1970.
    pub momento_ms: i64,
    pub velocidad: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Referencia {
    pub uri: String,
    pub nombre: String,
}

/// Canción, episodio, lista… tal como la describe Soloist.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entidad {
    pub uri: String,
    pub nombre: String,
    pub caratula: String,
    pub origen: Referencia,
    pub autores: Vec<Referencia>,
    pub duracion_ms: u32,
    pub explicita: bool,
}

impl Entidad {
    pub fn vacia(&self) -> bool {
        self.uri.is_empty()
    }

    pub fn autores_en_linea(&self) -> String {
        let mut salida = String::new();
        for autor in self.autores.iter().filter(|a| !a.nombre.is_empty()) {
            if !salida.is_empty() {
                salida.push_str(", ");
            }
            salida.push_str(&autor.nombre);
        }
        // Los episodios no traen autores: lo útil es el nombre del programa.
        if salida.is_empty() {
            salida.push_str(&self.origen.nombre);
        }
        salida
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Calidad {
    #[default]
    Desconocida,
    Baja,
    Normal,
    Alta,
    MuyAlta,
    SinPerdida(u8),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Foto {
    pub marcha: Marcha,
    pub pista: Entidad,
    pub contexto: Entidad,
    pub ancla: Ancla,
    pub volumen: Option<u8>,
    pub activo: bool,
    pub opciones: Opciones,
    pub calidad: Calidad,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Suceso {
    Sesion { conectado: bool, activo: bool },
    Foto(Box<Foto>),
    Pista(Box<Entidad>),
    Marcha(Marcha),
    Volumen(u8),
    Dispositivo { activo: bool },
    Contexto(Box<Entidad>),
    Opciones(Opciones),
    Posicion(Ancla),
    ColaCambio,
    Hecho,
    Error(String),
    Otro,
}

/// Lee un mensaje de Soloist.
pub fn leer_suceso(texto: &str) -> Resultado<Suceso> {
    let mut tipo = String::new();
    let mut foto = Foto::default();
    let mut conectado = false;
    let mut mensaje = String::new();

    let mut l = Lector::nuevo(texto.as_bytes());
    l.objeto(|l, clave| {
        match clave {
            "type" => tipo = l.texto()?.into_owned(),
            "status" => foto.marcha = Marcha::leer(&l.texto()?),
            "item" => foto.pista = entidad(l)?,
            "context" => foto.contexto = entidad(l)?,
            "position" => foto.ancla = ancla(l)?,
            "volume" => foto.volumen = l.numero()?.map(|n| n.clamp(0.0, 100.0) as u8),
            "is_active" => foto.activo = l.logico()?,
            "logged_in" => conectado = l.logico()?,
            "options" => foto.opciones = opciones(l)?,
            "audio_quality" => foto.calidad = calidad(l)?,
            "message" => mensaje = l.texto()?.into_owned(),
            _ => l.saltar()?,
        }
        Ok(())
    })?;
    l.terminar()?;

    Ok(match tipo.as_str() {
        "auth_state" => Suceso::Sesion { conectado, activo: foto.activo },
        "playback_state" => Suceso::Foto(Box::new(foto)),
        "track_changed" => Suceso::Pista(Box::new(foto.pista)),
        "playback_changed" => Suceso::Marcha(foto.marcha),
        "volume_changed" => foto.volumen.map_or(Suceso::Otro, Suceso::Volumen),
        "device_changed" => Suceso::Dispositivo { activo: foto.activo },
        "context_changed" => Suceso::Contexto(Box::new(foto.contexto)),
        "options_changed" => Suceso::Opciones(foto.opciones),
        "position_sync" => Suceso::Posicion(foto.ancla),
        "queue_changed" => Suceso::ColaCambio,
        "command_result" => Suceso::Hecho,
        "error" => Suceso::Error(mensaje),
        _ => Suceso::Otro,
    })
}

fn entidad(l: &mut Lector) -> Resultado<Entidad> {
    let mut e = Entidad::default();
    l.objeto(|l, clave| match clave {
        "uri" => {
            e.uri = l.texto()?.into_owned();
            Ok(())
        }
        "decorations" => l.objeto(|l, clave| {
            match clave {
                "identity" => e.nombre = nombre(l)?,
                "visual_identity" => e.caratula = caratula(l)?,
                "parent" => l.objeto(|l, clave| {
                    if clave == "entity" { referencia(l).map(|r| e.origen = r) } else { l.saltar() }
                })?,
                "creators" => l.lista(|l| {
                    l.objeto(|l, clave| {
                        if clave == "entity" { referencia(l).map(|r| e.autores.push(r)) } else { l.saltar() }
                    })
                })?,
                "playback" => l.objeto(|l, clave| {
                    match clave {
                        "duration_ms" => e.duracion_ms = l.natural()?,
                        "content_ratings" => l.lista(|l| {
                            e.explicita |= l.texto()? == "explicit";
                            Ok(())
                        })?,
                        _ => l.saltar()?,
                    }
                    Ok(())
                })?,
                _ => l.saltar()?,
            }
            Ok(())
        }),
        _ => l.saltar(),
    })?;
    Ok(e)
}

fn nombre(l: &mut Lector) -> Resultado<String> {
    let mut nombre = String::new();
    l.objeto(|l, clave| {
        if clave == "name" {
            nombre = l.texto()?.into_owned();
            Ok(())
        } else {
            l.saltar()
        }
    })?;
    Ok(nombre)
}

fn referencia(l: &mut Lector) -> Resultado<Referencia> {
    let mut r = Referencia::default();
    l.objeto(|l, clave| {
        match clave {
            "uri" => r.uri = l.texto()?.into_owned(),
            "decorations" => l.objeto(|l, clave| {
                if clave == "identity" {
                    r.nombre = nombre(l)?;
                    Ok(())
                } else {
                    l.saltar()
                }
            })?,
            _ => l.saltar()?,
        }
        Ok(())
    })?;
    Ok(r)
}

/// Se queda con la carátula más parecida a 300 píxeles, que alcanza para la ventana.
fn caratula(l: &mut Lector) -> Resultado<String> {
    let mut mejor = (u8::MAX, String::new());
    l.objeto(|l, clave| {
        if clave != "cover" {
            return l.saltar();
        }
        l.lista(|l| {
            let mut direccion = String::new();
            let mut preferencia = 4;
            l.objeto(|l, clave| {
                match clave {
                    "url" => direccion = l.texto()?.into_owned(),
                    "size" => {
                        preferencia = match &*l.texto()? {
                            "default" => 0,
                            "large" => 1,
                            "small" => 2,
                            "xlarge" => 3,
                            _ => 4,
                        }
                    }
                    _ => l.saltar()?,
                }
                Ok(())
            })?;
            if preferencia < mejor.0 && !direccion.is_empty() {
                mejor = (preferencia, direccion);
            }
            Ok(())
        })
    })?;
    Ok(mejor.1)
}

fn ancla(l: &mut Lector) -> Resultado<Ancla> {
    let mut a = Ancla::default();
    l.objeto(|l, clave| {
        match clave {
            "position_ms" => a.posicion_ms = l.natural()?,
            "timestamp_ms" => a.momento_ms = l.numero()?.unwrap_or(0.0) as i64,
            "speed" => a.velocidad = l.numero()?.unwrap_or(0.0).clamp(0.0, 4.0) as f32,
            _ => l.saltar()?,
        }
        Ok(())
    })?;
    Ok(a)
}

fn opciones(l: &mut Lector) -> Resultado<Opciones> {
    let mut o = Opciones::default();
    l.objeto(|l, clave| {
        match clave {
            "shuffle" => o.aleatorio = l.logico()?,
            "repeat" => o.repetir = Repetir::leer(&l.texto()?),
            _ => l.saltar()?,
        }
        Ok(())
    })?;
    Ok(o)
}

fn calidad(l: &mut Lector) -> Resultado<Calidad> {
    let mut nivel = String::new();
    let mut bits = 0;
    l.objeto(|l, clave| {
        match clave {
            "tier" => nivel = l.texto()?.into_owned(),
            "source_bit_depth" => bits = l.natural()?.min(64) as u8,
            _ => l.saltar()?,
        }
        Ok(())
    })?;
    Ok(match nivel.as_str() {
        "low" => Calidad::Baja,
        "normal" => Calidad::Normal,
        "high" => Calidad::Alta,
        "very_high" => Calidad::MuyAlta,
        "lossless" => Calidad::SinPerdida(bits),
        _ => Calidad::Desconocida,
    })
}

/// Lo que se le puede pedir a Soloist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Orden {
    VerEstado,
    Seguir,
    Abrir(String),
    Pausar,
    Siguiente,
    Anterior,
    Ir(u32),
    Volumen(u8),
    Aleatorio(bool),
    Repetir(Repetir),
    Encolar(String),
    Activar,
}

impl Orden {
    /// Los mensajes que hay que enviar, en orden. Repetir necesita dos.
    pub fn mensajes(&self) -> Vec<String> {
        let orden = |nombre: &str| Escritor::nuevo().texto("type", "command").texto("command", nombre);
        let interruptor = |nombre: &str, valor: bool| orden(nombre).logico("enabled", valor).fin();
        vec![match self {
            Self::VerEstado => orden("get_state").fin(),
            Self::Seguir => orden("play").fin(),
            Self::Abrir(uri) => orden("play").texto("uri", uri).fin(),
            Self::Pausar => orden("pause").fin(),
            Self::Siguiente => orden("skip_next").fin(),
            Self::Anterior => orden("skip_prev").fin(),
            Self::Ir(ms) => orden("seek").numero("position_ms", *ms as i64).fin(),
            Self::Volumen(v) => orden("set_volume").numero("volume", (*v).min(100) as i64).fin(),
            Self::Aleatorio(si) => interruptor("set_shuffle", *si),
            Self::Encolar(uri) => orden("add_to_queue").texto("uri", uri).fin(),
            Self::Activar => orden("activate").fin(),
            Self::Repetir(modo) => {
                return match modo {
                    Repetir::No => {
                        vec![interruptor("set_repeat_track", false), interruptor("set_repeat_context", false)]
                    }
                    Repetir::Lista => {
                        vec![interruptor("set_repeat_track", false), interruptor("set_repeat_context", true)]
                    }
                    Repetir::Pista => {
                        vec![interruptor("set_repeat_context", false), interruptor("set_repeat_track", true)]
                    }
                };
            }
        }]
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Ejemplo de la referencia oficial.
    const ESTADO: &str = r#"{"type":"playback_state","status":"playing",
      "audio_quality":{"tier":"lossless","source_bit_depth":24},
      "item":{"uri":"spotify:track:2JRo0gjbX4GrCqBYdRohoo","entity_type":"track","decorations":{
        "identity":{"name":"My Song"},
        "visual_identity":{"cover":[{"url":"https://i.scdn.co/image/chica","size":"small"},
          {"url":"https://i.scdn.co/image/media","size":"default"},{"url":"https://i.scdn.co/image/grande","size":"large"}]},
        "parent":{"entity":{"uri":"spotify:album:4aawyAB9vmqN3uQ7FjRGTy","entity_type":"album","decorations":{"identity":{"name":"Album Name"}}}},
        "creators":[{"entity":{"uri":"spotify:artist:a","entity_type":"artist","decorations":{"identity":{"name":"Uno"}}}},
          {"entity":{"entity_type":"artist","decorations":{"identity":{"name":"Dos"}}}}],
        "playback":{"duration_ms":210000,"content_ratings":["explicit"]}}},
      "context":{"uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M","entity_type":"playlist","decorations":{"identity":{"name":"Today's Top Hits"}}},
      "position":{"position_ms":45000,"timestamp_ms":1747654321000,"speed":1.0},
      "volume":65,"is_active":true,
      "options":{"shuffle":true,"repeat":"context","playback_speed":1.0,"modes":{}},
      "available_actions":{"pause":{},"seek":{},"seek_forward":{"step_ms":15000}}}"#;

    #[test]
    fn lee_el_estado_completo() {
        let Suceso::Foto(f) = leer_suceso(ESTADO).unwrap() else { panic!() };
        assert_eq!(f.marcha, Marcha::Sonando);
        assert_eq!(f.pista.uri, "spotify:track:2JRo0gjbX4GrCqBYdRohoo");
        assert_eq!(f.pista.nombre, "My Song");
        assert_eq!(f.pista.caratula, "https://i.scdn.co/image/media");
        assert_eq!(f.pista.origen.nombre, "Album Name");
        assert_eq!(f.pista.autores_en_linea(), "Uno, Dos");
        assert_eq!(f.pista.duracion_ms, 210_000);
        assert!(f.pista.explicita);
        assert_eq!(f.contexto.uri, "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M");
        assert_eq!(f.ancla, Ancla { posicion_ms: 45_000, momento_ms: 1_747_654_321_000, velocidad: 1.0 });
        assert_eq!(f.volumen, Some(65));
        assert!(f.activo);
        assert_eq!(f.opciones, Opciones { aleatorio: true, repetir: Repetir::Lista });
        assert_eq!(f.calidad, Calidad::SinPerdida(24));
    }

    /// Mensajes reales de Soloist 2.1.1.16 en Windows, sin sesión iniciada.
    #[test]
    fn lee_los_mensajes_reales_sin_sesion() {
        assert_eq!(
            leer_suceso(
                r#"{"type":"auth_state","logged_in":false,"is_active":false,"device_name":"Prueba-CI"}"#
            ),
            Ok(Suceso::Sesion { conectado: false, activo: false })
        );
        assert_eq!(
            leer_suceso(r#"{"type":"error","message":"command requires authentication"}"#),
            Ok(Suceso::Error("command requires authentication".into()))
        );
    }

    #[test]
    fn lee_los_cambios_sueltos() {
        let casos = [
            (r#"{"type":"playback_changed","status":"paused"}"#, Suceso::Marcha(Marcha::Pausada)),
            (r#"{"status":"buffering","type":"playback_changed"}"#, Suceso::Marcha(Marcha::Cargando)),
            (r#"{"type":"volume_changed","volume":42}"#, Suceso::Volumen(42)),
            (
                r#"{"type":"device_changed","is_active":true,"device_name":"x"}"#,
                Suceso::Dispositivo { activo: true },
            ),
            (r#"{"type":"queue_changed","previous":[],"upcoming":[]}"#, Suceso::ColaCambio),
            (r#"{"type":"command_result","command":"pause"}"#, Suceso::Hecho),
            (r#"{"type":"algo_nuevo","x":[1,{"y":2}]}"#, Suceso::Otro),
            (
                r#"{"type":"position_sync","position":{"position_ms":1,"timestamp_ms":2,"speed":0.0}}"#,
                Suceso::Posicion(Ancla { posicion_ms: 1, momento_ms: 2, velocidad: 0.0 }),
            ),
        ];
        for (texto, esperado) in casos {
            assert_eq!(leer_suceso(texto).as_ref(), Ok(&esperado), "{texto}");
        }
    }

    /// Al terminar todo, Soloist manda la pista vacía o con campos nulos.
    #[test]
    fn aguanta_entidades_vacias() {
        for texto in [
            r#"{"type":"track_changed","item":{"uri":"","entity_type":"","decorations":{}}}"#,
            r#"{"type":"track_changed","item":null}"#,
            r#"{"type":"track_changed"}"#,
            r#"{"type":"track_changed","item":{"uri":null,"decorations":{"identity":null,"creators":null,"parent":null}}}"#,
        ] {
            let Ok(Suceso::Pista(p)) = leer_suceso(texto) else { panic!("{texto}") };
            assert!(p.vacia());
        }
    }

    #[test]
    fn un_episodio_muestra_su_programa() {
        let texto = r#"{"type":"track_changed","item":{"uri":"spotify:episode:x","decorations":{"identity":{"name":"Cap. 1"},
            "parent":{"entity":{"uri":"spotify:show:y","decorations":{"identity":{"name":"Un programa"}}}}}}}"#;
        let Ok(Suceso::Pista(p)) = leer_suceso(texto) else { panic!() };
        assert_eq!(p.autores_en_linea(), "Un programa");
    }

    #[test]
    fn ordenes_segun_la_referencia() {
        let texto = |o: Orden| o.mensajes().join("|");
        assert_eq!(texto(Orden::Seguir), r#"{"type":"command","command":"play"}"#);
        assert_eq!(texto(Orden::Ir(30_000)), r#"{"type":"command","command":"seek","position_ms":30000}"#);
        assert_eq!(texto(Orden::Volumen(250)), r#"{"type":"command","command":"set_volume","volume":100}"#);
        assert_eq!(
            texto(Orden::Abrir("spotify:album:x".into())),
            r#"{"type":"command","command":"play","uri":"spotify:album:x"}"#
        );
        assert_eq!(
            texto(Orden::Repetir(Repetir::Pista)),
            r#"{"type":"command","command":"set_repeat_context","enabled":false}|{"type":"command","command":"set_repeat_track","enabled":true}"#
        );
        assert_eq!(
            texto(Orden::Repetir(Repetir::Lista)),
            r#"{"type":"command","command":"set_repeat_track","enabled":false}|{"type":"command","command":"set_repeat_context","enabled":true}"#
        );
    }
}
