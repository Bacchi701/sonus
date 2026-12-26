//! El avance de la canción: qué segundo corresponde a cada punto de la barra.

/// Un tramo horizontal que representa la duración completa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Avance {
    pub x: i32,
    pub ancho: i32,
    pub duracion_ms: u32,
}

impl Avance {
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
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn va_y_vuelve() {
        let avance = Avance { x: 88, ancho: 892, duracion_ms: 222_000 };
        for ms in [0, 1000, 60_000, 111_111, 222_000] {
            let error = avance.ms_de(avance.x_de(ms)).abs_diff(ms);
            assert!(error <= 222_000 / 892 + 1, "{ms}: {error}");
        }
        assert_eq!(avance.ms_de(-500), 0);
        assert_eq!(avance.ms_de(5000), 222_000);
        assert_eq!(Avance::default().ms_de(10), 0);
        assert_eq!(Avance::default().x_de(10), 0);
    }
}
