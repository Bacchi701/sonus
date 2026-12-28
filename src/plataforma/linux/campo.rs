//! El campo de texto: lo escrito, el cursor y lo elegido. En Windows es un control del sistema.

use super::letras::{Letras, Linea, corte_anterior, corte_siguiente};
use crate::nucleo::escena::{Fuente, Lado};
use crate::nucleo::geometria::{Rect, mezclar};
use crate::nucleo::lienzo::Lienzo;
use crate::nucleo::tema::Tema;

const MAXIMO: usize = 512;
const TAPADO: &str = "●";
const FUENTE: Fuente = Fuente::Cuerpo;

/// Hasta dónde llega un movimiento o un borrado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adonde {
    Antes,
    Despues,
    PalabraAntes,
    PalabraDespues,
    Inicio,
    Fin,
}

/// Lo escrito tal como se ve.
struct Vista {
    linea: Linea,
    /// Lugares del cursor: byte de `texto` y distancia al comienzo, en 64 avos de píxel.
    paradas: Vec<(usize, i32)>,
}

#[derive(Default)]
pub struct Edicion {
    texto: String,
    cursor: usize,
    /// El otro extremo de lo elegido. Igual al cursor si no hay nada elegido.
    ancla: usize,
    secreto: bool,
    /// Cuánto quedó fuera por la izquierda, en 64 avos de píxel.
    corrida: i32,
    vista: Option<Vista>,
}

impl Edicion {
    /// Cambia todo el texto y deja el cursor al final.
    pub fn poner(&mut self, texto: &str, secreto: bool) {
        *self = Self { secreto, ..Self::default() };
        self.escribir(texto);
    }

    pub fn texto(&self) -> &str {
        &self.texto
    }

    /// Escribe en el cursor, encima de lo elegido. Verdadero si algo cambió.
    pub fn escribir(&mut self, texto: &str) -> bool {
        let limpio: Vec<&str> = texto.split(|c: char| c.is_control()).filter(|t| !t.is_empty()).collect();
        let (desde, hasta) = self.extremos();
        let quedan =
            MAXIMO.saturating_sub(self.texto.chars().count() - self.texto[desde..hasta].chars().count());
        let nuevo: String = limpio.join(" ").chars().take(quedan).collect();
        if nuevo.is_empty() {
            return false;
        }
        self.reemplazar(desde, hasta, &nuevo);
        true
    }

    /// Borra lo elegido, o desde el cursor hasta `adonde`. Verdadero si algo cambió.
    pub fn borrar(&mut self, adonde: Adonde) -> bool {
        let (mut desde, mut hasta) = self.extremos();
        if desde == hasta {
            let otro = self.lugar(adonde);
            (desde, hasta) = (self.cursor.min(otro), self.cursor.max(otro));
        }
        if desde < hasta {
            self.reemplazar(desde, hasta, "");
        }
        desde < hasta
    }

    pub fn mover(&mut self, adonde: Adonde, eligiendo: bool) {
        let (desde, hasta) = self.extremos();
        self.cursor = match adonde {
            Adonde::Antes if desde < hasta && !eligiendo => desde,
            Adonde::Despues if desde < hasta && !eligiendo => hasta,
            _ => self.lugar(adonde),
        };
        if !eligiendo {
            self.ancla = self.cursor;
        }
    }

    pub fn elegir_todo(&mut self) {
        (self.ancla, self.cursor) = (0, self.texto.len());
    }

    /// Lo que se puede copiar. Una clave no se copia.
    pub fn elegido(&self) -> Option<&str> {
        let (desde, hasta) = self.extremos();
        (desde < hasta && !self.secreto).then(|| &self.texto[desde..hasta])
    }

    /// Lleva el cursor a la letra más cercana a `x`, en píxeles desde el borde del campo.
    pub fn pulsar(&mut self, letras: &Letras, x: i32, eligiendo: bool) {
        self.cursor = self.cercana(letras, x);
        if !eligiendo {
            self.ancla = self.cursor;
        }
    }

    pub fn elegir_palabra(&mut self, letras: &Letras, x: i32) {
        let aqui = self.cercana(letras, x);
        let separa = |c: char| c == ' ' && !self.secreto;
        self.ancla = self.texto[..aqui].rfind(separa).map_or(0, |i| i + 1);
        self.cursor = self.texto[aqui..].find(separa).map_or(self.texto.len(), |i| aqui + i);
    }

