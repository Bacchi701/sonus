//! La app completa contra un Spotify y un motor de mentira, con un reloj que se adelanta a mano.

use super::entrada::Tecla;
use super::*;
use crate::nucleo::api::Datos;
use crate::nucleo::listas::pruebas::{pagina, pista};
use crate::nucleo::modelo::{Dispositivo, Ficha, Imagenes, Pagina, Resultados};
use crate::nucleo::panel::Fila;
use crate::nucleo::soloist::{Ancla, Foto};
use crate::nucleo::sugeridas::Origen;
use crate::nucleo::sugeridas::pruebas::{del_buscador, lista, suya};
use crate::nucleo::uri::ME_GUSTA;

const EPOCA: i64 = 1_798_300_000_000;
const MEDIDAS: Medidas = Medidas { an: 980, al: 700, escala: 1.0 };
const LISTA: &str = "spotify:playlist:3cEYpjA9oz9GiPac4AsH4n";
const ID: &str = "0123456789abcdef0123456789abcdef";
/// Lo primero que se hace cuando el motor parece pegado.
const SOSPECHA: [PedidoMotor; 2] = [PedidoMotor::Enviar(Orden::VerEstado), PedidoMotor::LeerRegistro];

struct Banco {
    app: App,
    ms: u64,
    api: Vec<(Asunto, Peticion)>,
    motor: Vec<PedidoMotor>,
    otros: Vec<Efecto>,
    despertares: usize,
}

impl Banco {
    /// Una app ya preparada, con la ventana abierta y el motor conectado.
    fn listo() -> Self {
        let ajustes = Ajustes {
            id_cliente: ID.into(),
            usuario: "violeta".into(),
            cambia_listas: true,
            motor_fecha: EPOCA / 1000 - 86_400,
            emparejado: true,
            ..Default::default()
        };
        let mut b = Self::con(ajustes, true, true);
        b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
        b.conectar();
        b.motor.clear();
        b
    }

    fn con(ajustes: Ajustes, clave: bool, permiso: bool) -> Self {
        let reloj = Reloj { mono: 1000, epoca: EPOCA };
        let app = App::nueva(ajustes, clave, permiso, reloj);
        Self { app, ms: 1000, api: vec![], motor: vec![], otros: vec![], despertares: 0 }
    }

    fn reloj(&self) -> Reloj {
        Reloj { mono: self.ms, epoca: EPOCA + self.ms as i64 }
    }

    fn hacer(&mut self, f: impl FnOnce(&mut App, Reloj)) {
        let reloj = self.reloj();
        f(&mut self.app, reloj);
        for e in self.app.efectos() {
            match e {
                Efecto::Api(a, p) => self.api.push((a, p)),
                Efecto::Motor(p) => self.motor.push(p),
                Efecto::Medir => self.app.medida(8_000_000, 40_000_000, reloj),
                otro => self.otros.push(otro),
            }
        }
    }

    /// Adelanta el reloj despertando a la app cuando ella lo pide, igual que hace Windows.
    fn avanzar(&mut self, ms: u64) {
        let hasta = self.ms + ms;
        while let Some(espera) = self.app.proximo(self.reloj()) {
            if self.ms + espera > hasta {
                break;
            }
            self.ms += espera;
            self.despertares += 1;
            self.hacer(|a, r| a.tic(r));
        }
        self.ms = hasta;
    }

    fn suceso(&mut self, s: Suceso) {
        self.hacer(|a, r| a.aviso_motor(AvisoMotor::Suceso(s), r));
    }

    fn conectar(&mut self) {
        self.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
        self.avanzar(400);
        self.suceso(Suceso::Sesion { conectado: true, activo: Some(false) });
    }

    /// El motor informa que suena una canción.
    fn suena(&mut self, uri: &str, contexto: &str, posicion_ms: u32) {
        self.suena_en(uri, contexto, posicion_ms, true);
    }

    /// El motor informa de lo que suena en el celular, que también es de la cuenta.
    fn celular(&mut self, uri: &str, contexto: &str, posicion_ms: u32) {
        self.suena_en(uri, contexto, posicion_ms, false);
    }

    fn marcha(&mut self, m: Marcha) {
        self.suceso(Suceso::Marcha(m));
    }

    /// Lo último que anotó el motor en su registro mientras sonaba.
    fn registro(&mut self, uri: &str, posicion_ms: u32) {
        let suena = Registro::Suena { uri: uri.into(), posicion_ms };
        self.hacer(|a, r| a.aviso_motor(AvisoMotor::Registro(suena), r));
    }

    /// Órdenes que recibió el motor desde la última vez.
    fn ordenes(&mut self) -> Vec<Orden> {
        let enviar = |p| if let PedidoMotor::Enviar(o) = p { Some(o) } else { None };
        std::mem::take(&mut self.motor).into_iter().filter_map(enviar).collect()
    }

    fn suena_en(&mut self, uri: &str, contexto: &str, posicion_ms: u32, aqui: bool) {
        let foto = Foto {
            marcha: Marcha::Sonando,
            pista: Entidad {
                uri: uri.into(),
                nombre: format!("Nombre de {uri}"),
                duracion_ms: 200_000,
                ..Default::default()
            },
            contexto: Entidad { uri: contexto.into(), nombre: "Mi lista".into(), ..Default::default() },
            ancla: Ancla { posicion_ms, momento_ms: self.reloj().epoca, velocidad: 1.0 },
            volumen: Some(if aqui { 50 } else { 90 }),
            activo: Some(aqui),
            opciones: self.app.rep.opciones,
            ..Default::default()
        };
        self.suceso(Suceso::Foto(Box::new(foto)));
    }

    fn responder(&mut self, cual: impl Fn(&Asunto) -> bool, r: Result<Datos, FallaApi>) {
        let i = self
            .api
            .iter()
            .position(|(a, _)| cual(a))
            .unwrap_or_else(|| panic!("no se pidió: {:?}", self.api));
        let (asunto, _) = self.api.remove(i);
        self.hacer(|a, reloj| a.respuesta(asunto, r, reloj));
    }

    fn dispositivo(&mut self) {
        let d = Dispositivo { id: "aparato".into(), nombre: NOMBRE.into(), activo: self.app.rep.activo };
        self.responder(|a| *a == Asunto::Dispositivos, Ok(Datos::Dispositivos(vec![d])));
    }

    /// Entrega «Canciones que te gustan» con mil canciones.
    fn llenar(&mut self) {
        self.responder(|a| matches!(a, Asunto::Pistas { .. }), Ok(Datos::Pistas(pagina(0, 1000))));
    }

    fn reproducciones(&self) -> Vec<&str> {
        self.api
            .iter()
            .filter(|(a, _)| *a == Asunto::Reproducir)
            .map(|(_, p)| p.cuerpo.as_deref().unwrap())
            .collect()
    }

    /// A cuántos milisegundos se le pide al motor la memoria que no usa, mirando por un minuto.
    fn cuando_devuelve(&mut self) -> Vec<u64> {
        let mut veces = vec![];
        for ms in (0..60_000).step_by(100) {
            if self.otros.contains(&Efecto::Adelgazar { motor: true }) {
                veces.push(ms);
            }
            self.otros.clear();
            self.avanzar(100);
        }
        veces
    }
}

fn uri(n: usize) -> String {
    format!("spotify:track:{n:022}")
}

fn ficha(n: usize, nombre: &str) -> Ficha {
    Ficha {
        uri: Uri::leer(&format!("spotify:playlist:{n:022}")).unwrap(),
        nombre: nombre.into(),
        detalle: "De Violeta".into(),
        imagenes: Imagenes::default(),
        total: 3,
        dueno: "violeta".into(),
        compartida: false,
    }
}

#[test]
fn preparar_la_app_desde_cero() {
    let mut b = Banco::con(Ajustes::default(), false, false);
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    assert!(b.app.en_asistente());
    assert!(b.api.is_empty() && b.motor.is_empty(), "sin permiso no se le habla a nadie");

    b.hacer(|a, r| a.escribio(Cual::IdCliente, "abc", r));
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::Entrar), r));
    assert_eq!(b.app.sesion, Sesion::SinEntrar);
    assert!(b.app.anuncio.is_some(), "avisa que el Client ID está incompleto");

    b.hacer(|a, r| a.escribio(Cual::IdCliente, &format!("  {} ", ID.to_uppercase()), r));
    b.hacer(|a, r| a.intro_en_campo(Cual::IdCliente, r));
    assert!(b.otros.contains(&Efecto::IniciarSesion(ID.into())));
    b.hacer(|a, r| a.sesion(AvisoSesion::Lista, r));
    assert!(b.app.en_asistente(), "todavía falta el motor");

    b.hacer(|a, r| a.escribio(Cual::Clave, " clave-de-soloist ", r));
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::Instalar), r));
    assert_eq!(b.motor, [PedidoMotor::Instalar]);
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Avance { hecho: 5, total: 10 }, r));
    assert_eq!(b.app.motor, EstadoMotor::Instalando { hecho: 5, total: 10 });
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Instalado { fecha: 1_798_221_707 }, r));
    assert_eq!(b.motor[1], PedidoMotor::GuardarClave("clave-de-soloist".into()));
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::ClaveGuardada, r));
    assert_eq!(b.app.texto_de(Cual::Clave), "", "la app no se queda con la clave");
    assert!(matches!(b.motor[2], PedidoMotor::Encender { .. }));

    b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
    assert_eq!(b.app.motor, EstadoMotor::SinEmparejar);
    // Buscar el celular puede tomar un buen rato: el motor no se apaga mientras tanto.
    b.avanzar(20 * 60_000);
    b.despertares = 0;
    b.avanzar(10 * 60_000);
    assert_eq!(b.app.motor, EstadoMotor::SinEmparejar);
    assert!(b.despertares < 300, "ni da vueltas esperando: {}", b.despertares);
    b.suceso(Suceso::Sesion { conectado: true, activo: Some(true) });
    assert!(!b.app.en_asistente() && b.app.ajustes.emparejado);
    assert_eq!(b.app.panel.destino, Destino::MeGusta);
}

#[test]
fn reproduce_la_cancion_elegida_con_su_lista_detras() {
    let mut b = Banco::listo();
    b.llenar();
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(6)), r));
    assert!(b.app.esperando());
    assert_eq!(b.app.a_la_vista().nombre, "Canción 5", "se ve enseguida lo que se pidió");
    b.dispositivo();
    assert_eq!(
        b.reproducciones(),
        [format!(r#"{{"context_uri":"{ME_GUSTA}","offset":{{"uri":"{}"}}}}"#, uri(5))]
    );
    b.suena(&uri(5), ME_GUSTA, 0);
    assert!(!b.app.esperando());
    assert!(b.app.es_la_que_suena(Fila::Pista(5)) && !b.app.es_la_que_suena(Fila::Pista(6)));

    // La segunda vez ya se sabe cuál es el dispositivo.
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(8)), r));
    assert_eq!(b.reproducciones().len(), 2);
}

#[test]
fn si_el_motor_abre_otra_cancion_se_corrige_solo() {
    let mut b = Banco::listo();
    b.llenar();
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(6)), r));
    b.dispositivo();
    b.suena(&uri(0), ME_GUSTA, 0);
    b.avanzar(4000);
    assert!(b.reproducciones()[1].starts_with(&format!(r#"{{"uris":["{}","{}""#, uri(5), uri(6))));
    b.responder(|a| *a == Asunto::Reproducir, Ok(Datos::Hecho));
    b.responder(|a| *a == Asunto::Reproducir, Err(FallaApi::Rechazada(403, String::new())));
    assert!(b.motor.contains(&PedidoMotor::Enviar(Orden::Abrir(uri(5)))), "último recurso: directo al motor");
    b.suena(&uri(5), "", 0);
    assert!(!b.app.esperando());
    assert!(b.motor.contains(&PedidoMotor::Enviar(Orden::Encolar(uri(6)))), "lo que sigue queda en cola");
}

#[test]
fn un_dispositivo_viejo_se_vuelve_a_buscar_una_vez() {
    let mut b = Banco::listo();
    b.llenar();
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(1)), r));
    b.dispositivo();
    b.suena(&uri(0), ME_GUSTA, 0);
    b.api.clear();
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(2)), r));
    b.responder(|a| *a == Asunto::Reproducir, Err(FallaApi::NoExiste));
    b.dispositivo();
    b.responder(|a| *a == Asunto::Reproducir, Err(FallaApi::NoExiste));
    assert!(b.reproducciones()[0].contains("uris"), "esta vez el problema es la lista, no el dispositivo");
}

/// Contesta con los Sonus de la cuenta: cómo se llama cada uno y si la cuenta suena ahí.
fn hay_sonus(b: &mut Banco, cuales: &[(&str, bool)]) {
    let todos = cuales.iter().map(|(id, activo)| Dispositivo {
        id: id.to_string(),
        nombre: NOMBRE.into(),
        activo: *activo,
    });
    b.responder(|a| *a == Asunto::Dispositivos, Ok(Datos::Dispositivos(todos.collect())));
}

/// En qué equipos se pidió reproducir.
fn donde_se_pidio(b: &Banco) -> Vec<bool> {
    b.api.iter().filter(|(a, _)| *a == Asunto::Reproducir).map(|(_, p)| p.ruta.contains("=este")).collect()
}

#[test]
fn con_otro_sonus_en_la_cuenta_la_musica_sale_en_este_equipo() {
    // La cuenta suena en el otro: este es el que está quieto.
    let mut b = Banco::listo();
    b.llenar();
    b.celular(&uri(7), LISTA, 0);
    b.motor.clear();
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(1)), r));
    hay_sonus(&mut b, &[("otro", true), ("este", false)]);
    assert_eq!(donde_se_pidio(&b), [true]);
    assert!(b.ordenes().is_empty(), "no hizo falta nada más");

    // Suena en este.
    let mut b = Banco::listo();
    b.llenar();
    b.suena(&uri(7), LISTA, 0);
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(1)), r));
    hay_sonus(&mut b, &[("otro", false), ("este", true)]);
    assert_eq!(donde_se_pidio(&b), [true]);
}

#[test]
fn si_no_se_sabe_cual_sonus_es_este_primero_se_trae_la_cuenta() {
    // Ninguno de los dos suena, o este todavía no aparece en la lista.
    for lista in [&[("otro", false), ("este", false)][..], &[("otro", true)][..]] {
        let mut b = Banco::listo();
        b.llenar();
        b.motor.clear();
        b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(1)), r));
        hay_sonus(&mut b, lista);
        assert!(donde_se_pidio(&b).is_empty());
        assert_eq!(b.ordenes(), [Orden::Activar]);
        b.avanzar(300);
        b.suceso(Suceso::Dispositivo { activo: true });
        hay_sonus(&mut b, &[("otro", false), ("este", true)]);
        assert_eq!(donde_se_pidio(&b), [true]);
        assert_eq!(b.ordenes(), [Orden::VerEstado], "se trae una sola vez");
    }
}

#[test]
fn si_el_otro_sonus_tapa_a_este_se_usa_el_motor() {
    let mut b = Banco::listo();
    b.llenar();
    b.motor.clear();
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(1)), r));
    hay_sonus(&mut b, &[("otro", true)]);
    b.avanzar(300);
    b.suceso(Suceso::Dispositivo { activo: true });
    for _ in 0..3 {
        hay_sonus(&mut b, &[("otro", false)]);
        b.avanzar(3000);
    }
    assert!(donde_se_pidio(&b).is_empty(), "nunca al otro");
    assert_eq!(b.ordenes(), [Orden::Activar, Orden::VerEstado, Orden::Abrir(uri(0))]);
}

