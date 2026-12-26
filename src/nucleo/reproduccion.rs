//! Estado de lo que suena: lo que muestra la ventana y lo que decide cuándo apagar el motor.

use super::json::{Escritor, Lector, Resultado};
use super::soloist::{Calidad, Entidad, Marcha, Opciones, Referencia, Repetir, Suceso};

/// A los 10 minutos en pausa el motor ya tiene que estar apagado y su memoria devuelta, así que se
/// cierra unos segundos antes.
pub const PAUSA_LARGA_MS: u64 = 10 * 60_000 - 15_000;
/// Cuánto se espera a que cargue una canción antes de darla por atascada.
const CARGA_MAXIMA_MS: u64 = 25_000;
/// Margen tras el final previsto de la canción antes de pensar que el motor se quedó pegado.
const MARGEN_FINAL_MS: u64 = 10_000;

/// Hora del sistema y reloj que nunca retrocede.
#[derive(Debug, Clone, Copy)]
pub struct Reloj {
    pub mono: u64,
    pub epoca: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cambios(pub u8);

impl Cambios {
    pub const PISTA: Self = Self(1);
    pub const MARCHA: Self = Self(2);
    pub const POSICION: Self = Self(4);
    pub const VOLUMEN: Self = Self(8);
    pub const OPCIONES: Self = Self(16);
    pub const SESION: Self = Self(32);
    pub const COLA: Self = Self(64);

    pub fn tiene(self, otro: Self) -> bool {
        self.0 & otro.0 != 0
    }

    fn si(self, condicion: bool) -> Self {
        if condicion { self } else { Self(0) }
    }
}

impl std::ops::BitOr for Cambios {
    type Output = Self;
    fn bitor(self, otro: Self) -> Self {
        Self(self.0 | otro.0)
    }
}

#[derive(Debug, Default)]
pub struct Reproduccion {
    pub conectado: bool,
    pub activo: bool,
    pub pista: Entidad,
    pub contexto: Referencia,
    pub volumen: u8,
    pub opciones: Opciones,
    pub calidad: Calidad,
    /// La canción a la vista es la última que sonó, pero el motor no la tiene cargada.
    recordada: bool,
    marcha: Marcha,
    posicion_ms: u32,
    posicion_mono: u64,
    velocidad: f32,
    marcha_desde: u64,
}

impl Reproduccion {
    pub fn nueva(volumen: u8, ahora: u64) -> Self {
        Self { volumen, marcha_desde: ahora, ..Self::default() }
    }

    pub fn marcha(&self) -> Marcha {
        self.marcha
    }

    /// Hay música sonando o a punto de sonar.
    pub fn en_marcha(&self) -> bool {
        matches!(self.marcha, Marcha::Sonando | Marcha::Cargando)
    }

    /// El motor tiene la canción a la vista y puede seguirla.
    pub fn cargada(&self) -> bool {
        self.activo && !self.recordada && !self.pista.vacia()
    }

    fn fijar_posicion(&mut self, posicion_ms: u32, mono: u64, velocidad: f32) {
        self.posicion_ms = posicion_ms;
        self.posicion_mono = mono;
        self.velocidad = velocidad;
    }

    fn avance(&self, ahora: u64) -> u64 {
        let pasado = ahora.saturating_sub(self.posicion_mono) as f64 * self.velocidad as f64;
        self.posicion_ms as u64 + pasado as u64
    }

    /// Posición en este instante, sin pasarse del final.
    pub fn posicion(&self, ahora: u64) -> u32 {
        let posicion = self.avance(ahora).min(u32::MAX as u64) as u32;
        if self.pista.duracion_ms > 0 { posicion.min(self.pista.duracion_ms) } else { posicion }
    }

    /// Mueve la aguja enseguida, sin esperar la confirmación del motor.
    pub fn adelantar_posicion(&mut self, posicion_ms: u32, ahora: u64) {
        self.fijar_posicion(posicion_ms, ahora, self.velocidad);
    }

    fn cambiar_marcha(&mut self, marcha: Marcha, ahora: u64) -> bool {
        if marcha == self.marcha {
            return false;
        }
        let quieta_antes = !self.en_marcha();
        let posicion = self.posicion(ahora);
        self.marcha = marcha;
        self.fijar_posicion(posicion, ahora, if marcha == Marcha::Sonando { 1.0 } else { 0.0 });
        // Pasar de pausada a detenida no reinicia la cuenta para apagar el motor.
        if !(quieta_antes && !self.en_marcha()) {
            self.marcha_desde = ahora;
        }
        true
    }

