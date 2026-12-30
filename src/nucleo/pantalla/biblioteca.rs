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
                let arriba = Rect::nuevo(0, 0, self.m.an, r.abajo() + self.p(8));
                self.recorte(arriba);
                self.rect(arriba, self.t.hoja);
            }
            self.buscador(r);
        }
    }

    fn buscador(&mut self, r: Rect) {
        let app = self.app;
        // Hay un solo campo de texto. Si hay un cuadro abierto es de él, y aquí queda dibujado lo que decía.
        let detras = app.cuadro.is_some();
        self.caja_de_texto(r, app.campo_enfocado && !detras);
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
        let r = Rect::nuevo(r.x + self.p(38), r.y + (r.al - alto) / 2, r.an - self.p(38) - cierre, alto);
        let sugerencia = "Buscar en Spotify";
        if detras {
            let (texto, color) = match app.texto_de(Cual::Buscador) {
                "" => (sugerencia, self.t.suave),
                escrito => (escrito, self.t.texto),
            };
            self.texto(r, texto, Fuente::Cuerpo, color, Lado::Izquierda);
        } else {
            self.e.campo = Some(Campo { r, cual: Cual::Buscador, sugerencia, secreto: false });
        }
    }

    fn pestanas(&mut self) {
        let fila = self.d.pestanas;
        if self.app.sesion == Sesion::Vencida {
            let r = fila.margen(-self.p(4), 0);
            let encima = self.encima(Accion::VolverAEntrar);
            self.redondo(r, 6, if encima { self.t.avance } else { self.t.barra });
            // Con la letra de algunos escritorios de Linux no cabe entero.
            let entero = "Tu permiso venció. Volver a entrar";
            let cabe = self.ancho(entero, Fuente::CuerpoFuerte) <= r.an;
            let texto = if cabe { entero } else { "Volver a entrar" };
            self.texto(r, texto, Fuente::CuerpoFuerte, self.t.tinta, Lado::Centro);
            self.zona(r, Accion::VolverAEntrar);
            return;
        }
        let mut x = fila.x;
        for s in Seccion::TODAS {
            let actual = s == self.app.biblioteca.seccion;
            let color = if actual || self.encima(Accion::Pestana(s)) { self.t.texto } else { self.t.suave };
            let r = Rect { x, an: self.ancho(s.nombre(), Fuente::Subtitulo) + self.p(1), ..fila };
            self.texto(r, s.nombre(), Fuente::Subtitulo, color, Lado::Izquierda);
            if actual {
                let grosor = self.p(2);
                self.rect(Rect::nuevo(r.x, r.abajo() - grosor, r.an, grosor), self.t.acento);
            }
            // Las zonas se tocan, para que no haya que apuntar justo a las letras.
            self.zona_en(self.d.biblioteca.unwrap_or(r), r.margen(-self.p(10), 0), Accion::Pestana(s));
            x = r.derecha() + self.p(20);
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
        let marco = r.margen(self.p(6), 0);
        let enfocada = self.app.con_teclado
            && self.app.foco == Foco::Biblioteca
            && self.app.biblioteca.elegida == Some(i);
        if enfocada {
            self.redondo(marco, 8, self.t.acento);
            let dentro = if abierta { self.t.elegida } else { self.t.fondo };
            self.redondo(marco.margen(self.p(2), self.p(2)), 6, dentro);
        } else if abierta {
            self.redondo(marco, 8, self.t.elegida);
        } else if self.encima(accion) {
            self.redondo(marco, 8, self.t.fondo_encima);
        }
        let lado = self.p(42);
        let caratula = Rect::nuevo(r.x + self.p(14), r.y + (r.al - lado) / 2, lado, lado);
        let (nombre, detalle, suena) = match &ficha {
            Some(f) => {
                let icono = if f.uri.clase == uri::Clase::Artista { Icono::Persona } else { Icono::Nota };
                self.caratula(&f.imagenes.fila, caratula, 6, self.t.hueco, icono);
                (f.nombre.to_string(), f.detalle.to_string(), self.app.rep.contexto.uri == f.uri.to_string())
            }
            None => {
                self.ficha_me_gusta(caratula, 6);
                let contexto = &self.app.rep.contexto.uri;
                let suena = contexto.contains(":collection") || contexto == uri::ME_GUSTA;
                ("Canciones que te gustan".into(), "Tu colección".into(), suena)
            }
        };
        let suena = suena && !self.app.rep.pista.vacia();
        let x = caratula.derecha() + self.p(11);
        let mut an = r.derecha() - self.p(16) - x;
        if suena {
            let marca = Rect::nuevo(r.derecha() - self.p(34), r.y, self.p(18), r.al);
            self.icono(Icono::Sonando, marca, 16, self.t.acento);
            an -= self.p(24);
        }
        let fuente = if abierta || suena { Fuente::CuerpoFuerte } else { Fuente::Cuerpo };
        // Bajo la pestaña Artistas no hace falta decir que cada uno es un artista.
        if self.app.biblioteca.seccion == Seccion::Artistas {
            self.texto(Rect::nuevo(x, r.y, an, r.al), &nombre, fuente, self.t.texto, Lado::Izquierda);
        } else {
            let arriba = Rect::nuevo(x, r.y + self.p(10), an, self.p(20));
            self.texto(arriba, &nombre, fuente, self.t.texto, Lado::Izquierda);
            let abajo = Rect::nuevo(x, r.y + self.p(29), an, self.p(18));
            // De quién es la lista se dice solo si cabe junto con cuántas canciones tiene.
            let corto = detalle.rsplit_once(", ").filter(|(d, _)| d.starts_with("De ")).map(|(_, n)| n);
            let cabe = self.ancho(&detalle, Fuente::Menuda) <= an;
            let detalle = corto.filter(|_| !cabe).unwrap_or(&detalle);
            self.texto(abajo, detalle, Fuente::Menuda, self.t.suave, Lado::Izquierda);
        }
        self.zona_en(self.d.estante, r, accion);
    }

    /// «Canciones que te gustan» no tiene carátula propia: lleva la misma marca que el botón de
    /// guardar.
    pub(super) fn ficha_me_gusta(&mut self, r: Rect, radio: i32) {
        self.redondo(r, radio, self.t.barra);
        let lado = r.an * 3 / 4;
        self.e.trazadas.push(Trazada::Figura(Icono::Disco, r.centrado(lado, lado), self.t.tinta));
        self.e.trazadas.push(Trazada::Figura(Icono::Hecho, r.centrado(lado, lado), self.t.barra));
    }

    fn pie(&mut self) {
        let r = self.d.pie;
        let boton = Rect::nuevo(r.derecha() - self.p(42), r.y + self.p(2), self.p(36), self.p(36));
        let activo = self.app.panel.destino == Destino::Ajustes || self.encima(Accion::Ajustes);
        self.icono(Icono::Ajustes, boton, 19, if activo { self.t.texto } else { self.t.suave });
        self.zona(boton, Accion::Ajustes);
        self.nombrar(boton, Accion::Ajustes, "Ajustes");

        let zona = Rect::nuevo(r.x + self.p(16), r.y, boton.x - r.x - self.p(20), r.al);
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