#[test]
fn si_el_motor_no_aparece_en_spotify_se_usa_directo() {
    let mut b = Banco::listo();
    b.llenar();
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(1)), r));
    for _ in 0..3 {
        b.responder(|a| *a == Asunto::Dispositivos, Ok(Datos::Dispositivos(vec![])));
        b.avanzar(3000);
    }
    assert_eq!(b.motor.last(), Some(&PedidoMotor::Enviar(Orden::Abrir(uri(0)))));
    b.avanzar(20_000);
    assert!(!b.app.esperando());
    assert!(b.app.anuncio.is_some() || b.app.a_la_vista().vacia());
}

#[test]
fn a_los_diez_minutos_en_pausa_se_apaga_y_despues_retoma() {
    let mut b = Banco::listo();
    b.app.rep.opciones = Opciones { aleatorio: true, repetir: Repetir::Lista };
    b.suena(&uri(7), LISTA, 0);
    b.avanzar(30_000);
    b.suceso(Suceso::Marcha(Marcha::Pausada));
    b.hacer(|a, r| a.cerrar_ventana(r));
    b.motor.clear();
    b.avanzar(9 * 60_000);
    assert!(b.motor.is_empty(), "antes de tiempo no se apaga");
    b.avanzar(60_000);
    assert_eq!(b.motor, [PedidoMotor::Apagar], "a los 10 minutos ya está apagado");
    assert_eq!(b.app.situacion(b.reloj()), Some(Situacion::Pausa));
    b.avanzar(8 * 3_600_000);
    assert_eq!(b.app.proximo(b.reloj()), None, "sin motor ni ventana no hay nada que despierte a la app");
    assert!(b.app.ajustes.consumo.de(Situacion::Pausa).is_some(), "se midió sola");

    b.motor.clear();
    b.hacer(|a, r| a.comando(Comando::Alternar, r));
    assert!(matches!(b.motor[..], [PedidoMotor::Encender { .. }]));
    b.app.rep.opciones = Opciones::default();
    b.conectar();
    b.dispositivo();
    assert_eq!(
        b.reproducciones(),
        [format!(r#"{{"context_uri":"{LISTA}","offset":{{"uri":"{}"}},"position_ms":30000}}"#, uri(7))]
    );
    b.app.rep.opciones = Opciones::default();
    b.suena(&uri(7), LISTA, 30_000);
    assert!(b.motor.contains(&PedidoMotor::Enviar(Orden::Aleatorio(true))));
    assert!(b.motor.contains(&PedidoMotor::Enviar(Orden::Repetir(Repetir::Lista))));
}

#[test]
fn los_controles_del_escritorio_piden_un_estado_y_no_un_cambio() {
    let mut b = Banco::listo();
    b.llenar();
    b.hacer(|a, r| a.doble_clic(Some(Accion::Fila(6)), r));
    b.hacer(|a, r| a.comando(Comando::Seguir, r));
    assert!(b.app.esperando(), "pedir que suene lo que ya viene en camino no lo cancela");

    b.dispositivo();
    b.suena(&uri(5), ME_GUSTA, 10_000);
    b.motor.clear();
    for igual in
        [Comando::Seguir, Comando::Aleatorio(false), Comando::Repetir(Repetir::No), Comando::Volumen(50)]
    {
        b.hacer(|a, r| a.comando(igual, r));
    }
    assert_eq!(b.ordenes(), [], "todo eso ya estaba así");
    for nuevo in [
        Comando::Aleatorio(true),
        Comando::Repetir(Repetir::Pista),
        Comando::Volumen(75),
        Comando::Ir(90_000),
    ] {
        b.hacer(|a, r| a.comando(nuevo, r));
    }
    let ordenes =
        [Orden::Aleatorio(true), Orden::Repetir(Repetir::Pista), Orden::Volumen(75), Orden::Ir(90_000)];
    assert_eq!(b.ordenes(), ordenes);
    assert_eq!(b.app.posicion(b.ms), 90_000);

    b.marcha(Marcha::Pausada);
    b.hacer(|a, r| a.comando(Comando::Seguir, r));
    assert_eq!(b.ordenes(), [Orden::Seguir]);
}

#[test]
fn en_la_bandeja_casi_no_despierta() {
    let mut b = Banco::listo();
    b.llenar();
    b.suena(&uri(7), LISTA, 0);
    b.avanzar(20_000);
    assert!(b.despertares > 18, "con ventana, la aguja avanza cada segundo");
    b.hacer(|a, r| a.cerrar_ventana(r));
    assert!(b.app.panel.pista(Fila::Pista(0)).is_none(), "las listas se sueltan");
    b.avanzar(60_000);
    b.despertares = 0;
    b.otros.clear();
    // Una hora de música: 18 canciones de 200 segundos.
    for n in 0..18 {
        b.suena(&uri(n), LISTA, 0);
        b.avanzar(200_000);
    }
    // Con cada canción el motor deja sin usar la mitad de lo que ocupa. Linux se lo pide ahí mismo, así que no cuesta despertar
    // de nuevo. En Windows hay que esperar a que termine de cargarla: una vez más por canción.
    let de_mas = if cfg!(windows) { 18 } else { 0 };
    assert!(b.despertares <= 10 + de_mas, "despertó {} veces en una hora", b.despertares);
    let pedidos = b.otros.iter().filter(|e| **e == Efecto::Adelgazar { motor: true }).count();
    assert_eq!(pedidos, 18);
    // Da lo mismo si la música se detiene un momento entre una y otra.
    b.otros.clear();
    b.marcha(Marcha::Cargando);
    b.suena(&uri(20), LISTA, 0);
    assert_eq!(b.cuando_devuelve(), [if cfg!(windows) { 20_000 } else { 0 }]);
}

#[test]
fn si_el_motor_se_cae_retoma_y_si_insiste_se_detiene() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 60_000);
    b.avanzar(10_000);
    for _ in 0..3 {
        b.motor.clear();
        b.api.clear();
        b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cayo, r));
        assert!(matches!(b.motor[..], [PedidoMotor::Encender { .. }]));
        b.conectar();
        b.dispositivo();
        assert!(b.reproducciones()[0].contains(r#""position_ms":70000"#), "{:?}", b.reproducciones());
        b.suena(&uri(7), LISTA, 70_000);
    }
    b.motor.clear();
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cayo, r));
    assert!(matches!(b.app.motor, EstadoMotor::Falla(_)) && b.motor.is_empty());
    // Se puede insistir a mano.
    b.hacer(|a, r| a.accionar(Accion::Alternar, r));
    assert!(matches!(b.motor[..], [PedidoMotor::Encender { .. }]));
}

#[test]
fn un_motor_pegado_se_reinicia() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 190_000);
    b.motor.clear();
    b.avanzar(21_000);
    assert_eq!(b.motor, SOSPECHA, "primero pregunta");
    b.avanzar(14_000);
    assert!(b.motor.contains(&PedidoMotor::Apagar));
    assert!(matches!(b.motor.last(), Some(PedidoMotor::Encender { .. })));
}

/// Un equipo que estuvo detenido un rato, o una hora corregida, dejan la aguja adelantada.
#[test]
fn si_la_musica_avanza_no_se_reinicia_el_motor() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    b.hacer(|a, r| a.cerrar_ventana(r));
    b.avanzar(210_000);
    b.motor.clear();
    b.registro(&uri(7), 140_000);
    b.avanzar(8_000);
    b.registro(&uri(7), 140_000);
    assert!(b.app.rep.posicion(b.ms) == 200_000, "todavía no se sabe");
    b.avanzar(4_000);
    b.registro(&uri(7), 150_000);
    b.motor.clear();
    b.despertares = 0;
    b.avanzar(30_000);
    assert_eq!(b.app.rep.posicion(b.ms), 180_000);
    assert!(b.motor.is_empty() && b.despertares <= 1, "ya no hay nada que vigilar: {:?}", b.motor);
}

#[test]
fn un_motor_pegado_retoma_donde_se_quedo() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    b.avanzar(211_000);
    for _ in 0..3 {
        b.registro(&uri(7), 61_000);
        b.registro(&uri(8), 5_000);
        b.avanzar(4_000);
    }
    b.avanzar(3_000);
    assert!(matches!(b.motor.last(), Some(PedidoMotor::Encender { .. })));
    b.conectar();
    b.dispositivo();
    assert!(b.reproducciones()[0].contains(r#""position_ms":61000"#), "{:?}", b.reproducciones());
}

#[test]
fn al_suspender_el_equipo_se_pausa_y_despues_sigue_donde_iba() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 60_000);
    b.hacer(|a, r| a.cerrar_ventana(r));
    b.avanzar(30_000);
    b.motor.clear();
    b.hacer(|a, r| a.suspender(r));
    assert_eq!(b.ordenes(), [Orden::Pausar]);
    // El reloj sigue corriendo, y el motor contesta recién al volver.
    b.ms += 8 * 3_600_000;
    b.hacer(|a, r| a.despertar(r));
    b.marcha(Marcha::Pausada);
    b.avanzar(1_000);
    assert_eq!(b.app.rep.posicion(b.ms), 90_000);
    assert_eq!(b.app.motor, EstadoMotor::Apagado, "la pausa fue larga");
    assert!(!b.motor.iter().any(|p| matches!(p, PedidoMotor::Encender { .. })), "nada parte solo");
    b.hacer(|a, r| a.comando(Comando::Alternar, r));
    b.conectar();
    b.dispositivo();
    assert!(b.reproducciones()[0].contains(r#""position_ms":90000"#), "{:?}", b.reproducciones());
}

#[test]
fn al_suspender_el_equipo_no_se_toca_lo_del_celular() {
    let mut b = Banco::listo();
    b.celular(&uri(7), LISTA, 60_000);
    b.motor.clear();
    b.hacer(|a, r| a.suspender(r));
    assert_eq!(b.motor, []);
    b.ms += 3_600_000;
    b.hacer(|a, r| a.despertar(r));
    assert_eq!(b.ordenes(), [Orden::VerEstado]);
}

#[test]
fn al_volver_de_una_suspension_se_espera_de_nuevo_a_internet() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 60_000);
    b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Registro(Registro::Rechazo), r));
    assert_eq!(b.app.motor, EstadoMotor::SinConexion);
    b.ms += 3_600_000;
    b.hacer(|a, r| a.despertar(r));
    b.avanzar(1_000);
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Registro(Registro::Rechazo), r));
    assert_eq!(b.app.motor, EstadoMotor::SinConexion, "la hora que durmió no cuenta como intentos");
}

#[test]
fn una_version_vencida_se_renueva_sola_y_no_entra_en_bucle() {
    let mut b = Banco::listo();
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Vencido, r));
    assert_eq!(b.motor, [PedidoMotor::Instalar]);
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Instalado { fecha: EPOCA / 1000 }, r));
    assert!(matches!(b.motor.last(), Some(PedidoMotor::Encender { .. })));
    b.motor.clear();
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Vencido, r));
    assert!(b.motor.is_empty() && matches!(b.app.motor, EstadoMotor::Falla(_)));
}

#[test]
fn renueva_el_motor_viejo_cuando_nadie_lo_usa() {
    let mut b = Banco::listo();
    b.app.ajustes.motor_fecha = EPOCA / 1000 - 70 * 86_400;
    b.suena(&uri(7), LISTA, 0);
    b.suceso(Suceso::Marcha(Marcha::Pausada));
    b.motor.clear();
    b.avanzar(10 * 60_000);
    assert_eq!(b.motor, [PedidoMotor::Apagar, PedidoMotor::Instalar]);
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Fallo("Sin internet.".into()), r));
    assert_eq!(b.app.motor, EstadoMotor::Apagado, "la versión que había sigue sirviendo");
    assert_eq!(b.motor.len(), 2);
}

#[test]
fn buscar_y_volver() {
    let mut b = Banco::listo();
    b.llenar();
    b.hacer(|a, r| a.rueda(600, 500, -5.0, r));
    let antes = b.app.panel.desplazamiento;
    assert!(antes > 0);
    b.api.clear();
    b.hacer(|a, r| a.escribio(Cual::Buscador, "v", r));
    b.avanzar(100);
    b.hacer(|a, r| a.escribio(Cual::Buscador, "violeta", r));
    b.avanzar(340);
    assert!(b.api.is_empty(), "espera a que se termine de escribir");
    b.avanzar(20);
    assert_eq!(b.api.len(), 1);
    assert!(b.api[0].1.ruta.contains("q=violeta&"));

    // Escribe otra cosa antes de que llegue la respuesta: la vieja se descarta.
    b.hacer(|a, r| a.escribio(Cual::Buscador, "violeta parra", r));
    let hallados =
        |n: usize| Resultados { pistas: Pagina::de((0..n).map(pista).collect(), 40), ..Default::default() };
    b.responder(|a| matches!(a, Asunto::Busqueda { .. }), Ok(Datos::Resultados(Box::new(hallados(1)))));
    assert_eq!(b.app.panel.fila(0), Some(Fila::Cargando));
    b.avanzar(400);
    b.responder(|a| matches!(a, Asunto::Busqueda { .. }), Ok(Datos::Resultados(Box::new(hallados(10)))));
    assert_eq!(b.app.panel.cuenta(), 8);

    // Abre algo desde los resultados, vuelve, y los resultados siguen ahí sin pedirlos de nuevo.
    b.hacer(|a, r| a.abrir_ficha(&ficha(1, "Antología"), r));
    assert!(b.otros.contains(&Efecto::EscribirCampo("".into())), "el buscador no queda con texto ajeno");
    b.api.clear();
    b.hacer(|a, r| a.accionar(Accion::Atras, r));
    assert_eq!(b.app.panel.destino, Destino::Busqueda);
    assert_eq!(b.app.panel.cuenta(), 8);
    assert!(b.otros.contains(&Efecto::EscribirCampo("violeta parra".into())));

    b.hacer(|a, r| a.escribio(Cual::Buscador, "", r));
    assert_eq!(b.app.panel.destino, Destino::MeGusta);
    assert_eq!(b.app.panel.desplazamiento, antes, "vuelve a donde estaba");
    assert!(b.api.is_empty());
}

#[test]
fn recorrer_una_lista_larga_no_descarga_todo() {
    let mut b = Banco::listo();
    b.llenar();
    b.api.clear();
    let d = b.app.distribucion().unwrap();
    let mango = b.app.barra_panel(&d).unwrap().mango();
    b.hacer(|a, r| a.pulsar(Some(Accion::BarraPanel), mango.x + 2, mango.y + 3, r));
    for y in (mango.y..700).step_by(5) {
        b.hacer(|a, r| a.mover(mango.x + 2, y, None, r));
    }
    b.hacer(|a, r| a.soltar(r));
    b.avanzar(200);
    let desde: Vec<_> = b
        .api
        .iter()
        .filter_map(|(a, _)| if let Asunto::Pistas { desde, .. } = a { Some(*desde) } else { None })
        .collect();
    assert_eq!(desde, [950], "solo lo que quedó a la vista");
    let total = b.app.alto_panel(&d);
    assert_eq!(b.app.panel.desplazamiento, total - d.panel.unwrap().al);
}

#[test]
fn el_teclado_recorre_y_la_vista_lo_sigue() {
    let mut b = Banco::listo();
    b.llenar();
    b.hacer(|a, r| a.tecla(Tecla::Abajo, r));
    assert_eq!(b.app.panel.elegida, Some(1), "salta el encabezado");
    for _ in 0..20 {
        b.hacer(|a, r| a.tecla(Tecla::Abajo, r));
    }
    assert_eq!(b.app.panel.elegida, Some(21));
    let d = b.app.distribucion().unwrap();
    let (arriba, alto) = (b.app.panel.arriba(21, &d.m) - b.app.panel.desplazamiento, d.panel.unwrap().al);
    assert!(arriba >= 0 && arriba + 50 <= alto, "{arriba} de {alto}");
    b.hacer(|a, r| a.tecla(Tecla::Fin, r));
    assert_eq!(b.app.panel.elegida, Some(1000));
    b.hacer(|a, r| a.tecla(Tecla::Inicio, r));
    assert_eq!((b.app.panel.elegida, b.app.panel.desplazamiento), (Some(1), 0));
    b.hacer(|a, r| a.tecla(Tecla::Intro, r));
    assert!(b.app.esperando());
}

