//! El cuadro que pregunta algo encima de la ventana.

use super::*;
use crate::nucleo::app::cuadro::{BotonCuadro, Cuadro};
use crate::nucleo::escena::renglones;

/// Si la ventana lo deja.
const ANCHO: i32 = 400;
const RELLENO: i32 = 20;

impl Obra<'_> {
    pub(super) fn cuadro(&mut self) {
        let Some(cuadro) = &self.app.cuadro else { return };
        let (titulo, explicacion, aceptar) = match cuadro {
            Cuadro::Crear(_) => ("Nueva playlist".to_string(), "", "Crear"),
            Cuadro::Renombrar { .. } => ("Cambiar nombre".to_string(), "", "Guardar"),
            Cuadro::Eliminar { nombre, propia: true, .. } => (
                format!("¿Eliminar «{nombre}»?"),
                "Si te arrepientes, puedes recuperarla durante 90 días en la página de tu cuenta de Spotify.",
                "Eliminar",
            ),
            Cuadro::Eliminar { nombre, .. } => (
                format!("¿Quitar «{nombre}» de tu biblioteca?"),
                "La playlist sigue en Spotify. Solo deja de aparecer en tu biblioteca.",
                "Quitar",
            ),
        };
        let relleno = self.p(RELLENO);
        let an = self.p(ANCHO).min(self.m.an - self.p(32));
        let dentro = an - 2 * relleno;
        let titulo = renglones(self.medidor, &titulo, Fuente::TituloChico, dentro);
        let explicacion = if explicacion.is_empty() {
            Vec::new()
        } else {
            renglones(self.medidor, explicacion, Fuente::Cuerpo, dentro)
        };
        let (renglon_titulo, renglon) =
            (self.p(Fuente::TituloChico.renglon()), self.p(Fuente::Cuerpo.renglon()));
        let medio = if explicacion.is_empty() { self.p(40) } else { renglon * explicacion.len() as i32 };
        let al =
            relleno + renglon_titulo * titulo.len() as i32 + self.p(12) + medio + self.p(20 + 36) + relleno;

        let ventana = Rect::nuevo(0, 0, self.m.an, self.m.al);
        self.e.trazadas.push(Trazada::Velo(ventana, if self.t.oscuro { 150 } else { 100 }));
        self.zona(ventana, Accion::Cuadro(BotonCuadro::Nada));
        let r = Rect::nuevo(0, 0, self.m.an, self.d.banda.y).centrado(an, al);
        let borde = self.p(1).max(1);
        self.redondo(r, 12, self.t.linea);
        self.redondo(
            r.margen(borde, borde),
            11,
            if self.t.oscuro { self.t.hoja_encima } else { self.t.hoja },
        );

        let (x, mut y) = (r.x + relleno, r.y + relleno);
        for linea in &titulo {
            let caja = Rect::nuevo(x, y, dentro, renglon_titulo);
            self.texto(caja, linea, Fuente::TituloChico, self.t.texto, Lado::Izquierda);
            y += renglon_titulo;
        }
        y += self.p(12);
        if explicacion.is_empty() {
            self.campo(Rect::nuevo(x, y, dentro, 0), ventana, Cual::Nombre, "Nombre de la playlist", false);
        }
        for linea in &explicacion {
            self.texto(
                Rect::nuevo(x, y, dentro, renglon),
                linea,
                Fuente::Cuerpo,
                self.t.suave,
                Lado::Izquierda,
            );
            y += renglon;
        }

        let y = r.abajo() - relleno - self.p(36);
        let ancho = |texto| self.ancho(texto, Fuente::CuerpoFuerte) + self.p(36);
        let x = r.derecha() - relleno - ancho(aceptar);
        let antes = x - self.p(8) - ancho("Cancelar");
        self.boton(ventana, antes, y, None, "Cancelar", Boton::Normal, Accion::Cuadro(BotonCuadro::Cancelar));
        let estilo = if self.app.se_puede_aceptar() { Boton::Principal } else { Boton::Apagado };
        self.boton(ventana, x, y, None, aceptar, estilo, Accion::Cuadro(BotonCuadro::Aceptar));
    }
}
