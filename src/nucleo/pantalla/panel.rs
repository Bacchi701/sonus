//! El panel principal: listas de canciones, resultados, consumo y ajustes.

use super::*;
use crate::nucleo::api::Grupo;
use crate::nucleo::app::{Arrastre, EstadoMotor, Foco, INICIAR_SOLA, Sesion};
use crate::nucleo::consumo::Situacion;
use crate::nucleo::modelo::{Ficha, Pista};
use crate::nucleo::panel::{Ajuste, Destino, Fila, Panel};
use crate::nucleo::soloist::Calidad;
use crate::nucleo::sugeridas::Origen;
use crate::nucleo::{segun, tiempo, uri};

/// Desde este ancho las canciones muestran también el álbum.
const CON_ALBUM: i32 = 600;
/// Margen a cada lado de las filas.
const MARGEN: i32 = 16;
/// Con menos ancho, lo que se ofrece para agregar no dice cuánto dura.
const CON_DURACION: i32 = 460;
/// A cada lado del texto de los botones que van dentro de una fila.
const RELLENO: i32 = 16;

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
            let alto = self.p(Panel::alto(fila, &self.m));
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
                let x = self.volver(r.x, r.y + self.p(20), limite);
                let titulo = self.app.panel.encabezado.titulo.clone();
                let caja = Rect::nuevo(x, r.y + self.p(18), r.derecha() - self.p(EJE) - x, self.p(40));
                let fuente = self.fuente_del_titulo();
                self.texto(caja, &titulo, fuente, self.t.texto, Lado::Izquierda);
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
            Fila::Sugeridas => self.titulo_de_sugeridas(r, limite),
            Fila::SinSugeridas => {
                let Some(s) = &self.app.panel.sugeridas else { return };
                let texto = match &s.falla {
                    Some(falla) => falla.mensaje(),
                    None if s.ya_se_vieron_todas() && s.boton().is_some() => {
                        "Ya viste todas las que encontramos.".into()
                    }
                    None => "No encontramos otras canciones de estos artistas.".into(),
                };
                self.texto(self.linea(r, 6, 22), &texto, Fuente::Cuerpo, self.t.suave, Lado::Izquierda);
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

    fn fuente_del_titulo(&self) -> Fuente {
        if self.m.encabezado_grande() { Fuente::Titulo } else { Fuente::TituloChico }
    }

    /// Botón para volver, si hay adónde. Devuelve dónde empieza lo que sigue.
    fn volver(&mut self, x: i32, y: i32, limite: Rect) -> i32 {
        if !self.app.puede_volver() {
            return x + self.p(EJE);
        }
        let caja = Rect::nuevo(x + self.p(MARGEN), y, self.p(36), self.p(36));
        self.nombrar(caja, Accion::Atras, "Volver (Esc)");
        if self.encima(Accion::Atras) {
            self.circulo(caja, self.t.elegida);
        }
        self.icono(Icono::Atras, caja, 22, self.t.texto);
        self.zona_en(limite, caja, Accion::Atras);
        caja.derecha() + self.p(8)
    }

    fn cabecera(&mut self, r: Rect, limite: Rect) {
        let e = self.app.panel.encabezado.clone();
        let destino = self.app.panel.destino;
        // Va primero para que los botones queden encima.
        if matches!(destino, Destino::Ficha(_)) {
            self.zona_en(limite, r, Accion::Cabecera);
        }
        let grande = self.m.encabezado_grande();
        // Con poco ancho la carátula cede lugar al nombre.
        let (lado, hueco, orilla) = if grande { (132, 24, 24) } else { (84, 14, 16) };
        let lado = self.p(lado);
        let arriba = r.y + self.p(20);
        let x = self.volver(r.x, arriba + (lado - self.p(36)) / 2, limite);
        let caratula = Rect::nuevo(x, arriba, lado, lado);
        if destino == Destino::MeGusta {
            self.ficha_me_gusta(caratula, 10);
        } else {
            let artista = matches!(destino, Destino::Ficha(u) if u.clase == uri::Clase::Artista);
            let icono = if artista { Icono::Persona } else { Icono::Nota };
            self.caratula(&e.imagen, caratula, 10, self.t.hueco, icono);
        }
        let x = caratula.derecha() + self.p(hueco);
        let an = r.derecha() - self.p(orilla) - x;
        let titulo = if e.titulo.is_empty() { "Cargando…" } else { &e.titulo };
        let fuente = self.fuente_del_titulo();
        // Nombre, detalle y botones, centrados con la carátula.
        let (alto, detalle, botones) = if grande { (40, 43, 77) } else { (26, 26, 50) };
        let y = arriba + (lado - self.p(botones + 36)) / 2;
        let nombre = Rect::nuevo(x, y, an, self.p(alto));
        self.texto(nombre, titulo, fuente, self.t.texto, Lado::Izquierda);
        let renglon = Rect::nuevo(x, y + self.p(detalle), an, self.p(20));
        self.texto(renglon, &e.detalle, Fuente::Cuerpo, self.t.suave, Lado::Izquierda);

        let y = y + self.p(botones);
        let hueco = self.p(8);
        let a = Accion::ReproducirTodo;
        let fin = self.boton(limite, x, y, Some(Icono::Reproducir), "Reproducir", Boton::Principal, a);
        let mut sigue = fin + hueco;
        if !matches!(destino, Destino::Ficha(u) if u.clase == uri::Clase::Artista) {
            let (icono, a) = (Icono::Aleatorio, Accion::TodoAleatorio);
            // Tiene que quedar espacio para el botón que sigue, aunque sea sin su nombre.
            let con_nombre = self.ancho("Aleatorio", Fuente::CuerpoFuerte) + self.p(39 + 18);
            if sigue - x + con_nombre + hueco + self.p(36) <= an {
                sigue = self.boton(limite, sigue, y, Some(icono), "Aleatorio", Boton::Normal, a);
            } else {
                sigue = self.boton_redondo(limite, sigue, y, icono, a, "Reproducir en desorden");
            }
            sigue += hueco;
        }
        self.boton_redondo(limite, sigue, y, Icono::Spotify, Accion::PanelEnSpotify, "Abrir en Spotify");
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
        if self.encima(accion) {
            self.circulo(r, self.t.elegida);
        }
        self.icono(icono, r, 22, self.t.texto);
        self.zona_en(limite, r, accion);
        r.derecha()
    }

    fn titulo_de_grupo(&mut self, texto: &str, r: Rect) {
        self.texto(self.linea(r, 18, 24), texto, Fuente::Subtitulo, self.t.suave, Lado::Izquierda);
    }

    /// Separa la playlist de lo que se le puede agregar.
    fn titulo_de_sugeridas(&mut self, r: Rect, limite: Rect) {
        let Some(s) = &self.app.panel.sugeridas else { return };
        let (origen, boton) = (s.origen(), s.boton());
        self.rect(self.linea(r, 16, 1), self.t.linea);
        let mut renglon = self.linea(r, 0, 0);
        if let Some(texto) = boton {
            let an = self.ancho(texto, Fuente::CuerpoFuerte) + self.p(2 * RELLENO);
            let boton = Rect::nuevo(r.derecha() - self.p(MARGEN + 4) - an, r.y + self.p(36), an, self.p(32));
            if self.encima(Accion::OtrasSugeridas) {
                self.redondo(boton, 16, self.t.elegida);
            }
            self.texto(boton, texto, Fuente::CuerpoFuerte, self.t.texto, Lado::Centro);
            self.zona_en(limite, boton, Accion::OtrasSugeridas);
            renglon.an = boton.x - self.p(4) - renglon.x;
        }
        let titulo = Rect { y: r.y + self.p(32), al: self.p(24), ..renglon };
        self.texto(titulo, "Para agregar a esta playlist", Fuente::Subtitulo, self.t.texto, Lado::Izquierda);
        let origen = match origen {
            Origen::Artistas => "Más canciones de los artistas de esta playlist",
            Origen::Spotify => "Recomendadas por Spotify, que sigue con ellas al terminar",
            Origen::Ambos => "Recomendadas por Spotify y más canciones de estos artistas",
        };
        let detalle = Rect { y: r.y + self.p(56), al: self.p(18), ..renglon };
        self.texto(detalle, origen, Fuente::Menuda, self.t.suave, Lado::Izquierda);
    }

    /// El botón de una canción que se ofrece. Devuelve dónde empieza.
    fn boton_de_agregar(&mut self, i: usize, p: &Pista, r: Rect, limite: Rect) -> i32 {
        let accion = Accion::AgregarSugerida(i);
        let en_camino = self.app.panel.sugeridas.as_ref().zip(p.uri).is_some_and(|(s, u)| s.se_agrega(u));
        let an = self.ancho("Agregar", Fuente::CuerpoFuerte) + self.p(2 * RELLENO);
        let boton = Rect::nuevo(
            r.derecha() - self.p(MARGEN + 14) - an,
            r.y + (r.al - self.p(32)) / 2,
            an,
            self.p(32),
        );
        let (fondo, color) = if en_camino {
            (self.t.elegida, mezclar(self.t.elegida, self.t.suave, 130))
        } else if self.encima(accion) {
            (self.t.barra, self.t.tinta)
        } else {
            (mezclar(self.t.elegida, self.t.suave, 30), self.t.texto)
        };
        self.redondo(boton, 16, fondo);
        self.texto(boton, "Agregar", Fuente::CuerpoFuerte, color, Lado::Centro);
        if !en_camino {
            self.zona_en(limite, boton, accion);
        }
        boton.x
    }

    /// El puntero está sobre la fila o sobre alguno de sus botones.
    fn encima_de_fila(&self, i: usize) -> bool {
        [Accion::Fila(i), Accion::ReproducirFila(i), Accion::AgregarSugerida(i)]
            .iter()
            .any(|a| self.encima(*a))
    }

    /// Pinta la fila según esté elegida, bajo el puntero o enfocada, y la vuelve pulsable.
    fn fondo_de_fila(&mut self, i: usize, r: Rect, limite: Rect) {
        let accion = Accion::Fila(i);
        let marco = r.margen(self.p(MARGEN), 0);
        let suena = self.app.panel.fila(i).is_some_and(|f| self.app.es_la_que_suena(f));
        let elegida = self.app.panel.elegida == Some(i);
        let encima = self.encima_de_fila(i);
        if elegida && self.app.con_teclado && self.app.foco == Foco::Panel {
            self.redondo(marco, 8, self.t.acento);
            self.redondo(marco.margen(self.p(2), self.p(2)), 6, self.t.elegida);
        } else if elegida || suena {
            self.redondo(marco, 8, self.t.elegida);
        } else if encima {
            self.redondo(marco, 8, self.t.hoja_encima);
        }
        self.zona_en(limite, r, accion);
    }

    /// Lugar del número, a la izquierda de cada canción.
    fn lugar_del_numero(&self, r: Rect) -> Rect {
        Rect::nuevo(r.x + self.p(EJE), r.y, self.p(28), r.al)
    }

    fn numero(&mut self, n: usize, r: Rect, color: Color) {
        let mut lugar = self.lugar_del_numero(r);
        if n >= 999 {
            // Los de cuatro cifras o más ocupan también el margen.
            lugar.x -= self.p(10);
            lugar.an += self.p(12);
        }
        self.texto(lugar, &tiempo::miles(n as u32 + 1), Fuente::Menuda, color, Lado::Izquierda);
    }

    /// En un álbum abierto todas las canciones tienen la misma carátula, que ya está arriba.
    fn con_caratulas(&self) -> bool {
        !matches!(self.app.panel.destino, Destino::Ficha(u) if u.clase == uri::Clase::Album)
    }

    fn pista(&mut self, i: usize, fila: Fila, p: &Pista, r: Rect, limite: Rect) {
        self.fondo_de_fila(i, r, limite);
        let suena = self.app.es_la_que_suena(fila);
        let encima = self.encima_de_fila(i);
        let (fuerte, suave) = if p.disponible {
            (self.t.texto, self.t.suave)
        } else {
            let apagado = mezclar(self.t.hoja, self.t.suave, 165);
            (apagado, apagado)
        };

        let lugar = self.lugar_del_numero(r);
        let senal = Rect { x: lugar.x - self.p(3), an: self.p(16), ..lugar };
        if encima && p.disponible {
            let sobre = self.encima(Accion::ReproducirFila(i));
            self.icono(Icono::Reproducir, senal, if sobre { 20 } else { 17 }, self.t.texto);
            let zona = Rect::nuevo(r.x + self.p(MARGEN), r.y, self.p(40), r.al);
            self.zona_en(limite, zona, Accion::ReproducirFila(i));
        } else if suena {
            self.icono(Icono::Sonando, senal, 16, self.t.acento);
        } else if let Fila::Pista(n) = fila {
            self.numero(n, r, suave);
        } else {
            self.icono(Icono::Nota, senal, 17, mezclar(self.t.hoja, self.t.suave, 150));
        }

        let mut x = r.x + self.p(EJE + 30);
        if self.con_caratulas() {
            let lado = self.p(38);
            let caratula = Rect::nuevo(x, r.y + (r.al - lado) / 2, lado, lado);
            self.caratula(&p.imagen, caratula, 5, self.t.hueco, Icono::Nota);
            x = caratula.derecha() + self.p(12);
        }
        let mut fin = r.derecha() - self.p(30);
        let mut an_duracion = self.p(56);
        if matches!(fila, Fila::Sugerida(_)) {
            fin = self.boton_de_agregar(i, p, r, limite) - self.p(16);
            if r.an < self.p(CON_DURACION) {
                an_duracion = 0;
            }
        }
        let duracion = Rect::nuevo(fin - an_duracion, r.y, an_duracion, r.al);
        if p.duracion_ms > 0 {
            self.texto(duracion, &tiempo::duracion(p.duracion_ms), Fuente::Menuda, suave, Lado::Derecha);
        }
        let libre = duracion.x - x;
        let con_album = !p.album.is_empty() && r.an >= self.p(CON_ALBUM);
        let an = if con_album { libre * 53 / 100 } else { libre };
        let titulo = Rect::nuevo(x, r.y + self.p(7), an, self.p(20));
        self.texto(titulo, &p.titulo, Fuente::CuerpoFuerte, fuerte, Lado::Izquierda);
        let mut autores = Rect::nuevo(x, r.y + self.p(27), an, self.p(18));
        if p.explicita {
            let caja = Rect::nuevo(x, autores.y + self.p(2), self.p(14), self.p(14));
            self.redondo(caja, 3, suave);
            self.texto(caja, "E", Fuente::Menuda, self.t.hoja, Lado::Centro);
            autores.x += self.p(20);
            autores.an -= self.p(20);
        }
        self.texto(autores, &p.artistas, Fuente::Menuda, suave, Lado::Izquierda);
        if con_album {
            let album = Rect::nuevo(x + an + self.p(16), r.y, libre - an - self.p(16), r.al);
            self.texto(album, &p.album, Fuente::Menuda, suave, Lado::Izquierda);
        }
    }

    /// Fila cuyo contenido viene en camino.
    fn pista_por_llegar(&mut self, fila: Fila, r: Rect) {
        if let Fila::Pista(n) | Fila::Sugerida(n) = fila {
            if matches!(fila, Fila::Pista(_)) {
                self.numero(n, r, mezclar(self.t.hoja, self.t.suave, 120));
            }
            let mut x = r.x + self.p(EJE + 30);
            if self.con_caratulas() {
                let lado = self.p(38);
                self.redondo(Rect::nuevo(x, r.y + (r.al - lado) / 2, lado, lado), 5, self.t.hoja_encima);
                x += lado + self.p(12);
            }
            // Largos distintos, para que se lea como una lista y no como una tabla vacía.
            let an = self.p(120 + (n as i32 * 53) % 130);
            self.redondo(Rect::nuevo(x, r.y + self.p(13), an, self.p(9)), 4, self.t.hoja_encima);
            self.redondo(Rect::nuevo(x, r.y + self.p(31), an * 3 / 5, self.p(7)), 3, self.t.hoja_encima);
        }
    }

    fn ficha(&mut self, i: usize, f: &Ficha, r: Rect, limite: Rect) {
        self.fondo_de_fila(i, r, limite);
        let caratula = Rect::nuevo(r.x + self.p(EJE), r.y + self.p(7), self.p(42), self.p(42));
        let icono = if f.uri.clase == uri::Clase::Artista { Icono::Persona } else { Icono::Nota };
        self.caratula(&f.imagenes.fila, caratula, 6, self.t.hueco, icono);
        let x = caratula.derecha() + self.p(12);
        let renglon = |y: i32, alto: i32| Rect::nuevo(x, r.y + y, r.derecha() - self.p(30) - x, alto);
        let (arriba, abajo) = (renglon(self.p(9), self.p(20)), renglon(self.p(29), self.p(18)));
        self.texto(arriba, &f.nombre, Fuente::CuerpoFuerte, self.t.texto, Lado::Izquierda);
        // En la página de un artista sobra repetir su nombre en cada álbum.
        let anio = f.detalle.strip_prefix(self.app.panel.encabezado.titulo.as_str());
        let detalle = match anio.and_then(|r| r.strip_prefix(", ")) {
            Some(anio) if anio.len() == 4 => format!("{anio}, {}", tiempo::canciones(f.total)),
            _ => f.detalle.to_string(),
        };
        self.texto(abajo, &detalle, Fuente::Menuda, self.t.suave, Lado::Izquierda);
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

    /// Una barra en megabytes: lo oscuro es la app, lo gris el motor y la marca, el máximo permitido.
    fn medidor_de(&mut self, s: Situacion, r: Rect) {
        let (tope_app, tope) = s.meta();
        let medicion = self.app.ajustes.consumo.de(s);
        self.texto(self.linea(r, 10, 22), s.nombre(), Fuente::Subtitulo, self.t.texto, Lado::Izquierda);
        let maximo = format!("máximo {tope}");
        self.texto(self.linea(r, 12, 18), &maximo, Fuente::Menuda, self.t.suave, Lado::Derecha);
        let riel = self.linea(r, 42, 10);
        // Las tres barras usan la misma medida, así se comparan a simple vista.
        let x_de = |mb: f32| riel.x + (mb.clamp(0.0, 80.0) * riel.an as f32 / 80.0) as i32;
        self.redondo(riel, 5, self.t.elegida);
        let mut leyenda = "Todavía no se mide. Se anota sola la próxima vez que pase.".to_string();
        if let Some(m) = medicion {
            let mb = |bytes: u64| bytes as f32 / (1024.0 * 1024.0);
            let hasta = |x: i32| Rect { an: (x - riel.x).max(riel.al), ..riel };
            if m.motor > 0 {
                let gris = mezclar(self.t.hoja, self.t.suave, 150);
                self.redondo(hasta(x_de(mb(m.total()))), 5, gris);
            }
            self.redondo(hasta(x_de(mb(m.app))), 5, self.t.acento);
            leyenda = format!(
                "{} de {tope} en total, {} de {tope_app} la app. {}",
                tiempo::megas(m.total()),
                tiempo::megas(m.app),
                if m.cumple(s) { "Cumple la meta." } else { "Se pasa de la meta." }
            );
        }
        let marca = Rect::nuevo(x_de(tope as f32) - self.p(1), riel.y - self.p(5), self.p(2), self.p(20));
        self.rect(marca, self.t.texto);
        self.texto(self.linea(r, 64, 20), &leyenda, Fuente::Menuda, self.t.suave, Lado::Izquierda);
    }

    fn ahora(&mut self, r: Rect) {
        let m = self.app.ajustes.consumo.ahora;
        let linea = if m.motor == 0 {
            format!("Ahora mismo: {} la app, con el motor apagado.", tiempo::megas(m.app))
        } else {
            format!("Ahora mismo: {} la app y {} el motor.", tiempo::megas(m.app), tiempo::megas(m.motor))
        };
        let y = self.parrafo(&linea, self.linea(r, 12, 0), Fuente::Cuerpo, self.t.texto);
        let nota = segun(
            "Es la columna Memoria del Administrador de tareas, en MB, sumando la app y todos los procesos del motor.",
            "En MB, sumando la app y todos los procesos del motor. El Monitor del sistema muestra más, porque cuenta \
             también las copias de lo que está en el disco.",
        );
        let caja = Rect { y: y + self.p(6), ..self.linea(r, 0, 0) };
        self.parrafo(nota, caja, Fuente::Menuda, self.t.suave);
    }

    // ---- Ajustes ----------------------------------------------------------------------------

    fn calidad(&self) -> Option<String> {
        if !self.app.rep.en_marcha() {
            return None;
        }
        Some(match self.app.rep.calidad {
            Calidad::Desconocida => return None,
            Calidad::Baja => "calidad baja".into(),
            Calidad::Normal => "calidad normal".into(),
            Calidad::Alta => "calidad alta".into(),
            Calidad::MuyAlta => "calidad muy alta".into(),
            Calidad::SinPerdida(0) => "calidad sin pérdida".into(),
            Calidad::SinPerdida(bits) => format!("calidad sin pérdida de {bits} bits"),
        })
    }

    fn ajuste(&mut self, i: usize, a: Ajuste, r: Rect, limite: Rect) {
        self.fondo_de_fila(i, r, limite);
        let aj = &self.app.ajustes;
        let entrar = self.app.sesion != Sesion::Lista;
        let (nombre, detalle) = match a {
            Ajuste::InicioConWindows => {
                (INICIAR_SOLA, "Parte en la bandeja, sin abrir la ventana.".to_string())
            }
            Ajuste::TeclasMultimedia => {
                let detalle = segun(
                    "Reproducir, pausar y saltar desde el teclado.",
                    "También muestra lo que suena en los controles del escritorio.",
                );
                ("Usar las teclas multimedia", detalle.into())
            }
            Ajuste::IgualarVolumen => {
                ("Igualar el volumen entre canciones", "Evita saltos fuertes de una a otra.".into())
            }
            Ajuste::Tema => {
                let detalle =
                    segun("Claro, oscuro o el que use Windows.", "Claro, oscuro o el que use el sistema.");
                ("Colores", detalle.into())
            }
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
                    _ => {
                        let version = version_del_motor(aj.motor_fecha, self.reloj.epoca / 1000);
                        // Las tres cosas juntas no caben en el renglón.
                        let resto = self.calidad().map(|c| format!("Suena en {c}."));
                        format!("{version} {}", resto.as_deref().unwrap_or("Se renueva solo cada 60 días."))
                    }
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
        let mut caja = self.linea(r, 10, 20);
        caja.an -= ancho_valor + self.p(12);
        self.texto(caja, nombre, Fuente::CuerpoFuerte, self.t.texto, Lado::Izquierda);
        let segunda = Rect::nuevo(caja.x, r.y + self.p(30), caja.an, self.p(18));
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
    format!("Soloist, versión {cuando}.")
}
