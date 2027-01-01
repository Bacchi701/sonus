//! Estado de la app y las decisiones que toma.
//!
//! Aquí no se toca el sistema ni la red: cada suceso cambia el estado y deja anotados efectos, que la
//! plataforma ejecuta después. Así todo el comportamiento se puede probar sin abrir una ventana.

mod cambios;
pub mod cuadro;
pub mod entrada;
pub mod navegar;
#[cfg(test)]
mod pruebas;
pub mod sonido;
mod sugerir;

use std::cell::Cell;
use std::collections::HashMap;

use super::ajustes::Ajustes;
use super::api::{Asunto, Cambio, FallaApi, Grupo};
use super::biblioteca::{Biblioteca, Seccion};
use super::caratulas::Caratulas;
use super::consumo::{Medicion, Situacion};
use super::distribucion::{Columna, Distribucion, Medidas};
use super::panel::{Ajuste, Contenido, Destino, Panel};
use super::pedido::Pedido;
use super::reproduccion::{Reloj, Reproduccion};
use super::rutas::Peticion;
use super::segun;
use super::soloist::{Entidad, Marcha, Opciones, Orden, Registro, Repetir, Suceso};
use super::uri::Uri;
use cuadro::{BotonCuadro, Cuadro};

/// Dirección a la que vuelve el navegador después de dar permiso. Hay que registrarla tal cual.
/// Lleva el primer nombre de la app para no obligar a cambiarla en el panel de Spotify.
pub const RETORNO_LOCAL: &str = "http://127.0.0.1:8898/chincol";
/// Nombre con que aparece en la lista de dispositivos de Spotify.
pub const NOMBRE: &str = "Sonus";
/// Se ofrece en los ajustes y en el menú de la bandeja.
pub const INICIAR_SOLA: &str = segun("Iniciar con Windows", "Iniciar con el sistema");

