//! Listas largas que se cargan por páginas. Solo se conserva lo que está cerca de la vista.

use super::modelo::{Ficha, Pagina, Pista};
use super::rutas::{POR_PAGINA_CATALOGO, POR_PAGINA_PISTAS};

/// Páginas de 50 canciones que se guardan en memoria. Alcanzan para una pantalla 4K y lo que la rodea.
const PAGINAS_EN_MEMORIA: usize = 10;

#[derive(Debug, Default)]
pub struct ListaPistas {
    pub total: Option<usize>,
    /// Ordenadas por uso: la última es la más reciente.
    paginas: Vec<(u32, Box<[Pista]>)>,
    en_camino: Vec<u32>,
    /// Páginas que ya cambiaron en Spotify. Se siguen mostrando hasta que llega la nueva.
    vencidas: Vec<u32>,
}

impl ListaPistas {
    pub fn pista(&self, i: usize) -> Option<&Pista> {
        let pagina = i as u32 / POR_PAGINA_PISTAS;
        let (_, pistas) = self.paginas.iter().find(|(p, _)| *p == pagina)?;
        pistas.get(i % POR_PAGINA_PISTAS as usize)
    }

    /// Las que están en memoria.
    pub fn cargadas(&self) -> impl Iterator<Item = &Pista> {
        self.paginas.iter().flat_map(|(_, pistas)| pistas)
    }

    /// El final de la lista está en memoria.
    pub fn con_final(&self) -> bool {
        self.total.is_some_and(|n| n > 0 && self.pista(n - 1).is_some())
    }

    /// Posición desde la que hay que pedir cada página que falta para mostrar `desde..hasta`.
    /// Las que devuelve quedan anotadas como pedidas.
    pub fn faltan(&mut self, desde: usize, hasta: usize) -> Vec<u32> {
        let ultima = match self.total {
            Some(0) => return Vec::new(),
            Some(n) => n.min(hasta.max(1)) - 1,
            None => 0,
        };
        let desde = desde.min(ultima);
        let mut salida = Vec::new();
        for pagina in desde as u32 / POR_PAGINA_PISTAS..=ultima as u32 / POR_PAGINA_PISTAS {
            let guardada = self.paginas.iter().position(|(p, _)| *p == pagina);
            if let Some(i) = guardada {
                let usada = self.paginas.remove(i);
                self.paginas.push(usada);
            }
            let sirve = guardada.is_some() && !self.vencidas.contains(&pagina);
            if !sirve && !self.en_camino.contains(&pagina) {
                self.en_camino.push(pagina);
                salida.push(pagina * POR_PAGINA_PISTAS);
            }
        }
        salida
    }

    pub fn recibir(&mut self, desde: u32, recibida: Pagina<Pista>) {
        let pagina = desde / POR_PAGINA_PISTAS;
        self.en_camino.retain(|p| *p != pagina);
        self.vencidas.retain(|p| *p != pagina);
        self.paginas.retain(|(p, _)| *p != pagina);
        self.total = Some(recibida.total as usize);
        self.paginas.push((pagina, recibida.elementos.into()));
        if self.paginas.len() > PAGINAS_EN_MEMORIA {
            self.paginas.remove(0);
        }
    }

    pub fn fallo(&mut self, desde: u32) {
        self.en_camino.retain(|p| *p != desde / POR_PAGINA_PISTAS);
    }

    /// La lista cambió: hay que volver a pedir cada página cuando esté a la vista.
    pub fn vencer(&mut self) {
        self.vencidas = self.paginas.iter().map(|(p, _)| *p).collect();
        // Lo que venía en camino puede ser de antes del cambio.
        self.en_camino.clear();
    }

    /// Direcciones de las canciones que se pueden reproducir desde `i`, hasta el primer hueco sin
    /// cargar.
    pub fn sueltas_desde(&self, i: usize, maximo: usize) -> Vec<String> {
        (i..i.saturating_add(maximo))
            .map_while(|i| self.pista(i))
            .filter(|p| p.disponible)
            .filter_map(|p| p.uri.map(|u| u.to_string()))
            .collect()
    }
}

/// Lista corta que se va completando hacia abajo, como los álbumes de un artista.
#[derive(Debug, Default)]
pub struct ListaFichas {
    pub fichas: Vec<Ficha>,
    pub total: Option<u32>,
    recibidas: u32,
    en_camino: bool,
}

impl ListaFichas {
    /// Posición desde la que hay que seguir pidiendo, si se está por llegar al final.
    pub fn falta(&mut self, hasta: usize) -> Option<u32> {
        let completa = self.total.is_some_and(|t| self.recibidas >= t);
        if completa || self.en_camino || hasta + POR_PAGINA_CATALOGO as usize / 2 < self.fichas.len() {
            return None;
        }
        self.en_camino = true;
        Some(self.recibidas)
    }

