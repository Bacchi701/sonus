//! Los controles multimedia del escritorio, que en Linux se llaman MPRIS: las teclas del teclado, el panel de Plasma o
//! de GNOME y los botones de los audífonos llegan todos por aquí.

use super::dbus::{Contestacion, Mensaje, Negativa, PROPIEDADES, Propiedades, Valor, cambiaron, consultar};
use super::enlace::Encargo;
use super::sistema::ID;
use crate::nucleo::app::{App, Comando, NOMBRE};
use crate::nucleo::codificar::huella;
use crate::nucleo::soloist::{Entidad, Repetir};
use crate::nucleo::uri::Uri;

pub const EN_EL_BUS: &str = "org.mpris.MediaPlayer2.sonus";
pub const RUTA: &str = "/org/mpris/MediaPlayer2";
const PROGRAMA: &str = "org.mpris.MediaPlayer2";
const REPRODUCTOR: &str = "org.mpris.MediaPlayer2.Player";
/// Una diferencia menor puede ser la aguja acomodándose a lo que dice el motor.
const SALTO_MS: u64 = 1500;

/// Lo último que se les contó a los demás.
#[derive(Default)]
pub struct Mpris {
    contado: Propiedades,
    aguja: Option<Aguja>,
}

struct Aguja {
    pista: String,
    ms: u32,
    cuando: u64,
    avanza: bool,
}

impl Mpris {
    /// Los avisos de lo que cambió desde la última vez.
    pub fn actualizar(&mut self, app: &App, ahora: u64) -> Vec<Mensaje> {
        let mut avisos = Vec::new();
        let nuevas = reproductor(app);
        let cambios: Propiedades = nuevas.iter().filter(|n| !self.contado.contains(n)).cloned().collect();
        if !cambios.is_empty() {
            avisos.push(cambiaron(RUTA, REPRODUCTOR, cambios));
            self.contado = nuevas;
        }
        let pista = app.a_la_vista();
        let ms = app.posicion(ahora);
        // Los demás mueven la aguja por su cuenta: solo hay que avisarles de los saltos.
        if let Some(a) = self.aguja.as_ref().filter(|a| a.pista == pista.uri) {
            let avance = if a.avanza { ahora.saturating_sub(a.cuando) } else { 0 };
            let esperada = (a.ms as u64 + avance).min(pista.duracion_ms.max(a.ms) as u64);
            if esperada.abs_diff(ms as u64) > SALTO_MS {
                avisos.push(Mensaje::senal(RUTA, REPRODUCTOR, "Seeked", vec![micros(ms)]));
            }
        }
        let avanza = app.rep.avanza() && !app.esperando();
        self.aguja = Some(Aguja { pista: pista.uri.clone(), ms, cuando: ahora, avanza });
        avisos
    }

    pub fn atender(&self, m: &Mensaje, app: &App, ahora: u64) -> (Contestacion, Option<Encargo>) {
        if let Some(comando) = cambio_pedido(m) {
            return (Ok(vec![]), comando.map(Encargo::Comando));
        }
        let propiedades = |interfaz: &str| match interfaz {
            PROGRAMA => programa(),
            REPRODUCTOR => {
                let mut p = reproductor(app);
                p.push(("Position", micros(app.posicion(ahora))));
                p
            }
            _ => vec![],
        };
        if let Some(respuesta) = consultar(m, propiedades) {
            return (respuesta, None);
        }
        let encargo = match (m.miembro.as_str(), &m.cuerpo[..]) {
            ("PlayPause", _) => Some(Comando::Alternar),
            ("Play", _) => Some(Comando::Seguir),
            ("Pause" | "Stop", _) => Some(Comando::Detener),
            ("Next", _) => Some(Comando::Siguiente),
            ("Previous", _) => Some(Comando::Anterior),
            ("Quit", _) => Some(Comando::Salir),
            ("Seek", [Valor::I64(cuanto)]) => {
                let pista = app.a_la_vista();
                let donde = app.posicion(ahora) as i64 + cuanto / 1000;
                // Pasarse del final es pedir la que sigue.
                let queda = donde < pista.duracion_ms as i64;
                Some(if queda { Comando::Ir(donde.max(0) as u32) } else { Comando::Siguiente })
            }
            ("SetPosition", [Valor::Ruta(pista), Valor::I64(donde)]) => {
                let actual = app.a_la_vista();
                let ms =
                    u32::try_from(donde / 1000).ok().filter(|ms| *donde >= 0 && *ms <= actual.duracion_ms);
                // Puede venir atrasada, de cuando sonaba otra.
                ms.filter(|_| *pista == numero_de(actual)).map(Comando::Ir)
            }
            ("Raise", _) => return (Ok(vec![]), Some(Encargo::Mostrar(None))),
            _ => return (Err(Negativa::Metodo), None),
        };
        (Ok(vec![]), encargo.map(Encargo::Comando))
    }
}

