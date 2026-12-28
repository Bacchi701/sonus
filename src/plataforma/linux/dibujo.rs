//! Pinta la escena en los píxeles de la ventana. Las figuras las hace el núcleo y las letras, `letras`.

use super::letras::Letras;
use crate::nucleo::escena::{Fuente, Medidor, Trazada};
use crate::nucleo::geometria::{Color, Rect};
use crate::nucleo::lienzo::Lienzo;
use crate::nucleo::pantalla::Escena;

/// Lo que hace falta para dibujar a una escala.
pub struct Taller {
    pub letras: Letras,
}

impl Taller {
    /// `None` si en el equipo no hay ninguna letra que sirva.
    pub fn nuevo(escala: f32) -> Option<Self> {
        Some(Self { letras: Letras::nuevas(escala)? })
    }

    /// Dibuja la parte `sucia` de la escena en `pixeles`, que representan la `zona` de la ventana.
    pub fn pintar(&self, pixeles: &mut [Color], zona: Rect, escena: &Escena, sucia: Rect) {
        let sucia = sucia.cruce(&zona);
        let mut lienzo = Lienzo::nuevo(pixeles, zona);
        let mut recorte = zona;
        for t in &escena.trazadas {
            if let Trazada::Recorte(r) = t {
                recorte = *r;
                continue;
            }
            let visible = recorte.cruce(&sucia);
            if visible.vacio() || t.caja().is_some_and(|c| !c.toca(&visible)) {
                continue;
            }
            if let Trazada::Texto { r, texto, fuente, color, lado } = t {
                lienzo.recortar(visible.cruce(r));
                self.letras.escribir(&mut lienzo, *r, texto, *fuente, *color, *lado);
            } else {
                lienzo.recortar(visible);
                t.pintar(&mut lienzo);
            }
        }
    }
}

impl Medidor for Taller {
    fn ancho(&self, texto: &str, fuente: Fuente) -> i32 {
        self.letras.ancho(texto, fuente)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::nucleo::ajustes::Ajustes;
    use crate::nucleo::app::App;
    use crate::nucleo::distribucion::Medidas;
    use crate::nucleo::pantalla::componer;
    use crate::nucleo::reproduccion::Reloj;
    use crate::nucleo::tema;

    /// Pintar por pedazos, en cualquier orden, tiene que dejar lo mismo que pintar de una vez.
    #[test]
    fn los_pedazos_calzan() {
        let reloj = Reloj { mono: 5000, epoca: 1_798_300_000_000 };
        let m = Medidas { an: 720, al: 560, escala: 1.25 };
        let mut app = App::nueva(Ajustes::default(), false, false, reloj);
        app.abrir_ventana(m, reloj);
        let taller = Taller::nuevo(m.escala).expect("hace falta fontconfig y una letra instalada");
        let escena = componer(&app, &tema::OSCURO, &taller, reloj).unwrap();
        // La ventana lleva encima una barra propia: esa parte del búfer no es de la escena.
        let zona = Rect::nuevo(0, -30, m.an, m.al + 30);
        let nuevo = || vec![0x00FF00; (zona.an * zona.al) as usize];
        let mut entera = nuevo();
        taller.pintar(&mut entera, zona, &escena, Rect::nuevo(0, 0, m.an, m.al));
        assert!(entera[..30 * 720].iter().all(|p| *p == 0x00FF00));
        assert!(entera[30 * 720..].iter().all(|p| *p != 0x00FF00), "queda algo sin pintar");

        let mut partes = nuevo();
        for y in (0..m.al).rev().step_by(37) {
            for x in (0..m.an).step_by(101) {
                taller.pintar(&mut partes, zona, &escena, Rect::nuevo(x, y - 36, 101, 37));
            }
        }
        assert!(entera == partes);
    }

    #[test]
    #[ignore]
    fn muestra() {
        use crate::nucleo::escena::Lado;
        for escala in [1.0_f32, 1.25, 2.0] {
            let taller = Taller::nuevo(escala).unwrap();
            let p = |n: i32| (n as f32 * escala).round() as i32;
            let (an, al) = (p(700), p(420));
            let mut pixeles = vec![0xFFFFFF; (an * al) as usize];
            let mut l = Lienzo::nuevo(&mut pixeles, Rect::nuevo(0, 0, an, al));
            l.rellenar(Rect::nuevo(an / 2, 0, an / 2, al), 0x101010);
            let textos = [
                "Violeta Parra – Gracias a la vida",
                "El derecho de vivir en paz, ñandú, ÁÉÍÓÚ",
                "夜に駆ける YOASOBI 🔥 lofi 👨‍👩‍👧‍👦 🇨🇱 ❤️ ★ ♥",
                "방탄소년단 (BTS) 月亮代表我的心",
                "שלום abc مرحبا بالعالم 123",
                "Поехали Ελληνικά ไทย हिन्दी",
                "Este texto es demasiado largo para la columna donde va escrito y termina en puntos",
            ];
            for (lado, color) in [(0, 0x111111), (1, 0xF2F2F2)] {
                let mut y = 6;
                for f in Fuente::TODAS {
                    for t in &textos[..if f == Fuente::Cuerpo { 7 } else { 3 }] {
                        let r = Rect::nuevo(p(10 + 350 * lado), p(y), p(330), p(f.renglon()));
                        l.recortar(r);
                        taller.letras.escribir(&mut l, r, t, f, color, Lado::Izquierda);
                        y += f.renglon();
                    }
                }
            }
            let bytes: Vec<u8> =
                pixeles.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let mut salida = format!("P6 {an} {al} 255\n").into_bytes();
            salida.extend(bytes);
            std::fs::write(format!("{}-{escala}.ppm", std::env::var("MUESTRA").unwrap()), salida).unwrap();
        }
    }
}
