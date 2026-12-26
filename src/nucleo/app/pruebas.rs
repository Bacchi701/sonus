//! La app completa contra un Spotify y un motor de mentira, con un reloj que se adelanta a mano.

use super::entrada::Tecla;
use super::*;
use crate::nucleo::api::Datos;
use crate::nucleo::listas::pruebas::{pagina, pista};
use crate::nucleo::modelo::{Dispositivo, Ficha, Imagenes, Pagina, Resultados};
use crate::nucleo::panel::Fila;
use crate::nucleo::soloist::{Ancla, Foto, Marcha, Repetir};
use crate::nucleo::uri::ME_GUSTA;

const EPOCA: i64 = 1_798_300_000_000;
const MEDIDAS: Medidas = Medidas { an: 980, al: 700, escala: 1.0 };
const LISTA: &str = "spotify:playlist:3cEYpjA9oz9GiPac4AsH4n";
const ID: &str = "0123456789abcdef0123456789abcdef";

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
        self.suceso(Suceso::Sesion { conectado: false, activo: false });
        self.avanzar(400);
        self.suceso(Suceso::Sesion { conectado: true, activo: false });
    }

    /// El motor informa que suena una canción.
    fn suena(&mut self, uri: &str, contexto: &str, posicion_ms: u32) {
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
            volumen: Some(50),
            activo: true,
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
        let d = Dispositivo { id: "aparato".into(), nombre: NOMBRE.into() };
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

    b.suceso(Suceso::Sesion { conectado: false, activo: false });
    assert_eq!(b.app.motor, EstadoMotor::SinEmparejar);
    // Buscar el celular puede tomar un buen rato: el motor no se apaga mientras tanto.
    b.avanzar(30 * 60_000);
    assert_eq!(b.app.motor, EstadoMotor::SinEmparejar);
    b.suceso(Suceso::Sesion { conectado: true, activo: true });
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
    // Una hora de música: 18 canciones de 200 segundos.
    for n in 0..18 {
        b.suena(&uri(n), LISTA, 0);
        b.avanzar(200_000);
    }
    assert!(b.despertares <= 10, "despertó {} veces en una hora", b.despertares);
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
    assert_eq!(b.motor, [PedidoMotor::Enviar(Orden::VerEstado)], "primero pregunta");
    b.avanzar(11_000);
    assert!(b.motor.contains(&PedidoMotor::Apagar));
    assert!(matches!(b.motor.last(), Some(PedidoMotor::Encender { .. })));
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
    let hallados = |n: usize| Resultados {
        pistas: Pagina { elementos: (0..n).map(pista).collect(), total: 40, siguiente: None },
        ..Default::default()
    };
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
    b.responder(|a| *a == Asunto::Guardada(actual), Ok(Datos::Guardada(false)));
    b.hacer(|a, r| a.accionar(Accion::GuardarActual, r));
    assert_eq!(b.app.guardada, Some((actual, true)), "responde de inmediato");
    b.responder(|a| *a == Asunto::Guardar(actual, true), Err(FallaApi::SinInternet));
    assert_eq!(b.app.guardada, Some((actual, false)), "si falla, se deshace");
}

#[test]
fn mover_la_aguja_y_el_volumen() {
    let mut b = Banco::listo();
    b.suena(&uri(7), LISTA, 0);
    b.motor.clear();
    let d = b.app.distribucion().unwrap();
    let medio = d.dial.x + d.dial.an / 2;
    b.hacer(|a, r| a.pulsar(Some(Accion::Dial), d.dial.x, d.dial.y + 5, r));
    b.hacer(|a, r| a.mover(medio, d.dial.y + 5, None, r));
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
    b.hacer(|a, r| a.rueda(10, 10, -1.0, r));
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
    b.hacer(|a, _| a.menu(Some(Accion::Dial)));
    assert!(b.otros.is_empty(), "donde no hay nada que hacer no aparece menú");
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
