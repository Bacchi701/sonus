//! La meta de memoria: qué se mide, cuánto se permite y cuánto dio la última vez.
//!
//! La app se mide sola en cada situación de la tabla y guarda el resultado, porque dos de las tres
//! ocurren con la ventana cerrada.

use super::json::{Escritor, Lector, Resultado};

const MB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Situacion {
    Ventana,
    Bandeja,
    Pausa,
}

impl Situacion {
    pub const TODAS: [Self; 3] = [Self::Ventana, Self::Bandeja, Self::Pausa];

    pub fn nombre(self) -> &'static str {
        match self {
            Self::Ventana => "Ventana abierta, con música",
            Self::Bandeja => "En la bandeja, con música",
            Self::Pausa => "En pausa más de 10 minutos",
        }
    }

    /// Máximo para la app y máximo en total, en megabytes.
    pub fn meta(self) -> (u32, u32) {
        match self {
            Self::Ventana => (15, 75),
            Self::Bandeja => (6, 66),
            Self::Pausa => (6, 6),
        }
    }

    fn clave(self) -> &'static str {
        match self {
            Self::Ventana => "ventana",
            Self::Bandeja => "bandeja",
            Self::Pausa => "pausa",
        }
    }
}

/// Memoria en un instante, en bytes. En los dos sistemas son los datos que cada proceso tiene en la RAM, sin las copias de lo
/// que está en el disco. En Windows es la columna Memoria del Administrador de tareas, que cuenta el conjunto de trabajo
/// privado. En Linux es menos que la del Monitor del sistema de Plasma, que incluye esas copias.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Medicion {
    pub app: u64,
    pub motor: u64,
    /// Segundos desde 1970.
    pub cuando: i64,
}

impl Medicion {
    pub fn total(&self) -> u64 {
        self.app + self.motor
    }

    pub fn cumple(&self, s: Situacion) -> bool {
        let (app, total) = s.meta();
        self.app <= app as u64 * MB && self.total() <= total as u64 * MB
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Consumo {
    pub ahora: Medicion,
    guardadas: [Option<Medicion>; 3],
}

impl Consumo {
    pub fn de(&self, s: Situacion) -> Option<Medicion> {
        self.guardadas[s as usize]
    }

    pub fn anotar(&mut self, s: Option<Situacion>, m: Medicion) {
        self.ahora = m;
        if let Some(s) = s {
            self.guardadas[s as usize] = Some(m);
        }
    }

    pub fn a_json(&self) -> String {
        let mut e = Escritor::nuevo();
        for s in Situacion::TODAS {
            if let Some(m) = self.de(s) {
                let m = Escritor::nuevo()
                    .numero("app", m.app as i64)
                    .numero("motor", m.motor as i64)
                    .numero("cuando", m.cuando)
                    .fin();
                e = e.crudo(s.clave(), &m);
            }
        }
        e.fin()
    }

    pub fn de_json(l: &mut Lector) -> Resultado<Self> {
        let mut c = Self::default();
        l.objeto(|l, clave| {
            let Some(s) = Situacion::TODAS.into_iter().find(|s| s.clave() == clave) else {
                return l.saltar();
            };
            let mut m = Medicion::default();
            l.objeto(|l, clave| {
                match clave {
                    "app" => m.app = l.numero()?.unwrap_or(0.0) as u64,
                    "motor" => m.motor = l.numero()?.unwrap_or(0.0) as u64,
                    "cuando" => m.cuando = l.numero()?.unwrap_or(0.0) as i64,
                    _ => l.saltar()?,
                }
                Ok(())
            })?;
            c.guardadas[s as usize] = Some(m);
            Ok(())
        })?;
        Ok(c)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_meta_es_la_que_se_pidio() {
        let m = |app, motor| Medicion { app: app * MB, motor: motor * MB, cuando: 0 };
        assert!(m(15, 60).cumple(Situacion::Ventana));
        assert!(!m(16, 10).cumple(Situacion::Ventana), "la app tiene su propio tope");
        assert!(!m(10, 66).cumple(Situacion::Ventana));
        assert!(m(6, 60).cumple(Situacion::Bandeja));
        assert!(!m(6, 61).cumple(Situacion::Bandeja));
        assert!(m(6, 0).cumple(Situacion::Pausa));
        assert!(!m(3, 4).cumple(Situacion::Pausa));
    }

    #[test]
    fn se_guarda_y_se_lee() {
        let mut c = Consumo::default();
        c.anotar(
            Some(Situacion::Bandeja),
            Medicion { app: 3_000_000, motor: 40_000_000, cuando: 1_798_000_000 },
        );
        c.anotar(None, Medicion::default());
        let texto = c.a_json();
        let leido = Consumo::de_json(&mut Lector::nuevo(texto.as_bytes())).unwrap();
        assert_eq!(leido.de(Situacion::Bandeja), c.de(Situacion::Bandeja));
        assert_eq!(leido.de(Situacion::Pausa), None);
    }
}