    /// Una pista vacía significa que el motor no tiene nada: recién encendido, o al terminar todo. Se
    /// deja a la vista la última, lista para retomarla.
    fn cambiar_pista(&mut self, pista: Entidad, ahora: u64) -> bool {
        self.recordada = pista.vacia();
        if self.recordada || pista == self.pista {
            return false;
        }
        if pista.uri != self.pista.uri {
            self.fijar_posicion(0, ahora, self.velocidad);
        }
        self.pista = pista;
        true
    }

    fn anclar(&mut self, ancla: super::soloist::Ancla, reloj: Reloj) {
        // La hora viene de este mismo equipo. Si la diferencia no tiene sentido, se ignora.
        let demora = (reloj.epoca - ancla.momento_ms).clamp(0, 60_000);
        let demora = if ancla.momento_ms <= 0 { 0 } else { demora as u64 };
        self.fijar_posicion(ancla.posicion_ms, reloj.mono.saturating_sub(demora), ancla.velocidad);
    }

    pub fn aplicar(&mut self, suceso: Suceso, reloj: Reloj) -> Cambios {
        let ahora = reloj.mono;
        match suceso {
            Suceso::Sesion { conectado, activo } => {
                let cambio = conectado != self.conectado || activo != self.activo;
                self.conectado = conectado;
                self.activo = activo;
                Cambios::SESION.si(cambio)
            }
            Suceso::Foto(foto) => {
                let mut cambios = Cambios::POSICION;
                cambios = cambios | Cambios::SESION.si(self.activo != foto.activo || !self.conectado);
                self.conectado = true;
                self.activo = foto.activo;
                cambios = cambios | Cambios::MARCHA.si(self.cambiar_marcha(foto.marcha, ahora));
                cambios = cambios | Cambios::PISTA.si(self.cambiar_pista(foto.pista, ahora));
                if let Some(v) = foto.volumen {
                    cambios = cambios | Cambios::VOLUMEN.si(v != self.volumen);
                    self.volumen = v;
                }
                if self.recordada {
                    return cambios;
                }
                let distintas = foto.opciones != self.opciones || foto.calidad != self.calidad;
                cambios = cambios | Cambios::OPCIONES.si(distintas);
                self.opciones = foto.opciones;
                self.calidad = foto.calidad;
                self.contexto = Referencia { uri: foto.contexto.uri, nombre: foto.contexto.nombre };
                self.anclar(foto.ancla, reloj);
                cambios
            }
            Suceso::Pista(pista) => Cambios::PISTA.si(self.cambiar_pista(*pista, ahora)),
            Suceso::Marcha(marcha) => Cambios::MARCHA.si(self.cambiar_marcha(marcha, ahora)),
            Suceso::Volumen(v) => {
                let cambio = v != self.volumen;
                self.volumen = v;
                Cambios::VOLUMEN.si(cambio)
            }
            Suceso::Dispositivo { activo } => {
                let cambio = activo != self.activo;
                self.activo = activo;
                Cambios::SESION.si(cambio)
            }
            // Sin canción cargada, lo demás tampoco dice nada y taparía lo que se recuerda.
            Suceso::Contexto(c) if self.recordada && c.vacia() => Cambios::default(),
            Suceso::Opciones(_) | Suceso::Posicion(_) if self.recordada => Cambios::default(),
            Suceso::Contexto(c) => {
                self.contexto = Referencia { uri: c.uri, nombre: c.nombre };
                Cambios::PISTA
            }
            Suceso::Opciones(o) => {
                let cambio = o != self.opciones;
                self.opciones = o;
                Cambios::OPCIONES.si(cambio)
            }
            Suceso::Posicion(ancla) => {
                self.anclar(ancla, reloj);
                Cambios::POSICION
            }
            Suceso::ColaCambio => Cambios::COLA,
            Suceso::Hecho | Suceso::Error(_) | Suceso::Otro => Cambios::default(),
        }
    }

    /// El motor se cerró: queda la última canción a la vista, detenida donde iba.
    pub fn motor_apagado(&mut self, ahora: u64) {
        self.cambiar_marcha(Marcha::Detenida, ahora);
        self.conectado = false;
        self.activo = false;
        self.recordada = true;
    }

    /// El motor recién parte: la cuenta para apagarlo empieza ahora.
    pub fn reiniciar_cuenta(&mut self, ahora: u64) {
        self.marcha_desde = ahora;
    }

