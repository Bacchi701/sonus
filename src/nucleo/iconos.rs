//! Iconos dibujados por la app, en una cuadrícula de 24 por 24.

use super::lienzo::Trazo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icono {
    Reproducir,
    Pausa,
    Siguiente,
    Anterior,
    Aleatorio,
    Repetir,
    RepetirPista,
    Guardar,
    Disco,
    Hecho,
    Cola,
    Altavoz,
    Silencio,
    Lupa,
    Atras,
    Ajustes,
    Cerrar,
    Nota,
    Persona,
    /// Marca de Spotify, obligatoria junto a su contenido. Viene de Simple Icons (CC0).
    Spotify,
    /// Partes del chincol, el pájaro de la app.
    PajaroCuerpo,
    PajaroCollar,
    PajaroPico,
    PajaroOjo,
}

const GROSOR: f32 = 1.9;

const SPOTIFY: &str = "M12 0C5.4 0 0 5.4 0 12s5.4 12 12 12 12-5.4 12-12S18.66 0 12 0zm5.521 17.34c-.24.359-.66.48-1.021.24-2.82-1.74-6.36-2.101-10.561-1.141-.418.122-.779-.179-.899-.539-.12-.421.18-.78.54-.9 4.56-1.021 8.52-.6 11.64 1.32.42.18.479.659.301 1.02zm1.44-3.3c-.301.42-.841.6-1.262.3-3.239-1.98-8.159-2.58-11.939-1.38-.479.12-1.02-.12-1.14-.6-.12-.48.12-1.021.6-1.141C9.6 9.9 15 10.561 18.72 12.84c.361.181.54.78.241 1.2zm.12-3.36C15.24 8.4 8.82 8.16 5.16 9.301c-.6.179-1.2-.181-1.38-.721-.18-.601.18-1.2.72-1.381 4.26-1.26 11.28-1.02 15.721 1.621.539.3.719 1.02.419 1.56-.299.421-1.02.599-1.559.3z";

