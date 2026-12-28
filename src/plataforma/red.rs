//! Los hilos que hablan con Spotify: uno para la biblioteca y otro para las carátulas.
//!
//! Nacen cuando hay algo que pedir y terminan solos al rato de no hacer nada, para que en la bandeja
//! no quede ni la conexión ni su memoria.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, JpegScale};
use zune_jpeg::JpegDecoder;

use super::archivos;
use super::buzon::{self, Aviso};
use super::cripto;
use super::http::{self, Http};
use super::sesion::{self, Acceso, Credencial, FallaPermiso};
use crate::nucleo::api::{Asunto, FallaApi, Respuesta, interpretar};
use crate::nucleo::caratulas::PedidoCaratula;
use crate::nucleo::codificar::huella;
use crate::nucleo::lienzo::{Imagen, escalar};
use crate::nucleo::rutas::{Metodo, Peticion};

/// Cuánto espera un hilo sin trabajo antes de terminar.
const OCIO: Duration = Duration::from_secs(15);
const RESPUESTA_MAXIMA: usize = 8 * 1024 * 1024;
const CARATULA_MAXIMA: usize = 4 * 1024 * 1024;
/// Si se baja muy rápido por una lista, solo importan las últimas que quedaron a la vista.
const CARATULAS_EN_FILA: usize = 48;

struct Fila<T> {
    dentro: Mutex<Dentro<T>>,
    hay: Condvar,
}

struct Dentro<T> {
    cosas: VecDeque<T>,
    /// Hay un hilo atendiendo.
    atendida: bool,
    /// Al quedarse sin trabajo debe terminar de inmediato.
    prisa: bool,
}

impl<T> Fila<T> {
    fn nueva() -> Self {
        Self {
            dentro: Mutex::new(Dentro { cosas: VecDeque::new(), atendida: false, prisa: false }),
            hay: Condvar::new(),
        }
    }

    /// Agrega y dice si hace falta lanzar un hilo.
    fn poner(&self, cosas: impl IntoIterator<Item = T>) -> bool {
        let mut d = self.dentro.lock().unwrap();
        d.cosas.extend(cosas);
        if d.cosas.is_empty() {
            return false;
        }
        d.prisa = false;
        self.hay.notify_one();
        !std::mem::replace(&mut d.atendida, true)
    }

    /// Espera el siguiente trabajo. `None` significa que el hilo debe terminar.
    fn sacar(&self, ultima: bool) -> Option<T> {
        let d = self.dentro.lock().unwrap();
        let (mut d, _) = self.hay.wait_timeout_while(d, OCIO, |d| d.cosas.is_empty() && !d.prisa).unwrap();
        let cosa = if ultima { d.cosas.pop_back() } else { d.cosas.pop_front() };
        d.atendida = cosa.is_some();
        cosa
    }

    fn con_prisa(&self) -> bool {
        self.dentro.lock().unwrap().prisa
    }

    fn apurar(&self) -> VecDeque<T> {
        let mut d = self.dentro.lock().unwrap();
        d.prisa = true;
        self.hay.notify_all();
        std::mem::take(&mut d.cosas)
    }
}

#[derive(Default)]
struct Permiso {
    credencial: Option<Credencial>,
    /// Client ID del permiso que está guardado y todavía no se lee.
    por_leer: Option<String>,
    acceso: Option<Acceso>,
    /// Cambia al entrar o salir, para descartar una renovación que venía de antes.
    vuelta: u32,
}

struct Compartido {
    api: Fila<(Asunto, Peticion)>,
    caratulas: Fila<PedidoCaratula>,
    permiso: Mutex<Permiso>,
    /// Hasta cuándo pidió Spotify que no se le pregunte.
    espera: Mutex<Option<Instant>>,
}

#[derive(Clone)]
pub struct Red(Arc<Compartido>);

fn hilo(nombre: &str, f: impl FnOnce() + Send + 'static) {
    if thread::Builder::new().name(nombre.into()).stack_size(512 * 1024).spawn(f).is_err() {
        archivos::anotar("no se pudo crear un hilo");
    }
}