#[test]
fn el_permiso_vencido_se_renueva_con_un_boton() {
    let mut b = Banco::listo();
    b.responder(|a| matches!(a, Asunto::Pistas { .. }), Err(FallaApi::SinPermiso));
    assert_eq!(b.app.sesion, Sesion::Vencida);
    assert_eq!(b.app.panel.fila(1), Some(Fila::Falla));
    b.hacer(|a, r| a.accionar(Accion::VolverAEntrar, r));
    assert!(b.otros.contains(&Efecto::IniciarSesion(ID.into())));
    b.api.clear();
    b.hacer(|a, r| a.sesion(AvisoSesion::Lista, r));
    b.llenar();
    assert_eq!(b.app.panel.cuenta(), 1001);
}

#[test]
fn el_boton_de_guardar_dice_la_verdad() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    let actual = Uri::leer(&uri(7)).unwrap();
    b.responder(|a| matches!(a, Asunto::Guardada { uri, .. } if *uri == actual), Ok(Datos::Guardada(false)));
    b.hacer(|a, r| a.accionar(Accion::GuardarActual, r));
    assert_eq!(b.app.guardada, Some((actual, true)), "responde de inmediato");
    b.responder(
        |a| matches!(a, Asunto::Guardar { uri, valor: true, .. } if *uri == actual),
        Err(FallaApi::SinInternet),
    );
    assert_eq!(b.app.guardada, Some((actual, false)), "si falla, se deshace");
}

#[test]
fn mover_la_aguja_y_el_volumen() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    b.motor.clear();
    let d = b.app.distribucion().unwrap();
    let medio = d.avance.x + d.avance.an / 2;
    b.hacer(|a, r| a.pulsar(Some(Accion::Avance), d.avance.x, d.avance.y + 5, r));
    b.hacer(|a, r| a.mover(medio, d.avance.y + 5, None, r));
    assert!(b.motor.is_empty(), "mientras se arrastra no se salta");
    b.hacer(|a, r| a.soltar(r));
    let [PedidoMotor::Enviar(Orden::Ir(ms))] = b.motor[..] else { panic!("{:?}", b.motor) };
    assert!(ms.abs_diff(100_000) < 300);
    assert!(b.app.rep.posicion(b.ms).abs_diff(ms) < 2, "la aguja queda ahí enseguida");

    b.motor.clear();
    b.hacer(|a, r| a.pulsar(Some(Accion::Volumen), d.volumen.derecha(), d.volumen.y, r));
    b.hacer(|a, r| a.soltar(r));
    assert_eq!(b.motor, [PedidoMotor::Enviar(Orden::Volumen(100))]);
    b.hacer(|a, r| a.accionar(Accion::Silencio, r));
    b.hacer(|a, r| a.accionar(Accion::Silencio, r));
    assert_eq!(b.app.rep.volumen, 100);
    b.hacer(|a, r| a.rueda(10, d.banda.y + 10, -1.0, r));
    assert_eq!(b.app.rep.volumen, 94);
}

#[test]
fn el_menu_actua_sobre_la_fila_elegida() {
    let mut b = Banco::listo();
    b.llenar();
    b.suena(&uri(7), LISTA, 0);
    b.motor.clear();
    b.hacer(|a, _| a.menu(Some(Accion::Fila(3))));
    let Some(Efecto::Menu(opciones)) = b.otros.last().cloned() else { panic!() };
    assert!(opciones.iter().any(|o| matches!(o, Opcion::Comando { comando: Comando::Guardar(false), .. })));
    b.hacer(|a, r| a.comando(Comando::Encolar, r));
    assert_eq!(b.motor, [PedidoMotor::Enviar(Orden::Encolar(uri(2)))]);
    b.hacer(|a, r| a.comando(Comando::CopiarEnlace, r));
    assert!(b.otros.contains(&Efecto::Copiar(format!("https://open.spotify.com/track/{:022}", 2))));
    b.otros.clear();
    b.hacer(|a, _| a.menu(Some(Accion::Avance)));
    assert!(b.otros.is_empty(), "donde no hay nada que hacer no aparece menú");
}

// ---- Canciones parecidas ---------------------------------------------------------------------

/// Con el buscador abierto y diez canciones halladas.
fn buscando() -> Banco {
    let mut b = Banco::listo();
    b.llenar();
    b.api.clear();
    b.hacer(|a, r| a.escribio(Cual::Buscador, "violeta", r));
    b.avanzar(400);
    let hallados = Resultados { pistas: Pagina::de((0..10).map(pista).collect(), 40), ..Default::default() };
    b.responder(|a| matches!(a, Asunto::Busqueda { .. }), Ok(Datos::Resultados(Box::new(hallados))));
    b
}

fn en_menu(b: &mut Banco, accion: Accion) -> Vec<Opcion> {
    b.otros.clear();
    b.hacer(|a, _| a.menu(Some(accion)));
    let Some(Efecto::Menu(opciones)) = b.otros.pop() else { panic!("no hubo menú") };
    opciones
}

fn rotulos(opciones: &[Opcion]) -> Vec<&str> {
    let rotulo = |o| match o {
        &Opcion::Comando { ref texto, .. } | &Opcion::Submenu { ref texto, .. } => texto.as_str(),
        Opcion::Separador => "-",
    };
    opciones.iter().map(rotulo).collect()
}

fn submenu<'a>(opciones: &'a [Opcion], cual: &str) -> &'a [Opcion] {
    let hallado = opciones.iter().find_map(|o| match o {
        Opcion::Submenu { texto, opciones, activa: true } if texto == cual => Some(&opciones[..]),
        _ => None,
    });
    hallado.unwrap_or_else(|| panic!("no está «{cual}»: {opciones:?}"))
}

#[test]
fn una_cancion_buscada_suena_sola_para_que_siga_spotify() {
    let mut b = buscando();
    // En la fila 0 está el nombre del grupo.
    b.hacer(|a, r| a.accionar(Accion::ReproducirFila(2), r));
    assert_eq!(b.ordenes(), [Orden::Activar]);
    b.suceso(Suceso::Dispositivo { activo: true });
    assert!(b.ordenes().contains(&Orden::Abrir(uri(1))));
    assert_eq!(b.reproducciones(), [""; 0], "por la Web API no seguiría con nada");
    b.suena(&uri(1), "", 0);
    assert!(!b.app.esperando());
    assert!(b.ordenes().iter().all(|o| !matches!(o, Orden::Encolar(_))), "ni los demás resultados");
    // La que elige Spotify se muestra como cualquier otra.
    b.suena(&uri(77), "", 0);
    assert_eq!(b.app.a_la_vista().uri, uri(77));
}

#[test]
fn siguiente_en_una_cancion_sola_va_al_final() {
    let mut b = buscando();
    b.app.rep.activo = true;
    b.hacer(|a, r| a.accionar(Accion::ReproducirFila(2), r));
    b.suena(&uri(1), "", 0);
    b.motor.clear();
    b.hacer(|a, r| a.comando(Comando::Siguiente, r));
    assert_eq!(b.ordenes(), [Orden::Ir(199_000)]);
    // Insistir mientras termina no hace nada más.
    b.hacer(|a, r| a.comando(Comando::Siguiente, r));
    assert_eq!(b.ordenes(), []);
    // La que eligió Spotify ya tiene otras detrás.
    b.suena(&uri(77), "", 0);
    b.motor.clear();
    b.hacer(|a, r| a.comando(Comando::Siguiente, r));
    assert_eq!(b.ordenes(), [Orden::Siguiente]);
    // En pausa, además hay que ponerla en marcha.
    b.hacer(|a, r| a.accionar(Accion::ReproducirFila(2), r));
    b.suena(&uri(1), "", 0);
    b.marcha(Marcha::Pausada);
    b.motor.clear();
    b.hacer(|a, r| a.comando(Comando::Siguiente, r));
    assert_eq!(b.ordenes(), [Orden::Ir(199_000), Orden::Seguir]);
    // Desde una lista, Siguiente es la siguiente.
    b.hacer(|a, r| a.reproducir_ficha(&ficha(1, "Antología"), r));
    b.dispositivo();
    b.suena(&uri(1), &ficha(1, "").uri.to_string(), 0);
    b.avanzar(3_000);
    b.suena(&uri(1), &ficha(1, "").uri.to_string(), 3_000);
    b.motor.clear();
    b.hacer(|a, r| a.comando(Comando::Siguiente, r));
    assert_eq!(b.ordenes(), [Orden::Siguiente]);
}

#[test]
fn si_no_sigue_ninguna_parecida_se_dice_que_revisar() {
    let sola = |desde: u32| {
        let mut b = buscando();
        b.app.rep.activo = true;
        b.hacer(|a, r| a.accionar(Accion::ReproducirFila(2), r));
        b.suena(&uri(1), "", desde);
        b.app.anuncio = None;
        b
    };
    let avisa = |b: &Banco| b.app.anuncio.as_ref().is_some_and(|a| a.texto.contains("Autoplay"));
    let al_comienzo =
        |b: &Banco| Suceso::Posicion(Ancla { posicion_ms: 0, momento_ms: b.reloj().epoca, velocidad: 0.0 });

    // Con Autoplay apagado, el motor vuelve al comienzo y se queda en pausa.
    let mut b = sola(199_000);
    b.marcha(Marcha::Pausada);
    let comienzo = al_comienzo(&b);
    b.suceso(comienzo);
    b.avanzar(4_000);
    assert!(!avisa(&b), "Spotify puede estar buscándola");
    b.avanzar(4_000);
    assert!(avisa(&b));

    // Si sigue otra, no hay nada que decir.
    let mut b = sola(199_000);
    b.marcha(Marcha::Pausada);
    b.suena(&uri(77), "", 0);
    b.avanzar(9_000);
    assert!(!avisa(&b));

    // Tampoco si la pausó la persona, en el medio o casi al final.
    for desde in [100_000, 198_000] {
        let mut b = sola(desde);
        b.marcha(Marcha::Pausada);
        b.avanzar(9_000);
        assert!(!avisa(&b), "{desde}");
    }
}

#[test]
fn descubrir_parecidas_deja_la_cancion_sola() {
    let mut b = Banco::listo();
    b.llenar();
    b.suena(&uri(7), LISTA, 60_000);
    b.app.rep.opciones.repetir = Repetir::Pista;
    b.motor.clear();
    en_menu(&mut b, Accion::Fila(3));
    b.hacer(|a, r| a.comando(Comando::Descubrir, r));
    assert_eq!(b.ordenes(), [Orden::Abrir(uri(2))]);
    assert_eq!(b.app.a_la_vista().nombre, "Canción 2");
    b.suena(&uri(2), "", 0);
    assert_eq!(b.ordenes(), [Orden::Repetir(Repetir::No)], "repetida no terminaría nunca");

    // La que ya suena no vuelve a empezar.
    b.avanzar(30_000);
    b.app.rep.opciones.repetir = Repetir::No;
    b.motor.clear();
    let opciones = en_menu(&mut b, Accion::VerAlbum);
    assert!(rotulos(&opciones).contains(&"Descubrir parecidas"));
    b.hacer(|a, r| a.comando(Comando::Descubrir, r));
    assert_eq!(b.ordenes(), [Orden::Abrir(uri(2))]);
    b.suena(&uri(2), "", 0);
    let [Orden::Ir(ms)] = b.ordenes()[..] else { panic!() };
    assert!(ms.abs_diff(30_000) < 1_500, "{ms}");

    // Una que Spotify no tiene se dice de inmediato.
    en_menu(&mut b, Accion::Fila(4));
    b.hacer(|a, r| a.comando(Comando::Descubrir, r));
    assert!(b.ordenes().is_empty() && b.app.anuncio.is_some());
}

#[test]
fn repetir_la_lista_no_deja_atrapada_a_la_cancion_buscada() {
    for (antes, manda) in [(Repetir::Lista, true), (Repetir::Pista, false), (Repetir::No, false)] {
        let mut b = buscando();
        b.app.rep.activo = true;
        b.app.rep.opciones.repetir = antes;
        b.hacer(|a, r| a.accionar(Accion::ReproducirFila(2), r));
        b.suena(&uri(1), "", 0);
        assert_eq!(b.ordenes().contains(&Orden::Repetir(Repetir::No)), manda, "{antes:?}");
    }
}

// ---- Menú de una canción ---------------------------------------------------------------------

/// Con una playlist propia abierta, otra más en la biblioteca y una ajena.
fn en_una_propia() -> Banco {
    let mut b = Banco::listo();
    let ajena = Ficha { dueno: "spotify".into(), ..ficha(9, "Éxitos") };
    let fichas = vec![ficha(1, "Antología"), ajena, ficha(2, "Asado & más")];
    b.responder(|a| matches!(a, Asunto::Estante { .. }), Ok(Datos::Fichas(Pagina::de(fichas, 3))));
    b.hacer(|a, r| a.abrir_ficha(&ficha(1, "Antología"), r));
    b.api.retain(|(a, _)| matches!(a, Asunto::Pistas { .. }));
    b.api.remove(0);
    b.llenar();
    b.api.clear();
    b.otros.clear();
    b
}

#[test]
fn el_menu_completo_de_una_cancion() {
    let mut b = en_una_propia();
    let opciones = en_menu(&mut b, Accion::Fila(3));
    assert_eq!(
        rotulos(&opciones),
        [
            "Reproducir",
            "Descubrir parecidas",
            "Agregar a la cola",
            "-",
            "Guardar en Canciones que te gustan",
            "Agregar a una playlist",
            "Quitar de esta playlist",
            "-",
            "Abrir en Spotify",
            "Copiar enlace"
        ]
    );
    let listas = submenu(&opciones, "Agregar a una playlist");
    assert_eq!(rotulos(listas), ["Nueva playlist", "-", "Antología", "Asado & más"], "la ajena no se ofrece");
    // Fuera de una playlist propia no hay de dónde quitarla.
    b.hacer(|a, r| a.abrir(Destino::MeGusta, None, r));
    b.llenar();
    let opciones = en_menu(&mut b, Accion::Fila(3));
    assert!(!rotulos(&opciones).contains(&"Quitar de esta playlist"));
}

#[test]
fn se_puede_ir_a_cualquiera_de_sus_artistas() {
    use crate::nucleo::modelo::Autor;
    use crate::nucleo::uri::Id;
    let id = |n: usize| Id::leer(&format!("{n:022}")).unwrap();
    let mut b = Banco::listo();
    let mut varias = pagina(0, 2);
    let p = &mut varias.elementos[0];
    p.artistas = "Tyler, The Creator, Otra".into();
    p.artista_id = Some(id(1));
    p.autores = [(1, "Tyler, The Creator"), (2, "Otra")]
        .map(|(n, nombre)| Autor { id: id(n), nombre: nombre.into() })
        .into();
    varias.elementos[1].artista_id = Some(id(3));
    b.responder(|a| matches!(a, Asunto::Pistas { .. }), Ok(Datos::Pistas(varias)));
    let opciones = en_menu(&mut b, Accion::Fila(1));
    assert_eq!(rotulos(submenu(&opciones, "Ir al artista")), ["Tyler, The Creator", "Otra"]);
    // Con uno solo no hace falta elegir.
    let artista = |n| Uri::nueva(crate::nucleo::uri::Clase::Artista, id(n));
    let opciones = en_menu(&mut b, Accion::Fila(2));
    let directa =
        |o: &Opcion| matches!(o, Opcion::Comando { comando: Comando::IrArtista(u), .. } if *u == artista(3));
    assert!(opciones.iter().any(directa));
    en_menu(&mut b, Accion::Fila(1));
    // También mientras empieza a sonar.
    b.hacer(|a, r| a.accionar(Accion::ReproducirFila(1), r));
    let opciones = en_menu(&mut b, Accion::VerArtista);
    assert_eq!(rotulos(submenu(&opciones, "Ir al artista")), ["Tyler, The Creator", "Otra"]);
    b.hacer(|a, r| a.comando(Comando::IrArtista(artista(2)), r));
    assert_eq!(b.app.panel.destino, Destino::Ficha(artista(2)));
}