    /// Hay que volver a medir: cambió la escala.
    pub fn olvidar_medidas(&mut self) {
        self.vista = None;
    }

    /// Dibuja en la parte `visible` del campo, que ocupa `r`. Quien llama ya pintó el fondo.
    pub fn pintar(
        &mut self,
        lienzo: &mut Lienzo,
        letras: &Letras,
        r: Rect,
        visible: Rect,
        tema: &Tema,
        sugerencia: &str,
        cursor: bool,
    ) {
        lienzo.recortar(visible.cruce(&r));
        let grosor = (r.al / 20).max(1);
        let (desde, hasta) = self.extremos();
        let ancho = self.vista(letras).linea.ancho;
        let x_del_cursor = self.distancia(letras, self.cursor);
        // Que el cursor se vea, y que no quede un hueco mientras haya texto escondido.
        let caben = (r.an - grosor).max(0) * 64;
        self.corrida = self.corrida.clamp(x_del_cursor - caben, x_del_cursor).min(ancho - caben).max(0);
        let corrida = self.corrida;
        let en_pantalla = |x: i32| r.x + ((x - corrida + 32) >> 6);
        if desde < hasta {
            let (a, b) = (self.distancia(letras, desde), self.distancia(letras, hasta));
            let (a, b) = (en_pantalla(a.min(b)), en_pantalla(a.max(b)));
            lienzo.rellenar(Rect { x: a, an: b - a, ..r }, mezclar(tema.campo, tema.texto, 56));
        }
        if self.texto.is_empty() {
            letras.escribir(lienzo, r, sugerencia, FUENTE, tema.suave, Lado::Izquierda);
        } else {
            let linea = &self.vista(letras).linea;
            letras.poner(lienzo, linea, r.x * 64 - corrida, letras.apoyo(r, FUENTE), tema.texto);
        }
        if cursor {
            let x = en_pantalla(x_del_cursor).min(r.derecha() - grosor);
            lienzo.rellenar(Rect { x, an: grosor, ..r }, tema.texto);
        }
    }

    fn extremos(&self) -> (usize, usize) {
        (self.cursor.min(self.ancla), self.cursor.max(self.ancla))
    }

    fn reemplazar(&mut self, desde: usize, hasta: usize, nuevo: &str) {
        self.texto.replace_range(desde..hasta, nuevo);
        self.cursor = desde + nuevo.len();
        self.ancla = self.cursor;
        self.vista = None;
    }

    fn lugar(&self, adonde: Adonde) -> usize {
        let (antes, despues) = self.texto.split_at(self.cursor);
        match adonde {
            Adonde::Antes => corte_anterior(&self.texto, self.cursor),
            Adonde::Despues if despues.is_empty() => self.cursor,
            Adonde::Despues => corte_siguiente(&self.texto, self.cursor),
            Adonde::Inicio => 0,
            Adonde::Fin => self.texto.len(),
            // Una clave se trata como una sola palabra, para no mostrar dónde tiene espacios.
            Adonde::PalabraAntes if self.secreto => 0,
            Adonde::PalabraDespues if self.secreto => self.texto.len(),
            Adonde::PalabraAntes => antes.trim_end_matches(' ').rfind(' ').map_or(0, |i| i + 1),
            Adonde::PalabraDespues => {
                let palabra = despues.find(' ').unwrap_or(despues.len());
                let espacios = despues[palabra..].find(|c| c != ' ').unwrap_or(despues.len() - palabra);
                self.cursor + palabra + espacios
            }
        }
    }

    fn vista(&mut self, letras: &Letras) -> &Vista {
        self.vista.get_or_insert_with(|| {
            if !self.secreto {
                let linea = letras.linea(&self.texto, FUENTE);
                let paradas = linea.paradas(&self.texto);
                return Vista { linea, paradas };
            }
            let tapado = TAPADO.repeat(self.texto.chars().count());
            let linea = letras.linea(&tapado, FUENTE);
            let bytes = self.texto.char_indices().map(|(i, _)| i).chain([self.texto.len()]);
            let paradas = bytes.zip(linea.paradas(&tapado)).map(|(byte, (_, x))| (byte, x)).collect();
            Vista { linea, paradas }
        })
    }

    /// Distancia del comienzo del texto a un lugar del cursor, en 64 avos de píxel.
    fn distancia(&mut self, letras: &Letras, byte: usize) -> i32 {
        let paradas = &self.vista(letras).paradas;
        paradas.iter().rfind(|p| p.0 <= byte).map_or(0, |p| p.1)
    }

