//! Convierte el estado de la app en una escena para dibujar.

mod asistente;
mod banda;
mod biblioteca;
mod cuadro;
mod panel;
#[cfg(test)]
mod pruebas;

use super::app::{Accion, App, Cual};
use super::distribucion::{Distribucion, Medidas};
use super::escena::{Fuente, Lado, Medidor, Trazada};
use super::geometria::{Color, Rect, mezclar};
use super::iconos::Icono;
use super::reproduccion::Reloj;
use super::tema::Tema;

/// Lugar que responde al ratón.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zona {
    pub r: Rect,
    pub accion: Accion,
}

/// Dónde va el campo de texto. Lo coloca la plataforma: en Windows es un control del sistema.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Campo {
    pub r: Rect,
    pub cual: Cual,
    pub sugerencia: &'static str,
    /// Oculta lo escrito, como una contraseña.
    pub secreto: bool,
}

pub struct Escena {
    pub d: Distribucion,
    pub trazadas: Vec<Trazada>,
    pub zonas: Vec<Zona>,
    pub campo: Option<Campo>,
    /// Lugar del nombre del botón que está bajo el puntero.
    pub rotulo: Option<Rect>,
}

impl Escena {
    /// Qué hay en este punto. Gana lo último que se dibujó.
    pub fn en(&self, x: i32, y: i32) -> Option<Accion> {
        self.zonas.iter().rev().find(|z| z.r.contiene(x, y)).map(|z| z.accion)
    }
}

/// Eje del panel: ahí empiezan títulos, números y carátulas.
const EJE: i32 = 28;

struct Obra<'a> {
    app: &'a App,
    d: Distribucion,
    m: Medidas,
    t: &'a Tema,
    medidor: &'a dyn Medidor,
    reloj: Reloj,
    /// Botón bajo el puntero y su nombre, para dibujarlo encima de todo lo demás.
    rotulo: Option<(Rect, String)>,
    e: Escena,
}

pub fn componer(app: &App, t: &Tema, medidor: &dyn Medidor, reloj: Reloj) -> Option<Escena> {
    let d = app.distribucion()?;
    let e = Escena {
        d,
        trazadas: Vec::with_capacity(256),
        zonas: Vec::with_capacity(64),
        campo: None,
        rotulo: None,
    };
    let mut o = Obra { app, d, m: d.m, t, medidor, reloj, rotulo: None, e };
    if app.en_asistente() {
        o.asistente();
    } else {
        o.panel();
        o.biblioteca();
    }
    o.recorte(Rect::nuevo(0, 0, d.m.an, d.m.al));
    o.banda();
    o.globo_del_avance();
    o.dibujar_rotulo();
    o.cuadro();
    o.anuncio();
    Some(o.e)
}

#[derive(Clone, Copy, PartialEq)]
enum Boton {
    Principal,
    Normal,
    /// No hace nada mientras falte algo.
    Apagado,
}