#[test]
fn el_menu_sabe_si_la_cancion_esta_guardada() {
    let mut b = buscando();
    let dice = |b: &mut Banco, fila| {
        let opciones = en_menu(b, Accion::Fila(fila));
        rotulos(&opciones).iter().find(|t| t.contains("que te gustan")).unwrap().to_string()
    };
    let i = b.api.iter().position(|(a, _)| matches!(a, Asunto::Guardadas { .. })).expect("pregunta sola");
    let Asunto::Guardadas { uris, .. } = &b.api[i].0 else { panic!() };
    assert_eq!(uris.len(), 6, "las que se ven del grupo");
    let valores = (0..6).map(|n| n == 1).collect();
    b.responder(|a| matches!(a, Asunto::Guardadas { .. }), Ok(Datos::Guardadas(valores)));
    assert_eq!(dice(&mut b, 1), "Guardar en Canciones que te gustan");
    assert_eq!(dice(&mut b, 2), "Quitar de Canciones que te gustan");
    b.hacer(|a, r| a.comando(Comando::Guardar(false), r));
    assert_eq!(dice(&mut b, 2), "Guardar en Canciones que te gustan");
    b.responder(|a| matches!(a, Asunto::Guardar { .. }), Err(FallaApi::SinInternet));
    assert_eq!(dice(&mut b, 2), "Quitar de Canciones que te gustan", "no se pudo");
    // No se pregunta de nuevo por lo que ya se sabe.
    b.api.clear();
    b.hacer(|a, r| a.rueda(600, 300, -1.0, r));
    b.avanzar(500);
    assert!(!b.api.iter().any(|(a, _)| matches!(a, Asunto::Guardadas { .. })), "{:?}", b.api);
    // Lo que se guardó mientras llegaba la respuesta no se pierde.
    let mut b = buscando();
    en_menu(&mut b, Accion::Fila(1));
    b.hacer(|a, r| a.comando(Comando::Guardar(true), r));
    b.responder(|a| matches!(a, Asunto::Guardadas { .. }), Ok(Datos::Guardadas(vec![false; 6])));
    assert_eq!(dice(&mut b, 1), "Quitar de Canciones que te gustan");
}

#[test]
fn quitar_de_las_que_te_gustan_actualiza_la_lista() {
    let mut b = Banco::listo();
    b.llenar();
    b.api.clear();
    b.hacer(|a, r| a.rueda(600, 500, -5.0, r));
    let antes = b.app.panel.desplazamiento;
    en_menu(&mut b, Accion::Fila(6));
    b.hacer(|a, r| a.comando(Comando::Guardar(false), r));
    b.api.retain(|(a, _)| matches!(a, Asunto::Guardar { .. }));
    b.responder(|a| matches!(a, Asunto::Guardar { .. }), Ok(Datos::Hecho));
    assert!(b.app.panel.pista(Fila::Pista(5)).is_some(), "la pantalla no se vacía");
    b.responder(|a| matches!(a, Asunto::Pistas { .. }), Ok(Datos::Pistas(pagina(0, 999))));
    assert_eq!((b.app.panel.cuenta(), b.app.panel.desplazamiento), (1000, antes));
    assert_eq!(b.app.panel.encabezado.detalle, "999 canciones");
}

// ---- Cambios en las playlists ----------------------------------------------------------------

fn es_usuario(a: &Asunto) -> bool {
    matches!(a, Asunto::Usuario { .. })
}

fn es_cambio(a: &Asunto) -> bool {
    matches!(a, Asunto::Cambio { .. })
}

fn anuncio(b: &Banco) -> &str {
    &b.app.anuncio.as_ref().unwrap().texto
}

#[test]
fn agregar_a_una_playlist_y_quitar_de_ella() {
    let mut b = en_una_propia();
    b.hacer(|a, r| a.rueda(600, 500, -5.0, r));
    let antes = b.app.panel.desplazamiento;
    en_menu(&mut b, Accion::Fila(3));
    let otra = ficha(2, "").uri;
    b.hacer(|a, r| a.comando(Comando::AgregarALista(otra), r));
    let (_, p) = &b.api[0];
    assert_eq!(p.metodo.como_texto(), "POST");
    assert_eq!(p.ruta, format!("/v1/playlists/{}/items", otra.id.como_texto()));
    b.responder(es_cambio, Ok(Datos::Hecho));
    assert_eq!(anuncio(&b), "«Canción 2» quedó en «Asado & más».");
    assert!(b.api.iter().any(|(a, _)| matches!(a, Asunto::Estante { .. })), "cambió su cantidad");
    assert!(!b.api.iter().any(|(a, _)| matches!(a, Asunto::Pistas { .. })), "la abierta es otra");

    b.api.clear();
    en_menu(&mut b, Accion::Fila(3));
    b.hacer(|a, r| a.comando(Comando::QuitarDeLista, r));
    assert_eq!(b.api[0].1.metodo.como_texto(), "DELETE");
    b.responder(es_cambio, Ok(Datos::Hecho));
    assert_eq!(anuncio(&b), "«Canción 2» ya no está en «Antología».");
    b.responder(|a| matches!(a, Asunto::Pistas { .. }), Ok(Datos::Pistas(pagina(0, 999))));
    assert_eq!(
        (b.app.panel.donde_sugiere(), b.app.panel.desplazamiento),
        (Some(1000), antes),
        "sigue donde estaba"
    );

    en_menu(&mut b, Accion::Fila(3));
    b.hacer(|a, r| a.comando(Comando::QuitarDeLista, r));
    b.responder(es_cambio, Err(FallaApi::SinInternet));
    assert_eq!(anuncio(&b), FallaApi::SinInternet.mensaje());
}

#[test]
fn dos_cambios_seguidos_dejan_las_cantidades_al_dia() {
    let mut b = en_una_propia();
    for n in [1, 2] {
        en_menu(&mut b, Accion::Fila(3));
        b.hacer(|a, r| a.comando(Comando::AgregarALista(ficha(n, "").uri), r));
        b.responder(es_cambio, Ok(Datos::Hecho));
    }
    let es_estante = |a: &Asunto| matches!(a, Asunto::Estante { .. });
    let fichas = || Ok(Datos::Fichas(Pagina::de(vec![ficha(1, "Antología"), ficha(2, "Asado & más")], 2)));
    for quedan in [1, 0] {
        b.responder(es_estante, fichas());
        // La primera lectura pudo salir antes del segundo cambio.
        assert_eq!(b.api.iter().filter(|(a, _)| es_estante(a)).count(), quedan);
    }
}

/// Escribe un nombre en el cuadro abierto y lo acepta con Intro.
fn aceptar_con(b: &mut Banco, nombre: &str) {
    b.hacer(|a, r| a.escribio(Cual::Nombre, nombre, r));
    b.hacer(|a, r| a.intro_en_campo(Cual::Nombre, r));
}

/// Elige una opción del clic derecho en una fila de la biblioteca.
fn en_la_columna(b: &mut Banco, fila: usize, comando: Comando) {
    en_menu(b, Accion::FilaBiblioteca(fila));
    b.hacer(|a, r| a.comando(comando, r));
}

fn nombres(b: &Banco) -> Vec<&str> {
    b.app.biblioteca.estante(Seccion::Listas).fichas.iter().map(|f| &*f.nombre).collect()
}

/// Lo último que quedó en el disco para mostrar las playlists al abrir la ventana.
fn copia(b: &Banco) -> &str {
    let copia = |e| if let &Efecto::GuardarEstante(Seccion::Listas, ref c) = e { Some(c) } else { None };
    b.otros.iter().rev().find_map(copia).expect("no se guardó")
}