/// Lo que se puede cambiar escribiendo una propiedad. `None` si la llamada es otra cosa.
fn cambio_pedido(m: &Mensaje) -> Option<Option<Comando>> {
    let [_, Valor::Texto(cual), nuevo] = &m.cuerpo[..] else { return None };
    if !m.es(PROPIEDADES, "Set") {
        return None;
    }
    match (cual.as_str(), nuevo.dentro()) {
        ("Volume", Valor::F64(v)) => {
            let v = v.is_finite().then(|| (v.clamp(0.0, 1.0) * 100.0).round() as u8);
            Some(v.map(Comando::Volumen))
        }
        ("Shuffle", Valor::Si(si)) => Some(Some(Comando::Aleatorio(*si))),
        ("LoopStatus", Valor::Texto(t)) => {
            let todos = [Repetir::No, Repetir::Lista, Repetir::Pista];
            Some(todos.into_iter().find(|r| repeticion(*r) == t).map(Comando::Repetir))
        }
        // Solo hay una velocidad.
        ("Rate", _) => Some(None),
        _ => None,
    }
}

fn repeticion(r: Repetir) -> &'static str {
    match r {
        Repetir::No => "None",
        Repetir::Lista => "Playlist",
        Repetir::Pista => "Track",
    }
}

fn micros(ms: u32) -> Valor {
    Valor::I64(ms as i64 * 1000)
}

fn numero_de(pista: &Entidad) -> String {
    format!("/sonus/{:016x}", huella(pista.uri.as_bytes()))
}

fn programa() -> Propiedades {
    vec![
        ("CanQuit", Valor::Si(true)),
        ("CanRaise", Valor::Si(true)),
        ("HasTrackList", Valor::Si(false)),
        ("Identity", NOMBRE.into()),
        ("DesktopEntry", ID.into()),
        ("SupportedUriSchemes", Valor::textos(&[])),
        ("SupportedMimeTypes", Valor::textos(&[])),
    ]
}

/// Todo menos la posición, que cambia sin que nadie lo avise.
fn reproductor(app: &App) -> Propiedades {
    let pista = app.a_la_vista();
    let hay = Valor::Si(!pista.vacia());
    let estado = match () {
        _ if app.rep.en_marcha() || app.esperando() => "Playing",
        _ if pista.vacia() => "Stopped",
        _ => "Paused",
    };
    let movible = pista.duracion_ms > 0 && !app.esperando() && !app.rep.en_otra_parte();
    vec![
        ("PlaybackStatus", estado.into()),
        ("LoopStatus", repeticion(app.rep.opciones.repetir).into()),
        ("Shuffle", Valor::Si(app.rep.opciones.aleatorio)),
        ("Metadata", datos_de(pista)),
        ("Volume", Valor::F64(app.rep.volumen as f64 / 100.0)),
        ("Rate", Valor::F64(1.0)),
        ("MinimumRate", Valor::F64(1.0)),
        ("MaximumRate", Valor::F64(1.0)),
        ("CanGoNext", hay.clone()),
        ("CanGoPrevious", hay.clone()),
        ("CanPlay", hay.clone()),
        ("CanPause", hay),
        ("CanSeek", Valor::Si(movible)),
        ("CanControl", Valor::Si(true)),
    ]
}