    /// Lleva en pausa lo suficiente como para apagar el motor.
    pub fn pausa_larga(&self, ahora: u64) -> bool {
        !self.en_marcha() && ahora.saturating_sub(self.marcha_desde) >= PAUSA_LARGA_MS
    }

    /// El motor dice que suena o que carga, pero lleva demasiado sin avanzar.
    pub fn atascada(&self, ahora: u64) -> bool {
        self.limite_atasco().is_some_and(|limite| ahora >= limite)
    }

    fn limite_atasco(&self) -> Option<u64> {
        match self.marcha {
            Marcha::Cargando => Some(self.marcha_desde + CARGA_MAXIMA_MS),
            Marcha::Sonando if self.pista.duracion_ms > 0 && self.velocidad > 0.0 => {
                let falta =
                    self.pista.duracion_ms.saturating_sub(self.posicion_ms) as f64 / self.velocidad as f64;
                Some(self.posicion_mono + falta as u64 + MARGEN_FINAL_MS)
            }
            _ => None,
        }
    }

    /// Milisegundos hasta que haga falta volver a mirar el estado. Así la app puede dormir en la
    /// bandeja y despertar una sola vez por canción.
    pub fn proximo_control(&self, ahora: u64) -> u64 {
        let limite = self.limite_atasco().unwrap_or(self.marcha_desde + PAUSA_LARGA_MS);
        limite.saturating_sub(ahora).max(250)
    }

    pub fn retorno(&self, ahora: u64) -> Option<Retorno> {
        (!self.pista.vacia()).then(|| Retorno {
            pista: self.pista.clone(),
            contexto: self.contexto.clone(),
            posicion_ms: self.posicion(ahora),
            opciones: self.opciones,
        })
    }

    /// Muestra lo último que sonó, antes de que el motor arranque.
    pub fn recordar(&mut self, retorno: &Retorno, ahora: u64) {
        self.pista = retorno.pista.clone();
        self.contexto = retorno.contexto.clone();
        self.opciones = retorno.opciones;
        self.recordada = true;
        self.fijar_posicion(retorno.posicion_ms, ahora, 0.0);
    }
}

/// Dónde quedó la música, para retomarla después de apagar el motor o de reiniciar el equipo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Retorno {
    pub pista: Entidad,
    pub contexto: Referencia,
    pub posicion_ms: u32,
    pub opciones: Opciones,
}

fn escribir_referencia(r: &Referencia) -> String {
    Escritor::nuevo().texto("uri", &r.uri).texto("nombre", &r.nombre).fin()
}

fn leer_referencia(l: &mut Lector) -> Resultado<Referencia> {
    let mut r = Referencia::default();
    l.objeto(|l, clave| {
        match clave {
            "uri" => r.uri = l.texto()?.into_owned(),
            "nombre" => r.nombre = l.texto()?.into_owned(),
            _ => l.saltar()?,
        }
        Ok(())
    })?;
    Ok(r)
}

impl Retorno {
    pub fn a_json(&self) -> String {
        let autores: Vec<String> = self.pista.autores.iter().map(escribir_referencia).collect();
        let pista = Escritor::nuevo()
            .texto("uri", &self.pista.uri)
            .texto("nombre", &self.pista.nombre)
            .texto("caratula", &self.pista.caratula)
            .numero("ms", self.pista.duracion_ms as i64)
            .logico("explicita", self.pista.explicita)
            .crudo("origen", &escribir_referencia(&self.pista.origen))
            .crudo("autores", &format!("[{}]", autores.join(",")))
            .fin();
        Escritor::nuevo()
            .crudo("pista", &pista)
            .crudo("contexto", &escribir_referencia(&self.contexto))
            .numero("posicion", self.posicion_ms as i64)
            .logico("aleatorio", self.opciones.aleatorio)
            .texto("repetir", self.opciones.repetir.como_texto())
            .fin()
    }

    pub fn de_json(l: &mut Lector) -> Resultado<Self> {
        let mut r = Self::default();
        l.objeto(|l, clave| {
            match clave {
                "pista" => l.objeto(|l, clave| {
                    let p = &mut r.pista;
                    match clave {
                        "uri" => p.uri = l.texto()?.into_owned(),
                        "nombre" => p.nombre = l.texto()?.into_owned(),
                        "caratula" => p.caratula = l.texto()?.into_owned(),
                        "ms" => p.duracion_ms = l.natural()?,
                        "explicita" => p.explicita = l.logico()?,
                        "origen" => p.origen = leer_referencia(l)?,
                        "autores" => l.lista(|l| {
                            p.autores.push(leer_referencia(l)?);
                            Ok(())
                        })?,
                        _ => l.saltar()?,
                    }
                    Ok(())
                })?,
                "contexto" => r.contexto = leer_referencia(l)?,
                "posicion" => r.posicion_ms = l.natural()?,
                "aleatorio" => r.opciones.aleatorio = l.logico()?,
                "repetir" => r.opciones.repetir = Repetir::leer(&l.texto()?),
                _ => l.saltar()?,
            }
            Ok(())
        })?;
        Ok(r)
    }
}