#[test]
fn una_playlist_nueva_pregunta_como_se_llama() {
    let mut b = en_una_propia();
    let nueva = |b: &mut Banco| {
        en_menu(b, Accion::Fila(3));
        b.hacer(|a, r| a.comando(Comando::AgregarAListaNueva, r));
    };
    nueva(&mut b);
    assert!(b.api.is_empty(), "todavía no se crea nada");
    assert_eq!(b.app.texto_de(Cual::Nombre), "Canción 2", "propone el de la canción");
    assert_eq!(b.otros, [Efecto::EnfocarCampo]);
    aceptar_con(&mut b, "  ");
    assert!(b.api.is_empty() && b.app.cuadro.is_some(), "sin nombre no hay playlist");
    aceptar_con(&mut b, "  Para el \"asado\" ");
    assert!(b.app.cuadro.is_none() && b.otros.contains(&Efecto::SoltarCampo));
    assert!(b.api[0].1.cuerpo.as_ref().unwrap().contains(r#""name":"Para el \"asado\"""#));
    let creada = ficha(50, "Para el \"asado\"");
    b.responder(es_cambio, Ok(Datos::Ficha(Box::new(creada.clone()))));
    assert_eq!(nombres(&b)[0], "Para el \"asado\"", "se ve apenas existe");
    assert!(copia(&b).contains("Para el"));
    assert!(b.api[0].1.ruta.contains(creada.uri.id.como_texto()));
    assert!(b.api[0].1.cuerpo.as_ref().unwrap().contains(&uri(2)));
    b.responder(es_cambio, Ok(Datos::Hecho));
    assert_eq!(anuncio(&b), "Se creó la playlist «Para el \"asado\"» con la canción.");

    // Si se corta entre los dos pasos, se dice cómo quedó.
    nueva(&mut b);
    b.hacer(|a, r| a.intro_en_campo(Cual::Nombre, r));
    b.responder(es_cambio, Ok(Datos::Ficha(Box::new(ficha(51, "Canción 2")))));
    b.responder(es_cambio, Err(FallaApi::SinInternet));
    assert!(anuncio(&b).starts_with("Se creó «Canción 2», pero quedó vacía."));
}

#[test]
fn el_menu_de_una_playlist_ofrece_lo_que_se_puede_hacer_con_ella() {
    let mut b = en_una_propia();
    let propia = ["Cambiar nombre", "Eliminar playlist", "-", "Abrir en Spotify", "Copiar enlace"];
    let ajena = ["Quitar de tu biblioteca", "-", "Abrir en Spotify", "Copiar enlace"];
    let ninguna = ["Abrir en Spotify", "Copiar enlace"];
    let dice = |b: &mut Banco, accion, comienzo: &[&str], sigue: &[&str]| {
        let opciones = en_menu(b, accion);
        assert_eq!(rotulos(&opciones), [comienzo, &["-"], sigue].concat());
    };
    let (fila, abierta) = (["Reproducir", "Abrir"], ["Reproducir"]);
    dice(&mut b, Accion::FilaBiblioteca(1), &fila, &propia);
    dice(&mut b, Accion::FilaBiblioteca(2), &fila, &ajena);
    // Lo mismo en el nombre de la que está abierta, que ya no hace falta abrir.
    dice(&mut b, Accion::Cabecera, &abierta, &propia);
    // La que no está en su biblioteca no tiene de dónde quitarse.
    b.hacer(|a, r| a.abrir_ficha(&ficha(70, "De otra persona"), r));
    dice(&mut b, Accion::Cabecera, &abierta, &ninguna);
    // Mientras no se sabe quién es, no se sabe cuáles son suyas.
    b.app.ajustes.usuario.clear();
    dice(&mut b, Accion::FilaBiblioteca(1), &fila, &ninguna);
    b.hacer(|a, r| a.abrir(Destino::MeGusta, None, r));
    b.hacer(|a, _| a.menu(Some(Accion::Cabecera)));
    assert!(b.otros.is_empty(), "«Canciones que te gustan» no se toca");
    // Una colaborativa de otra persona se llena entre varios, pero el nombre lo pone quien la creó.
    let mut b = Banco::listo();
    let colaborativa = Ficha { dueno: "otra".into(), compartida: true, ..ficha(1, "Viaje") };
    let pagina = Pagina::de(vec![colaborativa], 1);
    b.responder(|a| matches!(a, Asunto::Estante { .. }), Ok(Datos::Fichas(pagina)));
    dice(&mut b, Accion::FilaBiblioteca(1), &fila, &ajena);
    // Sin permiso vigente se ve qué hay, pero no se puede usar.
    b.app.sesion = Sesion::Vencida;
    let opciones = en_menu(&mut b, Accion::FilaBiblioteca(1));
    let apagada = |o: &Opcion| matches!(o, Opcion::Comando { comando: Comando::Eliminar, activa: false, .. });
    assert!(opciones.iter().any(apagada));
}

#[test]
fn el_nombre_nuevo_se_ve_antes_de_que_conteste_spotify() {
    let mut b = en_una_propia();
    en_la_columna(&mut b, 1, Comando::Renombrar);
    assert_eq!(b.app.texto_de(Cual::Nombre), "Antología");
    aceptar_con(&mut b, "Poesía ");
    assert_eq!(nombres(&b), ["Poesía", "Éxitos", "Asado & más"]);
    assert_eq!(b.app.panel.encabezado.titulo, "Poesía");
    assert!(copia(&b).contains("Poesía") && !copia(&b).contains("Antología"));
    let (_, p) = &b.api[0];
    assert_eq!(p.metodo.como_texto(), "PUT");
    assert_eq!(p.ruta, format!("/v1/playlists/{}", ficha(1, "").uri.id.como_texto()));
    assert_eq!(p.cuerpo.as_deref(), Some(r#"{"name":"Poesía"}"#));
    b.responder(es_cambio, Ok(Datos::Hecho));
    assert!(b.api.is_empty(), "no se lee todo de nuevo por un nombre");
    assert!(b.app.anuncio.is_none(), "ya está a la vista");

    // Aceptar el mismo nombre no es cambiarlo.
    en_la_columna(&mut b, 1, Comando::Renombrar);
    aceptar_con(&mut b, " Poesía");
    assert!(b.api.is_empty() && b.app.cuadro.is_none());

    // Si no se pudo, vuelve el de antes en todas partes.
    b.hacer(|a, r| a.abrir(Destino::MeGusta, None, r));
    b.api.clear();
    en_la_columna(&mut b, 1, Comando::Renombrar);
    aceptar_con(&mut b, "Otra cosa");
    let encabezado = |b: &Banco| b.app.historial.last().unwrap().encabezado.titulo.clone();
    assert_eq!((nombres(&b)[0], &*encabezado(&b)), ("Otra cosa", "Otra cosa"));
    b.responder(es_cambio, Err(FallaApi::SinInternet));
    assert_eq!((nombres(&b)[0], &*encabezado(&b)), ("Poesía", "Poesía"));
    assert!(copia(&b).contains("Poesía"));
    let motivo = FallaApi::SinInternet.mensaje();
    assert_eq!(anuncio(&b), format!("«Poesía» no cambió de nombre. {motivo}"));
}

#[test]
fn lo_que_se_hace_desde_el_buscador_tambien_se_ve_ahi() {
    let mut b = en_una_propia();
    b.hacer(|a, r| a.escribio(Cual::Buscador, "asado", r));
    b.avanzar(400);
    let listas = Pagina::de(vec![ficha(2, "Asado & más"), ficha(60, "Asado ajeno")], 2);
    let hallados = Resultados { listas, ..Default::default() };
    b.responder(|a| matches!(a, Asunto::Busqueda { .. }), Ok(Datos::Resultados(Box::new(hallados))));
    b.api.clear();
    let vistas = |b: &Banco| {
        let Contenido::Busqueda(r) = &b.app.panel.contenido else { panic!() };
        let nombres = |fichas: &[Ficha]| fichas.iter().map(|f| f.nombre.to_string()).collect::<Vec<_>>();
        (nombres(&r.propias), nombres(&r.hallados.listas.elementos))
    };
    assert_eq!(vistas(&b).0, ["Asado & más"]);
    en_menu(&mut b, Accion::Fila(1));
    b.hacer(|a, r| a.comando(Comando::Renombrar, r));
    aceptar_con(&mut b, "Verano");
    assert_eq!(nombres(&b)[2], "Verano");
    assert_eq!(vistas(&b), (vec!["Verano".into()], vec!["Verano".into(), "Asado ajeno".into()]));
    assert_eq!(b.app.texto_de(Cual::Buscador), "asado", "lo buscado sigue igual");

    en_menu(&mut b, Accion::Fila(1));
    b.hacer(|a, r| a.comando(Comando::Eliminar, r));
    b.hacer(|a, r| a.tecla(Tecla::Intro, r));
    assert!(vistas(&b).0.is_empty());
}

#[test]
fn eliminar_pregunta_y_despues_se_ve_al_tiro() {
    let mut b = en_una_propia();
    en_la_columna(&mut b, 1, Comando::Eliminar);
    assert!(b.api.is_empty() && nombres(&b).len() == 3, "primero pregunta");
    b.hacer(|a, r| a.tecla(Tecla::Intro, r));
    assert_eq!(nombres(&b), ["Éxitos", "Asado & más"]);
    assert!(!copia(&b).contains("Antología"));
    assert_eq!(b.app.biblioteca.elegida, None, "la que ocupa su lugar no queda marcada");
    let suya = Destino::Ficha(ficha(1, "").uri);
    assert_eq!(b.app.panel.destino, Destino::MeGusta, "la que estaba abierta ya no está");
    assert!(b.app.historial.iter().all(|p| p.destino != suya) && b.app.ajustes.destino == "me-gusta");
    let i = b.api.iter().position(|(a, _)| es_cambio(a)).unwrap();
    let p = &b.api[i].1;
    assert_eq!(p.metodo.como_texto(), "DELETE");
    let id = ficha(1, "").uri.id;
    assert_eq!(p.ruta, format!("/v1/me/library?uris=spotify%3Aplaylist%3A{}", id.como_texto()));
    b.responder(es_cambio, Ok(Datos::Hecho));
    assert_eq!(anuncio(&b), "Se eliminó «Antología».");

    // Una lectura que venía en camino no la trae de vuelta.
    b.hacer(|a, r| a.tecla(Tecla::Recargar, r));
    let ajena = Ficha { dueno: "spotify".into(), ..ficha(9, "Éxitos") };
    let fichas = vec![ficha(1, "Antología"), ajena, ficha(2, "Asado & más")];
    b.responder(|a| matches!(a, Asunto::Estante { .. }), Ok(Datos::Fichas(Pagina::de(fichas, 3))));
    assert_eq!(nombres(&b), ["Éxitos", "Asado & más"]);

    // La de otra persona sigue existiendo: solo se deja de tener.
    en_la_columna(&mut b, 1, Comando::Eliminar);
    b.hacer(|a, r| a.accionar(Accion::Cuadro(BotonCuadro::Aceptar), r));
    assert_eq!(nombres(&b), ["Asado & más"]);
    // Si no se pudo, vuelve a su lugar.
    b.responder(es_cambio, Err(FallaApi::SinInternet));
    assert_eq!(nombres(&b), ["Éxitos", "Asado & más"]);
    assert!(copia(&b).contains("Éxitos"));
    let motivo = FallaApi::SinInternet.mensaje();
    assert_eq!(anuncio(&b), format!("«Éxitos» sigue en tu biblioteca. {motivo}"));
    en_la_columna(&mut b, 1, Comando::Eliminar);
    b.hacer(|a, r| a.tecla(Tecla::Intro, r));
    b.responder(es_cambio, Ok(Datos::Hecho));
    assert_eq!(anuncio(&b), "«Éxitos» ya no está en tu biblioteca.");
}

#[test]
fn al_eliminar_la_abierta_no_cambia_la_columna_que_se_mira() {
    for (desde, columna) in
        [(Accion::FilaBiblioteca(1), Columna::Biblioteca), (Accion::Cabecera, Columna::Panel)]
    {
        let mut b = en_una_propia();
        // Se vuelve a abrir la ventana: esa playlist es lo único que hay, sin pantallas anteriores.
        b.hacer(|a, r| a.cerrar_ventana(r));
        let angosta = Medidas { an: 500, ..MEDIDAS };
        b.hacer(|a, r| a.abrir_ventana(angosta, r));
        let fichas = Pagina::de(vec![ficha(1, "Antología"), ficha(2, "Asado & más")], 2);
        b.responder(|a| matches!(a, Asunto::Estante { .. }), Ok(Datos::Fichas(fichas)));
        assert_eq!(b.app.panel.destino, Destino::Ficha(ficha(1, "").uri));
        b.app.columna = columna;
        en_menu(&mut b, desde);
        b.hacer(|a, r| a.comando(Comando::Eliminar, r));
        b.hacer(|a, r| a.tecla(Tecla::Intro, r));
        assert_eq!((b.app.panel.destino, b.app.columna), (Destino::MeGusta, columna));
    }
}

#[test]
fn cancelar_deja_todo_igual() {
    let mut b = en_una_propia();
    for comando in [Comando::Renombrar, Comando::Eliminar] {
        for con_teclado in [true, false] {
            en_la_columna(&mut b, 1, comando);
            assert!(b.app.cuadro.is_some());
            b.hacer(|a, r| match con_teclado {
                true => a.tecla(Tecla::Escape, r),
                false => a.pulsar(Some(Accion::Cuadro(BotonCuadro::Cancelar)), 1, 1, r),
            });
            assert!(b.app.cuadro.is_none() && b.app.texto_de(Cual::Nombre).is_empty());
        }
    }
    assert!(b.api.is_empty());
    assert_eq!(nombres(&b), ["Antología", "Éxitos", "Asado & más"]);
    assert_eq!(b.app.panel.destino, Destino::Ficha(ficha(1, "").uri), "Escape no hizo dos cosas");
}

#[test]
fn con_el_cuadro_abierto_lo_de_atras_no_responde() {
    let mut b = en_una_propia();
    b.suena(&uri(7), LISTA, 0);
    b.api.clear();
    b.motor.clear();
    let foto = |b: &Banco| {
        let a = &b.app;
        (a.panel.destino, a.panel.desplazamiento, a.panel.elegida, a.biblioteca.seccion, a.rep.volumen)
    };
    en_la_columna(&mut b, 1, Comando::Eliminar);
    let antes = foto(&b);
    b.hacer(|a, r| a.rueda(600, 500, -5.0, r));
    let banda = b.app.distribucion().unwrap().banda;
    b.hacer(|a, r| a.rueda(10, banda.y + 10, -1.0, r));
    for t in [
        Tecla::Abajo,
        Tecla::Fin,
        Tecla::Espacio,
        Tecla::OtraColumna,
        Tecla::Recargar,
        Tecla::Buscar,
        Tecla::Menu,
        Tecla::SubirVolumen,
        Tecla::Siguiente,
        Tecla::Seccion(Seccion::Albumes),
    ] {
        b.hacer(|a, r| a.tecla(t, r));
    }
    b.hacer(|a, r| a.pulsar(Some(Accion::Cuadro(BotonCuadro::Nada)), 1, 1, r));
    assert_eq!(foto(&b), antes);
    assert!(b.app.cuadro.is_some() && b.api.is_empty() && b.motor.is_empty());
    // Las teclas multimedia no son de la ventana: siguen sirviendo.
    b.hacer(|a, r| a.comando(Comando::Alternar, r));
    assert_eq!(b.ordenes(), [Orden::Pausar]);
    // El segundo de dos clics seguidos en «Cancelar» cae en lo que había detrás.
    b.hacer(|a, r| a.pulsar(Some(Accion::Cuadro(BotonCuadro::Cancelar)), 1, 1, r));
    b.hacer(|a, r| a.doble_clic(Some(Accion::FilaBiblioteca(3)), r));
    assert!(b.app.cuadro.is_none() && !b.app.esperando() && foto(&b) == antes);
    b.hacer(|a, r| a.pulsar(Some(Accion::FilaBiblioteca(3)), 1, 1, r));
    b.hacer(|a, r| a.doble_clic(Some(Accion::FilaBiblioteca(3)), r));
    assert!(b.app.esperando(), "los de después valen");
}

#[test]
fn cerrar_la_ventana_olvida_lo_que_se_preguntaba() {
    let mut b = en_una_propia();
    en_la_columna(&mut b, 1, Comando::Renombrar);
    b.hacer(|a, r| a.cerrar_ventana(r));
    assert!(b.app.cuadro.is_none() && b.app.texto_de(Cual::Nombre).is_empty());

    // Lo que ya se aceptó sigue su camino. Al volver no se ve lo de antes, aunque Spotify tarde en enterarse.
    let mut b = en_una_propia();
    en_la_columna(&mut b, 1, Comando::Renombrar);
    aceptar_con(&mut b, "Poesía");
    en_la_columna(&mut b, 3, Comando::Eliminar);
    b.hacer(|a, r| a.tecla(Tecla::Intro, r));
    b.hacer(|a, r| a.cerrar_ventana(r));
    b.responder(es_cambio, Ok(Datos::Hecho));
    b.responder(es_cambio, Ok(Datos::Hecho));
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    let de_antes = || {
        let fichas = vec![ficha(1, "Antología"), ficha(2, "Asado & más")];
        Ok(Datos::Fichas(Pagina::de(fichas, 2)))
    };
    b.responder(|a| matches!(a, Asunto::Estante { .. }), de_antes());
    assert_eq!(nombres(&b), ["Poesía"]);

    // Y si no se pudo, al volver está todo como en Spotify.
    en_la_columna(&mut b, 1, Comando::Eliminar);
    b.hacer(|a, r| a.tecla(Tecla::Intro, r));
    b.hacer(|a, r| a.cerrar_ventana(r));
    b.responder(es_cambio, Err(FallaApi::SinInternet));
    assert!(nombres(&b).is_empty(), "con la ventana cerrada no se guarda nada en memoria");
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    b.responder(|a| matches!(a, Asunto::Estante { .. }), de_antes());
    assert_eq!(nombres(&b)[0], "Antología");
}

#[test]
fn el_permiso_que_falta_se_pide_antes_de_mostrar_el_cambio() {
    let entrar = Efecto::IniciarSesion(ID.into());
    let mut b = en_una_propia();
    b.app.ajustes.cambia_listas = false;
    en_la_columna(&mut b, 1, Comando::Renombrar);
    aceptar_con(&mut b, "Poesía");
    assert!(b.otros.contains(&entrar) && b.api.is_empty());
    assert_eq!(nombres(&b)[0], "Antología", "todavía no se puede");
    b.hacer(|a, r| a.sesion(AvisoSesion::Lista, r));
    assert_eq!(nombres(&b)[0], "Poesía");
    // Spotify dice que tampoco con ese: vuelve atrás y no se insiste.
    b.otros.clear();
    b.responder(es_cambio, Err(FallaApi::Rechazada(403, "Insufficient client scope".into())));
    assert!(nombres(&b)[0] == "Antología" && !b.otros.contains(&entrar));
    assert!(anuncio(&b).starts_with("«Antología» no cambió de nombre."));
}

#[test]
fn el_permiso_que_falta_se_pide_una_vez_y_el_cambio_sigue_solo() {
    let entrar = Efecto::IniciarSesion(ID.into());
    let agregar = |b: &mut Banco| {
        en_menu(b, Accion::Fila(3));
        b.hacer(|a, r| a.comando(Comando::AgregarALista(ficha(2, "").uri), r));
    };
    let mut b = en_una_propia();
    b.app.ajustes.cambia_listas = false;
    agregar(&mut b);
    assert!(b.api.is_empty(), "se sabe que Spotify diría que no");
    assert!(b.otros.contains(&entrar) && anuncio(&b).contains("permiso"));
    assert_eq!(b.app.sesion, Sesion::Lista, "lo demás sigue funcionando");
    // Se arrepiente: no pierde nada de lo que tenía.
    b.hacer(|a, r| a.sesion(AvisoSesion::Cancelada, r));
    assert_eq!(b.app.sesion, Sesion::Lista);
    assert!(b.api.is_empty() && anuncio(&b).contains("quedó igual"));

    agregar(&mut b);
    let vuelta = b.app.panel.vuelta;
    b.hacer(|a, r| a.sesion(AvisoSesion::Lista, r));
    assert!(b.app.ajustes.cambia_listas && b.app.panel.vuelta == vuelta, "la pantalla no se recarga");
    b.responder(es_cambio, Ok(Datos::Hecho));
    assert_eq!(anuncio(&b), "«Canción 2» quedó en «Asado & más».");
    b.responder(es_usuario, Ok(Datos::Usuario("violeta".into())));

    // Si Spotify lo retira, se vuelve a pedir; si aun así dice que no, no se insiste.
    let sin_permiso = || Err(FallaApi::Rechazada(403, "Insufficient client scope".into()));
    b.otros.clear();
    agregar(&mut b);
    b.otros.clear();
    b.responder(es_cambio, sin_permiso());
    assert!(b.otros.contains(&entrar));
    b.hacer(|a, r| a.sesion(AvisoSesion::Lista, r));
    b.otros.clear();
    b.responder(es_cambio, sin_permiso());
    assert!(!b.otros.contains(&entrar), "sería dar vueltas sin fin");
    assert!(anuncio(&b).contains("403"));
}

#[test]
fn se_averigua_quien_es_para_saber_cuales_son_suyas() {
    let mut b = Banco::con(Ajustes { id_cliente: ID.into(), ..Default::default() }, true, true);
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    assert_eq!(b.api.iter().filter(|(a, _)| es_usuario(a)).count(), 1);
    b.responder(
        |a| matches!(a, Asunto::Estante { .. }),
        Ok(Datos::Fichas(Pagina::de(vec![ficha(1, "A")], 1))),
    );
    assert_eq!(b.app.listas_propias().count(), 0);
    b.responder(es_usuario, Ok(Datos::Usuario("violeta".into())));
    assert_eq!(b.app.listas_propias().count(), 1);
    assert!(b.otros.contains(&Efecto::GuardarAjustes));
}

#[test]
fn navegar_no_molesta_al_motor() {
    let mut b = Banco::listo();
    b.avanzar(30_000);
    b.suena(&uri(7), LISTA, 0);
    b.avanzar(30_000);
    assert!(b.otros.contains(&Efecto::Adelgazar { motor: true }), "suelta lo que usó para empezar");
    b.otros.clear();
    b.hacer(|a, r| a.accionar(Accion::Consumo, r));
    b.avanzar(30_000);
    assert!(b.otros.contains(&Efecto::Adelgazar { motor: false }));
    assert!(!b.otros.contains(&Efecto::Adelgazar { motor: true }));
    b.hacer(|a, r| a.cerrar_ventana(r));
    b.avanzar(30_000);
    assert!(b.otros.contains(&Efecto::Adelgazar { motor: true }));
}

#[test]
fn la_memoria_del_motor_se_pide_con_cada_cosa_que_la_deja_sin_usar() {
    let mut b = Banco::listo();
    // Windows la devuelve en ese momento. Linux primero mira por varios segundos qué se usa, así que parte antes.
    let (abrir, cerrar) = if cfg!(windows) { (8_000, 4_000) } else { (3_000, 0) };
    // En Windows, primero lo que usó para partir y después lo que siguió cargando. Linux hace las dos cosas con un pedido.
    let empezar: &[u64] = if cfg!(windows) { &[5_000, 20_000] } else { &[0] };
    let desde_que_abrio = b.ms - 1000;
    assert_eq!(b.cuando_devuelve(), [abrir - desde_que_abrio]);
    b.suena(&uri(7), LISTA, 0);
    assert_eq!(b.cuando_devuelve(), empezar);
    // La siguiente puede partir sin que la música se detenga.
    b.suena(&uri(8), LISTA, 0);
    assert_eq!(b.cuando_devuelve(), empezar);
    // Si se pasan varias seguidas, se cuenta desde la última.
    b.suena(&uri(9), LISTA, 0);
    b.avanzar(2_000);
    b.otros.clear();
    b.suena(&uri(10), LISTA, 0);
    assert_eq!(b.cuando_devuelve(), empezar);
    b.hacer(|a, r| a.cerrar_ventana(r));
    assert_eq!(b.cuando_devuelve(), [cerrar]);
}

#[test]
fn el_motor_devuelve_lo_que_uso_para_obedecer() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    b.avanzar(60_000);
    b.otros.clear();
    b.motor.clear();
    // Con cualquier orden vuelve a ocupar de golpe lo que había devuelto. En Linux se nota al medirlo, y ahí se decide.
    let despues: &[u64] = if cfg!(windows) { &[5_000] } else { &[] };
    for orden in [Comando::Volumen(20), Comando::Ir(90_000), Comando::Aleatorio(true), Comando::Detener] {
        b.hacer(|a, r| a.comando(orden, r));
        assert_eq!(b.ordenes().len(), 1);
        assert_eq!(b.cuando_devuelve(), despues, "{orden:?}");
    }
    // Preguntarle cómo va no es darle trabajo.
    b.hacer(|a, r| a.despertar(r));
    assert_eq!(b.ordenes(), [Orden::VerEstado]);
    assert!(b.cuando_devuelve().is_empty());
}

#[test]
fn mientras_se_siga_tocando_no_se_le_pide_la_memoria_al_motor() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    b.avanzar(60_000);
    b.otros.clear();
    // Subir el volumen de a poco. Pedírsela entremedio lo haría traer todo de vuelta con cada paso.
    for paso in 1..=16 {
        b.hacer(|a, r| a.comando(Comando::Volumen(sonido::volumen_de_paso(paso)), r));
        b.avanzar(1_000);
        assert!(!b.otros.contains(&Efecto::Adelgazar { motor: true }), "en el paso {paso}");
    }
    assert_eq!(b.cuando_devuelve(), if cfg!(windows) { vec![4_000] } else { vec![] });
}

#[test]
fn desconectar_borra_todo() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    // Un clic suelto no borra nada, y si se deja pasar hay que empezar de nuevo.
    for _ in 0..2 {
        b.hacer(|a, r| a.ajustar(Ajuste::Desconectar, r));
        assert!(b.app.por_borrar() && !b.otros.contains(&Efecto::Desconectar));
        b.avanzar(10_000);
        assert!(!b.app.por_borrar());
    }
    b.hacer(|a, r| a.ajustar(Ajuste::Desconectar, r));
    b.hacer(|a, r| a.ajustar(Ajuste::Desconectar, r));
    assert!(b.motor.contains(&PedidoMotor::Apagar) && b.otros.contains(&Efecto::Desconectar));
    assert_eq!(b.app.ajustes.id_cliente, "");
    assert_eq!(b.app.ajustes.retorno, None);
    assert!(b.app.en_asistente() && b.app.rep.pista.vacia());
}

#[test]
fn lo_que_venia_en_camino_no_vuelve_a_guardarse_al_desconectar() {
    let de_antes = || {
        let pagina =
            Pagina { elementos: vec![ficha(1, "Privada")], recibidos: 1, total: 1, ..Default::default() };
        Ok(Datos::Fichas(pagina))
    };
    let de = |s: Seccion| move |a: &Asunto| matches!(a, Asunto::Estante { seccion, .. } if *seccion == s);
    let guarda = |b: &Banco| b.otros.iter().any(|e| matches!(e, Efecto::GuardarEstante(..)));
    // Con las tres secciones a medio pedir. Las listas se piden solas al abrir la ventana.
    let pidiendo = || {
        let mut b = Banco::listo();
        b.hacer(|a, r| a.poner_al_dia(Seccion::Albumes, true, r));
        b.hacer(|a, r| a.poner_al_dia(Seccion::Artistas, true, r));
        b
    };
    let mut b = pidiendo();
    b.hacer(|a, r| a.desconectar(r));
    for s in Seccion::TODAS {
        b.responder(de(s), de_antes());
        assert!(!guarda(&b), "{s:?} reaparece en el disco");
        assert!(b.app.biblioteca.estante(s).fichas.is_empty(), "{s:?} reaparece en la ventana");
    }

    let mut b = Banco::con(Ajustes { id_cliente: ID.into(), ..Default::default() }, true, true);
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    b.hacer(|a, r| a.desconectar(r));
    b.responder(es_usuario, Ok(Datos::Usuario("violeta".into())));
    assert_eq!(b.app.ajustes.usuario, "");

    // Tampoco si mientras tanto entró otra cuenta, que además no pierde su permiso por una falla ajena.
    let mut b = pidiendo();
    b.hacer(|a, r| a.desconectar(r));
    b.app.sesion = Sesion::Lista;
    b.responder(de(Seccion::Listas), de_antes());
    b.responder(de(Seccion::Albumes), Err(FallaApi::SinPermiso));
    assert!(!guarda(&b) && b.app.sesion == Sesion::Lista);

    // Lo que pide la cuenta nueva sí se guarda.
    b.hacer(|a, r| a.poner_al_dia(Seccion::Listas, true, r));
    b.responder(de(Seccion::Listas), de_antes());
    assert!(guarda(&b));
}

/// Deja un cambio y un corazón sin contestar, y el permiso retirado.
fn con_cambios_en_camino() -> Banco {
    let mut b = en_una_propia();
    en_la_columna(&mut b, 3, Comando::Eliminar);
    b.hacer(|a, r| a.tecla(Tecla::Intro, r));
    en_menu(&mut b, Accion::Fila(3));
    b.hacer(|a, r| a.comando(Comando::Guardar(true), r));
    assert_eq!(b.api.iter().filter(|(a, _)| es_cambio(a) || es_guardar(a)).count(), 2);
    b
}

fn es_guardar(a: &Asunto) -> bool {
    matches!(a, Asunto::Guardar { .. })
}

#[test]
fn un_cambio_atrasado_no_toca_nada_despues_de_desconectar() {
    let mut b = con_cambios_en_camino();
    b.hacer(|a, r| a.desconectar(r));
    b.otros.clear();
    let antes = anuncio(&b).to_string();
    // Con esta respuesta, antes se volvía a abrir el navegador para pedir permiso.
    b.responder(es_cambio, Err(FallaApi::Rechazada(403, "Insufficient client scope".into())));
    b.responder(es_guardar, Err(FallaApi::SinInternet));
    assert_eq!((b.otros.as_slice(), anuncio(&b)), (&[][..], antes.as_str()));
}

#[test]
fn un_cambio_atrasado_no_se_mezcla_con_la_cuenta_nueva() {
    let mut b = con_cambios_en_camino();
    b.hacer(|a, r| a.ajustar(Ajuste::Cuenta, r));
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::Entrar), r));
    b.hacer(|a, r| a.sesion(AvisoSesion::Lista, r));
    assert_eq!(b.app.sesion, Sesion::Lista);
    let cancion = Uri::leer(&uri(2)).unwrap();
    assert_eq!(b.app.gusta(cancion), None, "lo que le gusta a la otra persona no se sabe todavía");
    let antes = (nombres(&b).join(","), anuncio(&b).to_string());
    b.otros.clear();
    b.responder(es_cambio, Err(FallaApi::SinPermiso));
    b.responder(es_guardar, Err(FallaApi::SinPermiso));
    assert_eq!(b.app.sesion, Sesion::Lista, "la falla es de la cuenta anterior");
    assert_eq!((nombres(&b).join(","), anuncio(&b).to_string()), antes);
    assert!(b.otros.is_empty(), "{:?}", b.otros);
}