fn datos_de(pista: &Entidad) -> Valor {
    if pista.vacia() {
        return Valor::ficha(vec![]);
    }
    let mut autores: Vec<&str> = pista.autores.iter().map(|a| &*a.nombre).filter(|n| !n.is_empty()).collect();
    if autores.is_empty() {
        // Un episodio es de su programa.
        autores.push(&pista.origen.nombre);
    }
    let mut datos = vec![
        ("mpris:trackid", Valor::Ruta(numero_de(pista))),
        ("mpris:length", micros(pista.duracion_ms)),
        ("xesam:title", pista.nombre.as_str().into()),
        ("xesam:artist", Valor::textos(&autores)),
        ("xesam:album", pista.origen.nombre.as_str().into()),
    ];
    if let Some(uri) = Uri::leer(&pista.uri) {
        datos.push(("xesam:url", uri.enlace().as_str().into()));
    }
    if !pista.caratula.is_empty() {
        datos.push(("mpris:artUrl", pista.caratula.as_str().into()));
    }
    Valor::ficha(datos)
}

#[cfg(test)]
pub mod pruebas {
    use super::*;
    use crate::nucleo::ajustes::Ajustes;
    use crate::nucleo::app::AvisoMotor;
    use crate::nucleo::reproduccion::Reloj;
    use crate::nucleo::soloist::{Ancla, Foto, Marcha, Opciones, Referencia, Suceso};

    const PISTA: &str = "spotify:track:6rqhFgbbKwnb9MLmUQDhG6";

    pub fn reloj(mono: u64) -> Reloj {
        Reloj { mono, epoca: 1_798_300_000_000 + mono as i64 }
    }

    pub fn contar(app: &mut App, s: Suceso, mono: u64) {
        app.aviso_motor(AvisoMotor::Suceso(s), reloj(mono));
    }

    /// Una app con el motor encendido que todavía no toca nada.
    pub fn app_callada() -> App {
        let ajustes = Ajustes { motor_fecha: 1_798_200_000, emparejado: true, ..Default::default() };
        let mut app = App::nueva(ajustes, true, false, reloj(0));
        app.aviso_motor(AvisoMotor::ClaveGuardada, reloj(0));
        contar(&mut app, Suceso::Sesion { conectado: true, activo: Some(false) }, 0);
        app
    }

    /// Con una canción que suena desde el segundo diez, aquí o en otro dispositivo.
    pub fn app_sonando(aqui: bool) -> App {
        let mut app = app_callada();
        let nombrada = |nombre: &str| Referencia { nombre: nombre.into(), ..Default::default() };
        let pista = Entidad {
            uri: PISTA.into(),
            nombre: "Ñandú & Co".into(),
            caratula: "https://i.scdn.co/image/ab".into(),
            origen: nombrada("El álbum"),
            autores: vec![nombrada("Uno"), nombrada(""), nombrada("Otro")],
            duracion_ms: 200_000,
            explicita: false,
        };
        let foto = Foto {
            marcha: Marcha::Sonando,
            pista,
            ancla: Ancla { posicion_ms: 10_000, momento_ms: reloj(0).epoca, velocidad: 1.0 },
            volumen: Some(50),
            activo: Some(aqui),
            ..Default::default()
        };
        contar(&mut app, Suceso::Foto(Box::new(foto)), 0);
        app
    }

    fn llamar(app: &App, miembro: &str, cuerpo: Vec<Valor>) -> (Contestacion, Option<Encargo>) {
        Mpris::default().atender(&Mensaje::llamada("", RUTA, REPRODUCTOR, miembro, cuerpo), app, 5000)
    }

    fn comando(app: &App, miembro: &str, cuerpo: Vec<Valor>) -> Option<Comando> {
        match llamar(app, miembro, cuerpo) {
            (Ok(r), Some(Encargo::Comando(c))) if r.is_empty() => Some(c),
            (Ok(_), None) => None,
            otro => panic!("{otro:?}"),
        }
    }

    fn propiedad(app: &App, cual: &str) -> Valor {
        let m = Mensaje::llamada("", RUTA, PROPIEDADES, "Get", vec![REPRODUCTOR.into(), cual.into()]);
        Mpris::default().atender(&m, app, 5000).0.unwrap()[0].dentro().clone()
    }

    fn poner(app: &App, cual: &str, valor: Valor) -> (Contestacion, Option<Encargo>) {
        let cuerpo = vec![REPRODUCTOR.into(), cual.into(), valor.variante()];
        Mpris::default().atender(&Mensaje::llamada("", RUTA, PROPIEDADES, "Set", cuerpo), app, 5000)
    }