#[cfg(test)]
mod pruebas {
    use super::super::soloist::{Ancla, Foto};
    use super::*;

    const EPOCA: i64 = 1_798_000_000_000;

    fn reloj(mono: u64) -> Reloj {
        Reloj { mono, epoca: EPOCA + mono as i64 }
    }

    fn pista(uri: &str, ms: u32) -> Entidad {
        Entidad { uri: uri.into(), nombre: format!("Canción {uri}"), duracion_ms: ms, ..Default::default() }
    }

    /// Una canción de 200 s que empezó a sonar en el instante 1000 y va por el segundo 10.
    fn sonando() -> Reproduccion {
        let mut r = Reproduccion::nueva(40, 0);
        r.aplicar(Suceso::Sesion { conectado: true, activo: false }, reloj(500));
        let foto = Foto {
            marcha: Marcha::Sonando,
            pista: pista("a", 200_000),
            ancla: Ancla { posicion_ms: 10_000, momento_ms: EPOCA + 900, velocidad: 1.0 },
            volumen: Some(65),
            activo: true,
            ..Default::default()
        };
        r.aplicar(Suceso::Foto(Box::new(foto)), reloj(1000));
        r
    }

    #[test]
    fn la_aguja_avanza_sola() {
        let r = sonando();
        assert_eq!(r.posicion(1000), 10_100);
        assert_eq!(r.posicion(6000), 15_100);
        assert_eq!(r.posicion(9_999_999), 200_000, "no se pasa del final");
        assert_eq!(r.volumen, 65);
    }

    #[test]
    fn al_pausar_se_queda_donde_iba() {
        let mut r = sonando();
        assert_eq!(r.aplicar(Suceso::Marcha(Marcha::Pausada), reloj(5000)), Cambios::MARCHA);
        assert_eq!(r.posicion(5000), 14_100);
        assert_eq!(r.posicion(500_000), 14_100);
        r.aplicar(Suceso::Marcha(Marcha::Sonando), reloj(60_000));
        assert_eq!(r.posicion(61_000), 15_100);
    }

    #[test]
    fn una_hora_absurda_no_mueve_la_aguja() {
        let mut r = sonando();
        let ancla = Ancla { posicion_ms: 30_000, momento_ms: EPOCA + 999_999, velocidad: 1.0 };
        r.aplicar(Suceso::Posicion(ancla), reloj(2000));
        assert_eq!(r.posicion(2000), 30_000);
        r.aplicar(Suceso::Posicion(Ancla { momento_ms: 0, ..ancla }), reloj(3000));
        assert_eq!(r.posicion(3000), 30_000);
    }

    #[test]
    fn cambiar_de_cancion_vuelve_al_inicio() {
        let mut r = sonando();
        assert_eq!(r.aplicar(Suceso::Pista(Box::new(pista("b", 100_000))), reloj(2000)), Cambios::PISTA);
        assert_eq!(r.posicion(3000), 1000);
        assert_eq!(r.aplicar(Suceso::Pista(Box::new(pista("b", 100_000))), reloj(4000)), Cambios::default());
        assert_eq!(r.posicion(4000), 2000, "repetir el aviso no reinicia la aguja");
    }

    #[test]
    fn la_pausa_larga_apaga_el_motor_antes_de_los_diez_minutos() {
        let mut r = sonando();
        assert!(!r.pausa_larga(3_600_000), "sonando no se apaga nunca");
        r.aplicar(Suceso::Marcha(Marcha::Pausada), reloj(10_000));
        assert!(!r.pausa_larga(10_000 + PAUSA_LARGA_MS - 1));
        assert!(r.pausa_larga(10_000 + PAUSA_LARGA_MS));
        const { assert!(PAUSA_LARGA_MS < 600_000 && PAUSA_LARGA_MS > 540_000) };
        assert_eq!(r.proximo_control(10_000), PAUSA_LARGA_MS);

        // Pasar de pausada a detenida no estira el plazo; volver a sonar sí lo reinicia.
        r.aplicar(Suceso::Marcha(Marcha::Detenida), reloj(300_000));
        assert!(r.pausa_larga(10_000 + PAUSA_LARGA_MS));
        r.aplicar(Suceso::Marcha(Marcha::Sonando), reloj(400_000));
        r.aplicar(Suceso::Marcha(Marcha::Pausada), reloj(401_000));
        assert!(!r.pausa_larga(10_000 + PAUSA_LARGA_MS));
    }

