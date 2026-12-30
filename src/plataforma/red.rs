//! Los hilos que hablan con Spotify: uno para la biblioteca y otro para las carátulas.
//!
//! Nacen cuando hay algo que pedir y terminan solos al rato de no hacer nada, para que en la bandeja
//! no quede ni la conexión ni su memoria.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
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
    /// Cambia al entrar o salir, para descartar una renovación que venía de antes y no mezclar cuentas.
    vuelta: u32,
}

struct Pedido {
    asunto: Asunto,
    peticion: Peticion,
    /// La del permiso que había al pedirlo.
    vuelta: u32,
}

impl Pedido {
    /// Cambia algo en la cuenta, así que solo vale para la que lo pidió.
    fn escribe(&self) -> bool {
        self.peticion.metodo != Metodo::Get
    }
}

impl Permiso {
    /// Lo que cambia algo no sale con el permiso de otra cuenta.
    fn vale_para(&self, pedido: &Pedido) -> Result<(), FallaApi> {
        match &self.credencial {
            _ if !pedido.escribe() || pedido.vuelta == self.vuelta => Ok(()),
            Some(_) => Err(FallaApi::OtraSesion),
            None => Err(FallaApi::SinPermiso),
        }
    }
}

struct Compartido {
    api: Fila<Pedido>,
    caratulas: Fila<PedidoCaratula>,
    permiso: Mutex<Permiso>,
    /// Copia de `Permiso::vuelta`. La ventana la mira sin esperar a que un hilo termine de guardar el permiso.
    vuelta: AtomicU32,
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
            vuelta: AtomicU32::new(permiso.vuelta),
            permiso: Mutex::new(permiso),
            espera: Mutex::new(None),
        }))
    }

    pub fn entrar(&self, credencial: Credencial, acceso: Option<Acceso>) {
        let nuevo = Permiso { credencial: Some(credencial), acceso, ..Default::default() };
        self.0.cambiar(&mut self.0.permiso.lock().unwrap(), nuevo);
    }

    pub fn salir(&self) {
        self.0.cambiar(&mut self.0.permiso.lock().unwrap(), Permiso::default());
        self.0.caratulas.apurar();
        self.0.api.apurar();
    }

    pub fn pedir(&self, asunto: Asunto, peticion: Peticion) {
        let vuelta = self.0.vuelta.load(Ordering::Acquire);
        self.encolar([Pedido { asunto, peticion, vuelta }]);
    }

    fn encolar(&self, pedidos: impl IntoIterator<Item = Pedido>) {
        if self.0.api.poner(pedidos) {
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
        self.encolar(self.0.api.apurar().into_iter().filter(Pedido::escribe));
    }
}

impl Compartido {
    fn cambiar(&self, p: &mut Permiso, nuevo: Permiso) {
        let vuelta = p.vuelta + 1;
        *p = Permiso { vuelta, ..nuevo };
        self.vuelta.store(vuelta, Ordering::Release);
    }

    // ---- Biblioteca, buscador y órdenes -------------------------------------------------------

    fn atender_api(&self) {
        let mut http = None;
        while let Some(pedido) = self.api.sacar(false) {
            self.atender(pedido, |p| self.resolver(&mut http, p), |a, r| buzon::dejar(Aviso::Api(a, r)));
        }
    }

    /// Entrega la respuesta. Si mientras tanto se entró de nuevo, puede ser de otra cuenta: lo que solo se lee se vuelve
    /// a pedir, y que a la anterior le faltara permiso no dice nada de la nueva.
    fn atender(
        &self,
        pedido: Pedido,
        mut resolver: impl FnMut(&Pedido) -> Respuesta,
        entregar: impl FnOnce(Asunto, Respuesta),
    ) {
        loop {
            let antes = self.permiso.lock().unwrap().vuelta;
            let mut respuesta = resolver(&pedido);
            // Se entrega sin soltarlo, para que llegue antes que el aviso de que se entró.
            let p = self.permiso.lock().unwrap();
            if p.vuelta != antes && p.credencial.is_some() {
                if !pedido.escribe() {
                    continue;
                }
                if respuesta == Err(FallaApi::SinPermiso) {
                    respuesta = Err(FallaApi::OtraSesion);
                }
            }
            return entregar(pedido.asunto, respuesta);
        }
    }