    /// Nombres de lo que se avisa: señales, y de los cambios, cuáles.
    fn novedades(m: &mut Mpris, app: &App, ahora: u64) -> Vec<String> {
        let mut nombres = Vec::new();
        for a in m.actualizar(app, ahora) {
            let Some(Valor::Lista(_, pares)) = a.cuerpo.get(1) else {
                nombres.push(format!("{} {:?}", a.miembro, a.cuerpo));
                continue;
            };
            let clave =
                |p: &Valor| if let Valor::Par(k, _) = p { k.texto().unwrap().to_string() } else { panic!() };
            nombres.extend(pares.iter().map(clave));
        }
        nombres
    }

    #[test]
    fn cuenta_lo_que_suena() {
        let app = app_sonando(true);
        assert_eq!(propiedad(&app, "PlaybackStatus"), "Playing".into());
        assert_eq!(propiedad(&app, "Position"), Valor::I64(15_000_000));
        assert_eq!(propiedad(&app, "Volume"), Valor::F64(0.5));
        let ficha = Valor::ficha(vec![
            ("mpris:trackid", Valor::Ruta(numero_de(app.a_la_vista()))),
            ("mpris:length", Valor::I64(200_000_000)),
            ("xesam:title", "Ñandú & Co".into()),
            ("xesam:artist", Valor::textos(&["Uno", "Otro"])),
            ("xesam:album", "El álbum".into()),
            ("xesam:url", "https://open.spotify.com/track/6rqhFgbbKwnb9MLmUQDhG6".into()),
            ("mpris:artUrl", "https://i.scdn.co/image/ab".into()),
        ]);
        assert_eq!(propiedad(&app, "Metadata"), ficha);
        let valida =
            |r: &str| r.starts_with('/') && r[1..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/');
        assert!(valida(&numero_de(app.a_la_vista())));
    }

    #[test]
    fn sin_cancion_no_hay_nada_que_controlar() {
        let app = app_callada();
        assert_eq!(propiedad(&app, "PlaybackStatus"), "Stopped".into());
        assert_eq!(propiedad(&app, "Metadata"), Valor::ficha(vec![]));
        for cual in ["CanPlay", "CanPause", "CanGoNext", "CanGoPrevious", "CanSeek"] {
            assert_eq!(propiedad(&app, cual), Valor::Si(false), "{cual}");
        }
        assert_eq!(propiedad(&app, "CanControl"), Valor::Si(true));
    }

    #[test]
    fn lo_que_suena_en_otro_dispositivo_aqui_esta_en_pausa() {
        let app = app_sonando(false);
        assert_eq!(propiedad(&app, "PlaybackStatus"), "Paused".into());
        assert_eq!(propiedad(&app, "CanSeek"), Valor::Si(false), "no se mete con el otro dispositivo");
        assert_eq!(propiedad(&app, "CanPlay"), Valor::Si(true), "pero se puede traer");
    }

    #[test]
    fn plasma_exige_poder_reproducir_y_pausar_a_la_vez() {
        let mut app = app_sonando(true);
        for marcha in [Marcha::Sonando, Marcha::Pausada] {
            contar(&mut app, Suceso::Marcha(marcha), 1000);
            assert_eq!(propiedad(&app, "CanPlay"), Valor::Si(true));
            assert_eq!(propiedad(&app, "CanPause"), Valor::Si(true));
        }
    }

    #[test]
    fn las_ordenes_llegan_a_la_app() {
        let app = app_sonando(true);
        let esperados = [
            ("PlayPause", Comando::Alternar),
            ("Play", Comando::Seguir),
            ("Pause", Comando::Detener),
            ("Stop", Comando::Detener),
            ("Next", Comando::Siguiente),
            ("Previous", Comando::Anterior),
            ("Quit", Comando::Salir),
        ];
        for (miembro, c) in esperados {
            assert_eq!(comando(&app, miembro, vec![]), Some(c), "{miembro}");
        }
        assert_eq!(llamar(&app, "Raise", vec![]), (Ok(vec![]), Some(Encargo::Mostrar(None))));
        assert_eq!(llamar(&app, "OpenUri", vec!["x".into()]), (Err(Negativa::Metodo), None));
    }

    #[test]
    fn mueve_la_aguja_sin_salirse_de_la_cancion() {
        let app = app_sonando(true);
        let seek = |s: i64| comando(&app, "Seek", vec![Valor::I64(s * 1_000_000)]);
        assert_eq!(seek(5), Some(Comando::Ir(20_000)));
        assert_eq!(seek(-60), Some(Comando::Ir(0)));
        assert_eq!(seek(300), Some(Comando::Siguiente));
        assert_eq!(seek(i64::MIN / 1_000_000), Some(Comando::Ir(0)));
        let ir =
            |pista: String, us: i64| comando(&app, "SetPosition", vec![Valor::Ruta(pista), Valor::I64(us)]);
        let actual = || numero_de(app.a_la_vista());
        assert_eq!(ir(actual(), 90_000_000), Some(Comando::Ir(90_000)));
        assert_eq!(ir("/sonus/0".into(), 90_000_000), None, "era de otra canción");
        for fuera in [-1, 200_001_000, i64::MAX, i64::MIN] {
            assert_eq!(ir(actual(), fuera), None, "{fuera}");
        }
    }

    #[test]
    fn se_puede_cambiar_el_volumen_y_el_orden() {
        let app = app_sonando(true);
        let orden = |c| (Ok(vec![]), Some(Encargo::Comando(c)));
        assert_eq!(poner(&app, "Volume", Valor::F64(0.556)), orden(Comando::Volumen(56)));
        assert_eq!(poner(&app, "Volume", Valor::F64(7.0)), orden(Comando::Volumen(100)));
        assert_eq!(poner(&app, "Volume", Valor::F64(f64::NAN)), (Ok(vec![]), None));
        assert_eq!(poner(&app, "Shuffle", Valor::Si(true)), orden(Comando::Aleatorio(true)));
        assert_eq!(poner(&app, "LoopStatus", "Track".into()), orden(Comando::Repetir(Repetir::Pista)));
        assert_eq!(poner(&app, "LoopStatus", "Nada".into()), (Ok(vec![]), None));
        assert_eq!(poner(&app, "Rate", Valor::F64(2.0)), (Ok(vec![]), None));
        assert_eq!(poner(&app, "Metadata", "x".into()), (Err(Negativa::SoloLectura), None));
        assert_eq!(poner(&app, "Inventada", "x".into()), (Err(Negativa::Propiedad), None));
    }

    #[test]
    fn avisa_solo_lo_que_cambia() {
        let mut app = app_sonando(true);
        let mut m = Mpris::default();
        assert_eq!(novedades(&mut m, &app, 0).len(), 14, "la primera vez, todo");
        assert_eq!(novedades(&mut m, &app, 60_000), [""; 0], "la aguja avanza sola");
        contar(&mut app, Suceso::Marcha(Marcha::Pausada), 61_000);
        assert_eq!(novedades(&mut m, &app, 61_000), ["PlaybackStatus"]);
        assert_eq!(novedades(&mut m, &app, 90_000), [""; 0], "en pausa no avanza");
        contar(&mut app, Suceso::Opciones(Opciones { aleatorio: true, repetir: Repetir::Lista }), 90_000);
        assert_eq!(novedades(&mut m, &app, 90_000), ["LoopStatus", "Shuffle"]);
        app.comando(Comando::Ir(5000), reloj(91_000));
        assert_eq!(novedades(&mut m, &app, 91_000), ["Seeked [I64(5000000)]"]);
        assert_eq!(novedades(&mut m, &app, 92_000), [""; 0]);
    }

    #[test]
    fn otra_cancion_no_es_un_salto() {
        let mut app = app_sonando(true);
        let mut m = Mpris::default();
        novedades(&mut m, &app, 0);
        let otra =
            Entidad { uri: "spotify:episode:6rqhFgbbKwnb9MLmUQDhG7".into(), ..app.a_la_vista().clone() };
        let programa = Referencia { nombre: "Mi programa".into(), ..Default::default() };
        let otra = Entidad { autores: vec![], origen: programa, ..otra };
        contar(&mut app, Suceso::Pista(Box::new(otra)), 100_000);
        assert_eq!(novedades(&mut m, &app, 100_000), ["Metadata"]);
        let Valor::Lista(_, pares) = propiedad(&app, "Metadata") else { panic!() };
        let artista =
            Valor::Par(Box::new("xesam:artist".into()), Box::new(Valor::textos(&["Mi programa"]).variante()));
        assert!(pares.contains(&artista), "{pares:?}");
        // Una canción que se pasa de su final no está saltando.
        assert_eq!(novedades(&mut m, &app, 500_000), [""; 0]);
    }
}