impl Red {
    pub fn nueva(credencial: Option<Credencial>) -> Self {
        Self::con(Permiso { credencial, ..Default::default() })
    }

    /// Para cuando leer el permiso guardado puede tardar: se deja para la primera vez que haga falta.
    #[cfg(target_os = "linux")]
    pub fn por_leer(id_cliente: String) -> Self {
        Self::con(Permiso { por_leer: Some(id_cliente), ..Default::default() })
    }

    fn con(permiso: Permiso) -> Self {
        Self(Arc::new(Compartido {
            api: Fila::nueva(),
            caratulas: Fila::nueva(),
            permiso: Mutex::new(permiso),
            espera: Mutex::new(None),
        }))
    }

    pub fn entrar(&self, credencial: Credencial, acceso: Option<Acceso>) {
        let mut p = self.0.permiso.lock().unwrap();
        *p = Permiso { credencial: Some(credencial), por_leer: None, acceso, vuelta: p.vuelta + 1 };
    }

    pub fn salir(&self) {
        let mut p = self.0.permiso.lock().unwrap();
        *p = Permiso { vuelta: p.vuelta + 1, ..Default::default() };
        drop(p);
        self.soltar();
    }

    pub fn pedir(&self, asunto: Asunto, peticion: Peticion) {
        if self.0.api.poner([(asunto, peticion)]) {
            let c = self.0.clone();
            hilo("spotify", move || c.atender_api());
        }
    }

    pub fn caratulas(&self, pedidos: Vec<PedidoCaratula>) {
        if !self.0.caratulas.poner(pedidos) {
            return;
        }
        let c = self.0.clone();
        hilo("caratulas", move || {
            c.atender_caratulas();
            archivos::ordenar_cache();
        });
    }

    /// Termina los hilos en cuanto acaben lo que están haciendo y olvida lo que estaba en fila,
    /// salvo lo que cambia algo en la cuenta.
    pub fn soltar(&self) {
        self.0.caratulas.apurar();
        let pendientes: Vec<_> =
            self.0.api.apurar().into_iter().filter(|(_, p)| p.metodo != Metodo::Get).collect();
        for (asunto, peticion) in pendientes {
            self.pedir(asunto, peticion);
        }
    }
}

impl Compartido {
    // ---- Biblioteca, buscador y órdenes -------------------------------------------------------

    fn atender_api(&self) {
        let mut http = None;
        while let Some((asunto, peticion)) = self.api.sacar(false) {
            let respuesta = self.resolver(&mut http, &asunto, &peticion);
            buzon::dejar(Aviso::Api(asunto, respuesta));
        }
    }

    fn resolver(&self, http: &mut Option<Http>, asunto: &Asunto, p: &Peticion) -> Respuesta {
        if let Some(hasta) = *self.espera.lock().unwrap()
            && let Some(resto) = hasta.checked_duration_since(Instant::now()).filter(|r| !r.is_zero())
        {
            return Err(FallaApi::Espera(resto.as_secs() as u32 + 1));
        }
        let http = match http {
            Some(h) => h,
            None => http.insert(Http::nuevo().map_err(|e| self.sin_conexion(e))?),
        };
        let mut renovado = false;
        let mut reintentado = false;
        loop {
            let token = self.acceso(http, renovado)?;
            let mut cabeceras = format!("Authorization: Bearer {token}\r\nAccept: application/json");
            if p.cuerpo.is_some() {
                cabeceras.push_str("\r\nContent-Type: application/json");
            }
            let r = http
                .pedir(&http::Peticion {
                    metodo: p.metodo.como_texto(),
                    servidor: http::API,
                    ruta: &p.ruta,
                    cabeceras: &cabeceras,
                    cuerpo: p.cuerpo.as_deref().unwrap_or_default().as_bytes(),
                    tope: RESPUESTA_MAXIMA,
                })
                .map_err(|e| self.sin_conexion(e))?;
            match r.estado {
                // El permiso de una hora pudo vencer antes de lo previsto.
                401 if !renovado => {
                    renovado = true;
                    continue;
                }
                500 | 502 | 503 | 504 if p.metodo == Metodo::Get && !reintentado => {
                    reintentado = true;
                    thread::sleep(Duration::from_millis(700));
                    continue;
                }
                _ => {}
            }
            let respuesta = interpretar(asunto, r.estado, &r.cuerpo, r.reintentar);
            match &respuesta {
                Err(FallaApi::Espera(s)) => {
                    *self.espera.lock().unwrap() = Some(Instant::now() + Duration::from_secs(*s as u64));
                    archivos::anotar(&format!("Spotify pide esperar {s} s"));
                }
                Err(f) => archivos::anotar(&format!(
                    "{} {}: {}",
                    p.metodo.como_texto(),
                    sin_consulta(&p.ruta),
                    nombre_de(f)
                )),
                Ok(_) => {}
            }
            return respuesta;
        }
    }