impl Icono {
    pub fn trazo(self) -> Trazo {
        let t = Trazo::nuevo();
        let altavoz = [(3.5, 9.2), (7.5, 9.2), (12.5, 5.0), (12.5, 19.0), (7.5, 14.8), (3.5, 14.8)];
        match self {
            Self::Reproducir => t.poligono(&[(7.5, 4.5), (20.0, 12.0), (7.5, 19.5)]),
            Self::Pausa => t.poligono(&caja(6.5, 5.0, 4.0, 14.0)).poligono(&caja(13.5, 5.0, 4.0, 14.0)),
            Self::Siguiente => {
                t.poligono(&[(5.0, 5.5), (15.5, 12.0), (5.0, 18.5)]).poligono(&caja(16.5, 5.5, 2.5, 13.0))
            }
            Self::Anterior => {
                t.poligono(&[(19.0, 5.5), (8.5, 12.0), (19.0, 18.5)]).poligono(&caja(5.0, 5.5, 2.5, 13.0))
            }
            Self::Aleatorio => t
                .linea(&[(3.0, 7.0), (7.0, 7.0), (14.5, 17.0), (20.0, 17.0)], GROSOR)
                .linea(&[(3.0, 17.0), (7.0, 17.0), (9.4, 13.8)], GROSOR)
                .linea(&[(12.1, 10.2), (14.5, 7.0), (20.0, 7.0)], GROSOR)
                .linea(&[(17.6, 4.4), (20.4, 7.0), (17.6, 9.6)], GROSOR)
                .linea(&[(17.6, 14.4), (20.4, 17.0), (17.6, 19.6)], GROSOR),
            Self::Repetir => repetir(t),
            Self::RepetirPista => repetir(t).linea(&[(10.6, 10.6), (12.3, 9.6), (12.3, 14.4)], 1.7),
            Self::Guardar => t
                .arco(12.0, 12.0, 8.6, 0.0, 360.0, 1.8)
                .linea(&[(12.0, 8.0), (12.0, 16.0)], 1.8)
                .linea(&[(8.0, 12.0), (16.0, 12.0)], 1.8),
            Self::Disco => t.circulo(12.0, 12.0, 9.5),
            Self::Hecho => t.linea(&[(7.6, 12.4), (10.8, 15.6), (16.6, 9.0)], 2.1),
            Self::Cola => t
                .linea(&[(4.0, 6.5), (20.0, 6.5)], GROSOR)
                .linea(&[(4.0, 12.0), (12.5, 12.0)], GROSOR)
                .linea(&[(4.0, 17.5), (12.5, 17.5)], GROSOR)
                .poligono(&[(15.5, 11.0), (21.5, 14.75), (15.5, 18.5)]),
            Self::Altavoz => t
                .poligono(&altavoz)
                .arco(12.5, 12.0, 4.0, -42.0, 42.0, 1.7)
                .arco(12.5, 12.0, 7.6, -42.0, 42.0, 1.7),
            Self::Silencio => t
                .poligono(&altavoz)
                .linea(&[(15.8, 9.4), (21.0, 14.6)], 1.7)
                .linea(&[(21.0, 9.4), (15.8, 14.6)], 1.7),
            Self::Lupa => t.arco(10.5, 10.5, 6.0, 0.0, 360.0, GROSOR).linea(&[(15.0, 15.0), (20.0, 20.0)], 2.2),
            Self::Atras => t.linea(&[(14.5, 5.5), (8.0, 12.0), (14.5, 18.5)], 2.1),
            Self::Ajustes => t
                .linea(&[(4.0, 6.5), (20.0, 6.5)], 1.7)
                .linea(&[(4.0, 12.0), (20.0, 12.0)], 1.7)
                .linea(&[(4.0, 17.5), (20.0, 17.5)], 1.7)
                .circulo(9.0, 6.5, 2.7)
                .circulo(15.5, 12.0, 2.7)
                .circulo(7.5, 17.5, 2.7),
            Self::Cerrar => t.linea(&[(6.5, 6.5), (17.5, 17.5)], GROSOR).linea(&[(17.5, 6.5), (6.5, 17.5)], GROSOR),
            Self::Nota => t.circulo(8.7, 17.2, 3.1).linea(&[(10.9, 17.0), (10.9, 5.2), (17.5, 7.6)], 1.9),
            Self::Persona => t.circulo(12.0, 8.4, 3.9).poligono(&[
                (4.6, 20.0),
                (5.2, 17.0),
                (7.0, 14.9),
                (9.4, 13.9),
                (14.6, 13.9),
                (17.0, 14.9),
                (18.8, 17.0),
                (19.4, 20.0),
            ]),
            Self::Spotify => t.svg(SPOTIFY),
            Self::PajaroCuerpo => t
                // Cola, cuerpo, cabeza y el copete que lo distingue.
                .poligono(&[(6.2, 12.6), (1.6, 19.6), (4.4, 20.4), (9.6, 18.4)])
                .svg("M5.2 14.4C5.2 9.8 8.6 7.6 12.4 7.4L18.2 10.2C18.6 15.2 15.6 19 11.2 19 7.6 19 5.2 17.2 5.2 14.4z")
                .circulo(15.4, 7.9, 3.7)
                .svg("M12.2 6.6C12 4.4 11.4 2.8 10.4 1.6 13.4 1.8 16.2 2.8 17.6 5z"),
            Self::PajaroCollar => t.svg("M9.6 8.2C11.8 10.8 15 12 18.4 11.4L18.1 13.4C13.9 14 10.2 12.2 7.8 9.4z"),
            Self::PajaroPico => t.poligono(&[(18.7, 6.4), (22.6, 8.5), (18.6, 9.7)]),
            Self::PajaroOjo => t.circulo(16.4, 7.3, 0.85),
        }
    }
}

fn caja(x: f32, y: f32, an: f32, al: f32) -> [(f32, f32); 4] {
    [(x, y), (x + an, y), (x + an, y + al), (x, y + al)]
}

fn repetir(t: Trazo) -> Trazo {
    t.linea(&[(4.6, 11.6), (4.6, 9.6), (5.4, 7.8), (7.2, 7.0), (19.4, 7.0)], GROSOR)
        .linea(&[(16.8, 4.4), (19.6, 7.0), (16.8, 9.6)], GROSOR)
        .linea(&[(19.4, 12.4), (19.4, 14.4), (18.6, 16.2), (16.8, 17.0), (4.6, 17.0)], GROSOR)
        .linea(&[(7.2, 14.4), (4.4, 17.0), (7.2, 19.6)], GROSOR)
}