    #[test]
    fn detecta_un_motor_atascado() {
        let mut r = sonando();
        // La canción termina en el instante 190 900; hay 10 segundos de gracia.
        assert!(!r.atascada(200_800));
        assert!(r.atascada(200_900));
        assert_eq!(r.proximo_control(1000), 199_900);

        r.aplicar(Suceso::Marcha(Marcha::Cargando), reloj(5000));
        assert!(!r.atascada(5000 + CARGA_MAXIMA_MS - 1));
        assert!(r.atascada(5000 + CARGA_MAXIMA_MS));

        r.aplicar(Suceso::Marcha(Marcha::Pausada), reloj(6000));
        assert!(!r.atascada(u64::MAX / 2), "en pausa no hay atasco");
    }

    #[test]
    fn el_retorno_sobrevive_al_disco() {
        let mut r = sonando();
        r.pista.autores =
            vec![Referencia { uri: "spotify:artist:x".into(), nombre: "Los \"Jaivas\"".into() }];
        r.pista.origen = Referencia { uri: "spotify:album:y".into(), nombre: "Alturas".into() };
        r.pista.caratula = "https://i.scdn.co/image/z".into();
        r.contexto = Referencia { uri: "spotify:playlist:p".into(), nombre: "Mi lista ñ".into() };
        r.opciones = Opciones { aleatorio: true, repetir: Repetir::Pista };
        let guardado = r.retorno(3000).unwrap();
        assert_eq!(guardado.posicion_ms, 12_100);

        let texto = guardado.a_json();
        let leido = Retorno::de_json(&mut Lector::nuevo(texto.as_bytes())).unwrap();
        assert_eq!(leido, guardado);

        let mut nueva = Reproduccion::nueva(40, 0);
        assert_eq!(nueva.retorno(0), None);
        nueva.recordar(&leido, 100);
        assert_eq!(nueva.posicion(9000), 12_100);
        assert!(!nueva.en_marcha());
    }

    #[test]
    fn un_motor_recien_encendido_no_borra_lo_recordado() {
        let mut r = Reproduccion::nueva(40, 0);
        let recordado = Retorno {
            pista: pista("a", 200_000),
            contexto: Referencia { uri: "spotify:playlist:p".into(), nombre: "Mi lista".into() },
            posicion_ms: 90_000,
            opciones: Opciones { aleatorio: true, repetir: Repetir::Lista },
        };
        r.recordar(&recordado, 0);
        let vacia = Foto { marcha: Marcha::Detenida, volumen: Some(25), ..Default::default() };
        r.aplicar(Suceso::Foto(Box::new(vacia)), reloj(1000));
        r.aplicar(Suceso::Contexto(Box::default()), reloj(1000));
        r.aplicar(Suceso::Opciones(Opciones::default()), reloj(1000));
        r.aplicar(Suceso::Posicion(Ancla::default()), reloj(1000));
        assert_eq!(r.retorno(2000), Some(recordado));
        assert_eq!(r.volumen, 25);
        assert!(r.conectado && !r.cargada(), "para seguir hay que volver a pedirla");
    }

    #[test]
    fn al_terminar_la_lista_queda_la_ultima_a_la_vista() {
        let mut r = sonando();
        assert!(r.cargada());
        r.aplicar(Suceso::Pista(Box::default()), reloj(191_000));
        r.aplicar(Suceso::Marcha(Marcha::Detenida), reloj(191_000));
        assert_eq!(r.pista.uri, "a");
        assert!(!r.cargada() && !r.en_marcha());
        r.aplicar(Suceso::Pista(Box::new(pista("b", 100_000))), reloj(200_000));
        assert!(r.cargada());
    }

    #[test]
    fn apagar_el_motor_conserva_la_cancion_a_la_vista() {
        let mut r = sonando();
        r.motor_apagado(5000);
        assert!(!r.conectado && !r.activo && !r.en_marcha());
        assert_eq!(r.posicion(99_000), 14_100);
        assert_eq!(r.pista.uri, "a");
    }
}
