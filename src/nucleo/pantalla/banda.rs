//! La barra de abajo: lo que suena, los controles y el avance, que la va llenando de otro tono.

use super::*;
use crate::nucleo::app::sonido::{PASOS_VOLUMEN, paso_de_volumen};
use crate::nucleo::app::{Arrastre, EstadoMotor, NOMBRE};
use crate::nucleo::panel::Destino;
use crate::nucleo::soloist::Repetir;
use crate::nucleo::tiempo;

impl Obra<'_> {
    pub(super) fn banda(&mut self) {
        let d = self.d;
        self.rect(d.banda, self.t.barra);
        // Tapa lo que pudiera quedar debajo.
        self.e.zonas.retain(|z| !z.r.toca(&d.banda));
        let pista = self.app.a_la_vista().clone();
        let vacia = pista.vacia();
        let (tinta, suave) = (self.t.tinta, self.t.tinta_suave);
        if vacia {
            self.sonus(d.caratula);
            let (titulo, invitacion) = if self.app.en_asistente() {
                (NOMBRE, "Tu música de Spotify, sin el peso")
            } else {
                ("Nada sonando", "Elige algo de tu biblioteca")
            };
            self.texto(d.titulo, titulo, Fuente::Subtitulo, tinta, Lado::Izquierda);
            let linea = self.estado().unwrap_or_else(|| invitacion.into());
            self.texto(d.autores, &linea, Fuente::Menuda, suave, Lado::Izquierda);
        } else {
            self.avance();
            self.caratula(&pista.caratula, d.caratula, 0, self.t.barra_encima, Icono::Nota);
            self.zona(d.caratula, Accion::VerAlbum);
            self.enlace(d.titulo, &pista.nombre, Fuente::Subtitulo, tinta, Accion::VerAlbum);
            if let Some(estado) = self.estado() {
                self.texto(d.autores, &estado, Fuente::Menuda, tinta, Lado::Izquierda);
            } else {
                let autores = pista.autores_en_linea();
                self.enlace(d.autores, &autores, Fuente::Menuda, suave, Accion::VerArtista);
            }
        }
        self.controles(vacia);
        self.volumen();
    }

    /// Qué está pasando con el motor, cuando no es lo normal.
    fn estado(&self) -> Option<String> {
        match &self.app.motor {
            EstadoMotor::Instalando { hecho, total } if *total > 0 => {
                Some(format!("Descargando el motor: {} %", *hecho as u64 * 100 / *total as u64))
            }
            EstadoMotor::Instalando { .. } if self.app.esperando() => Some("Preparando el motor…".into()),
            EstadoMotor::Arrancando if self.app.esperando() => Some("Encendiendo el motor…".into()),
            EstadoMotor::SinConexion => Some("Sin conexión, reintentando…".into()),
            EstadoMotor::Falla(_) => Some("El motor está detenido".into()),
            _ if self.app.esperando() => Some("Cargando…".into()),
            _ if self.app.rep.en_otra_parte() => Some("Suena en otro dispositivo".into()),
            _ => None,
        }
    }

    /// Texto que se puede pulsar. Bajo el puntero se subraya.
    fn enlace(&mut self, r: Rect, texto: &str, fuente: Fuente, color: Color, accion: Accion) {
        let zona = self.ajustado(r, texto, fuente);
        let encima = self.encima(accion) && zona.contiene(self.app.puntero.0, self.app.puntero.1);
        self.texto(r, texto, fuente, color, Lado::Izquierda);
        if encima {
            let grosor = self.p(1).max(1);
            self.rect(Rect::nuevo(zona.x, zona.abajo() - self.p(1), zona.an, grosor), color);
        }
        self.zona(zona, accion);
    }

    /// La S de la app, en el lugar de la carátula cuando no suena nada.
    fn sonus(&mut self, r: Rect) {
        self.rect(r, self.t.avance);
        let lado = r.an * 6 / 11;
        self.e.trazadas.push(Trazada::Figura(Icono::Sonus, r.centrado(lado, lado), self.t.tinta));
    }

    fn boton_banda(&mut self, r: Rect, icono: Icono, color: Color, accion: Accion, nombre: &str) {
        self.nombrar(r, accion, nombre);
        if self.encima(accion) {
            self.circulo(r, self.t.barra_encima);
        }
        let lado = if matches!(icono, Icono::Anterior | Icono::Siguiente) { 23 } else { 21 };
        self.icono(icono, r, lado, color);
        self.zona(r, accion);
    }

    fn controles(&mut self, vacia: bool) {
        let d = self.d;
        let (tinta, suave) = (self.t.tinta, self.t.tinta_suave);
        let apagado = mezclar(self.t.barra, tinta, 115);
        let normal = if vacia { apagado } else { tinta };
        let nombre = "Anterior (Ctrl + izquierda)";
        self.boton_banda(d.anterior, Icono::Anterior, normal, Accion::Anterior, nombre);
        let nombre = "Siguiente (Ctrl + derecha)";
        self.boton_banda(d.siguiente, Icono::Siguiente, normal, Accion::Siguiente, nombre);

        let sonando = self.app.rep.en_marcha() || self.app.esperando();
        let encima = !vacia && self.encima(Accion::Alternar);
        self.circulo(d.alternar, if encima { mezclar(tinta, self.t.barra, 50) } else { normal });
        let icono = if sonando { Icono::Pausa } else { Icono::Reproducir };
        self.icono(icono, d.alternar, if d.alternar.an >= self.p(50) { 25 } else { 22 }, self.t.barra);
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
        let segun = |si: bool| match (vacia, si) {
            (true, _) => apagado,
            (_, true) => tinta,
            _ => suave,
        };
        // El nombre dice lo que hará el clic.
        let nombre = if o.aleatorio { "Volver al orden de la lista" } else { "Reproducir en desorden" };
        self.boton_banda(d.aleatorio, Icono::Aleatorio, segun(o.aleatorio), Accion::Aleatorio, nombre);
        let repite = o.repetir != Repetir::No;
        let (repetir, nombre) = match o.repetir {
            Repetir::No => (Icono::Repetir, "Repetir la lista"),
            Repetir::Lista => (Icono::Repetir, "Repetir esta canción"),
            Repetir::Pista => (Icono::RepetirPista, "Dejar de repetir"),
        };
        self.boton_banda(d.repetir, repetir, segun(repite), Accion::Repetir, nombre);
        let en_cola = self.app.panel.destino == Destino::Cola;
        for (r, si) in [(d.aleatorio, o.aleatorio), (d.repetir, repite), (d.cola, en_cola)] {
            if si {
                // Un punto debajo distingue lo encendido: en blanco y negro el tono no basta.
                let punto = self.p(4);
                let x = r.x + (r.an - punto) / 2;
                self.redondo(Rect::nuevo(x, r.abajo() - self.p(4), punto, punto), 2, segun(true));
            }
        }

        if self.app.en_asistente() {
            return;
        }
        let nombre = if en_cola { "Cerrar la cola" } else { "Lo que viene" };
        self.boton_banda(d.cola, Icono::Cola, tinta, Accion::VerCola, nombre);
        if vacia {
            return;
        }
        match self.app.guardada {
            Some((_, true)) => {
                let nombre = "Quitar de Canciones que te gustan";
                self.boton_banda(d.guardar, Icono::Disco, tinta, Accion::GuardarActual, nombre);
                self.icono(Icono::Hecho, d.guardar, 21, self.t.barra);
            }
            Some((_, false)) => {
                let nombre = "Guardar en Canciones que te gustan";
                self.boton_banda(d.guardar, Icono::Guardar, tinta, Accion::GuardarActual, nombre)
            }
            None => {}
        }
        self.boton_banda(d.spotify, Icono::Spotify, tinta, Accion::EnSpotify, "Abrir en Spotify");
    }

    fn volumen(&mut self) {
        let d = self.d;
        let paso = paso_de_volumen(self.app.rep.volumen);
        let icono = if paso == 0 { Icono::Silencio } else { Icono::Altavoz };
        let nombre = if paso == 0 { "Volver a oír" } else { "Silenciar" };
        self.boton_banda(d.altavoz, icono, self.t.tinta, Accion::Silencio, nombre);
        let r = d.volumen;
        let alto = self.p(4);
        let riel = Rect::nuevo(r.x, r.y + (r.al - alto) / 2, r.an, alto);
        self.redondo(riel, 2, mezclar(self.t.barra, self.t.tinta_suave, 115));
        let hasta = r.an * paso / PASOS_VOLUMEN;
        self.redondo(Rect { an: hasta, ..riel }, 2, self.t.tinta);
        let viva = self.encima(Accion::Volumen) || self.app.arrastre == Some(Arrastre::Volumen);
        let perilla = self.p(if viva { 17 } else { 14 });
        let x = (r.x + hasta - perilla / 2).clamp(r.x, r.derecha() - perilla);
        self.circulo(Rect::nuevo(x, r.y + (r.al - perilla) / 2, perilla, perilla), self.t.tinta);
        self.zona(r, Accion::Volumen);
        let nombre = format!("Volumen: {} % (Ctrl + arriba o abajo)", self.app.rep.volumen);
        self.nombrar(r, Accion::Volumen, nombre);
    }

    /// Pinta lo que ya sonó. La barra entera se puede pulsar para ir a otro punto.
    fn avance(&mut self) {
        let d = self.d;
        let duracion = self.app.a_la_vista().duracion_ms;
        if duracion == 0 {
            return;
        }
        let escala = d.escala_avance(duracion);
        let arrastre = match self.app.arrastre {
            Some(Arrastre::Avance(ms)) => Some(ms),
            _ => None,
        };
        let ahora = arrastre.unwrap_or_else(|| self.app.posicion(self.reloj.mono));
        let (r, x) = (d.avance, escala.x_de(ahora));
        self.rect(Rect { an: x - r.x, ..r }, self.t.avance);

        let viva = (arrastre.is_some() || self.encima(Accion::Avance)) && !self.app.esperando();
        if viva {
            // Adónde iría la canción, con el tiempo al lado.
            let ms = arrastre.unwrap_or_else(|| escala.ms_de(self.app.puntero.0));
            let fino = self.p(1).max(1);
            let guia = Rect::nuevo(escala.x_de(ms).min(r.derecha() - fino), r.y, fino, r.al);
            self.rect(guia, mezclar(self.t.barra, self.t.tinta, 130));
        }
        // Con dos renglones la carátula taparía la marca arriba, así que va abajo.
        let dos_renglones = d.avance.x < d.caratula.derecha();
        let alto = self.p(13);
        let y = if dos_renglones { r.abajo() - alto } else { r.y };
        self.rect(Rect::nuevo(x - self.p(2), y, self.p(4), alto).cruce(&r), self.t.tinta);

        let va = tiempo::duracion(ahora);
        self.texto(d.transcurrido, &va, Fuente::CuerpoFuerte, self.t.tinta, Lado::Derecha);
        let lado = if dos_renglones { Lado::Derecha } else { Lado::Izquierda };
        self.texto(d.total, &tiempo::duracion(duracion), Fuente::Cuerpo, self.t.tinta_suave, lado);
        // Lo que suena en otro dispositivo se mira y no se toca.
        if !self.app.rep.en_otra_parte() {
            self.zona(r, Accion::Avance);
        }
    }

    /// El tiempo que corresponde al puntero, flotando justo encima de la barra.
    pub(super) fn globo_del_avance(&mut self) {
        let arrastre = match self.app.arrastre {
            Some(Arrastre::Avance(ms)) => Some(ms),
            _ => None,
        };
        let duracion = self.app.a_la_vista().duracion_ms;
        let viva = arrastre.is_some() || self.encima(Accion::Avance);
        if !viva || duracion == 0 || self.app.esperando() {
            return;
        }
        let escala = self.d.escala_avance(duracion);
        let ms = arrastre.unwrap_or_else(|| escala.ms_de(self.app.puntero.0));
        let (an, al) = (self.p(56), self.p(26));
        let x = (escala.x_de(ms) - an / 2).clamp(self.p(4), self.m.an - an - self.p(4));
        let globo = Rect::nuevo(x, self.d.banda.y - al - self.p(6), an, al);
        self.redondo(globo, 6, self.t.texto);
        self.texto(globo, &tiempo::duracion(ms), Fuente::CuerpoFuerte, self.t.hoja, Lado::Centro);
    }
}