    fn sin_conexion(&self, falla: http::Falla) -> FallaApi {
        archivos::anotar(&falla.to_string());
        FallaApi::SinInternet
    }

    /// Permiso vigente. Con `forzar` pide uno nuevo aunque el actual parezca servir.
    fn acceso(&self, http: &mut Http, forzar: bool) -> Result<String, FallaApi> {
        if let Some(a) = &self.permiso.lock().unwrap().acceso
            && !forzar
            && a.vence > Instant::now()
        {
            return Ok(a.token.clone());
        }
        let (credencial, vuelta) = self.credencial(Credencial::leer)?;
        cripto::preparar();
        // Mientras se espera la respuesta no se retiene nada que la ventana pueda necesitar.
        let resultado = sesion::renovar(http, &credencial);
        let mut p = self.permiso.lock().unwrap();
        if p.vuelta != vuelta {
            return Err(FallaApi::SinPermiso);
        }
        match resultado {
            Ok((nueva, acceso)) => {
                let token = acceso.token.clone();
                p.acceso = Some(acceso);
                if nueva != credencial {
                    nueva.guardar();
                    p.credencial = Some(nueva);
                }
                Ok(token)
            }
            Err(FallaPermiso::SinInternet) => Err(FallaApi::SinInternet),
            Err(FallaPermiso::Revocado) => {
                *p = Permiso { vuelta: p.vuelta + 1, ..Default::default() };
                let _ = std::fs::remove_file(archivos::ruta(archivos::SESION));
                Err(FallaApi::SinPermiso)
            }
            Err(FallaPermiso::Otra(_)) => Err(FallaApi::SinPermiso),
        }
    }

    /// El permiso de larga duración y la vuelta a la que pertenece. Lo saca del disco si todavía no se hace.
    fn credencial(&self, leer: impl FnOnce() -> Option<Credencial>) -> Result<(Credencial, u32), FallaApi> {
        let por_leer = self.permiso.lock().unwrap().por_leer.clone();
        let leida = por_leer.and_then(|id| leer().filter(|c| c.id_cliente == id));
        let mut p = self.permiso.lock().unwrap();
        // Si mientras tanto la persona salió o entró de nuevo, ya no hay nada por leer y vale eso.
        if p.por_leer.take().is_some() {
            p.credencial = leida;
        }
        p.credencial.clone().map(|c| (c, p.vuelta)).ok_or(FallaApi::SinPermiso)
    }

    // ---- Carátulas ----------------------------------------------------------------------------

