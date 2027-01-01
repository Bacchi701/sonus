//! El motor y lo que suena.

use super::*;
use crate::nucleo::api::{Datos, Respuesta};
use crate::nucleo::codificar::mezclar_bits;
use crate::nucleo::modelo::{Ficha, Pista};
use crate::nucleo::pedido::{Accion as PorHacer, SUELTAS_MAXIMO, Veredicto, Via};
use crate::nucleo::reproduccion::{Cambios, Retorno};
use crate::nucleo::rutas;
use crate::nucleo::soloist::Referencia;
use crate::nucleo::uri::{Clase, Id, ME_GUSTA};

/// Caídas seguidas que se toleran antes de dejar de insistir.
const CAIDAS_MAXIMO: usize = 3;
const VENTANA_CAIDAS_MS: u64 = 10 * 60_000;
/// Tiempo que se le da al motor para entrar con la cuenta ya emparejada.
const ENTRADA_MS: u64 = 25_000;
/// Cada cuánto se mira su registro cuando algo no va bien. Recién encendido, el de la vez anterior ya no está.
const REGISTRO_MS: u64 = 4_000;
/// Antes de decir que se perdió el emparejamiento, por si solo está tardando.
const SIN_CUENTA_MS: u64 = 12_000;
/// Cuánto se insiste en entrar a Spotify, y la mayor espera entre dos intentos.
const INSISTIR_MS: u64 = 10 * 60_000;
const REINTENTO_MS: u64 = 60_000;
/// Espera a que la cuenta pase a este equipo.
const ACTIVAR_MS: u64 = 2_500;
/// Plazo para que un motor que parece pegado demuestre lo contrario. Mientras suena anota su avance cada
/// diez segundos, así que alcanza para ver una línea nueva.
const SOSPECHA_MS: u64 = 13_000;
/// Canciones que se encolan cuando no se pudo abrir la lista completa.
const ENCOLAR_MAXIMO: usize = 20;
/// Lo que se deja sonar para pasar a la siguiente cuando el motor todavía no sabe cuál es.
const FINAL_MS: u32 = 1_000;
/// Cuánto se espera a que Spotify siga con otra canción antes de pensar que no lo va a hacer.
const PARECIDA_MS: u64 = 8_000;
/// Pasos de volumen que distingue Soloist.
pub const PASOS_VOLUMEN: i32 = 16;

pub fn paso_de_volumen(volumen: u8) -> i32 {
    (volumen as i32 * PASOS_VOLUMEN + 50) / 100
}

pub fn volumen_de_paso(paso: i32) -> u8 {
    ((paso.clamp(0, PASOS_VOLUMEN) * 100 + PASOS_VOLUMEN / 2) / PASOS_VOLUMEN) as u8
}

/// Dirección que el motor y la Web API saben abrir. Spotify describe «Canciones que te gustan» de
/// varias maneras y no todas sirven para reproducirla.
fn contexto_reproducible(uri: &str) -> Option<String> {
    if uri.contains(":collection") {
        return Some(ME_GUSTA.into());
    }
    Uri::leer(uri)
        .filter(|u| matches!(u.clase, Clase::Album | Clase::Artista | Clase::Lista | Clase::Programa))
        .map(|u| u.to_string())
}

/// Lo que se muestra mientras empieza la canción pedida.
fn anticipar(p: &Pista, album: &str, caratula: &str) -> Entidad {
    let referencia = |uri: Option<Uri>, nombre: &str| Referencia {
        uri: uri.map(|u| u.to_string()).unwrap_or_default(),
        nombre: nombre.into(),
    };
    let album = if p.album.is_empty() { album } else { &p.album };
    let artista = |id: Id| Uri::nueva(Clase::Artista, id);
    let mut autores: Vec<_> = p.autores.iter().map(|a| referencia(Some(artista(a.id)), &a.nombre)).collect();
    if autores.is_empty() {
        autores.push(referencia(p.artista_id.map(artista), &p.artistas));
    }
    Entidad {
        uri: p.uri.map(|u| u.to_string()).unwrap_or_default(),
        nombre: p.titulo.to_string(),
        caratula: caratula.into(),
        origen: referencia(p.album_id.map(|id| Uri::nueva(Clase::Album, id)), album),
        autores,
        duracion_ms: p.duracion_ms,
        explicita: p.explicita,
    }
}

/// El motor parece pegado.
#[derive(Debug)]
pub(super) struct Sospecha {
    desde: u64,
    /// Por dónde iba la canción en su registro la primera vez que se miró.
    iba: Option<u32>,
}

impl App {
    pub fn motor_encendido(&self) -> bool {
        matches!(self.motor, EstadoMotor::Arrancando | EstadoMotor::SinEmparejar | EstadoMotor::Listo)
    }

    pub(super) fn encender(&mut self, reloj: Reloj) {
        let apagado =
            matches!(self.motor, EstadoMotor::Apagado | EstadoMotor::SinConexion | EstadoMotor::Falla(_));
        if self.falta_motor() || !apagado {
            return;
        }
        self.motor = EstadoMotor::Arrancando;
        self.arranque = reloj.mono;
        self.reintentar_en = None;
        self.registro_en = Some(reloj.mono + REGISTRO_MS);
        self.rep.reiniciar_cuenta(reloj.mono);
        let (volumen, igualar) = (self.ajustes.volumen, self.ajustes.igualar_volumen);
        self.efecto(Efecto::Motor(PedidoMotor::Encender { volumen, igualar }));
        self.ensuciar(Sucio::TODO);
    }

    pub(super) fn apagar_motor(&mut self, reloj: Reloj) {
        if self.motor == EstadoMotor::SinConexion {
            self.cancelar_pedido();
            self.no_insistir();
        }
        if !self.motor_encendido() {
            return;
        }
        self.anotar_retorno(reloj);
        self.soltar_motor(reloj);
        self.cancelar_pedido();
        self.efecto(Efecto::Motor(PedidoMotor::Apagar));
        self.efecto(Efecto::GuardarAjustes);
    }

