//! El panel principal: listas de canciones, resultados, consumo y ajustes.

use super::*;
use crate::nucleo::api::Grupo;
use crate::nucleo::app::{Arrastre, EstadoMotor, Foco, Sesion};
use crate::nucleo::consumo::Situacion;
use crate::nucleo::modelo::{Ficha, Pista};
use crate::nucleo::panel::{Ajuste, Destino, Fila, Panel};
use crate::nucleo::{tiempo, uri};

/// Desde este ancho las canciones muestran también el álbum.
const CON_ALBUM: i32 = 600;

impl Obra<'_> {
    pub(super) fn panel(&mut self) {
        let Some(r) = self.d.panel else { return };
        self.recorte(r);
        self.rect(r, self.t.hoja);
        let panel = &self.app.panel;
        let desplazamiento = panel.desplazamiento;
        let primera = panel.en(desplazamiento, &self.m);
        let mut y = r.y + panel.arriba(primera, &self.m) - desplazamiento;
        for i in primera..panel.cuenta() {
            if y >= r.abajo() {
                break;
            }
            let Some(fila) = self.app.panel.fila(i) else { break };
            let alto = self.p(Panel::alto(fila));
            self.fila(i, fila, Rect::nuevo(r.x, y, r.an, alto), r);
            y += alto;
        }
        if let Some(barra) = self.app.barra_panel(&self.d) {
            let arrastrando = matches!(self.app.arrastre, Some(Arrastre::BarraPanel(_)));
            self.barra(barra, Accion::BarraPanel, arrastrando);
        }
    }

    fn fila(&mut self, i: usize, fila: Fila, r: Rect, limite: Rect) {
        match fila {
            Fila::Cabecera => self.cabecera(r, limite),
            Fila::Rotulo => {
                self.volver(Rect::nuevo(r.x, r.y + self.p(14), r.an, self.p(36)), limite);
                let titulo = self.app.panel.encabezado.titulo.clone();
                let caja = self.linea(r, 16, 32);
                self.texto(caja, &titulo, Fuente::Titulo, self.t.texto, Lado::Izquierda);
            }
            Fila::Propias => self.titulo_de_grupo("En tu biblioteca", r),
            Fila::Grupo(g) => self.titulo_de_grupo(g.nombre(), r),
            Fila::VerMas(g) => {
                self.fondo_de_fila(i, r, limite);
                let texto = match g {
                    Grupo::Pistas => "Ver más canciones",
                    Grupo::Artistas => "Ver más artistas",
                    Grupo::Albumes => "Ver más álbumes",
                    Grupo::Listas => "Ver más playlists",
                };
                self.texto(self.linea(r, 0, 40), texto, Fuente::Subtitulo, self.t.acento, Lado::Izquierda);
            }
            Fila::Cargando => {
                self.texto(self.linea(r, 14, 22), "Cargando…", Fuente::Cuerpo, self.t.suave, Lado::Izquierda)
            }
            Fila::Vacio => {
                let texto = match self.app.panel.destino {
                    Destino::Busqueda => "Nada calza con esa búsqueda. Prueba con menos palabras.",
                    Destino::Cola => "No hay nada más en la cola.",
                    Destino::MeGusta => "Aquí aparecerán las canciones que guardes con el botón «+».",
                    _ => "Esta lista está vacía.",
                };
                self.parrafo(texto, self.linea(r, 14, 0), Fuente::Cuerpo, self.t.suave);
            }
            Fila::Falla => self.falla(r, limite),
            Fila::Medidor(s) => self.medidor_de(s, r),
            Fila::Ahora => self.ahora(r),
            Fila::Ajuste(a) => self.ajuste(i, a, r, limite),
            _ => {
                if let Some(pista) = self.app.panel.pista(fila).cloned() {
                    self.pista(i, fila, &pista, r, limite);
                } else if let Some(ficha) = self.app.panel.ficha(fila).cloned() {
                    self.ficha(i, &ficha, r, limite);
                } else {
                    self.pista_por_llegar(fila, r);
                }
            }
        }
    }

    /// Renglón alineado al eje del texto, a `y` puntos del borde superior de la fila.
    fn linea(&self, r: Rect, y: i32, alto: i32) -> Rect {
        let x = r.x + self.p(EJE);
        Rect::nuevo(x, r.y + self.p(y), r.derecha() - self.p(28) - x, self.p(alto))
    }

    fn volver(&mut self, r: Rect, limite: Rect) {
        if self.app.puede_volver() {
            let caja = Rect::nuevo(r.x + self.p(MARGEN + 2), r.y, self.p(36), self.p(36));
            if self.encima(Accion::Atras) {
                self.redondo(caja, 18, self.t.hoja_encima);
            }
            self.icono(Icono::Atras, caja, 22, self.t.texto);
            self.zona_en(limite, caja, Accion::Atras);
            self.nombrar(caja, Accion::Atras, "Volver (Esc)");
        }
    }

    fn cabecera(&mut self, r: Rect, limite: Rect) {
        self.volver(Rect::nuevo(r.x, r.y + self.p(20), r.an, self.p(36)), limite);
        let e = self.app.panel.encabezado.clone();
        let destino = self.app.panel.destino;
        // En la vista angosta la carátula cede lugar al nombre.
        let lado = if r.an >= self.p(520) { 104 } else { 64 };
        let caratula = Rect::nuevo(r.x + self.p(EJE), r.y + self.p(20), self.p(lado), self.p(lado));
        if destino == Destino::MeGusta {
            self.ficha_me_gusta(caratula, 8);
        } else {
            let artista = matches!(destino, Destino::Ficha(u) if u.clase == uri::Clase::Artista);
            let icono = if artista { Icono::Persona } else { Icono::Nota };
            self.caratula(&e.imagen, caratula, 8, self.t.hueco, icono);
        }
        let x = caratula.derecha() + self.p(if lado > 64 { 20 } else { 14 });
        let an = r.derecha() - self.p(if lado > 64 { 28 } else { 16 }) - x;
        let titulo = if e.titulo.is_empty() { "Cargando…" } else { &e.titulo };
        self.texto(
            Rect::nuevo(x, r.y + self.p(18), an, self.p(32)),
            titulo,
            Fuente::Titulo,
            self.t.texto,
            Lado::Izquierda,
        );
        let detalle = Rect::nuevo(x, r.y + self.p(50), an, self.p(21));
        self.texto(detalle, &e.detalle, Fuente::Cuerpo, self.t.suave, Lado::Izquierda);

        let y = r.y + self.p(86);
        let hueco = self.p(8);
        let ancho_total = |o: &Self, textos: &[&str]| {
            textos.iter().map(|t| o.ancho(t, Fuente::Subtitulo) + o.p(52)).sum::<i32>() + hueco * 2
        };
        let fin = self.boton(
            limite,
            x,
            y,
            Some(Icono::Reproducir),
            "Reproducir",
            Boton::Principal,
            Accion::ReproducirTodo,
        );
        let es_lista = !matches!(destino, Destino::Ficha(u) if u.clase == uri::Clase::Artista);
        let mut sigue = fin + hueco;
        if es_lista {
            // Tiene que quedar espacio para el botón que sigue, aunque sea sin su nombre.
            if ancho_total(self, &["Reproducir", "Aleatorio"]) + self.p(36) <= an {
                sigue = self.boton(
                    limite,
                    sigue,
                    y,
                    Some(Icono::Aleatorio),
                    "Aleatorio",
                    Boton::Normal,
                    Accion::TodoAleatorio,
                );
            } else {
                let nombre = "Reproducir en desorden";
                sigue = self.boton_redondo(limite, sigue, y, Icono::Aleatorio, Accion::TodoAleatorio, nombre);
            }
            sigue += hueco;
        }
        if sigue - x + self.ancho("Abrir en Spotify", Fuente::Subtitulo) + self.p(52) <= an {
            self.boton(
                limite,
                sigue,
                y,
                Some(Icono::Spotify),
                "Abrir en Spotify",
                Boton::Normal,
                Accion::PanelEnSpotify,
            );
        } else {
            self.boton_redondo(limite, sigue, y, Icono::Spotify, Accion::PanelEnSpotify, "Abrir en Spotify");
        }
    }

    fn boton_redondo(
        &mut self,
        limite: Rect,
        x: i32,
        y: i32,
        icono: Icono,
        accion: Accion,
        nombre: &str,
    ) -> i32 {
        let r = Rect::nuevo(x, y, self.p(36), self.p(36));
        self.nombrar(r, accion, nombre);
        let base = mezclar(self.t.hoja, self.t.elegida, 120);
        self.redondo(r, 8, if self.encima(accion) { self.t.elegida } else { base });
        self.icono(icono, r, 20, self.t.texto);
        self.zona_en(limite, r, accion);
        r.derecha()
    }

    fn titulo_de_grupo(&mut self, texto: &str, r: Rect) {
        self.texto(self.linea(r, 18, 24), texto, Fuente::Subtitulo, self.t.suave, Lado::Izquierda);
    }

    /// Pinta la fila según esté elegida, bajo el puntero o enfocada, y la vuelve pulsable.
    fn fondo_de_fila(&mut self, i: usize, r: Rect, limite: Rect) {
        let accion = Accion::Fila(i);
        let marco = r.margen(self.p(8), self.p(1));
        let elegida = self.app.panel.elegida == Some(i);
        let encima = self.encima(accion) || self.encima(Accion::ReproducirFila(i));
        if elegida && self.app.con_teclado && self.app.foco == Foco::Panel {
            self.redondo(marco, 8, self.t.acento);
            self.redondo(marco.margen(self.p(2), self.p(2)), 6, self.t.elegida);
        } else if elegida {
            self.redondo(marco, 8, self.t.elegida);
        } else if encima {
            self.redondo(marco, 8, self.t.hoja_encima);
        }
        self.zona_en(limite, r, accion);
    }

    fn margen_de_fila(&self, r: Rect) -> Rect {
        Rect::nuevo(r.x + self.p(MARGEN), r.y, self.p(40), r.al)
    }

    fn pista(&mut self, i: usize, fila: Fila, p: &Pista, r: Rect, limite: Rect) {
        self.fondo_de_fila(i, r, limite);
        let suena = self.app.es_la_que_suena(fila);
        let encima = self.encima(Accion::Fila(i)) || self.encima(Accion::ReproducirFila(i));
        let (fuerte, suave) = if p.disponible {
            (if suena { self.t.acento } else { self.t.texto }, self.t.suave)
        } else {
            let apagado = mezclar(self.t.hoja, self.t.suave, 165);
            (apagado, apagado)
        };

        let margen = self.margen_de_fila(r);
        if encima && p.disponible {
            let color = if self.encima(Accion::ReproducirFila(i)) { self.t.acento } else { self.t.texto };
            self.icono(Icono::Reproducir, margen, 20, color);
            self.zona_en(limite, margen, Accion::ReproducirFila(i));
        } else if suena {
            // Una aguja en miniatura, la misma señal que en el dial.
            let alto = self.p(22);
            let x = margen.x + (margen.an - self.p(3)) / 2;
            self.rect(Rect::nuevo(x, margen.y + (margen.al - alto) / 2, self.p(3), alto), self.t.acento);
        } else if let Fila::Pista(n) = fila {
            let numero = tiempo::miles(n as u32 + 1);
            self.texto(margen, &numero, Fuente::Dial, suave, Lado::Centro);
        } else {
            self.icono(Icono::Nota, margen, 18, mezclar(self.t.hoja, self.t.suave, 150));
        }

        let x = r.x + self.p(EJE);
        let duracion = Rect::nuevo(r.derecha() - self.p(28 + 56), r.y, self.p(56), r.al);
        if p.duracion_ms > 0 {
            self.texto(duracion, &tiempo::duracion(p.duracion_ms), Fuente::Dial, suave, Lado::Derecha);
        }
        let libre = duracion.x - self.p(16) - x;
        let con_album = !p.album.is_empty() && r.an >= self.p(CON_ALBUM);
        let an = if con_album { libre * 56 / 100 } else { libre };
        self.texto(
            Rect::nuevo(x, r.y + self.p(5), an, self.p(21)),
            &p.titulo,
            Fuente::Cuerpo,
            fuerte,
            Lado::Izquierda,
        );
        let mut autores = Rect::nuevo(x, r.y + self.p(26), an, self.p(18));
        if p.explicita {
            let caja = Rect::nuevo(x, autores.y + self.p(2), self.p(14), self.p(14));
            self.redondo(caja, 3, suave);
            self.texto(caja, "E", Fuente::Menuda, self.t.hoja, Lado::Centro);
            autores.x += self.p(20);
            autores.an -= self.p(20);
        }
        self.texto(autores, &p.artistas, Fuente::Menuda, suave, Lado::Izquierda);
        if con_album {
            let album = Rect::nuevo(x + an + self.p(20), r.y, libre - an - self.p(20), r.al);
            self.texto(album, &p.album, Fuente::Menuda, suave, Lado::Izquierda);
        }
    }

    /// Fila cuyo contenido viene en camino.
    fn pista_por_llegar(&mut self, fila: Fila, r: Rect) {
        if let Fila::Pista(n) = fila {
            let color = mezclar(self.t.hoja, self.t.suave, 120);
            self.texto(
                self.margen_de_fila(r),
                &tiempo::miles(n as u32 + 1),
                Fuente::Dial,
                color,
                Lado::Centro,
            );
            let x = r.x + self.p(EJE);
            // Largos distintos, para que se lea como una lista y no como una tabla vacía.
            let an = self.p(120 + (n as i32 * 53) % 130);
            self.redondo(Rect::nuevo(x, r.y + self.p(12), an, self.p(9)), 4, self.t.hoja_encima);
            self.redondo(Rect::nuevo(x, r.y + self.p(30), an * 3 / 5, self.p(7)), 3, self.t.hoja_encima);
        }
    }

    fn ficha(&mut self, i: usize, f: &Ficha, r: Rect, limite: Rect) {
        self.fondo_de_fila(i, r, limite);
        let caratula = Rect::nuevo(r.x + self.p(MARGEN), r.y + self.p(8), self.p(40), self.p(40));
        let icono = if f.uri.clase == uri::Clase::Artista { Icono::Persona } else { Icono::Nota };
        self.caratula(&f.imagenes.fila, caratula, 4, self.t.hueco, icono);
        self.texto(self.linea(r, 8, 21), &f.nombre, Fuente::Cuerpo, self.t.texto, Lado::Izquierda);
        // En la página de un artista sobra repetir su nombre en cada álbum.
        let anio = f.detalle.strip_prefix(self.app.panel.encabezado.titulo.as_str());
        let detalle = match anio.and_then(|r| r.strip_prefix(", ")) {
            Some(anio) if anio.len() == 4 => format!("{anio}, {}", tiempo::canciones(f.total)),
            _ => f.detalle.to_string(),
        };
        self.texto(self.linea(r, 29, 18), &detalle, Fuente::Menuda, self.t.suave, Lado::Izquierda);
    }

    fn falla(&mut self, r: Rect, limite: Rect) {
        let Some(falla) = &self.app.panel.falla else { return };
        if self.app.panel.solo_se_escucha() {
            let texto = "Spotify no deja que otras apps vean las canciones de esta lista. Igual puedes reproducirla con el botón de arriba.";
            self.parrafo(texto, self.linea(r, 14, 0), Fuente::Cuerpo, self.t.texto);
            return;
        }
        let vencida = matches!(self.app.sesion, Sesion::Vencida | Sesion::SinEntrar | Sesion::Entrando);
        let y = self.parrafo(&falla.mensaje(), self.linea(r, 14, 0), Fuente::Cuerpo, self.t.texto);
        let texto = if vencida { "Volver a entrar" } else { "Reintentar" };
        self.boton(limite, r.x + self.p(EJE), y + self.p(12), None, texto, Boton::Normal, Accion::Reintentar);
    }

    // ---- Consumo ----------------------------------------------------------------------------

    /// Una escala como la del dial, pero en megabytes: la marca es el máximo permitido.
    fn medidor_de(&mut self, s: Situacion, r: Rect) {
        let (tope_app, tope) = s.meta();
        let medicion = self.app.ajustes.consumo.de(s);
        self.texto(self.linea(r, 10, 22), s.nombre(), Fuente::Subtitulo, self.t.texto, Lado::Izquierda);
        let caja = self.linea(r, 40, 26);
        // Las tres escalas usan la misma medida, así se comparan a simple vista.
        let maximo = 80;
        let x_de = |mb: f32| caja.x + (mb.clamp(0.0, maximo as f32) * caja.an as f32 / maximo as f32) as i32;
        let base = caja.abajo() - self.p(2);
        self.rect(Rect::nuevo(caja.x, base, caja.an, self.p(2)), self.t.linea);
        let fino = self.p(1).max(1);
        for mb in (0..=maximo).step_by(5) {
            let alto = self.p(if mb % 10 == 0 { 9 } else { 5 });
            let x = x_de(mb as f32).min(caja.derecha() - fino);
            self.rect(Rect::nuevo(x, base - alto, fino, alto), self.t.linea);
        }
        let mut leyenda = "Todavía no se mide. Se anota sola la próxima vez que pase.".to_string();
        if let Some(m) = medicion {
            let mb = |bytes: u64| bytes as f32 / (1024.0 * 1024.0);
            let azul = if self.t.oscuro { 0x6F8FD6 } else { 0x3F5FA8 };
            let grosor = self.p(8);
            let (fin_app, fin) = (x_de(mb(m.app)), x_de(mb(m.total())));
            self.rect(Rect::nuevo(caja.x, base - grosor, fin - caja.x, grosor), azul);
            self.rect(
                Rect::nuevo(caja.x, base - grosor, (fin_app - caja.x).max(self.p(2)), grosor),
                self.t.acento,
            );
            leyenda = format!(
                "{} de {tope} en total, {} de {tope_app} la app. {}",
                tiempo::megas(m.total()),
                tiempo::megas(m.app),
                if m.cumple(s) { "Cumple la meta." } else { "Se pasa de la meta." }
            );
        }
        // El máximo permitido.
        let x = x_de(tope as f32);
        self.rect(Rect::nuevo(x - self.p(1), base - self.p(18), self.p(2), self.p(20)), self.t.texto);
        let rotulo = Rect::nuevo(x - self.p(60), caja.y - self.p(14), self.p(120), self.p(18));
        let rotulo = Rect { x: rotulo.x.min(caja.derecha() - rotulo.an + self.p(20)), ..rotulo };
        if tope > 40 {
            self.texto(rotulo, &format!("máximo {tope}"), Fuente::Menuda, self.t.suave, Lado::Centro);
        } else {
            let al_lado = Rect::nuevo(x + self.p(7), base - self.p(28), self.p(120), self.p(18));
            self.texto(al_lado, &format!("máximo {tope}"), Fuente::Menuda, self.t.suave, Lado::Izquierda);
        }
        self.texto(self.linea(r, 72, 20), &leyenda, Fuente::Menuda, self.t.suave, Lado::Izquierda);
    }

    fn ahora(&mut self, r: Rect) {
        let m = self.app.ajustes.consumo.ahora;
        let linea = if m.motor == 0 {
            format!("Ahora mismo: {} la app, con el motor apagado.", tiempo::megas(m.app))
        } else {
            format!("Ahora mismo: {} la app y {} el motor.", tiempo::megas(m.app), tiempo::megas(m.motor))
        };
        let y = self.parrafo(&linea, self.linea(r, 12, 0), Fuente::Cuerpo, self.t.texto);
        let nota = "Es la columna Memoria del Administrador de tareas, en MB, sumando la app y todos los procesos del motor.";
        let caja = Rect { y: y + self.p(6), ..self.linea(r, 0, 0) };
        self.parrafo(nota, caja, Fuente::Menuda, self.t.suave);
    }

    // ---- Ajustes ----------------------------------------------------------------------------

    fn ajuste(&mut self, i: usize, a: Ajuste, r: Rect, limite: Rect) {
        self.fondo_de_fila(i, r, limite);
        let aj = &self.app.ajustes;
        let entrar = self.app.sesion != Sesion::Lista;
        let (nombre, detalle) = match a {
            Ajuste::InicioConWindows => {
                ("Iniciar con Windows", "Parte en la bandeja, sin abrir la ventana.".to_string())
            }
            Ajuste::TeclasMultimedia => {
                ("Usar las teclas multimedia", "Reproducir, pausar y saltar desde el teclado.".into())
            }
            Ajuste::IgualarVolumen => {
                ("Igualar el volumen entre canciones", "Evita saltos fuertes de una a otra.".into())
            }
            Ajuste::Tema => ("Colores", "Claro, oscuro o el que use Windows.".into()),
            Ajuste::Cuenta if entrar => ("Biblioteca de Spotify", "Sin conectar.".into()),
            Ajuste::Cuenta => {
                ("Biblioteca de Spotify", "Conectada. Spotify pide renovar el permiso cada 6 meses.".into())
            }
            Ajuste::Clave => ("Clave de Soloist", "Cámbiala si la revocaste en el panel de Spotify.".into()),
            Ajuste::Motor => (
                "Motor de sonido",
                match &self.app.motor {
                    EstadoMotor::Instalando { hecho, total } if *total > 0 => {
                        format!("Descargando: {} %", *hecho as u64 * 100 / *total as u64)
                    }
                    EstadoMotor::Instalando { .. } => "Descargando…".into(),
                    EstadoMotor::Falla(motivo) => motivo.clone(),
                    _ => version_del_motor(aj.motor_fecha, self.reloj.epoca / 1000),
                },
            ),
            Ajuste::Desconectar if self.app.por_borrar() => {
                ("¿Borrar tu permiso, tu clave y las copias?", "Haz clic de nuevo para confirmar.".into())
            }
            Ajuste::Desconectar => (
                "Desconectar y borrar mis datos",
                "Quita de este equipo tu permiso, tu clave y las copias.".into(),
            ),
        };
        let interruptor = match a {
            Ajuste::InicioConWindows => Some(self.app.inicio_con_windows),
            Ajuste::TeclasMultimedia => Some(aj.teclas_multimedia),
            Ajuste::IgualarVolumen => Some(aj.igualar_volumen),
            _ => None,
        };
        let valor = match a {
            Ajuste::Tema => aj.tema.nombre(),
            Ajuste::Cuenta if entrar => "Conectar",
            Ajuste::Cuenta | Ajuste::Clave => "Cambiar",
            Ajuste::Motor => "Actualizar",
            Ajuste::Desconectar if self.app.por_borrar() => "Sí, borrar",
            Ajuste::Desconectar => "Borrar",
            _ => "",
        };
        let ancho_valor = self.ancho(valor, Fuente::Subtitulo).max(self.p(40)) + self.p(8);
        let mut caja = self.linea(r, 9, 21);
        caja.an -= ancho_valor + self.p(12);
        self.texto(caja, nombre, Fuente::Cuerpo, self.t.texto, Lado::Izquierda);
        let segunda = Rect::nuevo(caja.x, r.y + self.p(31), caja.an, self.p(18));
        self.texto(segunda, &detalle, Fuente::Menuda, self.t.suave, Lado::Izquierda);

        let derecha = r.derecha() - self.p(28);
        if let Some(si) = interruptor {
            let pista =
                Rect::nuevo(derecha - self.p(40), r.y + (r.al - self.p(22)) / 2, self.p(40), self.p(22));
            self.redondo(pista, 11, if si { self.t.acento } else { mezclar(self.t.hoja, self.t.suave, 140) });
            let x = if si { pista.derecha() - self.p(19) } else { pista.x + self.p(3) };
            self.redondo(Rect::nuevo(x, pista.y + self.p(3), self.p(16), self.p(16)), 8, self.t.hoja);
        } else {
            let caja = Rect::nuevo(derecha - ancho_valor, r.y, ancho_valor, r.al);
            self.texto(caja, valor, Fuente::Subtitulo, self.t.acento, Lado::Derecha);
        }
    }
}

fn version_del_motor(fecha: i64, ahora: i64) -> String {
    let dias = ((ahora - fecha) / 86_400).max(0);
    let cuando = match dias {
        0 => "de hoy".to_string(),
        1 => "de ayer".to_string(),
        n => format!("de hace {n} días"),
    };
    format!("Soloist, versión {cuando}. Se renueva solo cada 60 días.")
}