    fn atender_caratulas(&self) {
        let mut http = None;
        while let Some(p) = self.caratulas.sacar(true) {
            match caratula(&mut http, &p, &|| !self.caratulas.con_prisa()) {
                Ok(imagen) => buzon::dejar(Aviso::Caratula(p.clave, imagen)),
                Err(_) => {
                    // Sin conexión no tiene sentido probar con las demás. Se devuelven todas y se
                    // espera un poco, porque la ventana las va a pedir de nuevo.
                    http = None;
                    thread::sleep(Duration::from_secs(4));
                    buzon::dejar(Aviso::CaratulaPendiente(p.clave));
                    self.devolver(0);
                }
            }
            self.devolver(CARATULAS_EN_FILA);
        }
    }

    /// Descarta las que llevan más tiempo en la fila hasta dejar `cuantas`.
    fn devolver(&self, cuantas: usize) {
        let mut d = self.caratulas.dentro.lock().unwrap();
        let sobran = d.cosas.len().saturating_sub(cuantas);
        let viejas: Vec<_> = d.cosas.drain(..sobran).collect();
        drop(d);
        for p in viejas {
            buzon::dejar(Aviso::CaratulaPendiente(p.clave));
        }
    }
}

/// En el registro no queda lo que se buscó ni qué lista se abrió.
fn sin_consulta(ruta: &str) -> String {
    let ruta = ruta.split('?').next().unwrap_or_default();
    let partes: Vec<_> = ruta.split('/').map(|p| if p.len() == 22 { "…" } else { p }).collect();
    partes.join("/")
}

fn nombre_de(f: &FallaApi) -> String {
    match f {
        FallaApi::Rechazada(estado, motivo) => format!("error {estado} {motivo}"),
        FallaApi::Ilegible => "respuesta ilegible".into(),
        FallaApi::NoExiste => "no existe".into(),
        FallaApi::SinPermiso => "sin permiso".into(),
        FallaApi::SinInternet => "sin conexión".into(),
        FallaApi::Espera(s) => format!("esperar {s} s"),
    }
}

/// Busca la carátula en el disco o la descarga. `Ok(None)` si no existe o no se puede leer. Solo deja
/// una copia si `conviene`: puede que mientras tanto se haya pedido borrar todo.
fn caratula(
    http: &mut Option<Http>,
    p: &PedidoCaratula,
    conviene: &dyn Fn() -> bool,
) -> Result<Option<Imagen>, http::Falla> {
    let archivo = archivos::ruta(archivos::CACHE).join(format!("{:016x}.jpg", huella(p.url.as_bytes())));
    if let Some(datos) = archivos::leer(&archivo, CARATULA_MAXIMA as u64) {
        if let Some(imagen) = decodificar(&datos, p.lado) {
            return Ok(Some(imagen));
        }
        let _ = std::fs::remove_file(&archivo);
    }
    let Some((servidor, ruta)) = http::separar(&p.url) else { return Ok(None) };
    let http = match http {
        Some(h) => h,
        None => http.insert(Http::nuevo()?),
    };
    let r = http.pedir(&http::Peticion {
        metodo: "GET",
        servidor,
        ruta,
        cabeceras: "Accept: image/jpeg",
        cuerpo: b"",
        tope: CARATULA_MAXIMA,
    });
    let r = match r {
        Ok(r) => r,
        // Esto no se arregla volviendo a pedir.
        Err(http::Falla::Grande | http::Falla::Prohibida) => return Ok(None),
        Err(e) => return Err(e),
    };
    if r.estado != 200 {
        return Ok(None);
    }
    let imagen = decodificar(&r.cuerpo, p.lado);
    if imagen.is_some() && conviene() {
        let _ = archivos::guardar(&archivo, &r.cuerpo);
    }
    Ok(imagen)
}