    fn soltar_motor(&mut self, reloj: Reloj) {
        self.rep.motor_apagado(reloj.mono);
        self.motor = EstadoMotor::Apagado;
        // El próximo va a atender en otro puerto.
        self.cortafuegos = None;
        self.dispositivo = None;
        self.sospecha = None;
        self.registro_en = None;
        self.volumen_pendiente = None;
        self.repetir_pedido();
        self.efecto(Efecto::Bandeja);
        self.ensuciar(Sucio::TODO);
    }

    fn cancelar_pedido(&mut self) {
        self.pedido = None;
        self.anticipo = None;
        self.opciones_pedidas = None;
        self.despachar_en = None;
        self.dejar_de_insistir();
        self.ensuciar(Sucio::TODO);
    }

    /// El pedido queda como nuevo, para cuando el motor vuelva.
    fn repetir_pedido(&mut self) {
        self.activando = false;
        self.despachar_en = None;
        if let Some(p) = &mut self.pedido {
            p.volver_a_empezar();
        }
    }

    /// Sin nadie mirando ni esperando música, no hay para qué seguir intentando entrar a Spotify.
    pub(super) fn dejar_de_insistir(&mut self) {
        if self.motor == EstadoMotor::SinConexion && self.pedido.is_none() && self.medidas.is_none() {
            self.no_insistir();
        }
    }

    fn no_insistir(&mut self) {
        self.motor = EstadoMotor::Apagado;
        self.reintentar_en = None;
        self.sin_entrar = None;
    }

    pub(super) fn anotar_retorno(&mut self, reloj: Reloj) {
        if let Some(retorno) = self.rep.retorno(reloj.mono) {
            self.ajustes.retorno = Some(retorno);
        }
    }

    pub(super) fn ordenar(&mut self, orden: Orden, reloj: Reloj) {
        if self.motor != EstadoMotor::Listo {
            return;
        }
        // Contar cómo va no le da trabajo.
        if !matches!(orden, Orden::VerEstado | Orden::VerCola) {
            self.soltar_pronto(reloj);
        }
        self.efecto(Efecto::Motor(PedidoMotor::Enviar(orden)));
    }

    /// El motor tiene una canción cargada y acepta órdenes sobre ella.
    fn con_cancion(&self) -> bool {
        self.motor == EstadoMotor::Listo && self.rep.cargada()
    }

    // ---- Controles --------------------------------------------------------------------------

    pub(super) fn alternar(&mut self, reloj: Reloj) {
        if self.esperando() || self.rep.en_marcha() {
            // Volver a pulsar mientras carga es arrepentirse.
            self.detener(reloj);
        } else if self.rep.en_otra_parte() {
            self.traer(reloj);
        } else if self.con_cancion() {
            self.ordenar(Orden::Seguir, reloj);
        } else {
            self.retomar(reloj);
        }
    }

    /// Deja de sonar aquí, o de intentarlo. Lo que suena en otro dispositivo sigue como está.
    pub(super) fn detener(&mut self, reloj: Reloj) {
        let en_camino = self.pedido.as_ref().is_some_and(|p| p.se_envio());
        let hay_que_parar = en_camino || self.rep.en_marcha();
        self.cancelar_pedido();
        if hay_que_parar {
            self.ordenar(Orden::Pausar, reloj);
        }
        self.efecto(Efecto::Bandeja);
    }

    pub(super) fn saltar(&mut self, orden: Orden, reloj: Reloj) {
        if self.con_cancion() {
            if orden == Orden::Siguiente && self.sin_siguiente() {
                // Al llegar al final, Spotify elige la que sigue.
                let final_ = self.rep.pista.duracion_ms - FINAL_MS;
                if self.rep.posicion(reloj.mono) < final_ {
                    self.ir_a(final_, reloj);
                }
                if !self.rep.en_marcha() {
                    self.ordenar(Orden::Seguir, reloj);
                }
                return;
            }
            self.ordenar(orden, reloj);
        } else if self.esperando() {
            // Ya viene algo en camino.
        } else if self.rep.en_otra_parte() {
            // Saltar allá sería meterse con el otro dispositivo: primero se trae la música.
            self.traer(reloj);
        } else {
            // Sin motor no hay lista que recorrer: primero se retoma donde quedó.
            self.retomar(reloj);
        }
    }

    /// Suena una canción sola. Spotify elige una parecida recién cuando termina, y hasta entonces el motor no
    /// tiene a cuál pasar.
    fn sin_siguiente(&self) -> bool {
        self.suelta.as_ref() == Some(&self.rep.pista.uri)
            && self.rep.opciones.repetir == Repetir::No
            && self.rep.pista.duracion_ms > FINAL_MS
            && self.pedido.is_none()
    }

    /// Sigue aquí con lo que suena en otro dispositivo.
    fn traer(&mut self, reloj: Reloj) {
        if let Some(r) = self.rep.retorno(reloj.mono) {
            let pedido = continuar(&r).trayendo();
            self.reproducir(pedido, Some(r.pista), Some(r.opciones), reloj);
        }
    }

    /// Continúa donde quedó la última vez, aunque el motor esté apagado.
    fn retomar(&mut self, reloj: Reloj) {
        let retorno = self.rep.retorno(reloj.mono).or_else(|| self.ajustes.retorno.clone());
        let Some(r) = retorno else {
            self.anunciar("Elige algo de tu biblioteca para empezar.", reloj);
            return;
        };
        self.reproducir(continuar(&r), Some(r.pista), Some(r.opciones), reloj);
    }

    pub(super) fn fijar_aleatorio(&mut self, nuevo: bool, reloj: Reloj) {
        if nuevo == self.rep.opciones.aleatorio {
            return;
        }
        if self.con_cancion() {
            self.ordenar(Orden::Aleatorio(nuevo), reloj);
        } else {
            self.rep.opciones.aleatorio = nuevo;
        }
        self.ensuciar(Sucio::BANDA);
    }

