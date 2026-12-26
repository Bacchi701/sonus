//! La franja de arriba: lo que suena, los controles y el dial.

use super::*;
use crate::nucleo::app::sonido::{PASOS_VOLUMEN, paso_de_volumen};
use crate::nucleo::app::{Arrastre, EstadoMotor};
use crate::nucleo::dial::{Dial, Raya};
use crate::nucleo::soloist::{Calidad, Repetir};
use crate::nucleo::tema::{AGUJA, BANDA, BANDA_SUAVE, BANDA_TEXTO, MARCA, TRIGO};
use crate::nucleo::tiempo;

impl Obra<'_> {
    pub(super) fn banda(&mut self) {
        let d = self.d;
        self.rect(d.banda, BANDA);
        self.zona_muda(d.banda);
        let pista = self.app.a_la_vista().clone();
        if pista.vacia() {
            self.pajaro(d.caratula);
            let titulo = if self.app.en_asistente() { "Chincol" } else { "Nada sonando" };
            self.texto(d.titulo, titulo, Fuente::Titulo, BANDA_TEXTO, Lado::Izquierda);
            let linea = self.estado().unwrap_or_else(|| {
                if self.app.en_asistente() {
                    "Tu música de Spotify, sin el peso".into()
                } else {
                    "Elige algo de tu biblioteca".into()
                }
            });
            self.texto(d.autores, &linea, Fuente::Cuerpo, BANDA_SUAVE, Lado::Izquierda);
        } else {
            self.caratula(&pista.caratula, d.caratula, 4, tema::BANDA_ENCIMA, Icono::Nota);
            self.zona(d.caratula, Accion::VerAlbum);
            self.enlace(d.titulo, &pista.nombre, Fuente::Titulo, BANDA_TEXTO, Accion::VerAlbum);
            self.enlace(
                d.autores,
                &pista.autores_en_linea(),
                Fuente::Cuerpo,
                BANDA_SUAVE,
                Accion::VerArtista,
            );
            if let Some(estado) = self.estado() {
                self.texto(d.contexto, &estado, Fuente::Menuda, TRIGO, Lado::Izquierda);
            } else if !self.app.rep.contexto.nombre.is_empty() && !self.app.esperando() {
                let linea = format!("Desde {}", self.app.rep.contexto.nombre);
                self.enlace(d.contexto, &linea, Fuente::Menuda, BANDA_SUAVE, Accion::VerContexto);
            }
        }
        self.controles(pista.vacia());
        self.volumen();
        self.dial(pista.vacia());
    }

    /// Tapa lo que pudiera quedar debajo sin responder a nada.
    fn zona_muda(&mut self, r: Rect) {
        self.e.zonas.retain(|z| !z.r.toca(&r));
    }

    /// Qué está pasando con el motor, cuando no es lo normal.
    fn estado(&self) -> Option<String> {
        match &self.app.motor {
            EstadoMotor::Instalando { hecho, total } if *total > 0 => {
                Some(format!("Descargando el motor: {} %", *hecho as u64 * 100 / *total as u64))
            }
            EstadoMotor::Instalando { .. } if self.app.esperando() => Some("Preparando el motor…".into()),
            EstadoMotor::Arrancando if self.app.esperando() => Some("Encendiendo el motor…".into()),
            EstadoMotor::SinConexion => Some("Sin conexión con Spotify, reintentando…".into()),
            EstadoMotor::Falla(_) => Some("El motor está detenido".into()),
            _ if self.app.esperando() => Some("Cargando…".into()),
            _ if self.app.rep.en_otra_parte() => Some("Suena en otro dispositivo".into()),
            _ => None,
        }
    }

    fn enlace(&mut self, r: Rect, texto: &str, fuente: Fuente, color: Color, accion: Accion) {
        let zona = self.ajustado(r, texto, fuente);
        let encima = self.encima(accion) && zona.contiene(self.app.puntero.0, self.app.puntero.1);
        self.texto(r, texto, fuente, if encima { TRIGO } else { color }, Lado::Izquierda);
        self.zona(zona, accion);
    }

    fn pajaro(&mut self, r: Rect) {
        self.redondo(r, 8, tema::BANDA_ENCIMA);
        let lado = r.an * 11 / 12;
        let mut caja = r.centrado(lado, lado);
        // El pico y el copete pesan hacia arriba a la derecha; se compensa a ojo.
        caja.y += r.an / 48;
        for (parte, color) in [
            (Icono::PajaroCuerpo, BANDA_TEXTO),
            (Icono::PajaroCollar, TRIGO),
            (Icono::PajaroPico, TRIGO),
            (Icono::PajaroOjo, BANDA),
        ] {
            self.e.trazadas.push(Trazada::Figura(parte, caja, color));
        }
    }

    fn boton_banda(&mut self, r: Rect, icono: Icono, color: Color, accion: Accion, nombre: &str) {
        self.nombrar(r, accion, nombre);
        if self.encima(accion) {
            self.redondo(r, 18, ENCIMA_BANDA);
        }
        self.icono(icono, r, 22, color);
        self.zona(r, accion);
    }

    fn controles(&mut self, vacia: bool) {
        let d = self.d;
        let normal = if vacia { MARCA } else { BANDA_TEXTO };
        self.boton_banda(
            d.anterior,
            Icono::Anterior,
            normal,
            Accion::Anterior,
            "Anterior (Ctrl + izquierda)",
        );
        self.boton_banda(
            d.siguiente,
            Icono::Siguiente,
            normal,
            Accion::Siguiente,
            "Siguiente (Ctrl + derecha)",
        );

        let sonando = self.app.rep.en_marcha() || self.app.esperando();
        let fondo = match (vacia, self.encima(Accion::Alternar)) {
            (true, _) => MARCA,
            (false, true) => 0xFFE0A3,
            (false, false) => TRIGO,
        };
        self.redondo(d.alternar, 20, fondo);
        self.icono(if sonando { Icono::Pausa } else { Icono::Reproducir }, d.alternar, 22, BANDA);
        self.zona(d.alternar, Accion::Alternar);
        let nombre = if sonando {
            "Pausar (Espacio)"
        } else if self.app.rep.en_otra_parte() {
            "Reproducir aquí (Espacio)"
        } else {
            "Reproducir (Espacio)"
        };
        self.nombrar(d.alternar, Accion::Alternar, nombre);

        let o = self.app.rep.opciones;
        let encendida = |si: bool| if si { TRIGO } else { normal };
        let nombre = if o.aleatorio { "Volver al orden de la lista" } else { "Reproducir en desorden" };
        self.boton_banda(d.aleatorio, Icono::Aleatorio, encendida(o.aleatorio), Accion::Aleatorio, nombre);
        // El nombre dice lo que hará el clic.
        let (repetir, nombre) = match o.repetir {
            Repetir::No => (Icono::Repetir, "Repetir la lista"),
            Repetir::Lista => (Icono::Repetir, "Repetir esta canción"),
            Repetir::Pista => (Icono::RepetirPista, "Dejar de repetir"),
        };
        self.boton_banda(d.repetir, repetir, encendida(o.repetir != Repetir::No), Accion::Repetir, nombre);
        for (r, si) in [(d.aleatorio, o.aleatorio), (d.repetir, o.repetir != Repetir::No)] {
            if si {
                // El color solo no basta para distinguir lo encendido.
                let punto = self.p(4);
                let x = r.x + (r.an - punto) / 2;
                self.redondo(Rect::nuevo(x, r.abajo() - self.p(4), punto, punto), 2, TRIGO);
            }
        }

        if self.app.en_asistente() {
            return;
        }
        let en_cola = self.app.panel.destino == crate::nucleo::panel::Destino::Cola;
        let (color, nombre) = if en_cola { (TRIGO, "Cerrar la cola") } else { (BANDA_TEXTO, "Lo que viene") };
        self.boton_banda(d.cola, Icono::Cola, color, Accion::VerCola, nombre);
        if vacia {
            return;
        }
        match self.app.guardada {
            Some((_, true)) => {
                let nombre = "Quitar de Canciones que te gustan";
                self.boton_banda(d.guardar, Icono::Disco, TRIGO, Accion::GuardarActual, nombre);
                self.icono(Icono::Hecho, d.guardar, 22, BANDA);
            }
            Some((_, false)) => {
                let nombre = "Guardar en Canciones que te gustan";
                self.boton_banda(d.guardar, Icono::Guardar, BANDA_TEXTO, Accion::GuardarActual, nombre)
            }
            None => {}
        }
        self.boton_banda(d.spotify, Icono::Spotify, BANDA_TEXTO, Accion::EnSpotify, "Abrir en Spotify");
        if d.ancha && self.app.rep.en_marcha() {
            let calidad = match self.app.rep.calidad {
                Calidad::Desconocida => String::new(),
                Calidad::Baja => "Calidad baja".into(),
                Calidad::Normal => "Calidad normal".into(),
                Calidad::Alta => "Calidad alta".into(),
                Calidad::MuyAlta => "Calidad muy alta".into(),
                Calidad::SinPerdida(0) => "Sin pérdida".into(),
                Calidad::SinPerdida(bits) => format!("Sin pérdida, {bits} bits"),
            };
            let r = Rect::nuevo(d.volumen.x, d.contexto.y, d.volumen.an, d.contexto.al);
            self.texto(r, &calidad, Fuente::Menuda, BANDA_SUAVE, Lado::Derecha);
        }
    }

    /// Dieciséis barras, los mismos pasos que distingue Soloist.
    fn volumen(&mut self) {
        let d = self.d;
        let paso = paso_de_volumen(self.app.rep.volumen);
        let icono = if paso == 0 { Icono::Silencio } else { Icono::Altavoz };
        let nombre = if paso == 0 { "Volver a oír" } else { "Silenciar" };
        self.boton_banda(d.altavoz, icono, BANDA_TEXTO, Accion::Silencio, nombre);
        let r = d.volumen;
        let grosor = (r.an * 5 / 8 / PASOS_VOLUMEN).max(1);
        let viva = self.encima(Accion::Volumen) || self.app.arrastre == Some(Arrastre::Volumen);
        for i in 0..PASOS_VOLUMEN {
            let x = r.x + (r.an - grosor) * i / (PASOS_VOLUMEN - 1);
            let alto = self.p(5) + (self.p(23) - self.p(5)) * i / (PASOS_VOLUMEN - 1);
            let y = r.y + (r.al + self.p(23)) / 2 - alto;
            let color = match (i < paso, viva) {
                (true, true) => 0xFFE0A3,
                (true, false) => TRIGO,
                (false, _) => MARCA,
            };
            self.rect(Rect::nuevo(x, y, grosor, alto), color);
        }
        self.zona(r, Accion::Volumen);
        let nombre = format!("Volumen: {} % (Ctrl + arriba o abajo)", self.app.rep.volumen);
        self.nombrar(r, Accion::Volumen, nombre);
    }

    fn dial(&mut self, vacia: bool) {
        let d = self.d;
        let duracion = self.app.a_la_vista().duracion_ms;
        // Sin canción se muestra la escala apagada, como una radio sin sintonizar.
        let dial: Dial = d.escala_dial(if vacia || duracion == 0 { 240_000 } else { duracion });
        let ahora = match self.app.arrastre {
            Some(Arrastre::Dial(ms)) => ms,
            _ => self.app.posicion(self.reloj.mono),
        };
        let r = d.dial;
        let base = r.y + self.p(44);
        let fino = self.p(1).max(1);
        let aguja = dial.x_de(ahora);
        self.rect(Rect::nuevo(r.x, base, r.an, self.p(2)), MARCA);
        if !vacia {
            self.rect(Rect::nuevo(r.x, base, aguja - r.x, self.p(2)), TRIGO);
        }
        for marca in dial.marcas(self.m.escala) {
            let alto = self.p(match marca.raya {
                Raya::Corta => 7,
                Raya::Media => 12,
                Raya::Larga => 19,
            });
            let pasada = !vacia && marca.ms <= ahora;
            let x = (marca.x - fino / 2).min(r.derecha() - fino);
            self.rect(Rect::nuevo(x, base - alto, fino, alto), if pasada { TRIGO } else { MARCA });
            if let Some(minuto) = marca.minuto.filter(|_| !vacia) {
                let caja = Rect::nuevo(marca.x - self.p(24), base - self.p(39), self.p(48), self.p(18));
                let color = if pasada { TRIGO } else { BANDA_SUAVE };
                self.texto(caja, &minuto.to_string(), Fuente::Dial, color, Lado::Centro);
            }
        }
        if vacia || duracion == 0 {
            return;
        }
        let arrastrando = matches!(self.app.arrastre, Some(Arrastre::Dial(_)));
        let viva = arrastrando || self.encima(Accion::Dial);
        let grosor = self.p(2);
        self.rect(Rect::nuevo(aguja - grosor / 2, base - self.p(26), grosor, self.p(28)), AGUJA);
        self.circulo(aguja, base + self.p(1), self.p(if viva { 7 } else { 5 }), AGUJA);

        self.texto(d.transcurrido, &tiempo::duracion(ahora), Fuente::Dial, BANDA_TEXTO, Lado::Izquierda);
        self.texto(d.total, &tiempo::duracion(duracion), Fuente::Dial, BANDA_SUAVE, Lado::Derecha);
        if viva && !self.app.esperando() {
            let ms = if arrastrando { ahora } else { dial.ms_de(self.app.puntero.0) };
            let ancho = self.p(52);
            let x = (dial.x_de(ms) - ancho / 2).clamp(r.x - self.p(20), r.derecha() + self.p(20) - ancho);
            let globo = Rect::nuevo(x, r.y + self.p(1), ancho, self.p(20));
            self.redondo(globo, 6, BANDA_TEXTO);
            self.texto(globo, &tiempo::duracion(ms), Fuente::Dial, BANDA, Lado::Centro);
        }
        // La aguja de otro dispositivo se mira y no se toca.
        if !self.app.rep.en_otra_parte() {
            self.zona(r.margen(-self.p(6), 0), Accion::Dial);
        }
    }
}
