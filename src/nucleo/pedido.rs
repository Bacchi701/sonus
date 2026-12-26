//! Poner a sonar justo la canción elegida, aunque el motor se equivoque.
//!
//! Soloist es nuevo y a veces abre una lista por la primera canción en vez de la pedida, o no logra
//! cargar «Canciones que te gustan». Un pedido vigila qué empieza a sonar y, si no es lo pedido,
//! prueba de otra manera: primero la lista, después las canciones sueltas, y al final solo esa.
//!
//! Lo que ya suena en otro dispositivo se trae tal como va, y solo si no resulta se vuelve a pedir.

use super::rutas::{Desde, Que};
use super::soloist::Marcha;

/// Tiempo para que el motor empiece con la canción correcta.
const PLAZO_MS: u64 = 9_000;
/// Al cambiar de lista el motor avisa primero de la canción anterior; se le da este respiro.
const RESPIRO_MS: u64 = 2_500;
/// Canciones sueltas que se mandan como máximo en un pedido.
pub const SUELTAS_MAXIMO: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// Pasar a este equipo lo que suena en otro.
    Traer,
    Lista,
    Sueltas,
    Directa,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accion {
    Traer,
    /// Pedirlo por la Web API.
    WebApi(Que),
    /// Pedirle al motor solo esta canción.
    Motor(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Veredicto {
    Esperar,
    Logrado,
    Reintentar,
    Rendirse,
}

#[derive(Debug, Clone)]
pub struct Pedido {
    pub pista: Option<String>,
    /// Nombre de la canción. A veces Spotify la cambia por otra edición con distinta dirección, y sin
    /// esto parecería que suena algo que no se pidió.
    pub titulo: String,
    pub contexto: Option<String>,
    /// Si no se eligió canción, por cuál empezar.
    pub posicion_en_lista: Option<u32>,
    /// La canción elegida y las que siguen, tal como estaban en pantalla.
    pub sueltas: Vec<String>,
    pub posicion_ms: u32,
    via: Via,
    enviado: Option<u64>,
}

impl Pedido {
    pub fn nuevo(
        contexto: Option<String>,
        pista: Option<String>,
        sueltas: Vec<String>,
        posicion_ms: u32,
    ) -> Self {
        let mut p = Self {
            pista,
            titulo: String::new(),
            contexto,
            posicion_en_lista: None,
            sueltas,
            posicion_ms,
            via: Via::Directa,
            enviado: None,
        };
        p.via = p.primera_via();
        p
    }

    fn primera_via(&self) -> Via {
        if self.contexto.is_some() {
            Via::Lista
        } else if self.sueltas.len() > 1 {
            Via::Sueltas
        } else {
            Via::Directa
        }
    }

    /// Antes de empezar nada, prueba con traer lo que suena en el otro dispositivo.
    pub fn trayendo(mut self) -> Self {
        self.via = Via::Traer;
        self
    }

    pub fn con_titulo(mut self, titulo: &str) -> Self {
        self.titulo = titulo.into();
        self
    }

    pub fn via(&self) -> Via {
        self.via
    }

    /// Qué hay que hacer ahora para cumplirlo.
    pub fn accion(&self) -> Accion {
        match (self.via, &self.contexto, &self.pista) {
            (Via::Traer, _, _) => Accion::Traer,
            (Via::Lista, Some(uri), pista) => {
                let desde = match (pista, self.posicion_en_lista) {
                    (Some(pista), _) => Desde::Pista(pista.clone()),
                    (None, Some(n)) => Desde::Posicion(n),
                    (None, None) => Desde::Comienzo,
                };
                Accion::WebApi(Que::Contexto { uri: uri.clone(), desde })
            }
            (Via::Sueltas, _, _) if !self.sueltas.is_empty() => {
                Accion::WebApi(Que::Sueltas(self.sueltas.clone()))
            }
            (_, _, Some(pista)) => Accion::Motor(pista.clone()),
            (_, contexto, None) => Accion::Motor(contexto.clone().unwrap_or_default()),
        }
    }

    pub fn enviado(&mut self, ahora: u64) {
        self.enviado = Some(ahora);
    }

    /// Se olvida lo intentado: el motor se reinició.
    pub fn volver_a_empezar(&mut self) {
        self.enviado = None;
        self.via = self.primera_via();
    }

    pub fn se_envio(&self) -> bool {
        self.enviado.is_some()
    }

    /// Pasa a la manera siguiente. Falso si no quedan.
    pub fn siguiente_via(&mut self) -> bool {
        self.enviado = None;
        self.via = match self.via {
            Via::Traer => self.primera_via(),
            Via::Lista if !self.sueltas.is_empty() => Via::Sueltas,
            Via::Lista | Via::Sueltas => Via::Directa,
            Via::Directa => return false,
        };
        // Si solo se pidió la lista, sin canción concreta, abrirla en el motor ya es lo último.
        true
    }

    /// Compara lo que suena en este equipo con lo pedido.
    pub fn revisar(&self, pista_actual: &str, titulo_actual: &str, marcha: Marcha, ahora: u64) -> Veredicto {
        let Some(enviado) = self.enviado else { return Veredicto::Esperar };
        let pasado = ahora.saturating_sub(enviado);
        let sonando = marcha.corre() && !pista_actual.is_empty();
        let correcta = match &self.pista {
            // Mientras viaja, el otro dispositivo pudo pasar a la siguiente.
            _ if self.via == Via::Traer => true,
            Some(pedida) => pedida == pista_actual || !self.titulo.is_empty() && self.titulo == titulo_actual,
            None => true,
        };
        if marcha == Marcha::Sonando && correcta && (self.pista.is_some() || pasado >= RESPIRO_MS) {
            return Veredicto::Logrado;
        }
        if sonando && correcta && pasado >= PLAZO_MS {
            // Es la pedida y le cuesta cargar. Volver a pedirla sería empezar de cero.
            return Veredicto::Logrado;
        }
        let equivocada = sonando && !correcta && pasado >= RESPIRO_MS;
        if equivocada || pasado >= PLAZO_MS {
            return if self.via == Via::Directa { Veredicto::Rendirse } else { Veredicto::Reintentar };
        }
        Veredicto::Esperar
    }

    /// Milisegundos hasta la próxima revisión.
    pub fn proxima_revision(&self, ahora: u64) -> Option<u64> {
        let pasado = ahora.saturating_sub(self.enviado?);
        Some(if pasado < RESPIRO_MS { RESPIRO_MS - pasado } else { PLAZO_MS.saturating_sub(pasado).max(200) })
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn pedido() -> Pedido {
        Pedido::nuevo(Some("lista".into()), Some("c".into()), vec!["c".into(), "d".into()], 0)
    }

    #[test]
    fn si_suena_la_pedida_termina() {
        let mut p = pedido();
        assert_eq!(
            p.accion(),
            Accion::WebApi(Que::Contexto { uri: "lista".into(), desde: Desde::Pista("c".into()) })
        );
        assert_eq!(p.revisar("x", "", Marcha::Sonando, 0), Veredicto::Esperar, "todavía no se envió");
        p.enviado(1000);
        assert_eq!(p.revisar("vieja", "", Marcha::Sonando, 1500), Veredicto::Esperar);
        assert_eq!(p.revisar("c", "", Marcha::Cargando, 1800), Veredicto::Esperar);
        assert_eq!(p.revisar("c", "", Marcha::Sonando, 2000), Veredicto::Logrado);
    }

    #[test]
    fn si_abre_por_la_primera_prueba_con_las_sueltas_y_despues_directo() {
        let mut p = pedido();
        p.enviado(0);
        assert_eq!(p.revisar("a", "", Marcha::Sonando, 3000), Veredicto::Reintentar);
        assert!(p.siguiente_via());
        assert_eq!(p.accion(), Accion::WebApi(Que::Sueltas(vec!["c".into(), "d".into()])));
        p.enviado(3000);
        assert_eq!(p.revisar("", "", Marcha::Detenida, 6000), Veredicto::Esperar);
        assert_eq!(p.revisar("", "", Marcha::Detenida, 12_000), Veredicto::Reintentar);
        assert!(p.siguiente_via());
        assert_eq!(p.accion(), Accion::Motor("c".into()));
        p.enviado(12_000);
        assert_eq!(p.revisar("", "", Marcha::Detenida, 30_000), Veredicto::Rendirse);
        assert!(!p.siguiente_via());
    }

    #[test]
    fn si_la_pedida_tarda_en_cargar_se_la_espera() {
        let mut p = pedido();
        p.enviado(0);
        assert_eq!(p.revisar("c", "", Marcha::Cargando, PLAZO_MS - 1), Veredicto::Esperar);
        assert_eq!(p.revisar("c", "", Marcha::Cargando, PLAZO_MS), Veredicto::Logrado);
        assert_eq!(p.revisar("a", "", Marcha::Cargando, PLAZO_MS), Veredicto::Reintentar);
    }

    #[test]
    fn traer_acepta_la_cancion_que_venga_y_si_no_llega_la_pide() {
        let mut p = pedido().trayendo();
        assert_eq!(p.accion(), Accion::Traer);
        p.enviado(0);
        assert_eq!(p.revisar("c", "", Marcha::Pausada, 3000), Veredicto::Esperar, "sigue en el otro");
        assert_eq!(p.revisar("d", "", Marcha::Sonando, 3500), Veredicto::Logrado);
        assert_eq!(p.revisar("c", "", Marcha::Pausada, PLAZO_MS), Veredicto::Reintentar);
        assert!(p.siguiente_via() && !p.se_envio());
        assert_eq!(p.via(), Via::Lista);
        let mut sola = Pedido::nuevo(None, Some("c".into()), vec!["c".into()], 0).trayendo();
        assert!(sola.siguiente_via());
        assert_eq!(sola.accion(), Accion::Motor("c".into()));
    }

    #[test]
    fn otra_edicion_de_la_misma_cancion_vale() {
        let mut p = pedido().con_titulo("Gracias a la vida");
        p.enviado(0);
        assert_eq!(p.revisar("otra", "Gracias a la vida", Marcha::Sonando, 3000), Veredicto::Logrado);
        assert_eq!(p.revisar("otra", "Volver a los 17", Marcha::Sonando, 3000), Veredicto::Reintentar);
    }

    #[test]
    fn abrir_una_lista_sin_elegir_cancion() {
        let mut p = Pedido::nuevo(Some("album".into()), None, vec![], 0);
        p.enviado(0);
        assert_eq!(p.revisar("vieja", "", Marcha::Sonando, 500), Veredicto::Esperar);
        assert_eq!(p.revisar("cualquiera", "", Marcha::Sonando, 2600), Veredicto::Logrado);
        assert!(p.siguiente_via());
        assert_eq!(p.accion(), Accion::Motor("album".into()));
    }

    #[test]
    fn una_sola_cancion_va_directa_al_motor() {
        let p = Pedido::nuevo(None, Some("c".into()), vec!["c".into()], 0);
        assert_eq!(p.via(), Via::Directa);
        assert_eq!(p.accion(), Accion::Motor("c".into()));
    }

    #[test]
    fn revisa_solo_cuando_hace_falta() {
        let mut p = pedido();
        assert_eq!(p.proxima_revision(0), None);
        p.enviado(100);
        assert_eq!(p.proxima_revision(100), Some(RESPIRO_MS));
        assert_eq!(p.proxima_revision(100 + RESPIRO_MS), Some(PLAZO_MS - RESPIRO_MS));
        assert_eq!(p.proxima_revision(1_000_000), Some(200));
    }
}