    pub(super) fn fijar_repetir(&mut self, nuevo: Repetir, reloj: Reloj) {
        if nuevo == self.rep.opciones.repetir {
            return;
        }
        if self.con_cancion() {
            self.ordenar(Orden::Repetir(nuevo), reloj);
        } else {
            self.rep.opciones.repetir = nuevo;
        }
        self.ensuciar(Sucio::BANDA);
    }

    pub(super) fn fijar_volumen(&mut self, volumen: u8, reloj: Reloj) {
        if paso_de_volumen(volumen) == paso_de_volumen(self.rep.volumen) {
            return;
        }
        self.rep.volumen = volumen;
        self.ajustes.volumen = volumen;
        if self.rep.activo {
            self.ordenar(Orden::Volumen(volumen), reloj);
        } else if self.motor_encendido() {
            // Ahora se le cambiaría el volumen al celular.
            self.volumen_pendiente = Some(volumen);
        }
        self.ensuciar(Sucio::BANDA);
    }

    pub(super) fn mover_volumen(&mut self, pasos: i32, reloj: Reloj) {
        self.fijar_volumen(volumen_de_paso(paso_de_volumen(self.rep.volumen) + pasos), reloj);
    }

    pub(super) fn silenciar(&mut self, reloj: Reloj) {
        if self.rep.volumen > 0 {
            self.volumen_previo = self.rep.volumen;
            self.fijar_volumen(0, reloj);
        } else {
            self.fijar_volumen(self.volumen_previo.max(volumen_de_paso(3)), reloj);
        }
    }

    pub(super) fn ir_a(&mut self, ms: u32, reloj: Reloj) {
        if self.con_cancion() && self.pedido.is_none() {
            self.ordenar(Orden::Ir(ms), reloj);
            self.rep.adelantar_posicion(ms, reloj.mono);
        } else if !self.rep.pista.vacia() && self.pedido.is_none() && !self.rep.en_otra_parte() {
            // Con el motor apagado la aguja queda puesta para cuando se retome.
            self.rep.adelantar_posicion(ms, reloj.mono);
        }
        self.ensuciar(Sucio::BANDA);
    }

    // ---- Empezar a reproducir -----------------------------------------------------------------

    pub(super) fn reproducir(
        &mut self,
        pedido: Pedido,
        anticipo: Option<Entidad>,
        opciones: Option<Opciones>,
        reloj: Reloj,
    ) {
        if self.falta_motor() || !self.ajustes.emparejado {
            self.anunciar("Primero termina de preparar Sonus.", reloj);
            self.abrir(Destino::Asistente, None, reloj);
            return;
        }
        self.pedido = Some(pedido);
        self.anticipo = anticipo;
        self.opciones_pedidas = opciones;
        self.dispositivo_confirmado = false;
        self.intentos_dispositivo = 0;
        self.activando = false;
        self.despachar_en = None;
        self.efecto(Efecto::Bandeja);
        self.ensuciar(Sucio::TODO);
        if self.motor == EstadoMotor::Listo {
            self.despachar(reloj);
        } else {
            self.encender(reloj);
        }
    }

    /// Pone a sonar una canción sola. Al terminar, Spotify sigue con otras parecidas.
    pub(super) fn descubrir(&mut self, uri: Uri, reloj: Reloj) {
        let en_panel = |i: usize| self.panel.fila(i).and_then(|f| self.panel.pista(f));
        let pista = match self.objetivo.as_ref().map(|o| o.accion) {
            Some(Accion::Fila(i) | Accion::ReproducirFila(i)) => en_panel(i).filter(|p| p.uri == Some(uri)),
            _ => None,
        };
        if pista.is_some_and(|p| !p.disponible) {
            self.anunciar("Esta canción no está disponible en Spotify.", reloj);
            return;
        }
        let actual = self.a_la_vista();
        // La que ya suena sigue donde va: solo cambia lo que viene después.
        let (anticipo, posicion) = if actual.uri == uri.to_string() {
            (Some(actual.clone()), self.posicion(reloj.mono))
        } else {
            (pista.map(|p| anticipar(p, "", "")), 0)
        };
        let nombre = anticipo.as_ref().map(|a| a.nombre.clone()).unwrap_or_default();
        let uri = uri.to_string();
        let pedido = Pedido::nuevo(None, Some(uri.clone()), vec![uri], posicion).con_titulo(&nombre);
        let opciones = Opciones { repetir: Repetir::No, ..self.rep.opciones };
        self.reproducir(pedido, anticipo, Some(opciones), reloj);
    }

    /// Pone a sonar una canción de la pantalla actual, con el resto de su lista detrás. Las del buscador
    /// suenan solas, y después sigue Spotify con otras parecidas.
    pub(super) fn reproducir_pista(&mut self, fila: super::super::panel::Fila, reloj: Reloj) {
        let Some(pista) = self.panel.pista(fila).cloned() else { return };
        let Some(uri) = pista.uri.filter(|_| pista.disponible) else {
            self.anunciar("Esta canción no está disponible en Spotify.", reloj);
            return;
        };
        let (contexto, sueltas) = match (&self.panel.contenido, fila) {
            (Contenido::Pistas(l), super::super::panel::Fila::Pista(i)) => {
                (self.panel.uri().map(|u| u.to_string()), l.sueltas_desde(i, SUELTAS_MAXIMO))
            }
            (Contenido::Cola(Some(c)), super::super::panel::Fila::Pista(i)) => {
                (contexto_reproducible(&self.rep.contexto.uri), direcciones(&c[i..]))
            }
            _ => (None, vec![uri.to_string()]),
        };
        let de_album = matches!(self.panel.destino, Destino::Ficha(u) if u.clase == Clase::Album);
        let e = &self.panel.encabezado;
        let anticipo =
            if de_album { anticipar(&pista, &e.titulo, &e.imagen) } else { anticipar(&pista, "", "") };
        let pedido = Pedido::nuevo(contexto, Some(uri.to_string()), sueltas, 0).con_titulo(&pista.titulo);
        // Repetir la lista, cuando es una sola canción, sería no salir nunca de ella.
        let buscada = matches!(self.panel.contenido, Contenido::Busqueda(_))
            || matches!(fila, super::super::panel::Fila::Sugerida(_));
        let opciones = (buscada && self.rep.opciones.repetir == Repetir::Lista)
            .then_some(Opciones { repetir: Repetir::No, ..self.rep.opciones });
        self.reproducir(pedido, Some(anticipo), opciones, reloj);
    }

