//! Los tres pasos que hay que hacer una sola vez.

use super::*;
use crate::nucleo::app::{BotonAsistente, EstadoMotor, RETORNO_LOCAL, Sesion};
use crate::nucleo::{segun, tiempo};

const PASOS: [&str; 3] = ["Conecta tu biblioteca", "Instala el motor de sonido", "Empareja con tu cuenta"];

impl Obra<'_> {
    pub(super) fn asistente(&mut self) {
        let Some(r) = self.d.panel else { return };
        self.recorte(r);
        self.rect(r, self.t.hoja);
        let hechos = [!self.app.falta_biblioteca(), !self.app.falta_motor(), self.app.ajustes.emparejado];
        let actual = hechos.iter().position(|h| !h).unwrap_or(2);
        let ancha = r.an >= self.p(720);
        let y0 = r.y - self.app.panel.desplazamiento;

        let (x, an, mut y) = if ancha {
            self.pasos(r, y0, actual, hechos);
            let x = r.x + self.p(344);
            (x, (r.derecha() - self.p(40) - x).min(self.p(560)), y0 + self.p(32))
        } else {
            let x = r.x + self.p(20);
            let linea = Rect::nuevo(x, y0 + self.p(18), r.an - self.p(40), self.p(18));
            self.texto(
                linea,
                &format!("Paso {} de 3", actual + 1),
                Fuente::Menuda,
                self.t.suave,
                Lado::Izquierda,
            );
            (x, r.an - self.p(40), y0 + self.p(38))
        };
        self.texto(
            Rect::nuevo(x, y, an, self.p(34)),
            PASOS[actual],
            Fuente::TituloChico,
            self.t.texto,
            Lado::Izquierda,
        );
        y += self.p(44);
        let caja = Rect::nuevo(x, y, an, 0);
        let fin = match actual {
            0 => self.paso_biblioteca(caja, r),
            1 => self.paso_motor(caja, r),
            _ => self.paso_emparejar(caja, r),
        };
        self.app.alto_asistente.set(fin - y0 + self.p(32));
        if let Some(barra) = self.app.barra_panel(&self.d) {
            let arrastrando = matches!(self.app.arrastre, Some(crate::nucleo::app::Arrastre::BarraPanel(_)));
            self.barra(barra, Accion::BarraPanel, arrastrando);
        }
    }

    fn pasos(&mut self, r: Rect, y0: i32, actual: usize, hechos: [bool; 3]) {
        let columna = Rect::nuevo(r.x, r.y, self.p(304), r.al);
        self.rect(columna, self.t.fondo);
        let mut y = y0 + self.p(32);
        for (i, nombre) in PASOS.iter().enumerate() {
            let circulo = Rect::nuevo(r.x + self.p(24), y, self.p(28), self.p(28));
            let (fondo, tinta, texto) = match (hechos[i], i == actual) {
                (true, _) => (self.t.elegida, self.t.texto, self.t.suave),
                (_, true) => (self.t.acento, self.t.sobre_acento, self.t.texto),
                _ => (self.t.elegida, self.t.suave, self.t.suave),
            };
            self.redondo(circulo, 14, fondo);
            if hechos[i] {
                self.icono(Icono::Hecho, circulo, 26, tinta);
            } else {
                self.texto(circulo, &(i + 1).to_string(), Fuente::Subtitulo, tinta, Lado::Centro);
            }
            let caja = Rect::nuevo(circulo.derecha() + self.p(14), y, self.p(230), self.p(28));
            let fuente = if i == actual { Fuente::CuerpoFuerte } else { Fuente::Cuerpo };
            self.texto(caja, nombre, fuente, texto, Lado::Izquierda);
            y += self.p(48);
        }
        let caja = Rect::nuevo(r.x + self.p(24), y + self.p(10), self.p(256), 0);
        self.parrafo(
            "Se hace una sola vez. Necesitas tu cuenta Premium y unos cinco minutos.",
            caja,
            Fuente::Menuda,
            self.t.suave,
        );
    }

    fn instruccion(&mut self, texto: &str, r: Rect) -> i32 {
        self.parrafo(texto, r, Fuente::Cuerpo, self.t.texto) + self.p(10)
    }

    /// Fila de botones que baja al siguiente renglón si no cabe.
    fn botones(&mut self, r: Rect, limite: Rect, botones: &[(&str, Boton, BotonAsistente)]) -> i32 {
        let (mut x, mut y) = (r.x, r.y);
        for (texto, estilo, accion) in botones {
            let an = self.ancho(texto, Fuente::CuerpoFuerte) + self.p(36);
            if x > r.x && x + an > r.derecha() {
                x = r.x;
                y += self.p(44);
            }
            x = self.boton(limite, x, y, None, texto, *estilo, Accion::Asistente(*accion)) + self.p(8);
        }
        y + self.p(36)
    }

    pub(super) fn campo(
        &mut self,
        r: Rect,
        limite: Rect,
        cual: Cual,
        sugerencia: &'static str,
        secreto: bool,
    ) -> i32 {
        let caja = Rect { al: self.p(40), an: r.an.min(self.p(440)), ..r };
        self.caja_de_texto(caja, self.app.campo_enfocado);
        let alto = self.p(20);
        let dentro =
            Rect::nuevo(caja.x + self.p(12), caja.y + (caja.al - alto) / 2, caja.an - self.p(24), alto);
        // En Windows es un control del sistema y no se puede recortar: o se ve entero o no se muestra.
        if dentro.cruce(&limite) == dentro {
            self.e.campo = Some(Campo { r: dentro, cual, sugerencia, secreto });
        }
        caja.abajo()
    }

    fn paso_biblioteca(&mut self, r: Rect, limite: Rect) -> i32 {
        if self.app.sesion == Sesion::Entrando {
            let y = self.instruccion(
                "Se abrió tu navegador. Acepta el permiso y vuelve aquí: esta pantalla avanza sola.",
                r,
            );
            return self.botones(
                Rect { y, ..r },
                limite,
                &[("Cancelar", Boton::Normal, BotonAsistente::CancelarEntrada)],
            );
        }
        let mut y = self.instruccion(
            "Spotify pide que cada persona registre su propia app para leer su biblioteca. Nadie más podrá usarla.",
            r,
        );
        y = self.instruccion(
            "1. Abre el panel de Spotify, elige «Create app» y ponle cualquier nombre y descripción.",
            Rect { y, ..r },
        );
        y = self.instruccion(
            &format!("2. En «Redirect URI» pega {RETORNO_LOCAL} y más abajo marca «Web API»."),
            Rect { y, ..r },
        );
        y = self.botones(
            Rect { y, ..r },
            limite,
            &[
                ("Abrir el panel", Boton::Normal, BotonAsistente::AbrirPanelSpotify),
                ("Copiar la dirección", Boton::Normal, BotonAsistente::CopiarRetorno),
            ],
        ) + self.p(16);
        y = self.instruccion("3. Guarda, copia el Client ID de tu app y pégalo aquí.", Rect { y, ..r });
        y = self.campo(Rect { y, ..r }, limite, Cual::IdCliente, "Client ID", false) + self.p(14);
        self.botones(
            Rect { y, ..r },
            limite,
            &[
                ("Entrar con Spotify", Boton::Principal, BotonAsistente::Entrar),
                ("Seguir sin biblioteca", Boton::Normal, BotonAsistente::SinBiblioteca),
            ],
        )
    }

    fn paso_motor(&mut self, r: Rect, limite: Rect) -> i32 {
        if let EstadoMotor::Instalando { hecho, total } = self.app.motor {
            let texto = if total == 0 {
                "Descargando Soloist desde Spotify…".to_string()
            } else if hecho >= total {
                segun("Revisando la firma digital de Spotify…", "Revisando la descarga…").to_string()
            } else {
                format!(
                    "Descargando Soloist desde Spotify: {} de {}.",
                    tiempo::megas(hecho as u64),
                    tiempo::megas(total as u64)
                )
            };
            let y = self.instruccion(&texto, r);
            let pista = Rect::nuevo(r.x, y, r.an.min(self.p(440)), self.p(6));
            self.redondo(pista, 3, self.t.linea);
            if total > 0 {
                let an = (pista.an as i64 * hecho.min(total) as i64 / total as i64) as i32;
                self.redondo(Rect { an, ..pista }, 3, self.t.acento);
            }
            return pista.abajo();
        }
        // Spotify solo firma el de Windows.
        let mut y = self.instruccion(
            segun(
                "Soloist es el reproductor oficial de Spotify sin ventana. Sonus lo descarga de Spotify y comprueba su firma digital antes de usarlo.",
                "Soloist es el reproductor oficial de Spotify sin ventana. Sonus lo descarga directamente de Spotify.",
            ),
            r,
        );
        if !self.app.tiene_clave {
            y = self.instruccion("1. Crea una clave personal de Soloist y cópiala.", Rect { y, ..r });
            y = self.botones(
                Rect { y, ..r },
                limite,
                &[("Crear la clave", Boton::Normal, BotonAsistente::CrearClave)],
            ) + self.p(16);
            y = self.instruccion("2. Pégala aquí. Se guarda solo en este equipo.", Rect { y, ..r });
            y = self.campo(Rect { y, ..r }, limite, Cual::Clave, "Clave de Soloist", true) + self.p(14);
        }
        let instalar = ("Instalar", Boton::Principal, BotonAsistente::Instalar);
        let Some(orden) = &self.app.dependencia else {
            return self.botones(Rect { y, ..r }, limite, &[instalar]);
        };
        y = self.instruccion(
            "Al motor le falta una biblioteca de tu sistema. Copia esta orden, pégala en una terminal y pulsa «Instalar» otra vez.",
            Rect { y, ..r },
        );
        y = self.instruccion(orden, Rect { y, ..r });
        let copiar = ("Copiar la orden", Boton::Normal, BotonAsistente::CopiarOrden);
        self.botones(Rect { y, ..r }, limite, &[copiar, instalar])
    }

    fn paso_emparejar(&mut self, r: Rect, limite: Rect) -> i32 {
        let app = self.app;
        let (mut y, mut numero) = (r.y, 1);
        if let Some(orden) = &app.cortafuegos {
            let copia = if app.orden_vencida() {
                "1. Sonus volvió a encenderse y la orden que copiaste ya no sirve. Si vas a usar el celular, copia esta otra y pégala en una terminal: le abre paso por una hora y después lo cierra sola."
            } else {
                "1. Si vas a usar el celular, copia esta orden y pégala en una terminal, porque el cortafuegos de este equipo no lo deja entrar. Le abre paso por una hora y después lo cierra sola. La orden cambia cada vez que abres Sonus."
            };
            y = self.instruccion(copia, r);
            y = self.instruccion(orden, Rect { y, ..r });
            y = self.botones(
                Rect { y, ..r },
                limite,
                &[("Copiar la orden", Boton::Normal, BotonAsistente::CopiarOrden)],
            ) + self.p(16);
            numero = 2;
        } else if cfg!(windows) {
            y = self.instruccion("1. Si Windows pregunta por el firewall, permite las redes privadas.", r);
            numero = 2;
        }
        let abre = "Abre la app oficial de Spotify en este computador, o en tu celular conectado a la misma red, y pon cualquier canción.";
        y = self.instruccion(&format!("{numero}. {abre}"), Rect { y, ..r });
        let elige = "En el icono de dispositivos elige Sonus. La música pasará a este equipo y no tendrás que hacerlo más.";
        y = self.instruccion(&format!("{}. {elige}", numero + 1), Rect { y, ..r });
        y += self.p(6);
        let fallo = matches!(self.app.motor, EstadoMotor::Falla(_));
        let estado = match &self.app.motor {
            EstadoMotor::Falla(motivo) => motivo.clone(),
            EstadoMotor::SinEmparejar => "Esperando a que lo elijas…".into(),
            EstadoMotor::SinConexion => "Sin conexión con Spotify, reintentando…".into(),
            EstadoMotor::Listo => "Listo.".into(),
            _ => "Encendiendo el motor…".into(),
        };
        y = self.parrafo(&estado, Rect { y, ..r }, Fuente::CuerpoFuerte, self.t.acento) + self.p(18);
        y = self.parrafo(
            "¿No aparece o no conecta? Revisa que no haya una VPN encendida y que Spotify tenga en tu celular el permiso para buscar equipos: «Dispositivos cercanos» en Android, «Red local» en iPhone. Si sigue igual, elígelo desde la app de Spotify de este computador.",
            Rect { y, ..r },
            Fuente::Menuda,
            self.t.suave,
        ) + self.p(12);
        let botones = [
            ("Intentar de nuevo", Boton::Principal, BotonAsistente::Reintentar),
            ("Cambiar la clave", Boton::Normal, BotonAsistente::CambiarClave),
        ];
        self.botones(Rect { y, ..r }, limite, if fallo { &botones } else { &botones[1..] })
    }
}
