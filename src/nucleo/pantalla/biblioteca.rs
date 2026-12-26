//! La columna de la biblioteca.

use super::*;
use crate::nucleo::app::navegar::ALTO_FILA_BIBLIOTECA;
use crate::nucleo::app::{Arrastre, Foco, Sesion};
use crate::nucleo::biblioteca::Seccion;
use crate::nucleo::panel::Destino;
use crate::nucleo::{tiempo, uri};

impl Obra<'_> {
    pub(super) fn biblioteca(&mut self) {
        let d = self.d;
        if let Some(r) = d.biblioteca {
            self.recorte(r);
            self.rect(r, self.t.fondo);
            self.pestanas();
            self.recorte(d.estante);
            self.estante();
            self.recorte(r);
            self.pie();
        }
        if let Some(r) = d.buscador {
            // En una sola columna el buscador flota sobre el panel, con su propio fondo.
            if d.biblioteca.is_none() {
                let arriba =
                    Rect::nuevo(0, d.banda.abajo(), self.m.an, r.abajo() + self.p(8) - d.banda.abajo());
                self.recorte(arriba);
                self.rect(arriba, self.t.hoja);
            }
            self.buscador(r);
        }
    }

    fn buscador(&mut self, r: Rect) {
        self.caja_de_texto(r);
        self.icono(Icono::Lupa, Rect::nuevo(r.x + self.p(4), r.y, self.p(32), r.al), 18, self.t.suave);
        let buscando = self.app.panel.destino == Destino::Busqueda;
        let cierre = if buscando { self.p(34) } else { self.p(8) };
        if buscando {
            let x = Rect::nuevo(r.derecha() - cierre, r.y, cierre, r.al);
            let color = if self.encima(Accion::LimpiarBusqueda) { self.t.texto } else { self.t.suave };
            self.icono(Icono::Cerrar, x, 16, color);
            self.zona(x, Accion::LimpiarBusqueda);
            self.nombrar(x, Accion::LimpiarBusqueda, "Borrar la búsqueda (Esc)");
        }
        let alto = self.p(20);
        self.e.campo = Some(Campo {
            r: Rect::nuevo(r.x + self.p(38), r.y + (r.al - alto) / 2, r.an - self.p(38) - cierre, alto),
            cual: Cual::Buscador,
            sugerencia: "Buscar en Spotify",
            secreto: false,
        });
    }

    fn pestanas(&mut self) {
        let d = self.d;
        if self.app.sesion == Sesion::Vencida {
            let r = Rect::nuevo(
                d.pestanas[0].x,
                d.pestanas[0].y,
                d.pestanas[2].derecha() - d.pestanas[0].x,
                self.p(34),
            );
            let r = r.margen(self.p(4), 0);
            let fondo = if self.encima(Accion::VolverAEntrar) { self.t.acento_encima } else { self.t.acento };
            self.redondo(r, 8, fondo);
            self.texto(
                r,
                "Tu permiso venció. Volver a entrar",
                Fuente::CuerpoFuerte,
                self.t.sobre_acento,
                Lado::Centro,
            );
            self.zona(r, Accion::VolverAEntrar);
            return;
        }
        for (s, r) in Seccion::TODAS.into_iter().zip(d.pestanas) {
            let actual = s == self.app.biblioteca.seccion;
            let color = if actual || self.encima(Accion::Pestana(s)) { self.t.texto } else { self.t.suave };
            self.texto(r, s.nombre(), Fuente::Subtitulo, color, Lado::Centro);
            if actual {
                let an = self.ancho(s.nombre(), Fuente::Subtitulo);
                let marca = Rect::nuevo(r.x + (r.an - an) / 2, r.abajo() - self.p(5), an, self.p(2));
                self.rect(marca, self.t.acento);
            }
            self.zona(r, Accion::Pestana(s));
        }
    }

    fn estante(&mut self) {
        let r = self.d.estante;
        let b = &self.app.biblioteca;
        let alto = self.p(ALTO_FILA_BIBLIOTECA);
        let desplazamiento = b.desplazamiento[b.seccion as usize];
        let primera = (desplazamiento / alto).max(0) as usize;
        let ultima = (((desplazamiento + r.al) / alto) as usize + 1).min(b.filas());
        for i in primera..ultima {
            let fila = Rect::nuevo(r.x, r.y + i as i32 * alto - desplazamiento, r.an, alto);
            self.fila_biblioteca(i, fila);
        }
        let estante = self.app.biblioteca.actual();
        if estante.fichas.is_empty() {
            let y = r.y + self.app.biblioteca.filas() as i32 * alto + self.p(16);
            let aviso =
                match (estante.cargando(), estante.fallo, self.app.sesion, self.app.biblioteca.seccion) {
                    (true, ..) => "Cargando…",
                    (_, true, ..) => "No se pudo cargar. Pulsa F5 para reintentar.",
                    (_, _, Sesion::Lista, Seccion::Listas) => "Todavía no tienes playlists.",
                    (_, _, Sesion::Lista, Seccion::Albumes) => "Todavía no guardas álbumes.",
                    (_, _, Sesion::Lista, Seccion::Artistas) => "Todavía no sigues artistas.",
                    _ => "Conecta tu biblioteca desde Ajustes.",
                };
            self.parrafo(
                aviso,
                Rect::nuevo(r.x + self.p(20), y, r.an - self.p(40), 0),
                Fuente::Cuerpo,
                self.t.suave,
            );
        }
        if let Some(barra) = self.app.barra_biblioteca(&self.d) {
            let arrastrando = matches!(self.app.arrastre, Some(Arrastre::BarraBiblioteca(_)));
            self.barra(barra, Accion::BarraBiblioteca, arrastrando);
        }
    }

    fn fila_biblioteca(&mut self, i: usize, r: Rect) {
        let accion = Accion::FilaBiblioteca(i);
        let ficha = self.app.biblioteca.ficha(i).cloned();
        let abierta = match &ficha {
            Some(f) => self.app.panel.destino == Destino::Ficha(f.uri),
            None => self.app.panel.destino == Destino::MeGusta,
        };
        let marco = r.margen(self.p(6), self.p(2));
        let enfocada = self.app.con_teclado
            && self.app.foco == Foco::Biblioteca
            && self.app.biblioteca.elegida == Some(i);
        if enfocada {
            self.redondo(marco, 8, self.t.acento);
            self.redondo(
                marco.margen(self.p(2), self.p(2)),
                6,
                if abierta { self.t.elegida } else { self.t.fondo },
            );
        } else if abierta {
            self.redondo(marco, 8, self.t.elegida);
        } else if self.encima(accion) {
            self.redondo(marco, 8, self.t.fondo_encima);
        }
        let caratula = Rect::nuevo(r.x + self.p(MARGEN), r.y + self.p(8), self.p(40), self.p(40));
        let (nombre, detalle, suena) = match &ficha {
            Some(f) => {
                let icono = if f.uri.clase == uri::Clase::Artista { Icono::Persona } else { Icono::Nota };
                self.caratula(&f.imagenes.fila, caratula, 4, self.t.hueco, icono);
                (f.nombre.to_string(), f.detalle.to_string(), self.app.rep.contexto.uri == f.uri.to_string())
            }
            None => {
                self.ficha_me_gusta(caratula, 4);
                let contexto = &self.app.rep.contexto.uri;
                let suena = contexto.contains(":collection") || contexto == uri::ME_GUSTA;
                ("Canciones que te gustan".into(), "Tu colección".into(), suena)
            }
        };
        let x = r.x + self.p(EJE);
        let an = r.an - self.p(EJE + 16);
        let color = if suena && !self.app.rep.pista.vacia() { self.t.acento } else { self.t.texto };
        // Bajo la pestaña Artistas no hace falta decir que cada uno es un artista.
        let solo = self.app.biblioteca.seccion == Seccion::Artistas;
        let detalle = if solo { String::new() } else { detalle };
        self.texto(
            Rect::nuevo(x, r.y + self.p(if solo { 17 } else { 8 }), an, self.p(21)),
            &nombre,
            Fuente::Cuerpo,
            color,
            Lado::Izquierda,
        );
        self.texto(
            Rect::nuevo(x, r.y + self.p(29), an, self.p(18)),
            &detalle,
            Fuente::Menuda,
            self.t.suave,
            Lado::Izquierda,
        );
        self.zona_en(self.d.estante, r, accion);
    }

    /// «Canciones que te gustan» no tiene carátula propia: lleva la misma marca que el botón de
    /// guardar.
    pub(super) fn ficha_me_gusta(&mut self, r: Rect, radio: i32) {
        self.redondo(r, radio, tema::BANDA);
        let lado = r.an * 3 / 4;
        self.e.trazadas.push(Trazada::Figura(Icono::Disco, r.centrado(lado, lado), tema::TRIGO));
        self.e.trazadas.push(Trazada::Figura(Icono::Hecho, r.centrado(lado, lado), tema::BANDA));
    }

    fn pie(&mut self) {
        let r = self.d.pie;
        self.rect(Rect::nuevo(r.x + self.p(14), r.y, r.an - self.p(28), self.p(1).max(1)), self.t.linea);
        let boton = Rect::nuevo(r.derecha() - self.p(44), r.y + self.p(3), self.p(36), self.p(36));
        let activo = self.app.panel.destino == Destino::Ajustes || self.encima(Accion::Ajustes);
        self.icono(Icono::Ajustes, boton, 20, if activo { self.t.texto } else { self.t.suave });
        self.zona(boton, Accion::Ajustes);
        self.nombrar(boton, Accion::Ajustes, "Ajustes");

        let zona =
            Rect::nuevo(r.x + self.p(14), r.y + self.p(1), boton.x - r.x - self.p(18), r.al - self.p(1));
        let ahora = self.app.ajustes.consumo.ahora;
        let texto = if ahora.app == 0 {
            "Midiendo memoria…".to_string()
        } else if ahora.motor == 0 {
            format!("{} en memoria", tiempo::megas(ahora.app))
        } else {
            let (total, app) = (tiempo::megas(ahora.total()), tiempo::megas(ahora.app));
            let completo = format!("{total} en memoria, {app} la app");
            if self.ancho(&completo, Fuente::Menuda) <= zona.an {
                completo
            } else {
                format!("{total}, {app} la app")
            }
        };
        let encima = self.encima(Accion::Consumo) || self.app.panel.destino == Destino::Consumo;
        let color = if encima { self.t.texto } else { self.t.suave };
        self.texto(zona, &texto, Fuente::Menuda, color, Lado::Izquierda);
        self.zona(zona, Accion::Consumo);
        self.nombrar(zona, Accion::Consumo, "Ver si cumple la meta de memoria");
    }

    /// Texto en varios renglones. Devuelve dónde termina.
    pub(super) fn parrafo(&mut self, texto: &str, r: Rect, fuente: Fuente, color: Color) -> i32 {
        let renglon = self.p(fuente.renglon());
        let mut y = r.y;
        for linea in crate::nucleo::escena::renglones(self.medidor, texto, fuente, r.an) {
            self.texto(Rect::nuevo(r.x, y, r.an, renglon), &linea, fuente, color, Lado::Izquierda);
            y += renglon;
        }
        y
    }
}