    /// Pone a sonar una lista completa.
    pub(super) fn reproducir_lista(&mut self, uri: Uri, total: Option<usize>, aleatorio: bool, reloj: Reloj) {
        let mut pedido = Pedido::nuevo(Some(uri.to_string()), None, Vec::new(), 0);
        let mut opciones = None;
        if aleatorio {
            opciones = Some(Opciones { aleatorio: true, ..self.rep.opciones });
            // Sin esto siempre empezaría por la primera canción.
            if let Some(total) = total.filter(|t| *t > 1 && uri.clase != Clase::Artista) {
                pedido.posicion_en_lista = Some((mezclar_bits(reloj.epoca as u64) % total as u64) as u32);
            }
        }
        self.reproducir(pedido, None, opciones, reloj);
    }

    pub(super) fn reproducir_ficha(&mut self, ficha: &Ficha, reloj: Reloj) {
        self.reproducir_lista(ficha.uri, None, false, reloj);
    }

    pub(super) fn reproducir_panel(&mut self, aleatorio: bool, reloj: Reloj) {
        let Some(uri) = self.panel.uri() else { return };
        let total = match &self.panel.contenido {
            Contenido::Pistas(l) => l.total,
            _ => None,
        };
        if total == Some(0) {
            return;
        }
        self.reproducir_lista(uri, total, aleatorio, reloj);
    }

    /// Manda el pedido por la vía que toque.
    fn despachar(&mut self, reloj: Reloj) {
        while let Some(pedido) = &mut self.pedido {
            match pedido.accion() {
                PorHacer::Traer => {
                    pedido.enviado(reloj.mono);
                    self.ordenar(Orden::Activar, reloj);
                    return;
                }
                PorHacer::WebApi(que) if self.sesion == Sesion::Lista => {
                    if let Some(id) = &self.dispositivo {
                        let peticion = rutas::reproducir(id, &que, pedido.posicion_ms);
                        pedido.enviado(reloj.mono);
                        self.pedir(Asunto::Reproducir, peticion);
                    } else {
                        self.pedir(Asunto::Dispositivos, rutas::dispositivos());
                    }
                    return;
                }
                PorHacer::Motor(uri) if !uri.is_empty() => {
                    if self.rep.activo || self.activando {
                        pedido.enviado(reloj.mono);
                        self.ordenar(Orden::Abrir(uri), reloj);
                    } else {
                        self.activando = true;
                        self.despachar_en = Some(reloj.mono + ACTIVAR_MS);
                        self.ordenar(Orden::Activar, reloj);
                    }
                    return;
                }
                _ => {
                    if !pedido.siguiente_via() {
                        self.rendirse(reloj);
                    }
                }
            }
        }
    }

    fn rendirse(&mut self, reloj: Reloj) {
        let nombre = self.pedido.as_ref().map(|p| p.titulo.clone()).unwrap_or_default();
        self.cancelar_pedido();
        self.efecto(Efecto::Bandeja);
        self.anunciar(
            if nombre.is_empty() {
                "No se pudo empezar a reproducir.".into()
            } else {
                format!("No se pudo reproducir «{nombre}».")
            },
            reloj,
        );
    }

    fn cambiar_de_via(&mut self, reloj: Reloj) {
        if self.pedido.as_mut().is_some_and(|p| p.siguiente_via()) {
            self.despachar(reloj);
        } else {
            self.rendirse(reloj);
        }
    }

    pub(super) fn revisar_pedido(&mut self, reloj: Reloj) {
        let toca = self.despachar_en.take_if(|t| *t <= reloj.mono).is_some();
        if self.motor != EstadoMotor::Listo {
            return;
        }
        if toca {
            self.despachar(reloj);
        }
        let Some(pedido) = &self.pedido else { return };
        let pista = &self.rep.pista;
        match pedido.revisar(&pista.uri, &pista.nombre, self.rep.marcha(), reloj.mono) {
            Veredicto::Esperar => {}
            Veredicto::Reintentar => self.cambiar_de_via(reloj),
            Veredicto::Rendirse => self.rendirse(reloj),
            Veredicto::Logrado => {
                let pedido = self.pedido.take().unwrap();
                self.anticipo = None;
                let sola =
                    pedido.via() == Via::Directa && pedido.contexto.is_none() && pedido.sueltas.len() < 2;
                self.suelta = sola.then(|| self.rep.pista.uri.clone());
                if pedido.contexto.is_none() {
                    self.ultima_lista = None;
                }
                if pedido.via() == Via::Directa {
                    if pedido.posicion_ms > 0 {
                        self.ordenar(Orden::Ir(pedido.posicion_ms), reloj);
                    }
                    for uri in pedido.sueltas.iter().skip(1).take(ENCOLAR_MAXIMO) {
                        self.ordenar(Orden::Encolar(uri.clone()), reloj);
                    }
                }
                if let Some(o) = self.opciones_pedidas.take() {
                    if o.aleatorio != self.rep.opciones.aleatorio {
                        self.ordenar(Orden::Aleatorio(o.aleatorio), reloj);
                    }
                    if o.repetir != self.rep.opciones.repetir {
                        self.ordenar(Orden::Repetir(o.repetir), reloj);
                    }
                }
                self.efecto(Efecto::Bandeja);
                self.ensuciar(Sucio::TODO);
            }
        }
    }