#[test]
fn al_entrar_con_otra_cuenta_se_lee_todo_de_nuevo() {
    let de = |s: Seccion| move |a: &Asunto| matches!(a, Asunto::Estante { seccion, .. } if *seccion == s);
    let una = |n: usize, nombre: &str| {
        let elementos = vec![ficha(n, nombre)];
        Ok(Datos::Fichas(Pagina { elementos, recibidos: 1, total: 1, ..Default::default() }))
    };
    // Con las listas y quién es a medio pedir.
    let mut b = Banco::con(Ajustes { id_cliente: ID.into(), ..Default::default() }, true, true);
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    b.hacer(|a, r| a.poner_al_dia(Seccion::Albumes, true, r));
    b.responder(de(Seccion::Albumes), una(1, "Ajeno"));
    b.hacer(|a, r| a.ajustar(Ajuste::Cuenta, r));
    b.hacer(|a, r| a.sesion(AvisoSesion::Lista, r));
    b.otros.clear();
    // Primero llega lo de la cuenta anterior, y después lo de la nueva.
    b.responder(de(Seccion::Listas), una(1, "Privada"));
    b.responder(es_usuario, Ok(Datos::Usuario("violeta".into())));
    assert!(b.otros.is_empty() && b.app.ajustes.usuario.is_empty(), "{:?}", b.otros);
    b.responder(de(Seccion::Listas), una(2, "Mía"));
    b.responder(es_usuario, Ok(Datos::Usuario("nicanor".into())));
    assert_eq!((nombres(&b), b.app.ajustes.usuario.as_str()), (vec!["Mía"], "nicanor"));
    // Las otras secciones se leen al abrirlas, aunque se hayan revisado recién.
    b.hacer(|a, r| a.poner_al_dia(Seccion::Albumes, false, r));
    assert!(b.api.iter().any(|(a, _)| de(Seccion::Albumes)(a)));
}

/// Pulsa «Cambiar» en la cuenta y después elige seguir sin biblioteca.
fn sin_biblioteca(b: &mut Banco) {
    b.hacer(|a, r| a.ajustar(Ajuste::Cuenta, r));
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::SinBiblioteca), r));
    assert!(b.app.sesion == Sesion::SinEntrar && !b.app.en_asistente());
}

#[test]
fn sin_cuenta_el_corazon_no_guarda_en_la_anterior() {
    let es_pregunta = |a: &Asunto| matches!(a, Asunto::Guardada { .. } | Asunto::Guardadas { .. });
    let sin_corazon = |b: &mut Banco| {
        assert_eq!(b.app.guardada, None, "sin corazón no hay nada que pulsar");
        b.hacer(|a, r| a.accionar(Accion::GuardarActual, r));
        b.hacer(|a, r| a.guardar(Uri::leer(&uri(2)).unwrap(), true, r));
        assert!(!b.api.iter().any(|(a, _)| es_guardar(a)), "{:?}", b.api);
    };
    // Lo que ya se sabía de la canción que suena.
    let mut b = en_una_propia();
    b.suena(&uri(2), LISTA, 0);
    b.responder(|a| matches!(a, Asunto::Guardada { .. }), Ok(Datos::Guardada(false)));
    assert!(b.app.guardada.is_some());
    sin_biblioteca(&mut b);
    sin_corazon(&mut b);

    // Lo que Spotify contesta después, de la que suena y de las que estaban a la vista.
    let mut b = en_una_propia();
    b.app.gustan.clear();
    b.hacer(|a, _| a.preguntar_guardadas(0, 8));
    b.suena(&uri(2), LISTA, 0);
    sin_biblioteca(&mut b);
    b.responder(|a| matches!(a, Asunto::Guardadas { .. }), Ok(Datos::Guardadas(vec![false; 50])));
    b.responder(|a| matches!(a, Asunto::Guardada { .. }), Ok(Datos::Guardada(false)));
    sin_corazon(&mut b);

    // Y la canción siguiente, que tampoco se pregunta.
    b.api.clear();
    b.suena(&uri(3), LISTA, 0);
    sin_corazon(&mut b);
    assert!(!b.api.iter().any(|(a, _)| es_pregunta(a)), "{:?}", b.api);

    // Al entrar de nuevo vuelve, con lo que diga la cuenta que entró.
    b.hacer(|a, r| a.ajustar(Ajuste::Cuenta, r));
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::Entrar), r));
    b.hacer(|a, r| a.sesion(AvisoSesion::Lista, r));
    b.responder(|a| matches!(a, Asunto::Guardada { .. }), Ok(Datos::Guardada(true)));
    assert_eq!(b.app.guardada, Some((Uri::leer(&uri(3)).unwrap(), true)));
    b.hacer(|a, r| a.accionar(Accion::GuardarActual, r));
    assert!(b.api.iter().any(|(a, _)| es_guardar(a)));
}

#[test]
fn seguir_sin_biblioteca_vale_tambien_al_abrir_de_nuevo() {
    let mut b = Banco::listo();
    sin_biblioteca(&mut b);
    assert!(b.otros.contains(&Efecto::GuardarAjustes));
    // El permiso anterior sigue en el disco.
    let mut b = Banco::con(b.app.ajustes.clone(), true, true);
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    assert!(b.app.sesion == Sesion::SinEntrar && !b.app.en_asistente());
    assert!(b.api.is_empty(), "{:?}", b.api);
}

#[test]
fn si_el_cambio_no_alcanzo_a_salir_se_deshace_y_se_dice() {
    let mut b = con_cambios_en_camino();
    b.responder(es_cambio, Err(FallaApi::OtraSesion));
    assert_eq!(b.app.sesion, Sesion::Lista);
    assert!(nombres(&b).contains(&"Asado & más") && anuncio(&b).contains("sigue en tu biblioteca"));
    b.responder(es_guardar, Err(FallaApi::OtraSesion));
    assert_eq!(b.app.gusta(Uri::leer(&uri(2)).unwrap()), Some(false));
}

#[test]
fn en_una_sola_columna_se_va_y_se_vuelve() {
    let mut b = Banco::listo();
    b.hacer(|a, r| a.redimensionar(Medidas { an: 500, ..MEDIDAS }, r));
    assert_eq!(b.app.columna, Columna::Biblioteca);
    b.hacer(|a, r| a.accionar(Accion::FilaBiblioteca(0), r));
    assert_eq!(b.app.columna, Columna::Panel);
    b.hacer(|a, r| a.tecla(Tecla::Escape, r));
    assert_eq!(b.app.columna, Columna::Biblioteca);
    b.hacer(|a, r| a.escribio(Cual::Buscador, "algo", r));
    assert_eq!(b.app.columna, Columna::Panel);
    assert!(b.app.distribucion().unwrap().buscador.is_some());
    b.hacer(|a, r| a.escribio(Cual::Buscador, "", r));
    assert_eq!(b.app.panel.destino, Destino::MeGusta);
}