    pub fn recibir(&mut self, pagina: Pagina<Ficha>) {
        self.en_camino = false;
        // Una página vacía cierra la lista aunque el total diga otra cosa: si no, se pediría sin fin.
        self.total = Some(if pagina.recibidos == 0 { self.recibidas } else { pagina.total });
        self.recibidas += pagina.recibidos;
        self.fichas.extend(pagina.elementos);
    }

    pub fn fallo(&mut self) {
        self.en_camino = false;
    }
}

#[cfg(test)]
pub mod pruebas {
    use super::*;
    use crate::nucleo::uri::Uri;

    pub fn pista(n: usize) -> Pista {
        Pista {
            uri: Uri::leer(&format!("spotify:track:{n:022}")),
            titulo: format!("Canción {n}").into(),
            artistas: "Alguien".into(),
            album: "Un disco".into(),
            album_id: None,
            artista_id: None,
            autores: Box::default(),
            duracion_ms: 200_000,
            explicita: false,
            disponible: n % 10 != 3,
            imagen: Box::default(),
        }
    }

    pub fn pagina(desde: usize, total: usize) -> Pagina<Pista> {
        Pagina::de((desde..total.min(desde + 50)).map(pista).collect(), total as u32)
    }

    #[test]
    fn al_vencer_se_pide_de_nuevo_sin_vaciar_la_pantalla() {
        let mut l = ListaPistas::default();
        assert_eq!(l.faltan(0, 20), [0]);
        l.recibir(0, pagina(0, 120));
        assert_eq!(l.faltan(0, 80), [50]);
        l.vencer();
        assert!(l.pista(0).is_some() && l.total == Some(120));
        assert_eq!(l.faltan(0, 80), [0, 50]);
        assert_eq!(l.faltan(0, 80), [0; 0], "una sola vez");
        l.recibir(0, pagina(0, 119));
        assert_eq!((l.total, l.faltan(0, 20).len()), (Some(119), 0));
        // Si quedó más corta que lo que se estaba mirando, no se pide lo que ya no existe.
        l.recibir(0, pagina(0, 0));
        assert_eq!(l.faltan(0, 80), [0; 0]);
    }

    #[test]
    fn pide_solo_lo_que_falta_y_una_vez() {
        let mut l = ListaPistas::default();
        assert_eq!(l.faltan(0, 30), [0], "sin total conocido se empieza por la primera");
        assert!(l.faltan(0, 30).is_empty());
        l.recibir(0, pagina(0, 10_000));
        assert_eq!(l.faltan(40, 110), [50, 100]);
        assert_eq!(l.faltan(9_990, 20_000), [9_950]);
        l.fallo(100);
        assert_eq!(l.faltan(100, 120), [100], "lo que falló se puede volver a pedir");
        assert_eq!(l.pista(49).unwrap().titulo.as_ref(), "Canción 49");
        assert!(l.pista(50).is_none());
    }

    #[test]
    fn una_lista_enorme_no_crece_en_memoria() {
        let mut l = ListaPistas::default();
        l.faltan(0, 20);
        l.recibir(0, pagina(0, 10_000));
        for i in (0..10_000).step_by(20) {
            for desde in l.faltan(i, i + 20) {
                l.recibir(desde, pagina(desde as usize, 10_000));
            }
            assert!(l.pista(i).is_some());
        }
        assert_eq!(l.paginas.len(), PAGINAS_EN_MEMORIA);
        assert!(l.pista(0).is_none());
    }

    #[test]
    fn la_lista_vacia_no_pide_nada() {
        let mut l = ListaPistas::default();
        l.recibir(0, pagina(0, 0));
        assert!(l.faltan(0, 50).is_empty());
    }

    #[test]
    fn las_sueltas_saltan_lo_que_no_se_puede_reproducir() {
        let mut l = ListaPistas::default();
        l.recibir(0, pagina(0, 60));
        let sueltas = l.sueltas_desde(2, 100);
        assert_eq!(sueltas[0], format!("spotify:track:{:022}", 2));
        assert_eq!(sueltas[1], format!("spotify:track:{:022}", 4));
        assert_eq!(sueltas.len(), 43, "llega hasta donde hay datos");
    }

    #[test]
    fn el_catalogo_se_completa_y_se_detiene() {
        let ficha = |n: usize| Ficha {
            uri: Uri::leer(&format!("spotify:album:{n:022}")).unwrap(),
            nombre: "Disco".into(),
            detalle: "2020".into(),
            imagenes: Default::default(),
            total: 10,
            dueno: Box::default(),
            compartida: false,
        };
        let mut l = ListaFichas::default();
        assert_eq!(l.falta(5), Some(0));
        assert_eq!(l.falta(5), None);
        l.recibir(Pagina { recibidos: 10, ..Pagina::de((0..9).map(ficha).collect(), 14) });
        assert_eq!(l.falta(3), None, "todavía queda lejos del final");
        assert_eq!(l.falta(8), Some(10), "cuenta también el que llegó vacío");
        l.recibir(Pagina::de(vec![], 14));
        assert_eq!(l.falta(20), None);
    }
}