    pub(super) fn dispositivos(&mut self, respuesta: Respuesta, reloj: Reloj) {
        // Si el motor se está reiniciando, se vuelve a preguntar cuando esté listo.
        if self.pedido.is_none() || self.motor != EstadoMotor::Listo {
            return;
        }
        let mut sonus = match respuesta {
            Ok(Datos::Dispositivos(todos)) => todos,
            _ => Vec::new(),
        };
        sonus.retain(|d| d.nombre == NOMBRE);
        // En la cuenta puede haber otro equipo con Sonus, y Spotify no dice cuál es cuál. Pero el motor sabe si la
        // cuenta suena aquí, y la lista dice dónde suena.
        let (hay, aqui) = (!sonus.is_empty(), self.rep.activo);
        let en_duda = sonus.len() > 1 || self.activando;
        sonus.retain(|d| d.activo == aqui || !en_duda && aqui);
        if sonus.len() == 1 {
            self.dispositivo = sonus.pop().map(|d| d.id);
            self.dispositivo_confirmado = true;
            self.despachar(reloj);
        } else if hay && !aqui && !self.activando {
            // Con la cuenta en este equipo ya se lo puede reconocer.
            self.activando = true;
            self.despachar_en = Some(reloj.mono + ACTIVAR_MS);
            self.ordenar(Orden::Activar, reloj);
        } else if self.intentos_dispositivo < 2 {
            // Recién encendido, el motor puede tardar un poco en aparecer en la lista de Spotify.
            self.intentos_dispositivo += 1;
            self.despachar_en = Some(reloj.mono + 1200 * self.intentos_dispositivo as u64);
        } else {
            self.por_el_motor(reloj);
        }
    }

    /// La Web API no sirve para este pedido: se le pide al motor directamente.
    fn por_el_motor(&mut self, reloj: Reloj) {
        while self.pedido.as_mut().is_some_and(|p| p.via() != Via::Directa && p.siguiente_via()) {}
        self.despachar(reloj);
    }

    pub(super) fn respuesta_reproducir(&mut self, respuesta: Respuesta, reloj: Reloj) {
        let Err(falla) = respuesta else { return };
        if self.pedido.is_none() {
            return;
        }
        match falla {
            // El identificador guardado pudo cambiar: se busca otra vez, una sola vez por pedido.
            FallaApi::NoExiste if !self.dispositivo_confirmado => {
                self.dispositivo = None;
                self.despachar(reloj);
            }
            FallaApi::NoExiste | FallaApi::Rechazada(..) => self.cambiar_de_via(reloj),
            _ => self.por_el_motor(reloj),
        }
    }

    // ---- Lo que cuenta el motor ---------------------------------------------------------------

    pub fn aviso_motor(&mut self, aviso: AvisoMotor, reloj: Reloj) {
        match aviso {
            AvisoMotor::Avance { hecho, total } => {
                if matches!(self.motor, EstadoMotor::Instalando { .. }) {
                    self.motor = EstadoMotor::Instalando { hecho, total };
                    self.ensuciar(Sucio::PANEL);
                }
            }
            AvisoMotor::Instalado { fecha } => {
                self.ajustes.motor_fecha = fecha.max(1);
                self.instalado = Some(reloj.mono);
                self.motor = EstadoMotor::Apagado;
                self.efecto(Efecto::GuardarAjustes);
                self.guardar_clave(reloj);
                if self.pedido.is_some() {
                    self.encender(reloj);
                }
                self.ensuciar(Sucio::TODO);
            }
            AvisoMotor::ClaveGuardada => {
                self.tiene_clave = true;
                self.texto_clave = String::new();
                self.encender_al_instalar = false;
                self.encender(reloj);
            }
            AvisoMotor::Suceso(suceso) => self.suceso(suceso, reloj),
            AvisoMotor::Registro(registro) => self.segun_registro(registro, reloj),
            AvisoMotor::Cortafuegos(orden) => {
                if self.cortafuegos != orden {
                    self.cortafuegos = orden;
                    self.ensuciar(Sucio::PANEL);
                }
            }
            AvisoMotor::Cayo => self.motor_cayo(reloj),
            AvisoMotor::Vencido => {
                let recien = self.instalado.is_some_and(|t| reloj.mono.saturating_sub(t) < 5 * 60_000);
                self.soltar_motor(reloj);
                if recien {
                    self.fallo_motor(
                        "El motor dice que ya venció. Revisa la fecha de tu equipo.".into(),
                        reloj,
                    );
                } else {
                    self.encender_al_instalar = true;
                    self.motor = EstadoMotor::Instalando { hecho: 0, total: 0 };
                    self.efecto(Efecto::Motor(PedidoMotor::Instalar));
                }
            }
            AvisoMotor::FaltaBiblioteca(orden) => {
                let motivo = format!(
                    "Al motor de Spotify le falta una biblioteca de tu sistema. Instálala con “{orden}” y vuelve a intentarlo."
                );
                self.fallo_motor(motivo, reloj);
                if self.falta_motor() {
                    // El asistente lo deja escrito, con un botón para copiar la orden.
                    self.anuncio = None;
                    self.dependencia = Some(orden);
                }
            }
            AvisoMotor::Fallo(motivo) => self.fallo_motor(motivo, reloj),
        }
    }

    fn fallo_motor(&mut self, motivo: String, reloj: Reloj) {
        let instalando = matches!(self.motor, EstadoMotor::Instalando { .. });
        self.encender_al_instalar = false;
        if self.ajustes.motor_fecha == 0 {
            self.motor = EstadoMotor::SinInstalar;
        } else if instalando && self.pedido.is_none() {
            // No se pudo renovar, pero la versión que había sigue ahí.
            self.motor = EstadoMotor::Apagado;
        } else {
            self.soltar_motor(reloj);
            self.motor = EstadoMotor::Falla(motivo.clone());
        }
        self.cancelar_pedido();
        self.anunciar(motivo, reloj);
    }

    fn motor_cayo(&mut self, reloj: Reloj) {
        if !self.motor_encendido() {
            return;
        }
        let habia_musica = self.rep.en_marcha() || self.pedido.is_some();
        let emparejando = self.motor == EstadoMotor::SinEmparejar && self.medidas.is_some();
        self.anotar_retorno(reloj);
        self.soltar_motor(reloj);
        self.reintentar_motor(habia_musica, emparejando, reloj);
    }