    fn cercana(&mut self, letras: &Letras, x: i32) -> usize {
        let x = x * 64 + self.corrida;
        let paradas = &self.vista(letras).paradas;
        paradas.iter().min_by_key(|p| (p.1 - x).abs()).map_or(0, |p| p.0)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::nucleo::tema::CLARO;

    fn con(texto: &str) -> Edicion {
        let mut e = Edicion::default();
        e.poner(texto, false);
        e
    }

    fn letras() -> Letras {
        Letras::nuevas(1.0).expect("hace falta fontconfig y una letra instalada")
    }

    const AN: i32 = 120;
    const AL: i32 = 30;
    /// El campo deja borde a los cuatro lados de la hoja.
    const CAJA: Rect = Rect::nuevo(10, 5, 100, 20);

    fn pintada(e: &mut Edicion, l: &Letras, cursor: bool) -> Vec<u32> {
        let mut p = vec![CLARO.campo; (AN * AL) as usize];
        let hoja = Rect::nuevo(0, 0, AN, AL);
        e.pintar(&mut Lienzo::nuevo(&mut p, hoja), l, CAJA, hoja, &CLARO, "Buscar", cursor);
        p
    }

    /// Columnas donde solo cambia el cursor.
    fn columna_del_cursor(e: &mut Edicion, l: &Letras) -> i32 {
        let (con, sin) = (pintada(e, l, true), pintada(e, l, false));
        let distinta = |x: i32| (0..AL).any(|y| con[(y * AN + x) as usize] != sin[(y * AN + x) as usize]);
        (0..AN).find(|x| distinta(*x)).expect("no se ve el cursor")
    }

    #[test]
    fn se_escribe_donde_esta_el_cursor_y_encima_de_lo_elegido() {
        let mut e = con("ola");
        e.mover(Adonde::Inicio, false);
        assert!(e.escribir("h"));
        assert_eq!(e.texto(), "hola");
        e.mover(Adonde::Fin, false);
        assert!(e.escribir(" 夜"));
        e.elegir_todo();
        assert_eq!(e.elegido(), Some("hola 夜"));
        assert!(e.escribir("x"));
        assert_eq!((e.texto(), e.elegido()), ("x", None));
        assert!(!e.escribir(""));
    }

    #[test]
    fn se_borra_por_letras_enteras_y_por_palabras() {
        let mut e = con("nin\u{303}o 👨‍👩‍👧🇨🇱");
        assert!(e.borrar(Adonde::Antes));
        assert_eq!(e.texto(), "nin\u{303}o 👨‍👩‍👧");
        assert!(e.borrar(Adonde::Antes));
        assert_eq!(e.texto(), "nin\u{303}o ");
        assert!(e.borrar(Adonde::Antes) && e.borrar(Adonde::Antes) && e.borrar(Adonde::Antes));
        assert_eq!(e.texto(), "ni");
        assert!(!e.borrar(Adonde::Despues));

        let mut e = con("uno dos  tres");
        assert!(e.borrar(Adonde::PalabraAntes));
        assert_eq!(e.texto(), "uno dos  ");
        assert!(e.borrar(Adonde::PalabraAntes));
        assert_eq!(e.texto(), "uno ");
        e.mover(Adonde::Inicio, false);
        assert!(e.borrar(Adonde::PalabraDespues));
        assert_eq!(e.texto(), "");
        assert!(!e.borrar(Adonde::PalabraAntes));
    }

    #[test]
    fn se_mueve_y_se_elige() {
        let mut e = con("uno dos  tres");
        e.mover(Adonde::PalabraAntes, false);
        e.mover(Adonde::PalabraAntes, true);
        assert_eq!(e.elegido(), Some("dos  "));
        // Sin Mayúsculas, la flecha solo suelta lo elegido por ese lado.
        e.mover(Adonde::Despues, false);
        e.mover(Adonde::Despues, true);
        assert_eq!(e.elegido(), Some("t"));
        e.mover(Adonde::Inicio, true);
        assert_eq!(e.elegido(), Some("uno dos  "));
        e.mover(Adonde::PalabraDespues, false);
        e.mover(Adonde::PalabraDespues, true);
        assert_eq!(e.elegido(), Some("dos  "));
        assert!(e.borrar(Adonde::Antes));
        assert_eq!(e.texto(), "uno tres");
    }

    #[test]
    fn lo_pegado_queda_en_un_renglon_y_tiene_tope() {
        let mut e = con("");
        assert!(e.escribir("uno\r\ndos\ttres\u{7}\n"));
        assert_eq!(e.texto(), "uno dos tres");
        assert!(!e.escribir("\n"));
        assert!(e.escribir(&"ñ".repeat(900)));
        assert_eq!(e.texto().chars().count(), MAXIMO);
        assert!(!e.escribir("z"));
        e.poner(&"z".repeat(900), false);
        assert_eq!(e.texto().len(), MAXIMO);
    }

    #[test]
    fn una_clave_no_se_ve_ni_se_copia() {
        let l = letras();
        let mut a = Edicion::default();
        a.poner("iiii", true);
        let mut b = Edicion::default();
        b.poner("WñW夜", true);
        assert!(pintada(&mut a, &l, true) == pintada(&mut b, &l, true));
        assert!(pintada(&mut a, &l, true) != pintada(&mut con("iiii"), &l, true));
        a.elegir_todo();
        assert_eq!(a.elegido(), None);
        // Tampoco se delata dónde termina cada palabra.
        a.poner("ab cd", true);
        assert!(a.borrar(Adonde::PalabraAntes));
        assert_eq!(a.texto(), "");
    }

    #[test]
    fn el_cursor_siempre_queda_a_la_vista() {
        let l = letras();
        let mut e = con("hola");
        let corto = columna_del_cursor(&mut e, &l);
        assert!(corto > CAJA.x && corto < CAJA.x + 40, "{corto}");
        e.poner("una canción con un nombre bastante largo", false);
        assert_eq!(columna_del_cursor(&mut e, &l), CAJA.derecha() - 1);
        e.mover(Adonde::PalabraAntes, false);
        let medio = columna_del_cursor(&mut e, &l);
        assert!(medio > CAJA.x + 40 && medio < CAJA.derecha() - 10, "{medio}");
        e.mover(Adonde::Inicio, false);
        assert_eq!(columna_del_cursor(&mut e, &l), CAJA.x);
        // Al borrar no queda un hueco a la derecha mientras haya texto escondido a la izquierda.
        e.mover(Adonde::Fin, false);
        columna_del_cursor(&mut e, &l);
        e.borrar(Adonde::Antes);
        assert_eq!(columna_del_cursor(&mut e, &l), CAJA.derecha() - 1);
    }

    #[test]
    fn el_clic_pone_el_cursor_en_la_letra_mas_cercana() {
        let l = letras();
        let mut e = con("iiiiWWWW");
        let linea = l.linea("iiii", FUENTE);
        e.pulsar(&l, linea.ancho / 64 + 2, false);
        e.mover(Adonde::Inicio, true);
        assert_eq!(e.elegido(), Some("iiii"));
        e.pulsar(&l, -50, false);
        e.pulsar(&l, 5000, true);
        assert_eq!(e.elegido(), Some("iiiiWWWW"));

        e.poner("uno dos tres", false);
        let hasta_dos = l.linea("uno d", FUENTE).ancho / 64;
        e.elegir_palabra(&l, hasta_dos);
        assert_eq!(e.elegido(), Some("dos"));
        e.elegir_palabra(&l, 5000);
        assert_eq!(e.elegido(), Some("tres"));
    }

    #[test]
    fn no_pinta_fuera_de_su_caja_y_marca_lo_elegido() {
        let l = letras();
        let mut e = con("WWWWWWWWWWWWWWWWWWWWWWWWWWWW");
        let quieta = pintada(&mut e, &l, true);
        e.elegir_todo();
        let elegida = pintada(&mut e, &l, true);
        for y in 0..AL {
            for x in 0..AN {
                let i = (y * AN + x) as usize;
                if !CAJA.contiene(x, y) {
                    assert_eq!((quieta[i], elegida[i]), (CLARO.campo, CLARO.campo), "({x}, {y})");
                }
            }
        }
        let esquina = (CAJA.y * AN + CAJA.x + 1) as usize;
        assert_eq!(quieta[esquina], CLARO.campo);
        assert_ne!(elegida[esquina], CLARO.campo);
        // Vacío muestra la sugerencia, y con texto no.
        e.poner("", false);
        assert!(pintada(&mut e, &l, false).iter().any(|p| *p != CLARO.campo));
        e.poner(" ", false);
        assert!(pintada(&mut e, &l, false).iter().all(|p| *p == CLARO.campo));
    }
}
