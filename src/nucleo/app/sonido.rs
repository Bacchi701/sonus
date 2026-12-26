//! El motor y lo que suena.

use super::*;
use crate::nucleo::api::{Datos, Respuesta};
use crate::nucleo::modelo::{Ficha, Pista};
use crate::nucleo::pedido::{Accion as PorHacer, SUELTAS_MAXIMO, Veredicto, Via};
use crate::nucleo::reproduccion::Cambios;
use crate::nucleo::rutas;
use crate::nucleo::soloist::{Marcha, Referencia, Repetir};
use crate::nucleo::uri::{Clase, ME_GUSTA};

/// Caídas seguidas que se toleran antes de dejar de insistir.
const CAIDAS_MAXIMO: usize = 3;
const VENTANA_CAIDAS_MS: u64 = 10 * 60_000;
/// Tiempo que se le da al motor para entrar con la cuenta ya emparejada.
const ENTRADA_MS: u64 = 25_000;
const SOSPECHA_MS: u64 = 10_000;
/// Canciones que se encolan cuando no se pudo abrir la lista completa.
const ENCOLAR_MAXIMO: usize = 20;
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
    Entidad {
        uri: p.uri.map(|u| u.to_string()).unwrap_or_default(),
        nombre: p.titulo.to_string(),
        caratula: caratula.into(),
        origen: referencia(p.album_id.map(|id| Uri::nueva(Clase::Album, id)), album),
        autores: vec![referencia(p.artista_id.map(|id| Uri::nueva(Clase::Artista, id)), &p.artistas)],
        duracion_ms: p.duracion_ms,
        explicita: p.explicita,
    }
}

impl App {
    pub fn motor_encendido(&self) -> bool {
        matches!(self.motor, EstadoMotor::Arrancando | EstadoMotor::SinEmparejar | EstadoMotor::Listo)
    }

    pub(super) fn encender(&mut self, reloj: Reloj) {
        if self.falta_motor() || !matches!(self.motor, EstadoMotor::Apagado | EstadoMotor::Falla(_)) {
            return;
        }
        self.motor = EstadoMotor::Arrancando;
        self.arranque = reloj.mono;
        self.rep.reiniciar_cuenta(reloj.mono);
        let (volumen, igualar) = (self.ajustes.volumen, self.ajustes.igualar_volumen);
        self.efecto(Efecto::Motor(PedidoMotor::Encender { volumen, igualar }));
        self.ensuciar(Sucio::TODO);
    }

    pub(super) fn apagar_motor(&mut self, reloj: Reloj) {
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
        self.dispositivo = None;
        self.sospecha = None;
        self.efecto(Efecto::Bandeja);
        self.ensuciar(Sucio::TODO);
    }

    fn cancelar_pedido(&mut self) {
        self.pedido = None;
        self.anticipo = None;
        self.opciones_pedidas = None;
        self.dispositivo_en = None;
        self.ensuciar(Sucio::TODO);
    }

    pub(super) fn anotar_retorno(&mut self, reloj: Reloj) {
        if let Some(retorno) = self.rep.retorno(reloj.mono) {
            self.ajustes.retorno = Some(retorno);
        }
    }

    pub(super) fn ordenar(&mut self, orden: Orden) {
        if self.motor == EstadoMotor::Listo {
            self.efecto(Efecto::Motor(PedidoMotor::Enviar(orden)));
        }
    }

    /// El motor tiene una canción cargada y acepta órdenes sobre ella.
    fn con_cancion(&self) -> bool {
        self.motor == EstadoMotor::Listo && self.rep.cargada()
    }

    // ---- Controles --------------------------------------------------------------------------

    pub(super) fn alternar(&mut self, reloj: Reloj) {
        if self.pedido.is_some() {
            // Volver a pulsar mientras carga es arrepentirse.
            self.cancelar_pedido();
            self.ordenar(Orden::Pausar);
        } else if self.rep.en_marcha() {
            self.ordenar(Orden::Pausar);
        } else if self.con_cancion() {
            self.ordenar(Orden::Seguir);
        } else {
            self.retomar(reloj);
        }
    }