    fn reintentar_motor(&mut self, habia_musica: bool, emparejando: bool, reloj: Reloj) {
        self.caidas.retain(|t| reloj.mono.saturating_sub(*t) < VENTANA_CAIDAS_MS);
        self.caidas.push(reloj.mono);
        if self.caidas.len() > CAIDAS_MAXIMO {
            let motivo =
                "El motor de sonido se cerró varias veces seguidas. Espera un momento y vuelve a intentarlo.";
            self.caidas.clear();
            self.motor = EstadoMotor::Falla(motivo.into());
            self.cancelar_pedido();
            self.anunciar(motivo, reloj);
        } else if habia_musica && self.pedido.is_none() {
            self.retomar(reloj);
        } else if habia_musica || emparejando {
            self.encender(reloj);
        }
    }

    fn suceso(&mut self, mut suceso: Suceso, reloj: Reloj) {
        if !self.motor_encendido() {
            // Mensajes que venían en camino cuando se apagó.
            return;
        }
        let parecidas = match &mut suceso {
            Suceso::ColaCambio(p) => std::mem::take(p),
            _ => Vec::new(),
        };
        let es_sesion = matches!(suceso, Suceso::Sesion { .. });
        let es_foto = matches!(suceso, Suceso::Foto(_));
        let (sonaba, era_activo) = (self.rep.en_marcha(), self.rep.activo);
        let terminaba = sonaba && self.termina_sola(reloj);
        let cambios = self.rep.aplicar(suceso, reloj);
        if terminaba && !self.rep.en_marcha() {
            self.sin_parecida_en = Some(reloj.mono + PARECIDA_MS);
        }
        if es_sesion && !self.rep.conectado {
            self.fuera_de_la_cuenta(sonaba, reloj);
        } else if self.rep.conectado && self.motor != EstadoMotor::Listo {
            self.motor_listo(reloj);
        }
        if self.rep.activo && !era_activo {
            self.cuenta_aqui(es_foto, reloj);
        }
        if cambios.tiene(Cambios::VOLUMEN) {
            self.ajustes.volumen = self.rep.volumen;
        }
        if cambios.tiene(Cambios::PISTA | Cambios::MARCHA) {
            self.anotar_retorno(reloj);
            self.efecto(Efecto::GuardarAjustes);
            self.efecto(Efecto::Bandeja);
            self.ensuciar(Sucio::TODO);
            self.sospecha = None;
        }
        if cambios.tiene(Cambios::PISTA) {
            self.revisar_guardada();
            self.anotar_lista_que_suena();
            self.mirar_cola();
        }
        if !parecidas.is_empty() {
            self.llegaron_parecidas(parecidas, reloj);
        }
        if cambios.tiene(Cambios::PISTA | Cambios::COLA) && self.panel.destino == Destino::Cola {
            self.pedir_cola();
        }
        // Para empezar una canción el motor usa memoria que mientras suena ya no necesita. La que sigue sola puede partir sin
        // que la música se detenga.
        if cambios.tiene(Cambios::PISTA | Cambios::MARCHA) && self.rep.marcha() == Marcha::Sonando {
            // Con la ventana cerrada basta con la de después, para despertar una sola vez.
            if self.medidas.is_some() {
                self.soltar_pronto(reloj);
            }
            self.adelgazar(TRAS_EMPEZAR_MS, true, reloj);
            self.medir_en.get_or_insert(reloj.mono + 45_000);
        }
        if cambios != Cambios::default() {
            self.ensuciar(Sucio::BANDA);
        }
        self.revisar_pedido(reloj);
    }

    /// A la canción que se puso sola le quedan segundos.
    fn termina_sola(&self, reloj: Reloj) -> bool {
        let pista = &self.rep.pista;
        self.suelta.as_ref() == Some(&pista.uri)
            && self.rep.posicion(reloj.mono).saturating_add(3 * FINAL_MS) >= pista.duracion_ms
    }

    /// Al terminar sin que siga otra, el motor queda en pausa en el comienzo de la misma.
    pub(super) fn avisar_sin_parecida(&mut self, reloj: Reloj) {
        let detenida = self.rep.marcha() == Marcha::Detenida || self.rep.posicion(reloj.mono) < FINAL_MS;
        let misma = self.suelta.as_ref() == Some(&self.rep.pista.uri) && self.pedido.is_none();
        if misma && detenida && !self.rep.en_marcha() && !self.rep.en_otra_parte() && self.medidas.is_some() {
            self.anunciar(
                "Spotify no siguió con otra canción. Revisa que Autoplay esté encendido en la configuración de su app.",
                reloj,
            );
        }
    }

    /// La cuenta acaba de pasar a este equipo.
    fn cuenta_aqui(&mut self, con_foto: bool, reloj: Reloj) {
        if let Some(volumen) = self.volumen_pendiente.take() {
            self.rep.volumen = volumen;
            self.ajustes.volumen = volumen;
            self.ordenar(Orden::Volumen(volumen), reloj);
        }
        if !con_foto {
            // Lo último que contó el motor puede ser todavía del otro dispositivo.
            self.ordenar(Orden::VerEstado, reloj);
        }
        match self.pedido.as_ref().map(|p| (p.via(), p.se_envio())) {
            Some((Via::Traer, true)) if !self.rep.en_marcha() => self.ordenar(Orden::Seguir, reloj),
            Some((_, false)) if self.activando && self.despachar_en.take().is_some() => self.despachar(reloj),
            _ => {}
        }
    }

    /// El motor avisa que está fuera de la cuenta. Con la cuenta emparejada es pasajero: recién encendido
    /// entra un momento después, y si perdió la conexión suele volver solo.
    fn fuera_de_la_cuenta(&mut self, sonaba: bool, reloj: Reloj) {
        if !self.ajustes.emparejado {
            self.motor = EstadoMotor::SinEmparejar;
            self.efecto(Efecto::Motor(PedidoMotor::MirarCortafuegos));
        } else if self.motor == EstadoMotor::Listo {
            self.motor = EstadoMotor::Arrancando;
            self.arranque = reloj.mono;
            self.registro_en = Some(reloj.mono + REGISTRO_MS);
            self.repetir_pedido();
            if sonaba && self.pedido.is_none() {
                self.retomar(reloj);
            }
        }
        self.ensuciar(Sucio::TODO);
    }

