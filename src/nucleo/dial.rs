//! El dial: la barra de avance dibujada como la escala de una radio.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Raya {
    Corta,
    Media,
    Larga,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marca {
    pub x: i32,
    pub ms: u32,
    pub raya: Raya,
    /// Minuto que se escribe encima.
    pub minuto: Option<u32>,
}

/// Una escala horizontal que representa la duración completa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Dial {
    pub x: i32,
    pub ancho: i32,
    pub duracion_ms: u32,
}

/// Separación entre rayas, en segundos.
const PASOS: [u32; 9] = [10, 30, 60, 120, 300, 600, 900, 1800, 3600];

impl Dial {
    pub fn x_de(&self, ms: u32) -> i32 {
        if self.duracion_ms == 0 {
            return self.x;
        }
        let ms = ms.min(self.duracion_ms) as i64;
        self.x + ((ms * self.ancho as i64 + self.duracion_ms as i64 / 2) / self.duracion_ms as i64) as i32
    }

    pub fn ms_de(&self, x: i32) -> u32 {
        if self.ancho <= 0 {
            return 0;
        }
        let dentro = (x - self.x).clamp(0, self.ancho) as i64;
        (dentro * self.duracion_ms as i64 / self.ancho as i64) as u32
    }

    /// Las rayas se separan más cuanto más larga es la pieza, para que un programa de dos horas se
    /// lea igual de bien que una canción.
    pub fn marcas(&self, escala: f32) -> Vec<Marca> {
        let segundos = self.duracion_ms / 1000;
        if segundos == 0 || self.ancho <= 0 {
            return Vec::new();
        }
        let puntos_por_segundo = self.ancho as f32 / (self.duracion_ms as f32 / 1000.0) / escala;
        let paso_minimo = |separacion: f32| {
            PASOS.iter().copied().find(|p| *p as f32 * puntos_por_segundo >= separacion).unwrap_or(7200)
        };
        let fino = paso_minimo(6.0);
        // El número va en minutos enteros y tiene que caer sobre una raya.
        let numerado = PASOS
            .iter()
            .copied()
            .find(|p| *p >= 60 && p % fino == 0 && *p as f32 * puntos_por_segundo >= 34.0)
            .unwrap_or(7200);
        let medio = numerado / 2;
        (0..=segundos / fino)
            .map(|i| {
                let s = i * fino;
                let raya = if s % numerado == 0 {
                    Raya::Larga
                } else if s % medio == 0 {
                    Raya::Media
                } else {
                    Raya::Corta
                };
                let minuto = (raya == Raya::Larga && s > 0).then_some(s / 60);
                Marca { x: self.x_de(s * 1000), ms: s * 1000, raya, minuto }
            })
            .collect()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn una_cancion_tiene_una_raya_cada_diez_segundos() {
        let dial = Dial { x: 20, ancho: 880, duracion_ms: 222_000 };
        let marcas = dial.marcas(1.0);
        assert_eq!(marcas.len(), 23);
        assert_eq!(marcas.iter().filter_map(|m| m.minuto).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(marcas[3].raya, Raya::Media);
        assert_eq!(marcas[6].raya, Raya::Larga);
        assert_eq!(marcas[0].x, 20);
        assert!(marcas.iter().all(|m| m.x <= 900));
    }

    #[test]
    fn lo_largo_no_se_amontona() {
        for (minutos, ancho, escala) in
            [(1, 300, 1.0), (12, 300, 1.0), (75, 880, 1.0), (240, 420, 1.5), (900, 300, 1.0)]
        {
            let dial = Dial { x: 0, ancho, duracion_ms: minutos * 60_000 };
            let marcas = dial.marcas(escala);
            let numeros: Vec<i32> = marcas.iter().filter(|m| m.minuto.is_some()).map(|m| m.x).collect();
            assert!(marcas.windows(2).all(|p| (p[1].x - p[0].x) as f32 >= 5.0 * escala), "{minutos} min");
            assert!(numeros.windows(2).all(|p| (p[1] - p[0]) as f32 >= 33.0 * escala), "{minutos} min");
        }
    }

    #[test]
    fn la_aguja_va_y_vuelve() {
        let dial = Dial { x: 64, ancho: 852, duracion_ms: 222_000 };
        for ms in [0, 1000, 60_000, 111_111, 222_000] {
            let error = dial.ms_de(dial.x_de(ms)).abs_diff(ms);
            assert!(error <= 222_000 / 852 + 1, "{ms}: {error}");
        }
        assert_eq!(dial.ms_de(-500), 0);
        assert_eq!(dial.ms_de(5000), 222_000);
        assert_eq!(Dial::default().ms_de(10), 0);
        assert_eq!(Dial::default().x_de(10), 0);
        assert!(Dial::default().marcas(1.0).is_empty());
    }
}