    pub(super) fn detener(&mut self) {
        self.cancelar_pedido();
        if self.rep.en_marcha() {
            self.ordenar(Orden::Pausar);
        }
    }

    pub(super) fn saltar(&mut self, orden: Orden, reloj: Reloj) {
        if self.con_cancion() {
            self.ordenar(orden);
        } else if !self.esperando() {
            // Sin motor no hay lista que recorrer: primero se retoma donde quedó.
            self.retomar(reloj);
        }
    }

    /// Continúa donde quedó la última vez, aunque el motor esté apagado.
    fn retomar(&mut self, reloj: Reloj) {
        let retorno = self.rep.retorno(reloj.mono).or_else(|| self.ajustes.retorno.clone());
        let Some(r) = retorno else {
            self.anunciar("Elige algo de tu biblioteca para empezar.", reloj);
            return;
        };
        let uri = r.pista.uri.clone();
        let contexto = contexto_reproducible(&r.contexto.uri);
        // Al final de la canción no queda nada que retomar.
        let casi_termina = r.pista.duracion_ms > 0 && r.posicion_ms + 3000 >= r.pista.duracion_ms;
        let posicion = if casi_termina { 0 } else { r.posicion_ms };
        let pedido =
            Pedido::nuevo(contexto, Some(uri.clone()), vec![uri], posicion).con_titulo(&r.pista.nombre);
        self.reproducir(pedido, Some(r.pista), Some(r.opciones), reloj);
    }

    pub(super) fn cambiar_aleatorio(&mut self) {
        let nuevo = !self.rep.opciones.aleatorio;
        if self.con_cancion() {
            self.ordenar(Orden::Aleatorio(nuevo));
        } else {
            self.rep.opciones.aleatorio = nuevo;
        }
        self.ensuciar(Sucio::BANDA);
    }

    pub(super) fn cambiar_repetir(&mut self) {
        let nuevo: Repetir = self.rep.opciones.repetir.siguiente();
        if self.con_cancion() {
            self.ordenar(Orden::Repetir(nuevo));
        } else {
            self.rep.opciones.repetir = nuevo;
        }
        self.ensuciar(Sucio::BANDA);
    }

    pub(super) fn fijar_volumen(&mut self, volumen: u8) {
        if paso_de_volumen(volumen) == paso_de_volumen(self.rep.volumen) {
            return;
        }
        self.rep.volumen = volumen;
        self.ajustes.volumen = volumen;
        self.ordenar(Orden::Volumen(volumen));
        self.ensuciar(Sucio::BANDA);
    }

    pub(super) fn mover_volumen(&mut self, pasos: i32) {
        self.fijar_volumen(volumen_de_paso(paso_de_volumen(self.rep.volumen) + pasos));
    }

    pub(super) fn silenciar(&mut self) {
        if self.rep.volumen > 0 {
            self.volumen_previo = self.rep.volumen;
            self.fijar_volumen(0);
        } else {
            self.fijar_volumen(self.volumen_previo.max(volumen_de_paso(3)));
        }
    }

    pub(super) fn ir_a(&mut self, ms: u32, reloj: Reloj) {
        if self.con_cancion() && self.pedido.is_none() {
            self.ordenar(Orden::Ir(ms));
            self.rep.adelantar_posicion(ms, reloj.mono);
        } else if !self.rep.pista.vacia() && self.pedido.is_none() {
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
            self.anunciar("Primero termina de preparar Chincol.", reloj);
            self.abrir(Destino::Asistente, None, reloj);
            return;
        }
        self.pedido = Some(pedido);
        self.anticipo = anticipo;
        self.opciones_pedidas = opciones;
        self.dispositivo_confirmado = false;
        self.intentos_dispositivo = 0;
        self.dispositivo_en = None;
        self.efecto(Efecto::Bandeja);
        self.ensuciar(Sucio::TODO);
        if self.motor == EstadoMotor::Listo {
            self.despachar(reloj);
        } else {
            self.encender(reloj);
        }
    }