impl Obra<'_> {
    fn p(&self, puntos: i32) -> i32 {
        self.m.p(puntos)
    }

    fn rect(&mut self, r: Rect, c: Color) {
        self.e.trazadas.push(Trazada::Rect(r, c));
    }

    fn redondo(&mut self, r: Rect, radio: i32, c: Color) {
        let radio = self.p(radio);
        self.e.trazadas.push(Trazada::Redondo(r, radio, c));
    }

    fn circulo(&mut self, r: Rect, c: Color) {
        self.e.trazadas.push(Trazada::Redondo(r, r.an / 2, c));
    }

    fn icono(&mut self, icono: Icono, caja: Rect, lado: i32, c: Color) {
        let lado = self.p(lado);
        self.e.trazadas.push(Trazada::Figura(icono, caja.centrado(lado, lado), c));
    }

    fn texto(&mut self, r: Rect, texto: &str, fuente: Fuente, color: Color, lado: Lado) {
        if !texto.is_empty() && !r.vacio() {
            self.e.trazadas.push(Trazada::Texto { r, texto: texto.into(), fuente, color, lado });
        }
    }

    /// Fondo de un campo de texto. El borde toma el acento mientras se escribe en él.
    fn caja_de_texto(&mut self, r: Rect, activo: bool) {
        let borde = if activo { self.p(2) } else { self.p(1) }.max(1);
        let reposo = mezclar(self.t.linea, self.t.suave, 90);
        self.redondo(r, 6, if activo { self.t.acento } else { reposo });
        self.redondo(r.margen(borde, borde), 5, self.t.campo);
    }

    fn recorte(&mut self, r: Rect) {
        self.e.trazadas.push(Trazada::Recorte(r));
    }

    fn zona(&mut self, r: Rect, accion: Accion) {
        self.e.zonas.push(Zona { r, accion });
    }

    /// Zona que no se sale de su columna al desplazarse.
    fn zona_en(&mut self, limite: Rect, r: Rect, accion: Accion) {
        let r = r.cruce(&limite);
        if !r.vacio() {
            self.zona(r, accion);
        }
    }

    fn encima(&self, accion: Accion) -> bool {
        self.app.arrastre.is_none() && self.app.encima == Some(accion)
    }

    /// Anota cómo se llama un botón que no lleva texto.
    fn nombrar(&mut self, r: Rect, accion: Accion, nombre: impl Into<String>) {
        if self.app.rotulo && self.encima(accion) {
            self.rotulo = Some((r, nombre.into()));
        }
    }

    fn dibujar_rotulo(&mut self) {
        let Some((boton, nombre)) = self.rotulo.take() else { return };
        let (an, al) = (self.ancho(&nombre, Fuente::Menuda) + self.p(20), self.p(26));
        let borde = self.p(6);
        let x = (boton.x + (boton.an - an) / 2).min(self.m.an - an - borde).max(borde);
        // Los de la barra van encima de ella, para no tapar el título ni la carátula.
        let y = if boton.y >= self.d.banda.y {
            self.d.banda.y - al - borde
        } else if boton.abajo() + borde + al <= self.d.banda.y {
            boton.abajo() + borde
        } else {
            boton.y - al - borde
        };
        let r = Rect::nuevo(x, y, an, al);
        self.redondo(r, 6, self.t.texto);
        self.texto(r, &nombre, Fuente::Menuda, self.t.hoja, Lado::Centro);
        self.e.rotulo = Some(r);
    }

    fn ancho(&self, texto: &str, fuente: Fuente) -> i32 {
        self.medidor.ancho(texto, fuente)
    }

    /// Recorta un rectángulo de texto al ancho real de lo escrito, para que solo eso sea pulsable.
    fn ajustado(&self, r: Rect, texto: &str, fuente: Fuente) -> Rect {
        Rect { an: r.an.min(self.ancho(texto, fuente) + self.p(2)), ..r }
    }

    /// Carátula, o una nota sobre un fondo liso mientras llega.
    fn caratula(&mut self, url: &str, r: Rect, radio: i32, fondo: Color, icono: Icono) {
        match self.app.caratulas.ver(url, r.an.max(0) as u32) {
            Some(imagen) => {
                // Las que no son cuadradas se centran enteras: no se recortan.
                let dentro = r.centrado(imagen.ancho as i32, imagen.alto as i32);
                if dentro != r {
                    self.redondo(r, radio, fondo);
                }
                let radio = self.p(radio);
                self.e.trazadas.push(Trazada::Imagen(imagen, dentro.x, dentro.y, radio));
            }
            None => {
                self.redondo(r, radio, fondo);
                let lado = r.an * 5 / 11;
                let color = mezclar(fondo, self.t.suave, 150);
                self.e.trazadas.push(Trazada::Figura(icono, r.centrado(lado, lado), color));
            }
        }
    }

    /// Botón con texto y, si se quiere, un icono. Devuelve dónde termina.
    fn boton(
        &mut self,
        limite: Rect,
        x: i32,
        y: i32,
        icono: Option<Icono>,
        texto: &str,
        estilo: Boton,
        a: Accion,
    ) -> i32 {
        let alto = self.p(36);
        let (antes, despues) =
            if icono.is_some() { (self.p(39), self.p(18)) } else { (self.p(18), self.p(18)) };
        let ancho = self.ancho(texto, Fuente::CuerpoFuerte);
        let r = Rect::nuevo(x, y, ancho + antes + despues, alto);
        let (fondo, color) = match (estilo, self.encima(a)) {
            (Boton::Principal, false) => (self.t.barra, self.t.tinta),
            (Boton::Principal, true) => (self.t.avance, self.t.tinta),
            (Boton::Normal, false) => (self.t.elegida, self.t.texto),
            (Boton::Normal, true) => (mezclar(self.t.elegida, self.t.suave, 50), self.t.texto),
            (Boton::Apagado, _) => (self.t.elegida, mezclar(self.t.elegida, self.t.suave, 130)),
        };
        self.redondo(r, 18, fondo);
        if let Some(icono) = icono {
            self.icono(icono, Rect::nuevo(r.x + self.p(12), r.y, self.p(22), alto), 18, color);
        }
        let dentro = Rect::nuevo(r.x + antes, r.y, ancho + self.p(4), alto);
        self.texto(dentro, texto, Fuente::CuerpoFuerte, color, Lado::Izquierda);
        self.zona_en(limite, r, a);
        r.derecha()
    }

    fn barra(&mut self, b: super::app::entrada::Barra, accion: Accion, arrastrando: bool) {
        let viva = arrastrando || self.encima(accion);
        let mango = b.mango();
        let grosor = self.p(if viva { 8 } else { 4 });
        let r = Rect::nuevo(
            b.pista.derecha() - grosor - self.p(3),
            mango.y + self.p(3),
            grosor,
            mango.al - self.p(6),
        );
        let color = mezclar(self.t.hoja, self.t.suave, if viva { 190 } else { 95 });
        self.redondo(r, 4, color);
        self.zona(b.pista, accion);
    }

    fn anuncio(&mut self) {
        let Some(a) = &self.app.anuncio else { return };
        let texto = a.texto.clone();
        let ancho_maximo = (self.m.an - self.p(32)).min(self.p(620));
        let relleno = self.p(18);
        let lineas =
            super::escena::renglones(self.medidor, &texto, Fuente::Cuerpo, ancho_maximo - 2 * relleno);
        let renglon = self.p(Fuente::Cuerpo.renglon());
        let an =
            lineas.iter().map(|l| self.ancho(l, Fuente::Cuerpo)).max().unwrap_or(0) + 2 * relleno + self.p(2);
        let al = renglon * lineas.len() as i32 + self.p(20);
        let r = Rect::nuevo((self.m.an - an) / 2, self.d.banda.y - al - self.p(14), an, al);
        self.redondo(r, 8, self.t.texto);
        for (i, linea) in lineas.iter().enumerate() {
            let l = Rect::nuevo(r.x, r.y + self.p(10) + renglon * i as i32, r.an, renglon);
            self.texto(l, linea, Fuente::Cuerpo, self.t.hoja, Lado::Centro);
        }
    }
}