#[test]
fn el_nombre_de_un_boton_aparece_al_detenerse() {
    let mut b = Banco::listo();
    b.hacer(|a, r| a.mover(300, 100, Some(Accion::Aleatorio), r));
    b.avanzar(400);
    assert!(!b.app.rotulo);
    b.avanzar(300);
    assert!(b.app.rotulo);
    // Moverse dentro del mismo botón no lo quita; pasar a otro lo cambia enseguida.
    b.hacer(|a, r| a.mover(302, 100, Some(Accion::Aleatorio), r));
    assert!(b.app.rotulo);
    b.hacer(|a, r| a.mover(340, 100, Some(Accion::Repetir), r));
    assert!(!b.app.rotulo);
    b.avanzar(150);
    assert!(b.app.rotulo);
    // Al pulsar ya no hace falta, y no vuelve mientras no se salga.
    b.hacer(|a, r| a.pulsar(Some(Accion::Repetir), 340, 100, r));
    b.avanzar(2000);
    assert!(!b.app.rotulo);
    // Lo que ya se lee solo no lleva nombre.
    b.hacer(|a, r| a.mover(500, 400, Some(Accion::Fila(3)), r));
    b.avanzar(2000);
    assert!(!b.app.rotulo);
    b.hacer(|a, r| a.mover(300, 100, Some(Accion::Aleatorio), r));
    b.avanzar(700);
    b.hacer(|a, _| a.salio_puntero());
    assert!(!b.app.rotulo);
}

// ---- Con música en el celular -------------------------------------------------------------------

/// Cualquiera de estas se la llevaría el celular.
fn molesta(o: &Orden) -> bool {
    !matches!(o, Orden::VerEstado)
}

#[test]
fn lo_que_suena_en_el_celular_se_ve_y_no_se_interrumpe() {
    let mut b = Banco::listo();
    b.celular(&uri(7), LISTA, 60_000);
    assert!(b.app.leyenda().starts_with("En otro dispositivo: "));
    let textos = format!("{:?}", b.app.menu_bandeja());
    assert!(textos.contains("Reproducir aquí") && !textos.contains("Pausar"));
    assert_eq!(b.app.situacion(b.reloj()), None, "esta memoria no es la de reproducir");
    b.despertares = 0;
    b.avanzar(10_000);
    assert!(b.despertares >= 9, "la aguja acompaña al celular");

    // Lo que antes era una orden para el motor ahora sería meterse con el celular.
    b.hacer(|a, r| a.comando(Comando::Detener, r));
    b.hacer(|a, r| a.accionar(Accion::Silencio, r));
    let d = b.app.distribucion().unwrap();
    b.hacer(|a, r| a.pulsar(Some(Accion::Avance), d.avance.x, d.avance.y + 5, r));
    b.hacer(|a, r| a.soltar(r));
    assert!(b.app.rep.posicion(b.ms) >= 70_000);

    // En la bandeja el motor se apaga igual a los 10 minutos, aunque el celular siga cambiando de canción.
    b.hacer(|a, r| a.cerrar_ventana(r));
    for n in 0..4 {
        b.avanzar(140_000);
        b.celular(&uri(n), LISTA, 0);
    }
    assert_eq!(b.app.motor, EstadoMotor::Listo);
    b.despertares = 0;
    b.avanzar(20_000);
    assert_eq!(b.app.motor, EstadoMotor::Apagado, "no se espera a que el celular se detenga");
    assert!(b.despertares < 5);
    assert_eq!(b.app.situacion(b.reloj()), Some(Situacion::Pausa));
    assert!(!b.ordenes().iter().any(molesta));
}

#[test]
fn traer_la_musica_del_celular() {
    let mut b = Banco::listo();
    b.celular(&uri(7), LISTA, 60_000);
    b.api.clear();
    b.motor.clear();
    b.hacer(|a, r| a.accionar(Accion::Alternar, r));
    assert_eq!(b.ordenes(), [Orden::Activar], "la música pasa sin cortarse ni volver a empezar");
    assert!(b.app.esperando());
    // Así lo cuenta el motor de verdad: el aviso de que ahora suena aquí llega al final.
    b.avanzar(3000);
    b.marcha(Marcha::Detenida);
    b.marcha(Marcha::Cargando);
    b.marcha(Marcha::Sonando);
    b.celular(&uri(7), LISTA, 64_000);
    assert!(b.app.esperando() && b.ordenes().is_empty());
    b.suceso(Suceso::Dispositivo { activo: true });
    assert!(!b.app.esperando() && b.app.rep.en_marcha());
    assert_eq!(b.ordenes(), [Orden::VerEstado]);
    b.suena(&uri(7), LISTA, 64_500);
    assert!(b.api.is_empty(), "no hubo que pedirle nada a la Web API");
    assert_eq!(b.app.rep.volumen, 50, "ahora sí es el de aquí");

    // Si justo lo pausaron allá, llega en pausa y hay que echarlo a andar.
    b.celular(&uri(8), LISTA, 0);
    b.motor.clear();
    b.hacer(|a, r| a.comando(Comando::Siguiente, r));
    b.marcha(Marcha::Pausada);
    b.suceso(Suceso::Dispositivo { activo: true });
    assert_eq!(b.ordenes(), [Orden::Activar, Orden::VerEstado, Orden::Seguir]);
}

#[test]
fn si_la_musica_del_celular_no_llega_se_pide_aqui() {
    let mut b = Banco::listo();
    b.celular(&uri(7), LISTA, 60_000);
    b.hacer(|a, r| a.accionar(Accion::Alternar, r));
    b.avanzar(9_100);
    b.dispositivo();
    assert_eq!(
        b.reproducciones(),
        [format!(r#"{{"context_uri":"{LISTA}","offset":{{"uri":"{}"}},"position_ms":60000}}"#, uri(7))]
    );
}

#[test]
fn una_cancion_suelta_no_empieza_en_el_celular() {
    let mut b = Banco::listo();
    b.app.sesion = Sesion::SinEntrar;
    b.celular(&uri(7), LISTA, 0);
    b.motor.clear();
    b.hacer(|a, r| a.reproducir_lista(Uri::leer(LISTA).unwrap(), None, false, r));
    assert_eq!(b.ordenes(), [Orden::Activar]);
    b.avanzar(700);
    b.suceso(Suceso::Dispositivo { activo: true });
    assert_eq!(b.ordenes(), [Orden::VerEstado, Orden::Abrir(LISTA.into())]);
    b.avanzar(5000);
    assert!(b.ordenes().is_empty(), "se pide una sola vez");

    // Si el motor nunca avisa que ahora suena aquí, se le pide igual.
    b.celular(&uri(8), LISTA, 0);
    b.hacer(|a, r| a.reproducir_lista(Uri::leer(LISTA).unwrap(), None, false, r));
    b.avanzar(2600);
    assert_eq!(b.ordenes(), [Orden::Activar, Orden::Abrir(LISTA.into())]);
}

#[test]
fn el_volumen_espera_a_que_la_cuenta_pase_aqui() {
    let mut b = Banco::listo();
    b.celular(&uri(7), LISTA, 0);
    let antes = b.app.rep.volumen;
    b.hacer(|a, r| a.mover_volumen(-2, r));
    let nuevo = b.app.rep.volumen;
    assert!(nuevo < antes && b.ordenes().is_empty());
    b.suena(&uri(7), LISTA, 0);
    assert_eq!(b.ordenes(), [Orden::Volumen(nuevo)]);
    assert_eq!((b.app.rep.volumen, b.app.ajustes.volumen), (nuevo, nuevo));
}

// ---- Cuando algo falla --------------------------------------------------------------------------

#[test]
fn sin_internet_sigue_intentando_y_retoma_donde_iba() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    b.hacer(|a, r| a.cerrar_ventana(r));
    b.avanzar(50_000);
    b.motor.clear();
    b.api.clear();
    b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
    assert!(b.app.esperando() && b.motor.is_empty(), "suele volver solo: todavía no se reinicia");
    b.avanzar(4_100);
    assert_eq!(b.motor, [PedidoMotor::LeerRegistro]);
    let mut esperas = Vec::new();
    for _ in 0..4 {
        b.motor.clear();
        b.hacer(|a, r| a.aviso_motor(AvisoMotor::Registro(Registro::Rechazo), r));
        assert_eq!((&b.app.motor, &b.motor[..]), (&EstadoMotor::SinConexion, &[PedidoMotor::Apagar][..]));
        assert!(b.app.leyenda().starts_with("Sin conexión: "));
        assert_eq!(b.app.posicion(b.ms), 50_000, "la aguja no vuelve al principio mientras tanto");
        let desde = b.ms;
        while b.app.motor == EstadoMotor::SinConexion {
            b.avanzar(500);
        }
        esperas.push((b.ms - desde) / 1000);
        assert!(matches!(b.motor.last(), Some(PedidoMotor::Encender { .. })));
        b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
    }
    assert_eq!(esperas, [5, 10, 20, 40]);
    b.suceso(Suceso::Sesion { conectado: true, activo: Some(false) });
    b.dispositivo();
    assert!(b.reproducciones()[0].contains(r#""position_ms":50000"#), "{:?}", b.reproducciones());
    assert!(b.app.ajustes.emparejado && b.app.anuncio.is_none());
}

#[test]
fn si_el_motor_vuelve_solo_no_se_reinicia() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 30_000);
    b.motor.clear();
    b.suceso(Suceso::Sesion { conectado: false, activo: None });
    b.avanzar(2000);
    b.suceso(Suceso::Sesion { conectado: true, activo: Some(false) });
    assert_eq!(b.app.motor, EstadoMotor::Listo);
    b.dispositivo();
    b.suena(&uri(7), LISTA, 30_000);
    assert!(!b.app.esperando());
    assert!(!b.motor.contains(&PedidoMotor::Apagar));
}

#[test]
fn sin_internet_por_mucho_rato_se_detiene_y_lo_dice() {
    for con_ventana in [true, false] {
        let mut b = Banco::listo();
        b.suena(&uri(7), LISTA, 0);
        if !con_ventana {
            b.hacer(|a, r| a.cerrar_ventana(r));
        }
        // Sin registro que leer, cada intento se da por perdido a los 25 segundos.
        b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
        b.avanzar(12 * 60_000);
        assert!(matches!(&b.app.motor, EstadoMotor::Falla(m) if m.contains("internet")));
        assert!(!b.app.esperando(), "volver a sonar solo, horas después, sería un susto");
        assert!(b.app.ajustes.emparejado);
        if !con_ventana {
            b.avanzar(60_000);
            assert_eq!(b.app.proximo(b.reloj()), None);
        }
        b.motor.clear();
        b.hacer(|a, r| a.comando(Comando::Alternar, r));
        assert!(matches!(b.motor[..], [PedidoMotor::Encender { .. }]), "se puede insistir a mano");
    }
}

#[test]
fn en_la_bandeja_sin_nadie_esperando_no_se_insiste() {
    let mut b = Banco::listo();
    b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Registro(Registro::Rechazo), r));
    assert_eq!(b.app.motor, EstadoMotor::SinConexion, "con la ventana abierta sí");
    b.hacer(|a, r| a.cerrar_ventana(r));
    assert_eq!(b.app.motor, EstadoMotor::Apagado);
    b.motor.clear();
    b.avanzar(3_600_000);
    assert!(b.motor.is_empty());
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    assert!(matches!(b.motor[..], [PedidoMotor::Encender { .. }]));
}

#[test]
fn si_se_perdio_el_emparejamiento_lo_dice() {
    let mut b = Banco::listo();
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cayo, r));
    b.hacer(|a, r| a.accionar(Accion::Alternar, r));
    b.hacer(|a, r| a.encender(r));
    b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
    for espera in [4_000, 4_000, 4_000] {
        assert!(b.app.ajustes.emparejado, "puede que solo esté tardando");
        b.avanzar(espera);
        assert_eq!(b.motor.last(), Some(&PedidoMotor::LeerRegistro));
        b.hacer(|a, r| a.aviso_motor(AvisoMotor::Registro(Registro::SinCuenta), r));
    }
    assert_eq!(b.app.motor, EstadoMotor::SinEmparejar);
    assert!(!b.app.ajustes.emparejado && b.app.anuncio.is_some());
}

#[test]
fn una_clave_que_spotify_no_acepta_se_explica() {
    let ajustes = Ajustes { con_biblioteca: false, motor_fecha: EPOCA / 1000, ..Default::default() };
    let mut b = Banco::con(ajustes, true, false);
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
    b.avanzar(4_100);
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Registro(Registro::SinCuenta), r));
    assert_eq!(b.app.motor, EstadoMotor::SinEmparejar, "lo normal mientras nadie lo elige");
    b.motor.clear();
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Registro(Registro::Rechazo), r));
    assert!(matches!(&b.app.motor, EstadoMotor::Falla(m) if m.contains("clave")));
    assert_eq!(b.motor, [PedidoMotor::Apagar]);
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::Reintentar), r));
    assert!(matches!(b.motor.last(), Some(PedidoMotor::Encender { .. })));
}

#[test]
fn mientras_espera_al_celular_mira_si_el_cortafuegos_lo_deja_entrar() {
    let ajustes = Ajustes { con_biblioteca: false, motor_fecha: EPOCA / 1000, ..Default::default() };
    let mut b = Banco::con(ajustes, true, false);
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    b.motor.clear();
    b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
    assert_eq!(b.motor, [PedidoMotor::MirarCortafuegos], "apenas aparece ese paso");
    b.motor.clear();
    b.avanzar(4_100);
    assert_eq!(b.motor, [PedidoMotor::LeerRegistro, PedidoMotor::MirarCortafuegos], "y cada cierto rato");

    let orden = "sudo abrir la puerta";
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cortafuegos(Some(orden.into())), r));
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::CopiarOrden), r));
    assert_eq!(b.otros.last(), Some(&Efecto::Copiar(orden.into())));
    assert!(b.app.anuncio.is_some());
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cortafuegos(None), r));
    assert_eq!(b.app.cortafuegos, None, "lo apagaron");

    // El próximo motor atiende en otro puerto, así que esa orden ya no sirve.
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cortafuegos(Some(orden.into())), r));
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cayo, r));
    assert_eq!(b.app.cortafuegos, None);
}

#[test]
fn si_el_motor_vuelve_a_partir_la_orden_que_copiaron_ya_no_sirve() {
    let ajustes = Ajustes { con_biblioteca: false, motor_fecha: EPOCA / 1000, ..Default::default() };
    let mut b = Banco::con(ajustes, true, false);
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    let copiar = Accion::Asistente(BotonAsistente::CopiarOrden);
    let esperar = |b: &mut Banco, orden: &str| {
        b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
        b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cortafuegos(Some(orden.into())), r));
    };
    esperar(&mut b, "sudo abrir 35919");
    assert!(!b.app.orden_vencida(), "todavía no copian ninguna");
    b.hacer(|a, r| a.accionar(copiar, r));
    assert!(!b.app.orden_vencida());
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cayo, r));
    assert!(!b.app.orden_vencida(), "no se sabe qué puerto va a tener");
    esperar(&mut b, "sudo abrir 59563");
    assert!(b.app.orden_vencida());
    b.hacer(|a, r| a.accionar(copiar, r));
    assert!(!b.app.orden_vencida(), "ya tiene la nueva");
}