/// Abre un JPEG usando la menor resolución que alcance para `lado` píxeles. Una portada de 640 se
/// abre directamente a 80 y así no ocupa un megabyte por un instante.
fn decodificar(datos: &[u8], lado: u32) -> Option<Imagen> {
    use JpegScale::*;
    let opciones = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(4096)
        .set_max_height(4096);
    let mut d = JpegDecoder::new_with_options(ZCursor::new(datos), opciones);
    d.decode_headers().ok()?;
    let reducida = [Eighth, Quarter, ThreeEighths, Half, FiveEighths, ThreeQuarters, SevenEighths]
        .into_iter()
        .filter_map(|escala| Some((escala, d.scaled_dimensions(escala)?)))
        .find(|(_, (an, al))| *an.max(al) >= lado as usize);
    match reducida {
        Some((escala, (an, al))) => {
            let mut pixeles = vec![0; d.scaled_output_buffer_size(escala)?];
            d.decode_scaled_into(escala, &mut pixeles).ok()?;
            escalar(&pixeles, an, al, lado)
        }
        None => {
            let pixeles = d.decode().ok()?;
            let (an, al) = d.dimensions()?;
            escalar(&pixeles, an, al, lado)
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_registro_no_dice_que_se_abrio() {
        assert_eq!(sin_consulta("/v1/search?q=algo%20privado&type=track"), "/v1/search");
        assert_eq!(
            sin_consulta("/v1/playlists/37i9dQZF1F5p3rmiWPIYgZ/items?limit=50"),
            "/v1/playlists/…/items"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn el_permiso_guardado_se_lee_una_vez_y_sin_detener_a_nadie() {
        let guardada = |id: &str| Some(Credencial { id_cliente: id.into(), renovacion: "R".into() });
        let no_se_lee = || -> Option<Credencial> { panic!("ya se sabía") };

        let red = Red::por_leer("mio".into());
        let leida = red.0.credencial(|| {
            assert!(red.0.permiso.try_lock().is_ok(), "la ventana puede necesitarlo mientras tanto");
            guardada("mio")
        });
        assert_eq!(leida.unwrap().0.renovacion, "R");
        assert_eq!(red.0.credencial(no_se_lee).unwrap().0.renovacion, "R");

        // Uno que no se puede leer, o que es de otra app registrada, no sirve. Tampoco se insiste.
        for otra in [None, guardada("otro")] {
            let red = Red::por_leer("mio".into());
            assert!(matches!(red.0.credencial(|| otra), Err(FallaApi::SinPermiso)));
            assert!(matches!(red.0.credencial(no_se_lee), Err(FallaApi::SinPermiso)));
        }

        // Si mientras se leía la persona se desconectó o entró de nuevo, eso es lo que vale.
        let red = Red::por_leer("mio".into());
        let leida = red.0.credencial(|| {
            red.salir();
            guardada("mio")
        });
        assert!(matches!(leida, Err(FallaApi::SinPermiso)));
        assert!(matches!(red.0.credencial(no_se_lee), Err(FallaApi::SinPermiso)));
        let red = Red::por_leer("mio".into());
        let leida = red.0.credencial(|| {
            red.entrar(Credencial { id_cliente: "mio".into(), renovacion: "nueva".into() }, None);
            guardada("mio")
        });
        assert_eq!(leida.unwrap().0.renovacion, "nueva");
        assert_eq!(red.0.credencial(no_se_lee).unwrap().0.renovacion, "nueva");

        // Como en Windows, donde ya viene leída, o no hay.
        assert_eq!(Red::nueva(guardada("mio")).0.credencial(no_se_lee).unwrap().0.renovacion, "R");
        assert!(matches!(Red::nueva(None).0.credencial(no_se_lee), Err(FallaApi::SinPermiso)));
    }

    #[test]
    fn la_fila_entrega_en_orden_y_descansa() {
        let f = Fila::nueva();
        assert!(!f.poner(Vec::<u32>::new()));
        assert!(f.poner([1, 2, 3]), "el primero necesita un hilo");
        assert!(!f.poner([4]), "ya hay uno atendiendo");
        assert_eq!(f.sacar(false), Some(1));
        assert_eq!(f.sacar(true), Some(4));
        assert_eq!(f.apurar(), [2, 3]);
        assert_eq!(f.sacar(false), None, "con prisa no espera");
        assert!(f.poner([5]), "el hilo anterior terminó");
        assert_eq!(f.sacar(false), Some(5));
    }
}