    /// Lo que se leyó en el registro del motor mientras no entra, o mientras parece pegado.
    fn segun_registro(&mut self, registro: Registro, reloj: Reloj) {
        let esperado = reloj.mono.saturating_sub(self.arranque);
        match (registro, &self.motor) {
            (Registro::Suena { uri, posicion_ms }, EstadoMotor::Listo) if uri == self.rep.pista.uri => {
                self.escuchar_avance(posicion_ms, reloj)
            }
            (Registro::SinCuenta, EstadoMotor::Arrancando) if esperado >= SIN_CUENTA_MS => {
                self.sin_emparejar(reloj)
            }
            (Registro::Rechazo, EstadoMotor::Arrancando) => self.sin_conexion(reloj),
            // Lo eligieron desde otra app y Spotify no lo dejó entrar. Ya no vuelve a intentarlo solo.
            (Registro::Rechazo, EstadoMotor::SinEmparejar) => {
                self.efecto(Efecto::Motor(PedidoMotor::Apagar));
                self.soltar_motor(reloj);
                self.motor = EstadoMotor::Falla(
                    "Spotify no aceptó la conexión. Revisa que la clave de Soloist sea de esta misma cuenta Premium."
                        .into(),
                );
            }
            _ => {}
        }
    }

    /// Si la canción avanza, el motor no está pegado: la que iba adelantada era la aguja. Pasa cuando el
    /// equipo estuvo detenido un rato o cuando el sistema corrigió la hora.
    fn escuchar_avance(&mut self, posicion_ms: u32, reloj: Reloj) {
        let sonando = self.rep.marcha() == Marcha::Sonando;
        let Some(sospecha) = &mut self.sospecha else { return };
        let iba = *sospecha.iba.get_or_insert(posicion_ms);
        if sonando && iba != posicion_ms {
            self.sospecha = None;
            self.rep.adelantar_posicion(posicion_ms, reloj.mono);
            self.ensuciar(Sucio::BANDA);
        }
    }

    /// El motor no logra entrar, casi siempre porque no hay internet. Se apaga y se intenta de nuevo, cada
    /// vez con más calma, mientras alguien esté mirando o esperando música.
    fn sin_conexion(&mut self, reloj: Reloj) {
        let (desde, intentos) = self.sin_entrar.take().unwrap_or((reloj.mono, 0));
        self.anotar_retorno(reloj);
        self.efecto(Efecto::Motor(PedidoMotor::Apagar));
        self.soltar_motor(reloj);
        if reloj.mono.saturating_sub(desde) >= INSISTIR_MS {
            let motivo = "No se pudo entrar a Spotify. Revisa tu internet. Si está bien, cambia la clave de Soloist en los ajustes.";
            self.motor = EstadoMotor::Falla(motivo.into());
            self.cancelar_pedido();
            self.anunciar(motivo, reloj);
        } else if self.pedido.is_some() || self.medidas.is_some() {
            self.motor = EstadoMotor::SinConexion;
            self.sin_entrar = Some((desde, intentos + 1));
            self.reintentar_en = Some(reloj.mono + (5_000 << intentos.min(4)).min(REINTENTO_MS));
        }
    }

    fn sin_emparejar(&mut self, reloj: Reloj) {
        self.motor = EstadoMotor::SinEmparejar;
        if std::mem::take(&mut self.ajustes.emparejado) {
            self.cancelar_pedido();
            self.efecto(Efecto::GuardarAjustes);
            self.anunciar("Spotify pide emparejar Sonus otra vez.", reloj);
        }
        self.ensuciar(Sucio::TODO);
    }

    fn motor_listo(&mut self, reloj: Reloj) {
        self.motor = EstadoMotor::Listo;
        self.registro_en = None;
        self.sin_entrar = None;
        if !std::mem::replace(&mut self.ajustes.emparejado, true) {
            self.efecto(Efecto::GuardarAjustes);
        }
        self.ordenar(Orden::VerEstado, reloj);
        self.despachar(reloj);
        self.terminar_asistente(reloj);
        self.ensuciar(Sucio::TODO);
    }

    /// Cuándo hay que volver a mirar cómo va el motor.
    pub(super) fn proximo_control(&self, ahora: u64) -> Option<u64> {
        if !self.motor_encendido() {
            return None;
        }
        let control = match &self.sospecha {
            Some(s) => s.desde + SOSPECHA_MS,
            None => ahora + self.rep.proximo_control(ahora),
        };
        Some(if self.entrando() { control.min(self.arranque + ENTRADA_MS) } else { control })
    }

    /// Encendido y a punto de entrar a la cuenta, que ya está emparejada.
    fn entrando(&self) -> bool {
        self.motor == EstadoMotor::Arrancando && self.ajustes.emparejado
    }

    /// Detecta un motor pegado y apaga el que lleva demasiado en pausa.
    pub(super) fn vigilar_motor(&mut self, reloj: Reloj) {
        let ahora = reloj.mono;
        if !self.motor_encendido() {
            return;
        }
        if self.entrando() && ahora.saturating_sub(self.arranque) >= ENTRADA_MS {
            self.sin_conexion(reloj);
            return;
        }
        let mirar = self.motor != EstadoMotor::Listo || self.sospecha.is_some();
        if self.registro_en.take_if(|t| *t <= ahora).is_some() && mirar {
            self.leer_registro(ahora);
        }
        if self.rep.atascada(ahora) {
            match &self.sospecha {
                None => {
                    self.sospecha = Some(Sospecha { desde: ahora, iba: None });
                    self.ordenar(Orden::VerEstado, reloj);
                    self.leer_registro(ahora);
                }
                Some(s) if ahora.saturating_sub(s.desde) >= SOSPECHA_MS => self.desatascar(reloj),
                Some(_) => {}
            }
            return;
        }
        self.sospecha = None;
        if self.rep.pausa_larga(ahora) && self.pedido.is_none() {
            if self.motor == EstadoMotor::SinEmparejar && self.medidas.is_some() {
                // La persona sigue en eso, con la pantalla de emparejar abierta.
                self.rep.reiniciar_cuenta(ahora);
            } else {
                self.descansar(reloj);
            }
        }
    }