/// Pasado este tiempo la versión del motor se renueva sola; a los 90 días deja de funcionar.
const MOTOR_VIEJO_S: i64 = 60 * 86_400;
const ESPERA_BUSQUEDA_MS: u64 = 350;
const ESPERA_CARGA_MS: u64 = 120;
/// Quietud del puntero antes de mostrar el nombre de un botón.
const ESPERA_ROTULO_MS: u64 = 600;
/// Tiempo para confirmar que se quiere borrar todo.
const ESPERA_BORRAR_MS: u64 = 8000;
/// Cuándo ocuparse de la memoria que dejan sin usar abrir la ventana, cerrarla y empezar una canción. Windows la devuelve en
/// ese momento, así que se espera a que terminen. Linux primero mira por varios segundos qué se usa, y eso parte antes.
const TRAS_ABRIR_MS: u64 = if cfg!(windows) { 8000 } else { 3000 };
const TRAS_CERRAR_MS: u64 = if cfg!(windows) { 4000 } else { 0 };
const TRAS_EMPEZAR_MS: u64 = if cfg!(windows) { 20_000 } else { 0 };
/// Para atender lo que se toque, el motor puede volver a ocupar de golpe todo lo que había devuelto, y ahí se queda. En
/// Windows se le pide de nuevo después de la última vez. Linux nota que creció al medirlo.
const TRAS_TOCAR_MS: u64 = 5000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EstadoMotor {
    SinInstalar,
    Instalando {
        hecho: u32,
        total: u32,
    },
    Apagado,
    Arrancando,
    /// No logró entrar a Spotify. Está apagado y se vuelve a intentar en un momento.
    SinConexion,
    SinEmparejar,
    Listo,
    Falla(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sesion {
    SinEntrar,
    /// Se abrió el navegador y se espera la respuesta.
    Entrando,
    Lista,
    Vencida,
}

/// Campo de texto que se está mostrando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cual {
    Buscador,
    IdCliente,
    Clave,
    /// Cómo se va a llamar una playlist.
    Nombre,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PedidoMotor {
    Instalar,
    GuardarClave(String),
    Encender {
        volumen: u8,
        igualar: bool,
    },
    Apagar,
    Enviar(Orden),
    /// Mirar en su registro por qué no entra a la cuenta, o si la canción avanza de verdad.
    LeerRegistro,
    /// Ver si el cortafuegos del equipo deja entrar al celular que lo va a emparejar.
    MirarCortafuegos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AvisoMotor {
    Avance {
        hecho: u32,
        total: u32,
    },
    Instalado {
        fecha: i64,
    },
    ClaveGuardada,
    Suceso(Suceso),
    Registro(Registro),
    /// Lo que hay que escribir en una terminal para que el cortafuegos deje entrar al celular, si hace falta.
    Cortafuegos(Option<String>),
    /// Terminó sin que se lo pidieran.
    Cayo,
    /// Esta versión ya no sirve.
    Vencido,
    /// No se instaló porque al sistema le falta una biblioteca. Se arregla con esta orden.
    FaltaBiblioteca(String),
    Fallo(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AvisoSesion {
    Lista,
    Cancelada,
    Fallo(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Efecto {
    Api(Asunto, Peticion),
    Motor(PedidoMotor),
    IniciarSesion(String),
    CancelarSesion,
    /// Borra permiso, clave, copias y ajustes.
    Desconectar,
    LeerEstante(Seccion),
    GuardarEstante(Seccion, String),
    GuardarAjustes,
    Navegar(String),
    Copiar(String),
    Menu(Vec<Opcion>),
    /// Deja el foco en el campo de texto y selecciona lo escrito.
    EnfocarCampo,
    /// Devuelve el foco del teclado a la ventana.
    SoltarCampo,
    EscribirCampo(String),
    InicioConWindows(bool),
    TeclasMultimedia(bool),
    Medir,
    /// Devuelve al sistema la memoria que no se está usando, y si se pide, también la del motor.
    Adelgazar {
        motor: bool,
    },
    Bandeja,
    Salir,
}

/// Algo que se puede pedir desde un menú, una tecla multimedia, la bandeja o los controles del escritorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comando {
    Alternar,
    /// Que suene aquí. Si ya suena, o viene en camino, sigue igual.
    Seguir,
    Detener,
    Siguiente,
    Anterior,
    /// Lleva la aguja a ese milisegundo.
    Ir(u32),
    Volumen(u8),
    Aleatorio(bool),
    Repetir(Repetir),
    AbrirVentana,
    InicioConWindows,
    Salir,
    ReproducirObjetivo,
    /// Solo esa canción. Después sigue Spotify con otras parecidas.
    Descubrir,
    AbrirObjetivo,
    Encolar,
    Guardar(bool),
    AgregarALista(Uri),
    AgregarAListaNueva,
    /// A la playlist abierta, una de las que se ofrecen al final.
    AgregarAEsta,
    /// De la playlist que se está mirando.
    QuitarDeLista,
    Renombrar,
    /// Si es de otra persona, solo sale de la biblioteca.
    Eliminar,
    IrAlbum,
    IrArtista(Uri),
    /// La lista de la que viene lo que suena.
    IrContexto,
    AbrirEnSpotify,
    CopiarEnlace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opcion {
    Comando {
        comando: Comando,
        texto: String,
        activa: bool,
        marcada: bool,
    },
    /// Se abre al lado con más opciones.
    Submenu {
        texto: String,
        opciones: Vec<Opcion>,
        activa: bool,
    },
    Separador,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotonAsistente {
    AbrirPanelSpotify,
    CopiarRetorno,
    Entrar,
    CancelarEntrada,
    SinBiblioteca,
    CrearClave,
    Instalar,
    CopiarOrden,
    CambiarClave,
    Reintentar,
    Terminar,
}

/// Lo que hay bajo el puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accion {
    Alternar,
    Siguiente,
    Anterior,
    Aleatorio,
    Repetir,
    GuardarActual,
    VerCola,
    EnSpotify,
    Silencio,
    Volumen,
    Avance,
    VerAlbum,
    VerArtista,
    VerContexto,
    Pestana(Seccion),
    FilaBiblioteca(usize),
    BarraBiblioteca,
    Consumo,
    Ajustes,
    VolverAEntrar,
    Fila(usize),
    ReproducirFila(usize),
    /// Poner en la playlist abierta la canción de esa fila.
    AgregarSugerida(usize),
    OtrasSugeridas,
    BarraPanel,
    ReproducirTodo,
    TodoAleatorio,
    PanelEnSpotify,
    Atras,
    LimpiarBusqueda,
    Reintentar,
    /// El nombre y la carátula de lo que está abierto. Solo tiene menú.
    Cabecera,
    Asistente(BotonAsistente),
    Cuadro(BotonCuadro),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrastre {
    /// Posición a la que iría la aguja al soltar.
    Avance(u32),
    Volumen,
    /// Distancia entre el puntero y el borde de la barra.
    BarraBiblioteca(i32),
    BarraPanel(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Foco {
    Biblioteca,
    #[default]
    Panel,
}

/// Mensaje breve al pie de la ventana.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anuncio {
    pub texto: String,
    hasta: u64,
}

/// Partes de la ventana que hay que volver a dibujar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sucio(pub u8);

impl Sucio {
    /// Solo el avance y el tiempo.
    pub const AVANCE: Self = Self(1);
    pub const BANDA: Self = Self(2);
    pub const BIBLIOTECA: Self = Self(4);
    pub const PANEL: Self = Self(8);
    pub const TODO: Self = Self(15);

    pub fn tiene(self, otro: Self) -> bool {
        self.0 & otro.0 != 0
    }
}

/// A qué se refiere el menú contextual abierto.
#[derive(Debug, Clone, PartialEq)]
struct Objetivo {
    uri: Uri,
    titulo: String,
    album: Option<Uri>,
    /// Nombre y dirección de cada uno.
    artistas: Vec<(String, Uri)>,
    /// La playlist en la que está, si se puede sacar de ahí.
    lista: Option<(Uri, String)>,
    accion: Accion,
}

pub struct App {
    pub ajustes: Ajustes,
    pub rep: Reproduccion,
    pub motor: EstadoMotor,
    /// La orden que le abre el cortafuegos al celular, si hay uno que no lo deja entrar.
    pub cortafuegos: Option<String>,
    /// La última de esas que copiaron.
    orden_copiada: Option<String>,
    /// La orden que instala la biblioteca que le faltó al motor en este sistema.
    pub dependencia: Option<String>,
    pub tiene_clave: bool,
    pub sesion: Sesion,
    pub biblioteca: Biblioteca,
    pub panel: Panel,
    pub columna: Columna,
    pub caratulas: Caratulas,
    /// `Some` mientras hay ventana.
    pub medidas: Option<Medidas>,
    /// La ventana está minimizada: no vale la pena mover la aguja.
    pub oculta: bool,
    /// Se está escribiendo en el campo de texto.
    pub campo_enfocado: bool,
    pub encima: Option<Accion>,
    /// Hay que decir cómo se llama lo que está bajo el puntero.
    pub rotulo: bool,
    /// Posición del puntero, para mostrar el tiempo sobre la barra.
    pub puntero: (i32, i32),
    pub arrastre: Option<Arrastre>,
    pub foco: Foco,
    /// Muestra el contorno de la fila elegida solo si se está usando el teclado.
    pub con_teclado: bool,
    pub anuncio: Option<Anuncio>,
    /// Si lo que suena está en «Canciones que te gustan». `None` mientras no se sabe.
    pub guardada: Option<(Uri, bool)>,
    /// Lo mismo de las canciones que se han visto. `None` si se preguntó y no ha llegado.
    gustan: HashMap<Uri, Option<bool>>,
    usuario_en_camino: bool,
    /// Cambio en una playlist que espera a que la persona dé permiso en el navegador.
    cambio_pendiente: Option<Cambio>,
    pub inicio_con_windows: bool,
    /// Canción que se pidió y todavía no empieza.
    anticipo: Option<Entidad>,
    pedido: Option<Pedido>,
    opciones_pedidas: Option<Opciones>,
    volumen_previo: u8,
    dispositivo: Option<String>,
    /// El dispositivo se buscó para el pedido actual, así que un 404 no es culpa suya.
    dispositivo_confirmado: bool,
    intentos_dispositivo: u8,
    /// Ya se pidió que la cuenta pase a este equipo para el pedido actual.
    activando: bool,
    despachar_en: Option<u64>,
    /// Volumen elegido mientras la cuenta sonaba en otro lado.
    volumen_pendiente: Option<u8>,
    /// Canción que se puso sola, sin lista detrás.
    suelta: Option<String>,
    /// La canción sola ya terminó. Si a esta hora no ha seguido otra, se dice por qué.
    sin_parecida_en: Option<u64>,
    /// La última lista que sonó aquí, aunque Spotify ya haya seguido con otras canciones.
    ultima_lista: Option<Uri>,
    /// Qué sonaba cuando se le preguntó al motor con qué sigue, y cuando hubo que preguntarle de nuevo.
    cola_de: String,
    repreguntada: String,
    cola_en: Option<u64>,
    /// Para no ofrecer siempre lo mismo.
    azar: u64,
    /// Última canción por la que hubo que reiniciar el motor.
    pegada: String,
    registro_en: Option<u64>,
    /// Desde cuándo no se logra entrar a Spotify, y cuántas veces se ha intentado.
    sin_entrar: Option<(u64, u32)>,
    reintentar_en: Option<u64>,
    arranque: u64,
    instalado: Option<u64>,
    rueda_volumen: f32,
    /// Alto del asistente, que depende de cómo se parte el texto. Lo anota quien lo dibuja.
    pub alto_asistente: Cell<i32>,
    encender_al_instalar: bool,
    clave_por_guardar: Option<String>,
    texto_id: String,
    texto_clave: String,
    /// Lo que se está preguntando encima de todo lo demás.
    pub cuadro: Option<Cuadro>,
    texto_nombre: String,
    /// El último clic cerró un cuadro.
    recien_cerrado: bool,
    historial: Vec<Panel>,
    objetivo: Option<Objetivo>,
    vuelta: u32,
    /// Cambia al desconectar.
    cuenta: u32,
    caidas: Vec<u64>,
    sospecha: Option<sonido::Sospecha>,
    busqueda_en: Option<u64>,
    cargar_en: Option<u64>,
    medir_en: Option<u64>,
    adelgazar_en: Option<u64>,
    adelgazar_motor: bool,
    /// Cuándo pedirle al motor lo que usó para lo último que atendió.
    soltar_en: Option<u64>,
    rotulo_en: Option<u64>,
    /// Hasta cuándo vale el primer clic en borrar todo.
    borrar_hasta: Option<u64>,
    efectos: Vec<Efecto>,
    sucio: Sucio,
}

impl App {
    pub fn nueva(ajustes: Ajustes, tiene_clave: bool, tiene_permiso: bool, reloj: Reloj) -> Self {
        let mut rep = Reproduccion::nueva(ajustes.volumen, reloj.mono);
        if let Some(retorno) = &ajustes.retorno {
            rep.recordar(retorno, reloj.mono);
        }
        let motor = if ajustes.motor_fecha > 0 { EstadoMotor::Apagado } else { EstadoMotor::SinInstalar };
        // El permiso sigue en el disco aunque hayan elegido seguir sin biblioteca.
        let con_cuenta = tiene_permiso && ajustes.con_biblioteca && !ajustes.id_cliente.is_empty();
        let sesion = if con_cuenta { Sesion::Lista } else { Sesion::SinEntrar };
        Self {
            rep,
            motor,
            cortafuegos: None,
            orden_copiada: None,
            dependencia: None,
            tiene_clave,
            sesion,
            biblioteca: Biblioteca::default(),
            panel: Panel::nuevo(Destino::leer(&ajustes.destino), 0),
            columna: Columna::default(),
            caratulas: Caratulas::default(),
            medidas: None,
            oculta: false,
            campo_enfocado: false,
            encima: None,
            rotulo: false,
            puntero: (-1, -1),
            arrastre: None,
            foco: Foco::default(),
            con_teclado: false,
            anuncio: None,
            guardada: None,
            gustan: HashMap::new(),
            usuario_en_camino: false,
            cambio_pendiente: None,
            inicio_con_windows: false,
            anticipo: None,
            pedido: None,
            opciones_pedidas: None,
            volumen_previo: ajustes.volumen,
            dispositivo: None,
            dispositivo_confirmado: false,
            intentos_dispositivo: 0,
            activando: false,
            despachar_en: None,
            volumen_pendiente: None,
            suelta: None,
            sin_parecida_en: None,
            ultima_lista: None,
            cola_de: String::new(),
            repreguntada: String::new(),
            cola_en: None,
            azar: reloj.epoca as u64,
            pegada: String::new(),
            registro_en: None,
            sin_entrar: None,
            reintentar_en: None,
            arranque: 0,
            instalado: None,
            rueda_volumen: 0.0,
            alto_asistente: Cell::new(0),
            encender_al_instalar: false,
            clave_por_guardar: None,
            texto_id: String::new(),
            texto_clave: String::new(),
            cuadro: None,
            texto_nombre: String::new(),
            recien_cerrado: false,
            historial: Vec::new(),
            objetivo: None,
            vuelta: 0,
            cuenta: 0,
            caidas: Vec::new(),
            sospecha: None,
            busqueda_en: None,
            cargar_en: None,
            medir_en: None,
            adelgazar_en: None,
            adelgazar_motor: false,
            soltar_en: None,
            rotulo_en: None,
            borrar_hasta: None,
            efectos: Vec::new(),
            sucio: Sucio::default(),
            ajustes,
        }
    }

    /// Efectos pendientes, en orden.
    pub fn efectos(&mut self) -> Vec<Efecto> {
        std::mem::take(&mut self.efectos)
    }

    pub fn por_dibujar(&mut self) -> Sucio {
        std::mem::take(&mut self.sucio)
    }

    fn efecto(&mut self, e: Efecto) {
        self.efectos.push(e);
    }

    fn ensuciar(&mut self, parte: Sucio) {
        self.sucio.0 |= parte.0;
    }

    pub fn anunciar(&mut self, texto: impl Into<String>, reloj: Reloj) {
        let texto = texto.into();
        // Más tiempo cuanto más hay que leer.
        let hasta = reloj.mono + 2500 + texto.chars().count() as u64 * 55;
        self.anuncio = Some(Anuncio { texto, hasta });
        self.ensuciar(Sucio::TODO);
    }

    /// Falta algún paso que solo puede hacer la persona.
    pub fn sin_preparar(&self) -> bool {
        self.falta_biblioteca() || self.falta_motor() || !self.ajustes.emparejado
    }

    pub fn falta_biblioteca(&self) -> bool {
        self.ajustes.con_biblioteca && matches!(self.sesion, Sesion::SinEntrar | Sesion::Entrando)
    }

    pub fn falta_motor(&self) -> bool {
        self.ajustes.motor_fecha == 0 || !self.tiene_clave
    }

    /// El asistente ocupa la ventana completa.
    pub fn en_asistente(&self) -> bool {
        self.panel.destino == Destino::Asistente
    }

    pub fn distribucion(&self) -> Option<Distribucion> {
        let buscando = self.panel.destino == Destino::Busqueda;
        Some(Distribucion::nueva(self.medidas?, self.columna, self.en_asistente(), buscando))
    }

    /// Lo que se muestra como canción actual: la que se acaba de pedir, o la que suena.
    pub fn a_la_vista(&self) -> &Entidad {
        self.anticipo.as_ref().unwrap_or(&self.rep.pista)
    }

    /// Dónde va la canción a la vista. Si todavía no empieza, desde dónde lo hará.
    pub fn posicion(&self, ahora: u64) -> u32 {
        self.pedido.as_ref().map_or_else(|| self.rep.posicion(ahora), |p| p.posicion_ms)
    }

    /// Hay una canción pedida que todavía no empieza.
    pub fn esperando(&self) -> bool {
        self.pedido.is_some()
    }

    /// Texto que aparece al pasar por el icono de la bandeja.
    pub fn leyenda(&self) -> String {
        let pista = self.a_la_vista();
        if pista.vacia() {
            return NOMBRE.into();
        }
        let marcha = if self.motor == EstadoMotor::SinConexion {
            "Sin conexión: "
        } else if self.rep.en_marcha() || self.esperando() {
            ""
        } else if self.rep.en_otra_parte() {
            "En otro dispositivo: "
        } else {
            "En pausa: "
        };
        format!("{marcha}{}\n{}", pista.nombre, pista.autores_en_linea())
    }

    fn pedir(&mut self, asunto: Asunto, peticion: Peticion) {
        self.efecto(Efecto::Api(asunto, peticion));
    }

    /// Lo que debe decir un campo al aparecer.
    pub fn texto_de(&self, cual: Cual) -> &str {
        match cual {
            Cual::Buscador => match &self.panel.contenido {
                Contenido::Busqueda(b) => &b.texto,
                _ => "",
            },
            Cual::IdCliente if self.texto_id.is_empty() => &self.ajustes.id_cliente,
            Cual::IdCliente => &self.texto_id,
            Cual::Clave => &self.texto_clave,
            Cual::Nombre => &self.texto_nombre,
        }
    }

    // ---- Ventana ----------------------------------------------------------------------------

    pub fn abrir_ventana(&mut self, medidas: Medidas, reloj: Reloj) {
        self.medidas = Some(medidas);
        for s in Seccion::TODAS {
            self.efecto(Efecto::LeerEstante(s));
        }
        let destino =
            if self.sin_preparar() { Destino::Asistente } else { Destino::leer(&self.ajustes.destino) };
        self.columna = Columna::Biblioteca;
        self.mostrar(Panel::nuevo(destino, 0), reloj);
        self.columna = if destino == Destino::Asistente { Columna::Panel } else { Columna::Biblioteca };
        self.poner_al_dia(self.biblioteca.seccion, false, reloj);
        // El menú de una canción ofrece las playlists aunque se esté mirando otra sección.
        self.poner_al_dia(Seccion::Listas, false, reloj);
        self.revisar_guardada();
        // El motor parte junto con la ventana para que la primera canción no tarde.
        self.encender(reloj);
        self.medir_en = Some(reloj.mono + 3000);
        self.adelgazar(TRAS_ABRIR_MS, true, reloj);
        self.ensuciar(Sucio::TODO);
    }

    pub fn redimensionar(&mut self, medidas: Medidas, reloj: Reloj) {
        if self.medidas == Some(medidas) {
            return;
        }
        // Si cambia la escala, la fila que estaba arriba sigue arriba.
        let fila = self.medidas.map(|m| self.panel.en(self.panel.desplazamiento, &m));
        let otra_escala = self.medidas.is_some_and(|m| m.escala != medidas.escala);
        self.medidas = Some(medidas);
        if let (true, Some(fila)) = (otra_escala, fila) {
            self.panel.desplazamiento = self.panel.arriba(fila, &medidas);
        }
        self.acomodar();
        self.cargar_en = Some(reloj.mono + ESPERA_CARGA_MS);
        self.ensuciar(Sucio::TODO);
    }

    /// Suelta todo lo que solo servía para la ventana. La música sigue.
    pub fn cerrar_ventana(&mut self, reloj: Reloj) {
        self.medidas = None;
        self.oculta = false;
        self.campo_enfocado = false;
        self.vuelta += 1;
        self.panel = Panel::nuevo(Destino::Consumo, self.vuelta);
        self.historial = Vec::new();
        self.biblioteca.soltar();
        self.caratulas.vaciar();
        self.gustan = HashMap::new();
        self.encima = None;
        self.rotulo = false;
        self.rotulo_en = None;
        self.borrar_hasta = None;
        self.arrastre = None;
        self.anuncio = None;
        self.objetivo = None;
        self.busqueda_en = None;
        self.cargar_en = None;
        self.cola_en = None;
        self.cola_de = String::new();
        self.repreguntada = String::new();
        self.texto_id = String::new();
        self.texto_clave = String::new();
        self.cuadro = None;
        self.texto_nombre = String::new();
        self.dejar_de_insistir();
        self.anotar_retorno(reloj);
        self.efecto(Efecto::GuardarAjustes);
        self.adelgazar(TRAS_CERRAR_MS, true, reloj);
        self.medir_en = Some(reloj.mono + 45_000);
    }

    /// Programa la próxima devolución de memoria. El motor solo entra cuando dejó algo atrás: al
    /// navegar no cambia, y no hay por qué molestarlo mientras suena.
    fn adelgazar(&mut self, espera: u64, motor: bool, reloj: Reloj) {
        if espera == 0 {
            // Sin programar nada, que en la bandeja sería despertar otra vez.
            return self.efecto(Efecto::Adelgazar { motor });
        }
        self.adelgazar_en = Some(reloj.mono + espera);
        self.adelgazar_motor |= motor;
    }

    /// El motor acaba de atender algo. Va aparte de lo ya programado: a una canción que empieza hay que pedirle esto pronto, y
    /// otra vez cuando termina de cargar.
    fn soltar_pronto(&mut self, reloj: Reloj) {
        if cfg!(windows) {
            self.soltar_en = Some(reloj.mono + TRAS_TOCAR_MS);
        }
    }

    // ---- Reloj ------------------------------------------------------------------------------

    /// Milisegundos hasta la próxima vez que la app necesite despertar.
    pub fn proximo(&self, reloj: Reloj) -> Option<u64> {
        let ahora = reloj.mono;
        let mut plazos: Vec<u64> = Vec::new();
        let fijos = [
            self.busqueda_en,
            self.cargar_en,
            self.medir_en,
            self.adelgazar_en,
            self.soltar_en,
            self.despachar_en,
            self.registro_en,
            self.sin_parecida_en,
            self.cola_en,
            self.reintentar_en,
            self.rotulo_en,
            self.borrar_hasta,
        ];
        plazos.extend(fijos.into_iter().flatten());
        plazos.extend(self.anuncio.as_ref().map(|a| a.hasta));
        plazos.extend(self.pedido.as_ref().and_then(|p| p.proxima_revision(ahora)).map(|ms| ahora + ms));
        plazos.extend(self.proximo_control(ahora));
        if self.se_ve() && self.rep.avanza() {
            // Justo después de cambiar de segundo.
            plazos.push(ahora + 1005 - (self.rep.posicion(ahora) % 1000) as u64);
        }
        plazos.into_iter().min().map(|plazo| plazo.saturating_sub(ahora).max(10))
    }

    fn se_ve(&self) -> bool {
        self.medidas.is_some() && !self.oculta
    }

    pub fn tic(&mut self, reloj: Reloj) {
        let ahora = reloj.mono;
        let vencio = |plazo: &mut Option<u64>| plazo.take_if(|p| *p <= ahora).is_some();
        if vencio(&mut self.busqueda_en) {
            self.buscar_en_spotify();
        }
        if vencio(&mut self.cargar_en) {
            self.cargar_visible();
        }
        if vencio(&mut self.adelgazar_en) {
            let motor = std::mem::take(&mut self.adelgazar_motor);
            self.efecto(Efecto::Adelgazar { motor });
        }
        if vencio(&mut self.soltar_en) {
            self.efecto(Efecto::Adelgazar { motor: true });
        }
        if vencio(&mut self.medir_en) {
            self.efecto(Efecto::Medir);
        }
        if vencio(&mut self.rotulo_en) {
            self.rotulo = true;
            self.ensuciar(Sucio::TODO);
        }
        if vencio(&mut self.borrar_hasta) {
            self.ensuciar(Sucio::PANEL);
        }
        if self.anuncio.as_ref().is_some_and(|a| a.hasta <= ahora) {
            self.anuncio = None;
            self.ensuciar(Sucio::TODO);
        }
        if self.se_ve() && self.rep.avanza() {
            self.ensuciar(Sucio::AVANCE);
        }
        if vencio(&mut self.reintentar_en) {
            self.encender(reloj);
        }
        if vencio(&mut self.sin_parecida_en) {
            self.avisar_sin_parecida(reloj);
        }
        if vencio(&mut self.cola_en) {
            self.mirar_cola_otra_vez();
        }
        self.revisar_pedido(reloj);
        self.vigilar_motor(reloj);
    }

    /// Situación de la tabla en la que se está ahora, si es una de las tres.
    pub fn situacion(&self, reloj: Reloj) -> Option<Situacion> {
        if self.rep.marcha() == Marcha::Sonando && self.motor == EstadoMotor::Listo {
            return Some(if self.medidas.is_some() { Situacion::Ventana } else { Situacion::Bandeja });
        }
        let apagado = !self.motor_encendido() && !self.rep.pista.vacia();
        (apagado && self.rep.pausa_larga(reloj.mono)).then_some(Situacion::Pausa)
    }

    /// Resultado de medir la memoria.
    pub fn medida(&mut self, app: u64, motor: u64, reloj: Reloj) {
        let medicion = Medicion { app, motor, cuando: reloj.epoca / 1000 };
        let situacion = self.situacion(reloj);
        self.ajustes.consumo.anotar(situacion, medicion);
        self.medir_en = if self.medidas.is_some() {
            self.ensuciar(Sucio::BIBLIOTECA);
            if self.panel.destino == Destino::Consumo {
                self.ensuciar(Sucio::PANEL);
            }
            Some(reloj.mono + 5000)
        } else if situacion == Some(Situacion::Bandeja) {
            // En la bandeja basta con mirar de vez en cuando.
            Some(reloj.mono + 10 * 60_000)
        } else {
            None
        };
        if self.medidas.is_none() && situacion.is_some() {
            self.efecto(Efecto::GuardarAjustes);
        }
    }

    /// Lo que hay que dejar escrito antes de terminar.
    pub fn despedida(&mut self, reloj: Reloj) {
        self.anotar_retorno(reloj);
        self.efecto(Efecto::GuardarAjustes);
    }

    // ---- Preparación ------------------------------------------------------------------------

    pub fn sesion(&mut self, aviso: AvisoSesion, reloj: Reloj) {
        if aviso == AvisoSesion::Lista {
            self.ajustes.cambia_listas = true;
            // Pudo entrar con otra cuenta.
            self.ajustes.usuario = String::new();
        }
        if self.sesion == Sesion::Lista && self.cambio_pendiente.is_some() {
            // Solo faltaba ampliar el permiso: el que había sigue sirviendo, resulte o no.
            self.efecto(Efecto::GuardarAjustes);
            self.preguntar_usuario();
            return self.seguir_con_el_cambio(&aviso, reloj);
        }
        self.cambio_pendiente = None;
        match aviso {
            AvisoSesion::Lista => {
                self.sesion = Sesion::Lista;
                self.ajustes.con_biblioteca = true;
                self.empezar_cuenta();
                self.efecto(Efecto::GuardarAjustes);
                self.poner_al_dia(self.biblioteca.seccion, true, reloj);
                self.revisar_guardada();
                self.anunciar("Biblioteca conectada.", reloj);
                if !self.en_asistente() {
                    self.recargar_panel(reloj);
                }
            }
            AvisoSesion::Cancelada => self.sesion = Sesion::SinEntrar,
            AvisoSesion::Fallo(motivo) => {
                self.sesion = Sesion::SinEntrar;
                self.anunciar(motivo, reloj);
            }
        }
        self.terminar_asistente(reloj);
        self.ensuciar(Sucio::TODO);
    }

    /// Lo que se sabía, y lo que venía en camino, puede ser de otra persona. La biblioteca se sigue viendo mientras
    /// llega la nueva.
    fn empezar_cuenta(&mut self) {
        self.cuenta += 1;
        self.usuario_en_camino = false;
        self.gustan.clear();
        self.guardada = None;
        self.biblioteca.olvidar_revision();
    }

    /// Desde aquí nada se muestra ni se cambia con la cuenta que había, aunque su permiso siga sirviendo.
    fn dejar_cuenta(&mut self, sesion: Sesion) {
        self.sesion = sesion;
        self.empezar_cuenta();
    }

    fn asistente(&mut self, boton: BotonAsistente, reloj: Reloj) {
        match boton {
            BotonAsistente::AbrirPanelSpotify => {
                self.efecto(Efecto::Navegar("https://developer.spotify.com/dashboard".into()))
            }
            BotonAsistente::CopiarRetorno => {
                self.efecto(Efecto::Copiar(RETORNO_LOCAL.into()));
                self.anunciar("Dirección copiada.", reloj);
            }
            BotonAsistente::Entrar => self.entrar(reloj),
            BotonAsistente::CancelarEntrada => {
                self.sesion = Sesion::SinEntrar;
                self.efecto(Efecto::CancelarSesion);
            }
            BotonAsistente::SinBiblioteca => {
                self.ajustes.con_biblioteca = false;
                self.efecto(Efecto::GuardarAjustes);
                self.terminar_asistente(reloj);
            }
            BotonAsistente::CrearClave => {
                self.efecto(Efecto::Navegar("https://developer.spotify.com/dashboard/soloist".into()))
            }
            BotonAsistente::Instalar => self.instalar(reloj),
            BotonAsistente::CopiarOrden => {
                let orden = if self.falta_motor() {
                    self.dependencia.clone()
                } else {
                    self.orden_copiada.clone_from(&self.cortafuegos);
                    self.cortafuegos.clone()
                };
                if let Some(orden) = orden {
                    self.efecto(Efecto::Copiar(orden));
                    self.anunciar("Orden copiada. En la terminal se pega con Ctrl+Mayús+V.", reloj);
                }
            }
            BotonAsistente::CambiarClave => self.cambiar_clave(reloj),
            BotonAsistente::Reintentar => self.encender(reloj),
            BotonAsistente::Terminar => {
                let destino = Destino::leer(&self.ajustes.destino);
                self.mostrar(Panel::nuevo(destino, 0), reloj);
            }
        }
        self.ensuciar(Sucio::TODO);
    }

    /// La orden que copiaron le abría paso a un motor que ya no está: el de ahora atiende en otro puerto.
    pub fn orden_vencida(&self) -> bool {
        self.cortafuegos.is_some() && self.orden_copiada.is_some() && self.cortafuegos != self.orden_copiada
    }

    /// Con otra clave puede hacer falta emparejar de nuevo. Si no, el motor entra solo y no se nota.
    fn cambiar_clave(&mut self, reloj: Reloj) {
        self.apagar_motor(reloj);
        self.tiene_clave = false;
        self.ajustes.emparejado = false;
    }

    fn entrar(&mut self, reloj: Reloj) {
        let escrito = self.texto_id.trim();
        let id =
            if escrito.is_empty() { self.ajustes.id_cliente.clone() } else { escrito.to_ascii_lowercase() };
        if !super::ajustes::id_cliente_valido(&id) {
            self.anunciar("Ese Client ID no está completo. Son 32 letras y números.", reloj);
            return;
        }
        self.ajustes.id_cliente = id.clone();
        self.dejar_cuenta(Sesion::Entrando);
        self.efecto(Efecto::GuardarAjustes);
        self.efecto(Efecto::IniciarSesion(id));
        self.ensuciar(Sucio::TODO);
    }

    fn instalar(&mut self, reloj: Reloj) {
        let clave = self.texto_clave.trim().to_string();
        if !self.tiene_clave && (clave.len() < 8 || clave.contains(char::is_whitespace)) {
            self.anunciar("Pega la clave completa, sin espacios.", reloj);
            return;
        }
        self.clave_por_guardar = Some(clave).filter(|c| !c.is_empty());
        self.encender_al_instalar = true;
        self.dependencia = None;
        if self.ajustes.motor_fecha == 0 {
            self.motor = EstadoMotor::Instalando { hecho: 0, total: 0 };
            self.efecto(Efecto::Motor(PedidoMotor::Instalar));
        } else {
            self.guardar_clave(reloj);
        }
    }

    fn guardar_clave(&mut self, reloj: Reloj) {
        if let Some(clave) = self.clave_por_guardar.take() {
            self.efecto(Efecto::Motor(PedidoMotor::GuardarClave(clave)));
        } else if std::mem::take(&mut self.encender_al_instalar) && self.tiene_clave {
            self.encender(reloj);
        }
    }

    /// Pasa del asistente a la app cuando ya no falta nada.
    fn terminar_asistente(&mut self, reloj: Reloj) {
        if self.en_asistente() && !self.sin_preparar() {
            self.asistente(BotonAsistente::Terminar, reloj);
            self.anunciar("Todo listo. Elige algo y que suene.", reloj);
        }
    }

    fn desconectar(&mut self, reloj: Reloj) {
        self.apagar_motor(reloj);
        self.efecto(Efecto::Desconectar);
        let marco = self.ajustes.marco;
        let motor_fecha = self.ajustes.motor_fecha;
        self.ajustes = Ajustes { marco, motor_fecha, ..Ajustes::default() };
        self.rep = Reproduccion::nueva(self.ajustes.volumen, reloj.mono);
        self.sesion = Sesion::SinEntrar;
        self.tiene_clave = false;
        self.guardada = None;
        self.gustan = HashMap::new();
        self.cambio_pendiente = None;
        self.usuario_en_camino = false;
        self.dispositivo = None;
        self.biblioteca = Biblioteca::default();
        self.cuenta += 1;
        self.caratulas.vaciar();
        self.historial = Vec::new();
        self.efecto(Efecto::GuardarAjustes);
        self.efecto(Efecto::TeclasMultimedia(self.ajustes.teclas_multimedia));
        self.efecto(Efecto::Bandeja);
        self.mostrar(Panel::nuevo(Destino::Asistente, 0), reloj);
        self.anunciar("Se borraron tu permiso, tu clave y las copias.", reloj);
    }

    fn ajustar(&mut self, ajuste: Ajuste, reloj: Reloj) {
        match ajuste {
            Ajuste::InicioConWindows => self.comando(Comando::InicioConWindows, reloj),
            Ajuste::TeclasMultimedia => {
                self.ajustes.teclas_multimedia = !self.ajustes.teclas_multimedia;
                self.efecto(Efecto::TeclasMultimedia(self.ajustes.teclas_multimedia));
            }
            Ajuste::IgualarVolumen => {
                self.ajustes.igualar_volumen = !self.ajustes.igualar_volumen;
                if self.motor_encendido() {
                    self.anunciar("Se aplicará la próxima vez que arranque el motor.", reloj);
                }
            }
            Ajuste::Tema => self.ajustes.tema = self.ajustes.tema.siguiente(),
            Ajuste::Cuenta | Ajuste::Clave => {
                if ajuste == Ajuste::Cuenta {
                    self.ajustes.con_biblioteca = true;
                    self.dejar_cuenta(Sesion::SinEntrar);
                } else {
                    self.cambiar_clave(reloj);
                }
                self.mostrar(Panel::nuevo(Destino::Asistente, 0), reloj);
            }
            Ajuste::Motor => {
                if !matches!(self.motor, EstadoMotor::Instalando { .. }) {
                    self.encender_al_instalar = self.motor_encendido();
                    self.apagar_motor(reloj);
                    self.motor = EstadoMotor::Instalando { hecho: 0, total: 0 };
                    self.efecto(Efecto::Motor(PedidoMotor::Instalar));
                }
            }
            Ajuste::Desconectar => {
                if self.borrar_hasta.take().is_some() {
                    self.desconectar(reloj);
                } else {
                    self.borrar_hasta = Some(reloj.mono + ESPERA_BORRAR_MS);
                    self.ensuciar(Sucio::PANEL);
                }
                return;
            }
        }
        self.efecto(Efecto::GuardarAjustes);
        self.ensuciar(Sucio::TODO);
    }

    /// Se hizo un primer clic en borrar todo y falta el segundo.
    pub fn por_borrar(&self) -> bool {
        self.borrar_hasta.is_some()
    }

    /// Una respuesta con permiso vencido cambia el estado de toda la app.
    fn anotar_falla(&mut self, falla: &FallaApi) {
        if *falla == FallaApi::SinPermiso && self.sesion == Sesion::Lista {
            self.sesion = Sesion::Vencida;
            self.ensuciar(Sucio::TODO);
        }
    }

    fn grupo_por_ver(&self) -> Option<&super::panel::Busqueda> {
        match &self.panel.contenido {
            Contenido::Busqueda(b) => Some(b),
            _ => None,
        }
    }

    fn ver_mas(&mut self, grupo: Grupo) {
        let vuelta = self.panel.vuelta;
        let Some(texto) = self.grupo_por_ver().map(|b| b.texto.clone()) else { return };
        if let Contenido::Busqueda(b) = &mut self.panel.contenido
            && !b.cargando
            && let Some(desde) = b.ver_mas(grupo)
        {
            b.cargando = true;
            let peticion = super::rutas::buscar(&texto, grupo.tipo(), desde);
            self.pedir(Asunto::Busqueda { vuelta, grupo: Some(grupo) }, peticion);
        }
        self.ensuciar(Sucio::PANEL);
    }
}