#[test]
fn si_al_motor_le_falta_una_biblioteca_el_asistente_da_la_orden() {
    let ajustes = Ajustes { con_biblioteca: false, ..Default::default() };
    let mut b = Banco::con(ajustes, false, false);
    b.hacer(|a, r| a.abrir_ventana(MEDIDAS, r));
    b.hacer(|a, r| a.escribio(Cual::Clave, "una-clave-larga", r));
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::Instalar), r));
    let orden = "sudo dnf install libatomic";
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::FaltaBiblioteca(orden.into()), r));
    assert_eq!(b.app.motor, EstadoMotor::SinInstalar);
    assert_eq!(b.app.dependencia.as_deref(), Some(orden));
    assert!(b.app.anuncio.is_none(), "queda escrito en el paso, así que no hace falta un aviso que se va");
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::CopiarOrden), r));
    assert_eq!(b.otros.last(), Some(&Efecto::Copiar(orden.into())));

    b.motor.clear();
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::Instalar), r));
    assert_eq!(b.motor, [PedidoMotor::Instalar], "la clave ya estaba escrita");
    assert_eq!(b.app.dependencia, None, "a lo mejor ya la instaló");

    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Instalado { fecha: EPOCA / 1000 }, r));
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::Cortafuegos(Some("sudo abrir 35919".into())), r));
    assert!(!b.app.orden_vencida(), "la que copió era otra cosa");
}

#[test]
fn si_al_renovarlo_le_falta_una_biblioteca_lo_avisa_y_sigue_con_el_que_habia() {
    let mut b = Banco::listo();
    b.app.ajustes.motor_fecha = EPOCA / 1000 - 70 * 86_400;
    b.avanzar(10 * 60_000);
    assert!(matches!(b.app.motor, EstadoMotor::Instalando { .. }));
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::FaltaBiblioteca("sudo algo".into()), r));
    assert_eq!(b.app.motor, EstadoMotor::Apagado);
    assert!(b.app.anuncio.as_ref().is_some_and(|a| a.texto.contains("“sudo algo”")));
}

#[test]
fn con_la_cuenta_ya_emparejada_el_cortafuegos_da_lo_mismo() {
    let mut b = Banco::listo();
    b.suceso(Suceso::Sesion { conectado: false, activo: Some(false) });
    b.avanzar(8_100);
    assert!(b.motor.contains(&PedidoMotor::LeerRegistro));
    assert!(!b.motor.contains(&PedidoMotor::MirarCortafuegos));
}

#[test]
fn cambiar_la_clave_no_obliga_a_emparejar_si_no_hace_falta() {
    let mut b = Banco::listo();
    b.hacer(|a, r| a.ajustar(Ajuste::Clave, r));
    assert!(b.app.en_asistente() && !b.app.ajustes.emparejado);
    b.hacer(|a, r| a.escribio(Cual::Clave, "otra-clave-larga", r));
    b.hacer(|a, r| a.accionar(Accion::Asistente(BotonAsistente::Instalar), r));
    b.hacer(|a, r| a.aviso_motor(AvisoMotor::ClaveGuardada, r));
    b.conectar();
    assert!(!b.app.en_asistente() && b.app.ajustes.emparejado);
}

#[test]
fn una_cancion_que_nunca_carga_se_salta() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    for vuelta in 0..2 {
        b.motor.clear();
        b.api.clear();
        b.marcha(Marcha::Cargando);
        b.avanzar(26_000);
        assert_eq!(b.motor, SOSPECHA);
        b.registro(&uri(7), 195_000);
        b.avanzar(14_000);
        b.motor.retain(|p| *p != PedidoMotor::LeerRegistro);
        b.motor.remove(0);
        if vuelta == 0 {
            assert!(matches!(b.motor[..], [PedidoMotor::Apagar, PedidoMotor::Encender { .. }]));
            b.conectar();
            b.dispositivo();
            let desde_cero = !b.reproducciones()[0].contains("position_ms");
            assert!(desde_cero, "esa línea era de la vuelta anterior: {:?}", b.reproducciones());
            b.suena(&uri(7), LISTA, 0);
        }
    }
    assert_eq!(b.motor, [PedidoMotor::Enviar(Orden::Siguiente)], "la segunda vez no se insiste");
    assert!(b.app.anuncio.as_ref().unwrap().texto.contains("Spotify no entregó"));
    b.suena(&uri(8), LISTA, 0);
    b.motor.clear();
    b.avanzar(60_000);
    assert!(b.motor.is_empty());
}

#[test]
fn un_motor_pegado_que_contesta_igual_se_reinicia() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    let partio = b.reloj().epoca;
    b.motor.clear();
    b.avanzar(211_000);
    assert_eq!(b.motor, SOSPECHA);
    // Responde que sigue sonando lo mismo desde el mismo momento.
    let foto = Foto {
        marcha: Marcha::Sonando,
        pista: b.app.rep.pista.clone(),
        ancla: Ancla { posicion_ms: 0, momento_ms: partio, velocidad: 1.0 },
        activo: Some(true),
        ..Default::default()
    };
    b.suceso(Suceso::Foto(Box::new(foto)));
    b.avanzar(14_000);
    assert!(b.motor.contains(&PedidoMotor::Apagar));
}

// ---- Canciones para agregar al final de una playlist -----------------------------------------

fn es_sugerida(a: &Asunto) -> bool {
    matches!(a, Asunto::Sugeridas { .. })
}

/// Una playlist propia con una canción de cada uno de sus 29 artistas.
fn con_artistas() -> Banco {
    let mut b = en_una_propia();
    b.hacer(|a, r| a.abrir_ficha(&ficha(2, "Asado & más"), r));
    b.responder(|a| matches!(a, Asunto::Pistas { .. }), Ok(Datos::Pistas(lista(1..30))));
    b
}

fn al_final(b: &mut Banco) {
    b.hacer(|a, r| a.rueda(600, 500, -100.0, r));
    b.avanzar(500);
}

fn contestar_sugeridas(b: &mut Banco) {
    while let Some((Asunto::Sugeridas { artista, desde, .. }, _)) = b.api.iter().find(|(a, _)| es_sugerida(a))
    {
        let pistas = del_buscador(*artista, *desde);
        b.responder(
            es_sugerida,
            Ok(Datos::Resultados(Box::new(Resultados { pistas, ..Default::default() }))),
        );
    }
}

/// Las canciones que se ofrecen, y en qué fila va la primera.
fn ofrecidas(b: &Banco) -> (usize, Vec<Uri>) {
    let p = &b.app.panel;
    let titulo = p.donde_sugiere().unwrap();
    let uri = |i| p.fila(i).and_then(|f| p.pista(f)).and_then(|p| p.uri);
    (titulo + 1, (titulo + 1..p.cuenta()).filter_map(uri).collect())
}

fn de_autoplay(n: std::ops::Range<usize>, con_nombre: bool) -> Suceso {
    let entidad = |n| Entidad {
        uri: uri(n),
        nombre: if con_nombre { format!("Parecida {n}") } else { String::new() },
        duracion_ms: 180_000,
        ..Default::default()
    };
    Suceso::ColaCambio(n.map(entidad).collect())
}

#[test]
fn se_buscan_recien_al_llegar_al_final() {
    let mut b = con_artistas();
    assert!(!b.api.iter().any(|(a, _)| es_sugerida(a)), "el final todavía no se ve");
    al_final(&mut b);
    let pedidos: Vec<_> = b.api.iter().filter(|(a, _)| es_sugerida(a)).collect();
    assert_eq!(pedidos.len(), 3);
    assert!(pedidos.iter().all(|(_, p)| p.ruta.contains("type=track") && p.ruta.contains("artist")));
    assert_eq!(ofrecidas(&b), (31, vec![]));
    contestar_sugeridas(&mut b);
    assert_eq!(ofrecidas(&b).1.len(), 5);
    al_final(&mut b);
    b.avanzar(60_000);
    assert!(!b.api.iter().any(|(a, _)| es_sugerida(a)), "con cinco basta");
}

#[test]
fn en_las_que_no_se_pueden_cambiar_no_se_ofrece_nada() {
    let mut b = en_una_propia();
    for f in [Ficha { dueno: "spotify".into(), ..ficha(9, "Éxitos") }, ficha(70, "De otra persona")] {
        b.hacer(|a, r| a.abrir_ficha(&f, r));
        b.responder(|a| matches!(a, Asunto::Pistas { .. }), Ok(Datos::Pistas(lista(1..30))));
        al_final(&mut b);
        assert_eq!((b.app.panel.donde_sugiere(), b.app.panel.cuenta()), (None, 30));
        assert!(!b.api.iter().any(|(a, _)| es_sugerida(a)));
    }
}

#[test]
fn agregar_una_de_las_ofrecidas() {
    let mut b = con_artistas();
    al_final(&mut b);
    contestar_sugeridas(&mut b);
    b.api.clear();
    let (fila, antes) = ofrecidas(&b);
    b.hacer(|a, r| a.accionar(Accion::AgregarSugerida(fila), r));
    b.hacer(|a, r| a.accionar(Accion::AgregarSugerida(fila), r));
    let cambios: Vec<_> = b.api.iter().filter(|(a, _)| es_cambio(a)).collect();
    assert_eq!(cambios.len(), 1, "una sola vez");
    assert!(cambios[0].1.cuerpo.as_ref().unwrap().contains(&antes[0].to_string()));
    b.responder(es_cambio, Ok(Datos::Hecho));
    assert!(anuncio(&b).ends_with("quedó en «Asado & más»."));
    let quedan = ofrecidas(&b).1;
    assert_eq!(quedan.len(), 5, "otra ocupa su lugar");
    assert!(!quedan.contains(&antes[0]));
    assert_eq!(quedan[..4], antes[1..]);

    // Al crecer la playlist, el final no se mueve de donde se está mirando.
    let altura = |b: &Banco| b.app.panel.arriba(b.app.panel.donde_sugiere().unwrap(), &MEDIDAS);
    let se_veia = altura(&b) - b.app.panel.desplazamiento;
    let mut mas = lista(1..30);
    mas.elementos.push(crate::nucleo::modelo::Pista { uri: Some(antes[0]), ..suya(4_000) });
    (mas.total, mas.recibidos) = (30, 30);
    b.responder(|a| matches!(a, Asunto::Pistas { .. }), Ok(Datos::Pistas(mas)));
    assert_eq!(ofrecidas(&b), (32, quedan));
    assert_eq!(altura(&b) - b.app.panel.desplazamiento, se_veia);
}

#[test]
fn si_no_se_pudo_agregar_se_puede_otra_vez() {
    let mut b = con_artistas();
    al_final(&mut b);
    contestar_sugeridas(&mut b);
    let (fila, antes) = ofrecidas(&b);
    b.hacer(|a, r| a.accionar(Accion::AgregarSugerida(fila), r));
    assert!(b.app.panel.sugeridas.as_ref().unwrap().se_agrega(antes[0]));
    b.responder(es_cambio, Err(FallaApi::SinInternet));
    assert!(!b.app.panel.sugeridas.as_ref().unwrap().se_agrega(antes[0]));
    assert_eq!(ofrecidas(&b).1, antes);
}

#[test]
fn ver_otras_cambia_las_cinco() {
    let mut b = con_artistas();
    al_final(&mut b);
    contestar_sugeridas(&mut b);
    let antes = ofrecidas(&b).1;
    b.hacer(|a, r| a.accionar(Accion::OtrasSugeridas, r));
    contestar_sugeridas(&mut b);
    let otras = ofrecidas(&b).1;
    assert_eq!(otras.len(), 5);
    assert!(otras.iter().all(|u| !antes.contains(u)));
}

#[test]
fn una_falla_al_buscarlas_no_tapa_la_playlist() {
    let mut b = con_artistas();
    al_final(&mut b);
    for _ in 0..3 {
        b.responder(es_sugerida, Err(FallaApi::SinInternet));
    }
    let p = &b.app.panel;
    assert!(p.falla.is_none() && p.fila(31) == Some(Fila::SinSugeridas));
    b.hacer(|a, r| a.accionar(Accion::OtrasSugeridas, r));
    contestar_sugeridas(&mut b);
    assert_eq!(ofrecidas(&b).1.len(), 5);
}

#[test]
fn el_menu_de_una_ofrecida_la_agrega_y_no_la_quita() {
    let mut b = con_artistas();
    al_final(&mut b);
    contestar_sugeridas(&mut b);
    let (fila, ofrece) = ofrecidas(&b);
    for accion in [Accion::Fila(fila), Accion::AgregarSugerida(fila)] {
        let opciones = en_menu(&mut b, accion);
        let dice = rotulos(&opciones);
        assert!(dice.contains(&"Agregar a esta playlist") && !dice.contains(&"Quitar de esta playlist"));
    }
    // Aunque las filas cambien con el menú abierto, es la que se eligió.
    b.hacer(|a, _| a.otras_sugeridas());
    b.hacer(|a, r| a.comando(Comando::AgregarAEsta, r));
    let (_, p) = b.api.iter().find(|(a, _)| es_cambio(a)).unwrap();
    assert!(p.cuerpo.as_ref().unwrap().contains(&ofrece[0].to_string()));
}

#[test]
fn escuchar_una_ofrecida_no_arrastra_a_la_playlist() {
    let mut b = con_artistas();
    al_final(&mut b);
    contestar_sugeridas(&mut b);
    b.motor.clear();
    let (fila, ofrece) = ofrecidas(&b);
    b.hacer(|a, r| a.accionar(Accion::ReproducirFila(fila), r));
    let pedido = b.app.pedido.as_ref().unwrap();
    assert!(pedido.contexto.is_none() && pedido.sueltas.len() <= 1);
    assert_eq!(pedido.pista, Some(ofrece[0].to_string()));
}

#[test]
fn cuando_spotify_sigue_solo_se_ofrecen_las_suyas() {
    let mut b = con_artistas();
    al_final(&mut b);
    contestar_sugeridas(&mut b);
    let suya = ficha(2, "").uri.to_string();
    b.motor.clear();
    b.suena(&uri(2900), &suya, 0);
    assert_eq!(b.ordenes(), [Orden::VerCola]);
    b.suena(&uri(2900), &suya, 5_000);
    assert!(b.ordenes().is_empty(), "una vez por canción");
    b.suceso(de_autoplay(7_000..7_003, false));
    let antes = ofrecidas(&b).1;
    assert_eq!(antes.len(), 5, "sin nombre no sirven");
    b.avanzar(3_000);
    assert_eq!(b.ordenes(), [Orden::VerCola]);
    b.suceso(de_autoplay(7_000..7_003, false));
    b.avanzar(10_000);
    assert!(b.ordenes().is_empty(), "no se insiste");
    b.suceso(de_autoplay(7_000..7_003, true));
    let de = |b: &Banco| ofrecidas(b).1.iter().map(Uri::to_string).collect::<Vec<_>>();
    assert_eq!(de(&b)[..3], [uri(7_000), uri(7_001), uri(7_002)]);
    b.hacer(|a, r| a.accionar(Accion::OtrasSugeridas, r));
    contestar_sugeridas(&mut b);

    // La playlist terminó: suena la primera de Spotify, y siguen llegando.
    b.suena(&uri(7_000), "", 0);
    b.suceso(de_autoplay(7_001..7_006, true));
    b.hacer(|a, r| a.accionar(Accion::OtrasSugeridas, r));
    assert_eq!(de(&b)[..3], [uri(7_003), uri(7_004), uri(7_005)]);
    assert_eq!(b.app.panel.sugeridas.as_ref().unwrap().origen(), Origen::Ambos);
}

#[test]
fn las_de_spotify_valen_solo_para_la_playlist_que_termino() {
    let mut b = con_artistas();
    al_final(&mut b);
    contestar_sugeridas(&mut b);
    let antes = ofrecidas(&b).1;
    b.motor.clear();
    b.suena(&uri(1), LISTA, 0);
    b.suceso(de_autoplay(7_000..7_005, true));
    assert!(b.ordenes().is_empty());
    assert_eq!(ofrecidas(&b).1, antes);
    // Lo que suena en el celular se mira, pero no se le pregunta al motor de aquí.
    b.celular(&uri(2), &ficha(2, "").uri.to_string(), 0);
    assert!(b.ordenes().is_empty());
}
