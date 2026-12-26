//! Carátulas en memoria: cuáles hay, cuáles se pidieron y cuáles soltar.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::codificar::huella;
use super::lienzo::Imagen;

/// Tope de memoria para carátulas. Las que se ven siempre caben.
const TOPE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PedidoCaratula {
    pub clave: u64,
    pub url: Box<str>,
    pub lado: u32,
}

#[derive(Debug)]
enum Entrada {
    Pedida,
    Lista { imagen: Rc<Imagen>, uso: u64 },
    Fallida,
}

#[derive(Debug, Default)]
pub struct Caratulas {
    dentro: RefCell<Dentro>,
}

#[derive(Debug, Default)]
struct Dentro {
    entradas: HashMap<u64, Entrada>,
    pendientes: Vec<PedidoCaratula>,
    bytes: usize,
    cuenta: u64,
}

fn peso(i: &Imagen) -> usize {
    i.pixeles.len() * 4
}

impl Caratulas {
    /// Devuelve la carátula si ya está. Si no, la anota para pedirla.
    pub fn ver(&self, url: &str, lado: u32) -> Option<Rc<Imagen>> {
        if url.is_empty() || lado == 0 {
            return None;
        }
        let clave = huella(url.as_bytes()) ^ (lado as u64).rotate_left(48);
        let mut d = self.dentro.borrow_mut();
        d.cuenta += 1;
        let cuenta = d.cuenta;
        match d.entradas.get_mut(&clave) {
            Some(Entrada::Lista { imagen, uso }) => {
                *uso = cuenta;
                Some(imagen.clone())
            }
            Some(_) => None,
            None => {
                d.entradas.insert(clave, Entrada::Pedida);
                d.pendientes.push(PedidoCaratula { clave, url: url.into(), lado });
                None
            }
        }
    }

    pub fn por_pedir(&self) -> Vec<PedidoCaratula> {
        std::mem::take(&mut self.dentro.borrow_mut().pendientes)
    }

    pub fn recibir(&self, clave: u64, imagen: Option<Imagen>) {
        let mut d = self.dentro.borrow_mut();
        // Si ya se vació la memoria, la que llega tarde se descarta.
        if !matches!(d.entradas.get(&clave), Some(Entrada::Pedida)) {
            return;
        }
        let Some(imagen) = imagen else {
            d.entradas.insert(clave, Entrada::Fallida);
            return;
        };
        d.bytes += peso(&imagen);
        let uso = d.cuenta;
        d.entradas.insert(clave, Entrada::Lista { imagen: Rc::new(imagen), uso });
        while d.bytes > TOPE_BYTES {
            let vieja = d
                .entradas
                .iter()
                .filter_map(|(k, e)| match e {
                    Entrada::Lista { uso, .. } if *k != clave => Some((*uso, *k)),
                    _ => None,
                })
                .min();
            let Some((_, k)) = vieja else { break };
            if let Some(Entrada::Lista { imagen, .. }) = d.entradas.remove(&k) {
                d.bytes -= peso(&imagen);
            }
        }
    }

    /// Lo que no llegó a descargarse porque ya no estaba a la vista se podrá pedir de nuevo.
    pub fn olvidar(&self, clave: u64) {
        let mut d = self.dentro.borrow_mut();
        if matches!(d.entradas.get(&clave), Some(Entrada::Pedida)) {
            d.entradas.remove(&clave);
        }
    }

    pub fn vaciar(&self) {
        *self.dentro.borrow_mut() = Dentro::default();
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn imagen(lado: u32) -> Imagen {
        Imagen { ancho: lado, alto: lado, pixeles: vec![0; (lado * lado) as usize] }
    }

    #[test]
    fn se_pide_una_vez_y_queda() {
        let c = Caratulas::default();
        assert!(c.ver("https://i.scdn.co/a", 40).is_none());
        assert!(c.ver("https://i.scdn.co/a", 40).is_none());
        let pedidas = c.por_pedir();
        assert_eq!(pedidas.len(), 1);
        assert!(c.por_pedir().is_empty());
        c.recibir(pedidas[0].clave, Some(imagen(40)));
        assert_eq!(c.ver("https://i.scdn.co/a", 40).unwrap().ancho, 40);
        assert!(c.ver("https://i.scdn.co/a", 96).is_none(), "otro tamaño es otra carátula");
        assert!(c.ver("", 40).is_none());
        assert_eq!(c.por_pedir().len(), 1);
    }

    #[test]
    fn suelta_las_que_no_se_usan() {
        let c = Caratulas::default();
        for n in 0..100 {
            c.ver(&format!("https://i.scdn.co/{n}"), 100);
            let p = c.por_pedir().remove(0);
            c.recibir(p.clave, Some(imagen(100)));
            assert!(c.ver("https://i.scdn.co/0", 100).is_some(), "la que está a la vista no se suelta");
        }
        assert!(c.dentro.borrow().bytes <= TOPE_BYTES);
        assert!(c.ver("https://i.scdn.co/1", 100).is_none());
        assert_eq!(c.por_pedir().len(), 1, "la que se soltó se puede volver a pedir");
    }

    #[test]
    fn las_fallidas_no_se_insisten_y_las_tardias_se_descartan() {
        let c = Caratulas::default();
        c.ver("https://i.scdn.co/x", 40);
        let p = c.por_pedir().remove(0);
        c.recibir(p.clave, None);
        assert!(c.ver("https://i.scdn.co/x", 40).is_none());
        assert!(c.por_pedir().is_empty());
        c.vaciar();
        c.recibir(p.clave, Some(imagen(40)));
        assert!(c.ver("https://i.scdn.co/x", 40).is_none());
    }
}