    /// Pone a sonar una canción de la pantalla actual, con el resto de su lista detrás.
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
            (Contenido::Busqueda(b), super::super::panel::Fila::Resultado(_, i)) => {
                (None, direcciones(&b.hallados.pistas.elementos[i..]))
            }
            _ => (None, vec![uri.to_string()]),
        };
        let de_album = matches!(self.panel.destino, Destino::Ficha(u) if u.clase == Clase::Album);
        let e = &self.panel.encabezado;
        let anticipo =
            if de_album { anticipar(&pista, &e.titulo, &e.imagen) } else { anticipar(&pista, "", "") };
        let pedido = Pedido::nuevo(contexto, Some(uri.to_string()), sueltas, 0).con_titulo(&pista.titulo);
        self.reproducir(pedido, Some(anticipo), None, reloj);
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
                    pedido.enviado(reloj.mono);
                    self.ordenar(Orden::Abrir(uri));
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
        if self.dispositivo_en.take_if(|t| *t <= reloj.mono).is_some() && self.motor == EstadoMotor::Listo {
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
                if pedido.via() == Via::Directa {
                    if pedido.posicion_ms > 0 {
                        self.ordenar(Orden::Ir(pedido.posicion_ms));
                    }
                    for uri in pedido.sueltas.iter().skip(1).take(ENCOLAR_MAXIMO) {
                        self.ordenar(Orden::Encolar(uri.clone()));
                    }
                }
                if let Some(o) = self.opciones_pedidas.take() {
                    if o.aleatorio != self.rep.opciones.aleatorio {
                        self.ordenar(Orden::Aleatorio(o.aleatorio));
                    }
                    if o.repetir != self.rep.opciones.repetir {
                        self.ordenar(Orden::Repetir(o.repetir));
                    }
                }
                self.efecto(Efecto::Bandeja);
                self.ensuciar(Sucio::TODO);
            }
        }
    }

    pub(super) fn dispositivos(&mut self, respuesta: Respuesta, reloj: Reloj) {
        if self.pedido.is_none() {
            return;
        }
        let hallado = match respuesta {
            Ok(Datos::Dispositivos(todos)) => todos.into_iter().find(|d| d.nombre == NOMBRE).map(|d| d.id),
            _ => None,
        };
        if hallado.is_some() {
            self.dispositivo = hallado;
            self.dispositivo_confirmado = true;
            self.despachar(reloj);
        } else if self.intentos_dispositivo < 2 {
            // Recién encendido, el motor puede tardar un poco en aparecer en la lista de Spotify.
            self.intentos_dispositivo += 1;
            self.dispositivo_en = Some(reloj.mono + 1200 * self.intentos_dispositivo as u64);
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

    fn suceso(&mut self, suceso: Suceso, reloj: Reloj) {
        if !self.motor_encendido() {
            // Mensajes que venían en camino cuando se apagó.
            return;
        }
        let es_sesion = matches!(suceso, Suceso::Sesion { .. });
        let cambios = self.rep.aplicar(suceso, reloj);
        if self.rep.conectado && self.motor != EstadoMotor::Listo {
            self.motor_listo(reloj);
        } else if es_sesion && !self.rep.conectado && !self.entrando(reloj) {
            self.sin_emparejar(reloj);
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
        }
        if cambios.tiene(Cambios::PISTA | Cambios::COLA) && self.panel.destino == Destino::Cola {
            self.pedir_cola();
        }
        if cambios.tiene(Cambios::MARCHA) && self.rep.marcha() == Marcha::Sonando {
            // Para empezar usó memoria que mientras suena ya no necesita.
            self.adelgazar(20_000, true, reloj);
            self.medir_en.get_or_insert(reloj.mono + 45_000);
        }
        if cambios != Cambios::default() {
            self.ensuciar(Sucio::BANDA);
        }
        self.revisar_pedido(reloj);
    }

    /// Con la cuenta ya emparejada, el motor avisa primero que está fuera y un momento después entra.
    fn entrando(&self, reloj: Reloj) -> bool {
        self.ajustes.emparejado
            && self.motor == EstadoMotor::Arrancando
            && reloj.mono.saturating_sub(self.arranque) < ENTRADA_MS
    }

    fn sin_emparejar(&mut self, reloj: Reloj) {
        self.motor = EstadoMotor::SinEmparejar;
        if std::mem::take(&mut self.ajustes.emparejado) {
            self.cancelar_pedido();
            self.efecto(Efecto::GuardarAjustes);
            self.anunciar("Spotify pide emparejar Chincol otra vez.", reloj);
        }
        self.ensuciar(Sucio::TODO);
    }

    fn motor_listo(&mut self, reloj: Reloj) {
        self.motor = EstadoMotor::Listo;
        if !std::mem::replace(&mut self.ajustes.emparejado, true) {
            self.efecto(Efecto::GuardarAjustes);
        }
        self.ordenar(Orden::VerEstado);
        self.despachar(reloj);
        self.terminar_asistente(reloj);
        self.ensuciar(Sucio::TODO);
    }

    /// Detecta un motor pegado y apaga el que lleva demasiado en pausa.
    pub(super) fn vigilar_motor(&mut self, reloj: Reloj) {
        let ahora = reloj.mono;
        if !self.motor_encendido() {
            return;
        }
        if self.motor == EstadoMotor::Arrancando
            && ahora.saturating_sub(self.arranque) >= ENTRADA_MS
            && self.ajustes.emparejado
        {
            self.sin_emparejar(reloj);
            return;
        }
        if self.rep.atascada(ahora) {
            match self.sospecha {
                None => {
                    self.sospecha = Some(ahora);
                    self.ordenar(Orden::VerEstado);
                }
                Some(desde) if ahora.saturating_sub(desde) >= SOSPECHA_MS => {
                    self.anotar_retorno(reloj);
                    self.efecto(Efecto::Motor(PedidoMotor::Apagar));
                    self.soltar_motor(reloj);
                    self.reintentar_motor(true, false, reloj);
                }
                Some(_) => {}
            }
            return;
        }
        self.sospecha = None;
        let emparejando = self.motor == EstadoMotor::SinEmparejar && self.medidas.is_some();
        if self.rep.pausa_larga(ahora) && self.pedido.is_none() && !emparejando {
            self.apagar_motor(reloj);
            self.adelgazar(1500, false, reloj);
            self.medir_en = Some(ahora + 20_000);
            // Este es el mejor momento para renovar el motor: nadie lo está usando.
            if reloj.epoca / 1000 - self.ajustes.motor_fecha > MOTOR_VIEJO_S {
                self.motor = EstadoMotor::Instalando { hecho: 0, total: 0 };
                self.efecto(Efecto::Motor(PedidoMotor::Instalar));
            }
        }
    }

    // ---- Canciones que te gustan --------------------------------------------------------------

    pub(super) fn revisar_guardada(&mut self) {
        let uri = Uri::leer(&self.rep.pista.uri).filter(|u| u.clase == Clase::Pista);
        if self.guardada.is_some_and(|(u, _)| Some(u) == uri) {
            return;
        }
        self.guardada = None;
        if let Some(uri) = uri.filter(|_| self.medidas.is_some() && self.sesion == Sesion::Lista) {
            self.pedir(Asunto::Guardada(uri), rutas::esta_guardada(&uri));
        }
    }

    pub(super) fn guardar_actual(&mut self, reloj: Reloj) {
        if let Some((uri, guardada)) = self.guardada {
            self.guardar(uri, !guardada, reloj);
        }
    }

    pub(super) fn guardar(&mut self, uri: Uri, guardar: bool, reloj: Reloj) {
        if let Some((actual, estado)) = &mut self.guardada
            && *actual == uri
        {
            *estado = guardar;
        }
        self.pedir(Asunto::Guardar(uri, guardar), rutas::guardar(&uri, guardar));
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

fn direcciones(pistas: &[Pista]) -> Vec<String> {
    pistas
        .iter()
        .filter(|p| p.disponible)
        .filter_map(|p| p.uri.map(|u| u.to_string()))
        .take(SUELTAS_MAXIMO)
        .collect()
}

/// Desordena un número. Alcanza para elegir por qué canción empezar.
fn mezclar_bits(n: u64) -> u64 {
    let n = (n ^ (n >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let n = (n ^ (n >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    n ^ (n >> 31)
}