    fn leer_registro(&mut self, ahora: u64) {
        self.registro_en = Some(ahora + REGISTRO_MS);
        self.efecto(Efecto::Motor(PedidoMotor::LeerRegistro));
        if self.motor == EstadoMotor::SinEmparejar {
            self.efecto(Efecto::Motor(PedidoMotor::MirarCortafuegos));
        }
    }

    /// El equipo se va a suspender: la música queda en pausa, y así no parte sola cuando vuelva.
    pub fn suspender(&mut self, reloj: Reloj) {
        let sonaba = self.rep.en_marcha();
        self.detener(reloj);
        if sonaba {
            // El motor puede contestar recién al volver, con la aguja ya pasada del final.
            self.suceso(Suceso::Marcha(Marcha::Pausada), reloj);
        }
    }

    /// El equipo volvió. Internet suele tardar unos segundos más, así que se insiste como la primera vez.
    pub fn despertar(&mut self, reloj: Reloj) {
        if let Some(intentos) = &mut self.sin_entrar {
            *intentos = (reloj.mono, 0);
        }
        self.ordenar(Orden::VerEstado, reloj);
    }

    /// Apaga el motor después de una pausa larga.
    fn descansar(&mut self, reloj: Reloj) {
        self.apagar_motor(reloj);
        self.adelgazar(1500, false, reloj);
        self.medir_en = Some(reloj.mono + 20_000);
        // Este es el mejor momento para renovar el motor: nadie lo está usando.
        if reloj.epoca / 1000 - self.ajustes.motor_fecha > MOTOR_VIEJO_S {
            self.motor = EstadoMotor::Instalando { hecho: 0, total: 0 };
            self.efecto(Efecto::Motor(PedidoMotor::Instalar));
        }
    }

    /// El motor no avanza. Primero se reinicia; si se pega otra vez en la misma canción, no es el motor.
    fn desatascar(&mut self, reloj: Reloj) {
        let (uri, nombre) = (self.rep.pista.uri.clone(), self.rep.pista.nombre.clone());
        if !uri.is_empty() && self.pegada == uri {
            self.pegada = String::new();
            self.sospecha = None;
            self.rep.reiniciar_cuenta(reloj.mono);
            self.ordenar(Orden::Siguiente, reloj);
            self.anunciar(format!("Spotify no entregó «{nombre}». Sigue la próxima."), reloj);
            return;
        }
        self.pegada = uri;
        if let Some(ms) = self.sospecha.as_ref().and_then(|s| s.iba)
            && self.rep.marcha() == Marcha::Sonando
        {
            // Se quedó ahí, y no donde va la aguja.
            self.rep.adelantar_posicion(ms, reloj.mono);
        }
        self.anotar_retorno(reloj);
        self.efecto(Efecto::Motor(PedidoMotor::Apagar));
        self.soltar_motor(reloj);
        self.reintentar_motor(true, false, reloj);
    }

    // ---- Canciones que te gustan --------------------------------------------------------------

    pub(super) fn revisar_guardada(&mut self) {
        let uri = Uri::leer(&self.rep.pista.uri).filter(|u| u.clase == Clase::Pista);
        if self.guardada.is_some_and(|(u, _)| Some(u) == uri) {
            return;
        }
        self.guardada = uri.and_then(|u| Some((u, self.gusta(u)?)));
        if self.guardada.is_some() {
            return;
        }
        if let Some(uri) = uri.filter(|_| self.medidas.is_some() && self.sesion == Sesion::Lista) {
            let asunto = Asunto::Guardada { uri, cuenta: self.cuenta };
            self.pedir(asunto, rutas::estan_guardadas(&[uri]));
        }
    }

    pub(super) fn guardar_actual(&mut self, reloj: Reloj) {
        if let Some((uri, guardada)) = self.guardada {
            self.guardar(uri, !guardada, reloj);
        }
    }

    pub(super) fn guardar(&mut self, uri: Uri, guardar: bool, reloj: Reloj) {
        // El permiso anterior puede seguir sirviendo, pero la persona dejó esa cuenta.
        if matches!(self.sesion, Sesion::SinEntrar | Sesion::Entrando) {
            return;
        }
        if let Some((actual, estado)) = &mut self.guardada
            && *actual == uri
        {
            *estado = guardar;
        }
        self.gustan.insert(uri, Some(guardar));
        self.pedir(
            Asunto::Guardar { uri, valor: guardar, cuenta: self.cuenta },
            rutas::guardar(&uri, guardar),
        );
        self.anunciar(
            if guardar {
                "Agregada a Canciones que te gustan."
            } else {
                "Quitada de Canciones que te gustan."
            },
            reloj,
        );
    }
}

/// Pedido para seguir donde quedó la música.
fn continuar(r: &Retorno) -> Pedido {
    let uri = r.pista.uri.clone();
    let contexto = contexto_reproducible(&r.contexto.uri);
    // Al final de la canción no queda nada que retomar.
    let casi_termina = r.pista.duracion_ms > 0 && r.posicion_ms + 3000 >= r.pista.duracion_ms;
    let posicion = if casi_termina { 0 } else { r.posicion_ms };
    Pedido::nuevo(contexto, Some(uri.clone()), vec![uri], posicion).con_titulo(&r.pista.nombre)
}

fn direcciones(pistas: &[Pista]) -> Vec<String> {
    pistas
        .iter()
        .filter(|p| p.disponible)
        .filter_map(|p| p.uri.map(|u| u.to_string()))
        .take(SUELTAS_MAXIMO)
        .collect()
}