    fn resolver(&self, http: &mut Option<Http>, pedido: &Pedido) -> Respuesta {
        let Pedido { asunto, peticion: p, .. } = pedido;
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
            let token = self.acceso(http, pedido, renovado)?;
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
    fn acceso(&self, http: &mut Http, pedido: &Pedido, forzar: bool) -> Result<String, FallaApi> {
        if let Some(token) = self.token(pedido)?.filter(|_| !forzar) {
            return Ok(token);
        }
        let (credencial, vuelta) = self.credencial(pedido, Credencial::leer)?;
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
                self.cambiar(&mut p, Permiso::default());
                let _ = std::fs::remove_file(archivos::ruta(archivos::SESION));
                Err(FallaApi::SinPermiso)
            }
            Err(FallaPermiso::Otra(_)) => Err(FallaApi::SinPermiso),
        }
    }

    /// El de una hora, si todavía sirve.
    fn token(&self, pedido: &Pedido) -> Result<Option<String>, FallaApi> {
        let p = self.permiso.lock().unwrap();
        p.vale_para(pedido)?;
        Ok(p.acceso.as_ref().filter(|a| a.vence > Instant::now()).map(|a| a.token.clone()))
    }

    /// El permiso de larga duración y la vuelta a la que pertenece. Lo saca del disco si todavía no se hace.
    fn credencial(
        &self,
        pedido: &Pedido,
        leer: impl FnOnce() -> Option<Credencial>,
    ) -> Result<(Credencial, u32), FallaApi> {
        let por_leer = self.permiso.lock().unwrap().por_leer.clone();
        let leida = por_leer.and_then(|id| leer().filter(|c| c.id_cliente == id));
        let mut p = self.permiso.lock().unwrap();
        // Si mientras tanto la persona salió o entró de nuevo, ya no hay nada por leer y vale eso.
        if p.por_leer.take().is_some() {
            p.credencial = leida;
        }
        p.vale_para(pedido)?;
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
        FallaApi::OtraSesion => "se entró de nuevo".into(),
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
    use crate::nucleo::api::Datos;
    use crate::nucleo::rutas;
    use crate::nucleo::uri::Uri;

    fn pedido(asunto: Asunto, peticion: Peticion, vuelta: u32) -> Pedido {
        Pedido { asunto, peticion, vuelta }
    }

    /// Guardar una canción, que cambia algo, y preguntar por ella, que no.
    fn guardar_y_preguntar(vuelta: u32) -> [Pedido; 2] {
        let uri = Uri::leer("spotify:track:0000000000000000000001").unwrap();
        [
            pedido(Asunto::Guardar { uri, valor: true, cuenta: 0 }, rutas::guardar(&uri, true), vuelta),
            pedido(Asunto::Guardada { uri, cuenta: 0 }, rutas::estan_guardadas(&[uri]), vuelta),
        ]
    }

    fn persona(cual: &str) -> (Credencial, Option<Acceso>) {
        let vence = Instant::now() + Duration::from_secs(3600);
        (
            Credencial { id_cliente: "mio".into(), renovacion: cual.into() },
            Some(Acceso { token: cual.into(), vence }),
        )
    }

    fn red_de(cual: &str) -> Red {
        let (credencial, acceso) = persona(cual);
        Red::con(Permiso { credencial: Some(credencial), acceso, ..Default::default() })
    }

    fn entra(red: &Red, cual: &str) {
        let (credencial, acceso) = persona(cual);
        red.entrar(credencial, acceso);
    }

    #[test]
    fn lo_que_cambia_algo_no_sale_con_el_permiso_de_otra_cuenta() {
        let red = red_de("violeta");
        let [guardar, preguntar] = guardar_y_preguntar(0);
        assert_eq!(red.0.token(&guardar), Ok(Some("violeta".into())));

        entra(&red, "nicanor");
        assert_eq!(red.0.token(&guardar), Err(FallaApi::OtraSesion));
        assert_eq!(red.0.token(&preguntar), Ok(Some("nicanor".into())), "leer no cambia nada");
        // Lo mismo si hay que renovar, y si se entró justo mientras se leía el permiso.
        assert!(matches!(red.0.credencial(&guardar, || None), Err(FallaApi::OtraSesion)));
        let red = Red::con(Permiso { por_leer: Some("mio".into()), ..Default::default() });
        let leida = red.0.credencial(&guardar, || {
            entra(&red, "nicanor");
            Some(persona("violeta").0)
        });
        assert!(matches!(leida, Err(FallaApi::OtraSesion)));

        let [de_nicanor, _] = guardar_y_preguntar(1);
        assert_eq!(red.0.token(&de_nicanor), Ok(Some("nicanor".into())));
        red.salir();
        assert_eq!(red.0.token(&de_nicanor), Err(FallaApi::SinPermiso));
    }

    #[test]
    fn al_salir_se_olvida_la_fila_y_al_cerrar_la_ventana_solo_lo_que_se_lee() {
        let red = red_de("violeta");
        // Como si un hilo ya la estuviera atendiendo.
        red.0.api.dentro.lock().unwrap().atendida = true;
        let en_fila = || -> Vec<_> {
            let d = red.0.api.dentro.lock().unwrap();
            d.cosas.iter().map(|p| (p.escribe(), p.vuelta)).collect()
        };
        let guardando = red.0.permiso.lock().unwrap();
        for p in guardar_y_preguntar(0) {
            red.pedir(p.asunto, p.peticion);
        }
        drop(guardando);
        assert_eq!(en_fila(), [(true, 0), (false, 0)]);
        entra(&red, "nicanor");
        red.soltar();
        assert_eq!(en_fila(), [(true, 0)], "sigue siendo de la cuenta anterior");
        for p in guardar_y_preguntar(0) {
            red.pedir(p.asunto, p.peticion);
        }
        assert_eq!(en_fila()[1..], [(true, 1), (false, 1)]);
        red.salir();
        assert_eq!(en_fila(), []);
    }

    #[test]
    fn la_respuesta_que_se_cruza_con_otra_cuenta() {
        // Contesta con el nombre de quien estaba al salir, y se entra con otra cuenta mientras tanto.
        let cruzar = |pedido: Pedido, respuesta: &dyn Fn(&str) -> Respuesta| {
            let red = red_de("violeta");
            let (mut salidas, mut entregada) = (vec![], None);
            let resolver = |p: &Pedido| {
                let token = red.0.token(p)?.unwrap();
                salidas.push(token.clone());
                if salidas.len() == 1 {
                    entra(&red, "nicanor");
                }
                respuesta(&token)
            };
            let entregar = |_, r| {
                assert!(red.0.permiso.try_lock().is_err(), "otra entrada podría adelantarse");
                entregada = Some(r);
            };
            red.0.atender(pedido, resolver, entregar);
            (salidas, entregada.unwrap())
        };
        let sin_permiso = |_: &str| Err(FallaApi::SinPermiso);
        let quien = |token: &str| Ok(Datos::Usuario(token.into()));

        let [guardar, preguntar] = guardar_y_preguntar(0);
        let nicanor = Ok(Datos::Usuario("nicanor".into()));
        assert_eq!(cruzar(preguntar, &quien), (vec!["violeta".into(), "nicanor".into()], nicanor));
        assert_eq!(cruzar(guardar, &sin_permiso), (vec!["violeta".into()], Err(FallaApi::OtraSesion)));
        // Lo que sí se hizo se cuenta como fue, y no se repite.
        let [guardar, _] = guardar_y_preguntar(0);
        assert_eq!(cruzar(guardar, &|_| Ok(Datos::Hecho)), (vec!["violeta".into()], Ok(Datos::Hecho)));

        // Sin otra entrada de por medio, la falla llega igual.
        for p in guardar_y_preguntar(0) {
            let mut entregada = None;
            red_de("violeta").0.atender(p, |_| Err(FallaApi::SinPermiso), |_, r| entregada = Some(r));
            assert_eq!(entregada, Some(Err(FallaApi::SinPermiso)));
        }
    }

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
        let pedido = pedido(Asunto::Dispositivos, rutas::dispositivos(), 0);
        let no_se_lee = || -> Option<Credencial> { panic!("ya se sabía") };

        let red = Red::por_leer("mio".into());
        let leida = red.0.credencial(&pedido, || {
            assert!(red.0.permiso.try_lock().is_ok(), "la ventana puede necesitarlo mientras tanto");
            guardada("mio")
        });
        assert_eq!(leida.unwrap().0.renovacion, "R");
        assert_eq!(red.0.credencial(&pedido, no_se_lee).unwrap().0.renovacion, "R");

        // Uno que no se puede leer, o que es de otra app registrada, no sirve. Tampoco se insiste.
        for otra in [None, guardada("otro")] {
            let red = Red::por_leer("mio".into());
            assert!(matches!(red.0.credencial(&pedido, || otra), Err(FallaApi::SinPermiso)));
            assert!(matches!(red.0.credencial(&pedido, no_se_lee), Err(FallaApi::SinPermiso)));
        }

        // Si mientras se leía la persona se desconectó o entró de nuevo, eso es lo que vale.
        let red = Red::por_leer("mio".into());
        let leida = red.0.credencial(&pedido, || {
            red.salir();
            guardada("mio")
        });
        assert!(matches!(leida, Err(FallaApi::SinPermiso)));
        assert!(matches!(red.0.credencial(&pedido, no_se_lee), Err(FallaApi::SinPermiso)));
        let red = Red::por_leer("mio".into());
        let leida = red.0.credencial(&pedido, || {
            red.entrar(Credencial { id_cliente: "mio".into(), renovacion: "nueva".into() }, None);
            guardada("mio")
        });
        assert_eq!(leida.unwrap().0.renovacion, "nueva");
        assert_eq!(red.0.credencial(&pedido, no_se_lee).unwrap().0.renovacion, "nueva");

        // Como en Windows, donde ya viene leída, o no hay.
        assert_eq!(Red::nueva(guardada("mio")).0.credencial(&pedido, no_se_lee).unwrap().0.renovacion, "R");
        assert!(matches!(Red::nueva(None).0.credencial(&pedido, no_se_lee), Err(FallaApi::SinPermiso)));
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
