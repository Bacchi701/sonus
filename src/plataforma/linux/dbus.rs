//! El canal por donde se hablan los programas de un escritorio de Linux: la bandeja, los controles multimedia, los
//! avisos. Cubre lo que la app usa; una biblioteca completa trae su propio motor de tareas y ocupa más que la app.
//!
//! Nada aquí espera: se manda y se recibe cuando se puede, y cada respuesta llega como un mensaje más.

use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::PathBuf;

use super::superficie::oido;

/// Lo que la app intercambia nunca pasa de unos pocos kilobytes.
const MENSAJE_MAXIMO: usize = 1024 * 1024;
/// Si se junta tanto sin que el otro lado lo lea, es que está colgado.
const PENDIENTE_MAXIMO: usize = 4 * 1024 * 1024;
/// Lo que permite el estándar.
const NIVELES: usize = 64;
const DESCRIPTORES: usize = 16;

pub const BUS: &str = "org.freedesktop.DBus";
pub const RUTA_BUS: &str = "/org/freedesktop/DBus";
pub const PROPIEDADES: &str = "org.freedesktop.DBus.Properties";

#[derive(Debug, Clone, PartialEq)]
pub enum Valor {
    Byte(u8),
    Si(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    Texto(String),
    /// Nombre de un objeto de otro programa.
    Ruta(String),
    Firma(String),
    /// Lugar que ocupa entre los descriptores que acompañan al mensaje.
    Descriptor(u32),
    Bytes(Vec<u8>),
    /// Con el tipo de sus elementos, que hace falta aunque esté vacía.
    Lista(String, Vec<Valor>),
    Grupo(Vec<Valor>),
    /// Una entrada de un diccionario, que es una lista de estas.
    Par(Box<Valor>, Box<Valor>),
    Variante(Box<Valor>),
}

impl From<&str> for Valor {
    fn from(t: &str) -> Self {
        Self::Texto(t.into())
    }
}

impl Valor {
    pub fn variante(self) -> Self {
        Self::Variante(Box::new(self))
    }

    /// Un diccionario de nombres con valores de cualquier tipo.
    pub fn ficha(entradas: Vec<(&str, Valor)>) -> Self {
        let pares = entradas.into_iter().map(|(k, v)| Self::Par(Box::new(k.into()), Box::new(v.variante())));
        Self::Lista("{sv}".into(), pares.collect())
    }

    pub fn textos(lista: &[&str]) -> Self {
        Self::Lista("s".into(), lista.iter().map(|t| (*t).into()).collect())
    }

    #[cfg(test)]
    pub fn texto(&self) -> Option<&str> {
        match self {
            Self::Texto(t) | Self::Ruta(t) => Some(t),
            _ => None,
        }
    }

    /// Lo que hay dentro, si viene envuelto.
    pub fn dentro(&self) -> &Self {
        match self {
            Self::Variante(v) => v.dentro(),
            otro => otro,
        }
    }

    fn firmar(&self, f: &mut String) {
        match self {
            Self::Byte(_) => f.push('y'),
            Self::Si(_) => f.push('b'),
            Self::I16(_) => f.push('n'),
            Self::U16(_) => f.push('q'),
            Self::I32(_) => f.push('i'),
            Self::U32(_) => f.push('u'),
            Self::I64(_) => f.push('x'),
            Self::U64(_) => f.push('t'),
            Self::F64(_) => f.push('d'),
            Self::Texto(_) => f.push('s'),
            Self::Ruta(_) => f.push('o'),
            Self::Firma(_) => f.push('g'),
            Self::Descriptor(_) => f.push('h'),
            Self::Bytes(_) => f.push_str("ay"),
            Self::Lista(tipo, _) => {
                f.push('a');
                f.push_str(tipo);
            }
            Self::Grupo(partes) => {
                f.push('(');
                partes.iter().for_each(|p| p.firmar(f));
                f.push(')');
            }
            Self::Par(k, v) => {
                f.push('{');
                k.firmar(f);
                v.firmar(f);
                f.push('}');
            }
            Self::Variante(_) => f.push('v'),
        }
    }
}

fn firma_de(valores: &[Valor]) -> String {
    let mut f = String::new();
    valores.iter().for_each(|v| v.firmar(&mut f));
    f
}

/// Cada tipo parte en un múltiplo de su tamaño.
fn paso_de(tipo: u8) -> usize {
    match tipo {
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b's' | b'o' | b'a' | b'h' => 4,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 1,
    }
}

// ---- Escribir ------------------------------------------------------------------------------------

#[derive(Default)]
struct Escritor(Vec<u8>);

impl Escritor {
    fn alinear(&mut self, paso: usize) {
        self.0.resize(self.0.len().next_multiple_of(paso), 0);
    }

    fn numero<const N: usize>(&mut self, bytes: [u8; N]) {
        self.alinear(N);
        self.0.extend(bytes);
    }

    fn texto(&mut self, t: &str) {
        self.numero((t.len() as u32).to_le_bytes());
        self.0.extend(t.as_bytes());
        self.0.push(0);
    }

    fn firma(&mut self, f: &str) {
        self.0.push(f.len() as u8);
        self.0.extend(f.as_bytes());
        self.0.push(0);
    }

    fn valor(&mut self, v: &Valor) {
        match v {
            Valor::Byte(b) => self.0.push(*b),
            Valor::Si(b) => self.numero(u32::from(*b).to_le_bytes()),
            Valor::I16(n) => self.numero(n.to_le_bytes()),
            Valor::U16(n) => self.numero(n.to_le_bytes()),
            Valor::I32(n) => self.numero(n.to_le_bytes()),
            Valor::U32(n) | Valor::Descriptor(n) => self.numero(n.to_le_bytes()),
            Valor::I64(n) => self.numero(n.to_le_bytes()),
            Valor::U64(n) => self.numero(n.to_le_bytes()),
            Valor::F64(n) => self.numero(n.to_le_bytes()),
            Valor::Texto(t) | Valor::Ruta(t) => self.texto(t),
            Valor::Firma(f) => self.firma(f),
            Valor::Bytes(b) => {
                self.numero((b.len() as u32).to_le_bytes());
                self.0.extend(b);
            }
            Valor::Lista(tipo, valores) => {
                self.numero(0u32.to_le_bytes());
                let largo = self.0.len() - 4;
                self.alinear(paso_de(tipo.as_bytes().first().copied().unwrap_or_default()));
                // El relleno antes del primero no cuenta.
                let desde = self.0.len();
                valores.iter().for_each(|v| self.valor(v));
                let ocupa = (self.0.len() - desde) as u32;
                self.0[largo..largo + 4].copy_from_slice(&ocupa.to_le_bytes());
            }
            Valor::Grupo(partes) => {
                self.alinear(8);
                partes.iter().for_each(|p| self.valor(p));
            }
            Valor::Par(k, v) => {
                self.alinear(8);
                self.valor(k);
                self.valor(v);
            }
            Valor::Variante(v) => {
                self.firma(&firma_de(std::slice::from_ref(v)));
                self.valor(v);
            }
        }
    }
}

// ---- Leer ----------------------------------------------------------------------------------------

/// Todo lo que llega puede venir mal escrito: cualquier cosa rara es `None`.
struct Lector<'a> {
    datos: &'a [u8],
    en: usize,
    /// El que escribió pone primero el byte más alto.
    al_reves: bool,
}

impl<'a> Lector<'a> {
    fn tomar(&mut self, cuantos: usize) -> Option<&'a [u8]> {
        let parte = self.datos.get(self.en..self.en.checked_add(cuantos)?)?;
        self.en += cuantos;
        Some(parte)
    }

    fn alinear(&mut self, paso: usize) -> Option<()> {
        let hasta = self.en.next_multiple_of(paso);
        self.tomar(hasta - self.en).map(drop)
    }

    fn numero<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.alinear(N)?;
        let mut bytes: [u8; N] = self.tomar(N)?.try_into().ok()?;
        if self.al_reves {
            bytes.reverse();
        }
        Some(bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.numero().map(u32::from_le_bytes)
    }

    fn cadena(&mut self, largo: usize) -> Option<String> {
        let texto = std::str::from_utf8(self.tomar(largo)?).ok()?.into();
        (self.tomar(1)? == [0]).then_some(texto)
    }

    fn valor(&mut self, tipo: &str, nivel: usize) -> Option<Valor> {
        if nivel > NIVELES {
            return None;
        }
        Some(match tipo.as_bytes().first()? {
            b'y' => Valor::Byte(self.tomar(1)?[0]),
            b'b' => Valor::Si(self.u32()? != 0),
            b'n' => Valor::I16(i16::from_le_bytes(self.numero()?)),
            b'q' => Valor::U16(u16::from_le_bytes(self.numero()?)),
            b'i' => Valor::I32(i32::from_le_bytes(self.numero()?)),
            b'u' => Valor::U32(self.u32()?),
            b'x' => Valor::I64(i64::from_le_bytes(self.numero()?)),
            b't' => Valor::U64(u64::from_le_bytes(self.numero()?)),
            b'd' => Valor::F64(f64::from_le_bytes(self.numero()?)),
            b'h' => Valor::Descriptor(self.u32()?),
            b's' => {
                let largo = self.u32()? as usize;
                Valor::Texto(self.cadena(largo)?)
            }
            b'o' => {
                let largo = self.u32()? as usize;
                Valor::Ruta(self.cadena(largo)?)
            }
            b'g' => {
                let largo = self.tomar(1)?[0] as usize;
                Valor::Firma(self.cadena(largo)?)
            }
            b'a' => {
                let largo = self.u32()? as usize;
                let interior = &tipo[1..];
                self.alinear(paso_de(*interior.as_bytes().first()?))?;
                let fin = self.en.checked_add(largo).filter(|f| *f <= self.datos.len())?;
                if interior == "y" {
                    return Some(Valor::Bytes(self.tomar(largo)?.into()));
                }
                let mut valores = Vec::new();
                while self.en < fin {
                    valores.push(self.valor(interior, nivel + 1)?);
                }
                (self.en == fin).then_some(Valor::Lista(interior.into(), valores))?
            }
            b'(' => {
                self.alinear(8)?;
                let mut partes = Vec::new();
                for t in tipos(tipo.strip_prefix('(')?.strip_suffix(')')?)? {
                    partes.push(self.valor(t, nivel + 1)?);
                }
                (!partes.is_empty()).then_some(Valor::Grupo(partes))?
            }
            b'{' => {
                self.alinear(8)?;
                let [k, v] = tipos(tipo.strip_prefix('{')?.strip_suffix('}')?)?[..] else { return None };
                let k = Box::new(self.valor(k, nivel + 1)?);
                Valor::Par(k, Box::new(self.valor(v, nivel + 1)?))
            }
            b'v' => {
                let largo = self.tomar(1)?[0] as usize;
                let firma = self.cadena(largo)?;
                let [t] = tipos(&firma)?[..] else { return None };
                self.valor(t, nivel + 1)?.variante()
            }
            _ => return None,
        })
    }
}

/// Separa una firma en los tipos que la forman.
fn tipos(firma: &str) -> Option<Vec<&str>> {
    let mut resto = firma;
    let mut salida = Vec::new();
    while !resto.is_empty() {
        let (tipo, sigue) = resto.split_at_checked(largo_del_tipo(resto.as_bytes(), 0)?)?;
        salida.push(tipo);
        resto = sigue;
    }
    Some(salida)
}

fn largo_del_tipo(f: &[u8], nivel: usize) -> Option<usize> {
    if nivel > NIVELES {
        return None;
    }
    let cierra = match f.first()? {
        b'a' => return Some(1 + largo_del_tipo(&f[1..], nivel + 1)?),
        b'(' => b')',
        b'{' => b'}',
        c => return b"ybnqiuxtdsoghv".contains(c).then_some(1),
    };
    let mut en = 1;
    while *f.get(en)? != cierra {
        en += largo_del_tipo(&f[en..], nivel + 1)?;
    }
    Some(en + 1)
}

// ---- Mensajes ------------------------------------------------------------------------------------

/// Lo que ofrece un objeto, por su nombre.
pub type Propiedades = Vec<(&'static str, Valor)>;

/// Por qué no se atiende una llamada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Negativa {
    Objeto,
    Metodo,
    Propiedad,
    SoloLectura,
}

impl Negativa {
    fn nombre(self) -> &'static str {
        match self {
            Self::Objeto => "org.freedesktop.DBus.Error.UnknownObject",
            Self::Metodo => "org.freedesktop.DBus.Error.UnknownMethod",
            Self::Propiedad => "org.freedesktop.DBus.Error.UnknownProperty",
            Self::SoloLectura => "org.freedesktop.DBus.Error.PropertyReadOnly",
        }
    }
}

pub type Contestacion = Result<Vec<Valor>, Negativa>;

/// Contesta las consultas de propiedades, que son iguales para cualquier objeto. `None` si la llamada es otra cosa.
pub fn consultar(m: &Mensaje, propiedades: impl Fn(&str) -> Propiedades) -> Option<Contestacion> {
    if m.interfaz != PROPIEDADES {
        return None;
    }
    Some(match (m.miembro.as_str(), &m.cuerpo[..]) {
        ("GetAll", [Valor::Texto(interfaz)]) => Ok(vec![Valor::ficha(propiedades(interfaz))]),
        ("Get" | "Set", [Valor::Texto(interfaz), Valor::Texto(cual), ..]) => {
            match propiedades(interfaz).into_iter().find(|(nombre, _)| nombre == cual) {
                None => Err(Negativa::Propiedad),
                Some(_) if m.miembro == "Set" => Err(Negativa::SoloLectura),
                Some((_, valor)) => Ok(vec![valor.variante()]),
            }
        }
        _ => Err(Negativa::Metodo),
    })
}

/// Avisa que cambiaron algunas propiedades de un objeto.
pub fn cambiaron(ruta: &str, interfaz: &str, cuales: Propiedades) -> Mensaje {
    let cuerpo = vec![interfaz.into(), Valor::ficha(cuales), Valor::textos(&[])];
    Mensaje::senal(ruta, PROPIEDADES, "PropertiesChanged", cuerpo)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    Llamada = 1,
    Respuesta,
    Error,
    Senal,
}

const SIN_RESPUESTA: u8 = 1;
const SIN_ARRANCAR: u8 = 2;

#[derive(Debug)]
pub struct Mensaje {
    pub tipo: Tipo,
    banderas: u8,
    pub serie: u32,
    /// A qué llamada contesta.
    pub contesta: u32,
    pub ruta: String,
    pub interfaz: String,
    pub miembro: String,
    pub error: String,
    pub destino: String,
    pub remitente: String,
    pub cuerpo: Vec<Valor>,
    pub descriptores: Vec<OwnedFd>,
}

impl Mensaje {
    fn vacio(tipo: Tipo) -> Self {
        Self {
            tipo,
            banderas: 0,
            serie: 0,
            contesta: 0,
            ruta: String::new(),
            interfaz: String::new(),
            miembro: String::new(),
            error: String::new(),
            destino: String::new(),
            remitente: String::new(),
            cuerpo: Vec::new(),
            descriptores: Vec::new(),
        }
    }

    pub fn llamada(destino: &str, ruta: &str, interfaz: &str, miembro: &str, cuerpo: Vec<Valor>) -> Self {
        Self {
            ruta: ruta.into(),
            interfaz: interfaz.into(),
            miembro: miembro.into(),
            destino: destino.into(),
            cuerpo,
            ..Self::vacio(Tipo::Llamada)
        }
    }

    /// Si el programa no está abierto, que no lo abran por esto.
    pub fn sin_arrancar(self) -> Self {
        Self { banderas: self.banderas | SIN_ARRANCAR, ..self }
    }

    pub fn sin_respuesta(self) -> Self {
        Self { banderas: self.banderas | SIN_RESPUESTA, ..self }
    }

    pub fn senal(ruta: &str, interfaz: &str, miembro: &str, cuerpo: Vec<Valor>) -> Self {
        let llamada = Self::llamada("", ruta, interfaz, miembro, cuerpo);
        Self { tipo: Tipo::Senal, banderas: SIN_RESPUESTA, ..llamada }
    }

    pub fn respuesta(&self, que: Contestacion) -> Self {
        let base =
            Self { contesta: self.serie, destino: self.remitente.clone(), ..Self::vacio(Tipo::Respuesta) };
        match que {
            Ok(cuerpo) => Self { cuerpo, ..base },
            Err(n) => Self { tipo: Tipo::Error, error: n.nombre().into(), ..base },
        }
    }

    pub fn espera_respuesta(&self) -> bool {
        self.tipo == Tipo::Llamada && self.banderas & SIN_RESPUESTA == 0
    }

    /// Es esta señal o esta llamada.
    pub fn es(&self, interfaz: &str, miembro: &str) -> bool {
        self.interfaz == interfaz && self.miembro == miembro
    }

    fn a_bytes(&self) -> Vec<u8> {
        let mut cuerpo = Escritor::default();
        self.cuerpo.iter().for_each(|v| cuerpo.valor(v));
        let texto = |t: &String| Valor::Texto(t.clone());
        let campos = [
            (1, Valor::Ruta(self.ruta.clone()), !self.ruta.is_empty()),
            (2, texto(&self.interfaz), !self.interfaz.is_empty()),
            (3, texto(&self.miembro), !self.miembro.is_empty()),
            (4, texto(&self.error), !self.error.is_empty()),
            (5, Valor::U32(self.contesta), self.contesta != 0),
            (6, texto(&self.destino), !self.destino.is_empty()),
            (8, Valor::Firma(firma_de(&self.cuerpo)), !self.cuerpo.is_empty()),
        ];
        let campos = campos.into_iter().filter(|(_, _, hay)| *hay);
        let campos = campos.map(|(codigo, v, _)| Valor::Grupo(vec![Valor::Byte(codigo), v.variante()]));
        let mut m = Escritor(vec![b'l', self.tipo as u8, self.banderas, 1]);
        m.numero((cuerpo.0.len() as u32).to_le_bytes());
        m.numero(self.serie.to_le_bytes());
        m.valor(&Valor::Lista("(yv)".into(), campos.collect()));
        m.alinear(8);
        m.0.extend(cuerpo.0);
        m.0
    }

    /// Cuánto ocupa el mensaje que empieza aquí. `Ok(None)` si todavía no se sabe.
    fn largo(datos: &[u8]) -> Result<Option<usize>, Roto> {
        let Some(cabecera) = datos.get(..16) else { return Ok(None) };
        let mut l = Lector { datos: cabecera, en: 4, al_reves: orden(cabecera[0])? };
        let (cuerpo, _, campos) = (l.u32().ok_or(Roto)?, l.u32(), l.u32().ok_or(Roto)?);
        let total = (16 + campos as usize).next_multiple_of(8) + cuerpo as usize;
        if total > MENSAJE_MAXIMO { Err(Roto) } else { Ok(Some(total)) }
    }

    /// Lee un mensaje entero. Los descriptores que le tocan salen de los que ya llegaron.
    fn leer(datos: &[u8], descriptores: &mut VecDeque<OwnedFd>) -> Option<Self> {
        let mut l = Lector { datos, en: 12, al_reves: orden(datos[0]).ok()? };
        let tipo = match datos[1] {
            1 => Tipo::Llamada,
            2 => Tipo::Respuesta,
            3 => Tipo::Error,
            4 => Tipo::Senal,
            _ => return None,
        };
        let mut m = Self { banderas: datos[2], ..Self::vacio(tipo) };
        let Valor::Lista(_, campos) = l.valor("a(yv)", 0)? else { return None };
        let (mut firma, mut cuantos) = (String::new(), 0);
        for campo in campos {
            let Valor::Grupo(partes) = campo else { return None };
            let [Valor::Byte(codigo), Valor::Variante(v)] = &partes[..] else { return None };
            match (codigo, &**v) {
                (1, Valor::Ruta(t)) => m.ruta = t.clone(),
                (2, Valor::Texto(t)) => m.interfaz = t.clone(),
                (3, Valor::Texto(t)) => m.miembro = t.clone(),
                (4, Valor::Texto(t)) => m.error = t.clone(),
                (5, Valor::U32(n)) => m.contesta = *n,
                (6, Valor::Texto(t)) => m.destino = t.clone(),
                (7, Valor::Texto(t)) => m.remitente = t.clone(),
                (8, Valor::Firma(f)) => firma = f.clone(),
                (9, Valor::U32(n)) => cuantos = *n as usize,
                _ => {}
            }
        }
        l.alinear(8)?;
        for t in tipos(&firma)? {
            m.cuerpo.push(l.valor(t, 0)?);
        }
        m.serie = Lector { en: 8, ..l }.u32()?;
        m.descriptores = descriptores.drain(..cuantos.min(descriptores.len())).collect();
        Some(m)
    }
}

/// Algo que no se puede entender.
#[derive(Debug)]
struct Roto;

fn orden(marca: u8) -> Result<bool, Roto> {
    match marca {
        b'l' => Ok(false),
        b'B' => Ok(true),
        _ => Err(Roto),
    }
}

// ---- Conexión ------------------------------------------------------------------------------------

pub struct Bus {
    socket: UnixStream,
    /// Renglones del saludo que faltan por recibir.
    saludo: u8,
    entrada: Vec<u8>,
    descriptores: VecDeque<OwnedFd>,
    salida: Vec<u8>,
    serie: u32,
}

impl Bus {
    /// El de la sesión de la persona.
    pub fn de_la_sesion() -> Option<Self> {
        let elegida = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().filter(|d| !d.is_empty());
        let corriente = || Some(format!("unix:path={}/bus", std::env::var("XDG_RUNTIME_DIR").ok()?));
        Self::en(&elegida.or_else(corriente)?)
    }

    /// El del equipo, que es de todos los usuarios.
    pub fn del_sistema() -> Option<Self> {
        let elegida = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").ok().filter(|d| !d.is_empty());
        Self::en(elegida.as_deref().unwrap_or("unix:path=/run/dbus/system_bus_socket"))
    }

    pub fn en(direcciones: &str) -> Option<Self> {
        let socket = direcciones.split(';').find_map(|d| conectar(d).ok())?;
        Some(Self::con(socket))
    }

    fn con(socket: UnixStream) -> Self {
        // Quién es lo comprueba el núcleo. El resto va de corrido, sin esperar cada respuesta.
        let quien: String =
            unsafe { libc::getuid() }.to_string().bytes().map(|b| format!("{b:02x}")).collect();
        let saludo = format!("\0AUTH EXTERNAL {quien}\r\nNEGOTIATE_UNIX_FD\r\nBEGIN\r\n");
        let mut bus = Self {
            socket,
            saludo: 2,
            entrada: Vec::new(),
            descriptores: VecDeque::new(),
            salida: saludo.into_bytes(),
            serie: 0,
        };
        bus.pedir("Hello", vec![]);
        bus
    }

    pub fn oido(&self) -> libc::pollfd {
        oido(self.socket.as_raw_fd(), !self.salida.is_empty())
    }

    /// Deja el mensaje para mandarlo y entrega su número, que trae de vuelta la respuesta.
    pub fn mandar(&mut self, mensaje: Mensaje) -> u32 {
        self.serie += 1;
        self.salida.extend(Mensaje { serie: self.serie, ..mensaje }.a_bytes());
        self.serie
    }

    /// Le habla al bus mismo.
    pub fn pedir(&mut self, miembro: &str, cuerpo: Vec<Valor>) -> u32 {
        self.mandar(Mensaje::llamada(BUS, RUTA_BUS, BUS, miembro, cuerpo))
    }

    /// Empieza a recibir las señales que calzan con una regla.
    pub fn escuchar(&mut self, regla: &str) {
        let llamada = Mensaje::llamada(BUS, RUTA_BUS, BUS, "AddMatch", vec![regla.into()]);
        self.mandar(llamada.sin_respuesta());
    }

    pub fn enviar(&mut self) -> io::Result<()> {
        while !self.salida.is_empty() {
            let banderas = libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT;
            let (datos, largo) = (self.salida.as_ptr().cast(), self.salida.len());
            let n = unsafe { libc::send(self.socket.as_raw_fd(), datos, largo, banderas) };
            if n >= 0 {
                self.salida.drain(..n as usize);
                continue;
            }
            return match io::Error::last_os_error() {
                e if e.kind() == ErrorKind::Interrupted => continue,
                e if e.kind() == ErrorKind::WouldBlock && self.salida.len() <= PENDIENTE_MAXIMO => Ok(()),
                e => Err(e),
            };
        }
        // Un mensaje grande no se queda con la memoria.
        self.salida.shrink_to(1024);
        Ok(())
    }

    /// Lo que llegó. Un error significa que el bus se fue.
    pub fn recibir(&mut self) -> io::Result<Vec<Mensaje>> {
        let mut vivo = Ok(());
        loop {
            match self.leer() {
                Ok(0) => vivo = Err(ErrorKind::UnexpectedEof.into()),
                Ok(_) => continue,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => vivo = Err(e),
            }
            break;
        }
        let roto = |_| io::Error::from(ErrorKind::InvalidData);
        let mensajes = self.separar().map_err(roto)?;
        // Lo que alcanzó a llegar antes del corte todavía vale.
        if mensajes.is_empty() { vivo.map(|()| mensajes) } else { Ok(mensajes) }
    }

    fn separar(&mut self) -> Result<Vec<Mensaje>, Roto> {
        let mut mensajes = Vec::new();
        let mut en = 0;
        while self.saludo > 0 {
            let resto = &self.entrada[en..];
            let Some(fin) = resto.windows(2).position(|p| p == b"\r\n") else { break };
            // Sin acuerdo para pasar descriptores se sigue igual, pero sin entrar no.
            if self.saludo == 2 && !resto.starts_with(b"OK ") {
                return Err(Roto);
            }
            en += fin + 2;
            self.saludo -= 1;
        }
        while self.saludo == 0 {
            let resto = &self.entrada[en..];
            let Some(largo) = Mensaje::largo(resto)? else { break };
            let Some(datos) = resto.get(..largo) else { break };
            mensajes.push(Mensaje::leer(datos, &mut self.descriptores).ok_or(Roto)?);
            en += largo;
        }
        self.entrada.drain(..en);
        self.entrada.shrink_to(1024);
        Ok(mensajes)
    }

    fn leer(&mut self) -> io::Result<usize> {
        let mut datos = [0u8; 4096];
        // Con la alineación que pide una cabecera de control.
        let mut control = [0u64; 16];
        let espacio = unsafe { libc::CMSG_SPACE((DESCRIPTORES * size_of::<RawFd>()) as u32) } as usize;
        let mut parte = libc::iovec { iov_base: datos.as_mut_ptr().cast(), iov_len: datos.len() };
        let mut m: libc::msghdr = unsafe { std::mem::zeroed() };
        m.msg_iov = &mut parte;
        m.msg_iovlen = 1;
        m.msg_control = control.as_mut_ptr().cast();
        m.msg_controllen = espacio.min(size_of_val(&control)) as _;
        let banderas = libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC;
        let n = unsafe { libc::recvmsg(self.socket.as_raw_fd(), &mut m, banderas) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        unsafe {
            let mut c = libc::CMSG_FIRSTHDR(&m);
            while !c.is_null() {
                if ((*c).cmsg_level, (*c).cmsg_type) == (libc::SOL_SOCKET, libc::SCM_RIGHTS) {
                    let desde = libc::CMSG_DATA(c).cast::<RawFd>();
                    let ocupa = (*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                    let nuevos = (0..ocupa / size_of::<RawFd>()).map(|i| desde.add(i).read_unaligned());
                    self.descriptores.extend(nuevos.map(|fd| OwnedFd::from_raw_fd(fd)));
                }
                c = libc::CMSG_NXTHDR(&m, c);
            }
        }
        self.entrada.extend(&datos[..n as usize]);
        Ok(n as usize)
    }
}

/// Solo los buses de este mismo equipo, que son los que hay en un escritorio.
fn conectar(direccion: &str) -> io::Result<UnixStream> {
    let no = || io::Error::from(ErrorKind::Unsupported);
    let datos = direccion.strip_prefix("unix:").ok_or_else(no)?;
    let valor = |clave: &str| {
        let par = datos.split(',').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == clave);
        par.map(|(_, v)| sin_escapes(v))
    };
    let socket = if let Some(ruta) = valor("path") {
        UnixStream::connect(PathBuf::from(
            <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(ruta),
        ))?
    } else {
        UnixStream::connect_addr(&SocketAddr::from_abstract_name(valor("abstract").ok_or_else(no)?)?)?
    };
    Ok(socket)
}

fn sin_escapes(texto: &str) -> Vec<u8> {
    let mut salida = Vec::new();
    let mut resto = texto.as_bytes();
    while let Some((c, sigue)) = resto.split_first() {
        let hexa = sigue.get(..2).filter(|_| *c == b'%').and_then(|h| std::str::from_utf8(h).ok());
        match hexa.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) => {
                salida.push(b);
                resto = &sigue[2..];
            }
            None => {
                salida.push(*c);
                resto = sigue;
            }
        }
    }
    salida
}

#[cfg(test)]
pub mod pruebas {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    /// Un bus de verdad, propio de cada prueba. Necesita dbus-daemon.
    pub struct Servidor {
        proceso: Child,
        pub direccion: String,
    }

    impl Servidor {
        pub fn nuevo() -> Self {
            let mut proceso = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("falta instalar dbus-daemon");
            let mut direccion = String::new();
            BufReader::new(proceso.stdout.take().unwrap()).read_line(&mut direccion).unwrap();
            Self { proceso, direccion: direccion.trim().into() }
        }

        pub fn conectar(&self) -> Otro {
            Otro { bus: Bus::en(&self.direccion).unwrap(), llegados: VecDeque::new() }
        }

        pub fn matar(&mut self) {
            let _ = self.proceso.kill();
            let _ = self.proceso.wait();
        }
    }

    impl Drop for Servidor {
        fn drop(&mut self) {
            self.matar();
        }
    }

    /// Alguien más en el bus, que espera lo que haga falta.
    pub struct Otro {
        pub bus: Bus,
        llegados: VecDeque<Mensaje>,
    }

    impl Otro {
        /// El primer mensaje que cumpla algo, si ya está. Los demás quedan guardados.
        pub fn llego(&mut self, que: impl Fn(&Mensaje) -> bool) -> Option<Mensaje> {
            self.bus.enviar().unwrap();
            self.llegados.extend(self.bus.recibir().unwrap());
            let i = self.llegados.iter().position(que)?;
            self.llegados.remove(i)
        }

        pub fn oir(&mut self, que: impl Fn(&Mensaje) -> bool) -> Mensaje {
            let hasta = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(m) = self.llego(&que) {
                    return m;
                }
                assert!(Instant::now() < hasta, "no llegó");
                unsafe { libc::poll(&mut self.bus.oido(), 1, 100) };
            }
        }

        pub fn respuesta(&mut self, serie: u32) -> Mensaje {
            self.oir(|m| m.contesta == serie)
        }

        pub fn mandar(&mut self, mensaje: Mensaje) -> u32 {
            let serie = self.bus.mandar(mensaje);
            self.bus.enviar().unwrap();
            serie
        }

        pub fn tomar_nombre(&mut self, nombre: &str) {
            let serie = self.bus.pedir("RequestName", vec![nombre.into(), Valor::U32(4)]);
            assert_eq!(self.respuesta(serie).cuerpo, [Valor::U32(1)]);
        }

        /// Manda un mensaje que lleva un descriptor.
        pub fn mandar_con(&mut self, mensaje: Mensaje, fd: &OwnedFd) {
            self.bus.enviar().unwrap();
            assert!(self.bus.salida.is_empty());
            self.bus.serie += 1;
            let datos = con_descriptor(&Mensaje { serie: self.bus.serie, ..mensaje });
            mandar_descriptor(&self.bus.socket, &datos, fd);
        }
    }

    /// La app nunca manda descriptores, así que el campo que los cuenta se agrega aquí a mano.
    fn con_descriptor(m: &Mensaje) -> Vec<u8> {
        let mut m = m.a_bytes();
        let campos = u32::from_le_bytes(m[12..16].try_into().unwrap());
        let mut cabeza = m[..(16 + campos as usize).next_multiple_of(8)].to_vec();
        let cuerpo = m.split_off(cabeza.len());
        cabeza.extend(b"\x09\x01u\0\x01\0\0\0");
        let campos = (cabeza.len() - 16) as u32;
        cabeza[12..16].copy_from_slice(&campos.to_le_bytes());
        [cabeza, cuerpo].concat()
    }

    /// El descriptor viaja pegado a los datos.
    fn mandar_descriptor(por: &UnixStream, datos: &[u8], fd: &OwnedFd) {
        unsafe {
            let mut control = [0u64; 4];
            let mut parte = libc::iovec { iov_base: datos.as_ptr().cast_mut().cast(), iov_len: datos.len() };
            let mut h: libc::msghdr = std::mem::zeroed();
            (h.msg_iov, h.msg_iovlen) = (&mut parte, 1);
            h.msg_control = control.as_mut_ptr().cast();
            h.msg_controllen = libc::CMSG_SPACE(4) as _;
            let c = libc::CMSG_FIRSTHDR(&h);
            ((*c).cmsg_level, (*c).cmsg_type) = (libc::SOL_SOCKET, libc::SCM_RIGHTS);
            (*c).cmsg_len = libc::CMSG_LEN(4) as _;
            libc::CMSG_DATA(c).cast::<RawFd>().write_unaligned(fd.as_raw_fd());
            assert_eq!(libc::sendmsg(por.as_raw_fd(), &h, 0), datos.len() as isize);
        }
    }

    fn uno_de_cada() -> Vec<Valor> {
        vec![
            Valor::Byte(7),
            Valor::Si(true),
            Valor::I16(-300),
            Valor::U16(60000),
            Valor::I32(-70000),
            Valor::U32(4_000_000_000),
            Valor::I64(-5_000_000_000),
            Valor::U64(u64::MAX),
            Valor::F64(0.25),
            "Ñandú".into(),
            Valor::Ruta("/a/b_1".into()),
            Valor::Firma("a{sv}".into()),
            Valor::Bytes(vec![1, 2, 3]),
            Valor::Lista("x".into(), vec![]),
            Valor::textos(&["uno", "", "tres"]),
            Valor::Grupo(vec![Valor::Byte(1), Valor::Grupo(vec![Valor::I64(2), "x".into()])]),
            Valor::ficha(vec![("a", Valor::I32(1)), ("b", Valor::ficha(vec![("c", Valor::Si(false))]))]),
            Valor::Variante(Box::new(Valor::Lista("(iu)".into(), vec![]))),
        ]
    }

    fn con_socket() -> (Bus, UnixStream) {
        let (a, b) = UnixStream::pair().unwrap();
        let mut bus = Bus::con(a);
        bus.enviar().unwrap();
        let mut saludo = [0; 4096];
        let n = { &b }.read(&mut saludo).unwrap();
        assert!(saludo[..n].starts_with(b"\0AUTH EXTERNAL 3"), "el usuario va en hexadecimal");
        (bus, b)
    }

    #[test]
    fn escribe_los_mensajes_como_dice_el_estandar() {
        let llamada = Mensaje::llamada("a.b", "/", "", "M", vec![Valor::Byte(9), Valor::U64(1)]);
        let bytes = Mensaje { serie: 5, ..llamada.sin_arrancar() }.a_bytes();
        let esperado: Vec<u8> = [
            &b"l\x01\x02\x01\x10\0\0\0\x05\0\0\0\x38\0\0\0"[..],
            b"\x01\x01o\0\x01\0\0\0/\0\0\0\0\0\0\0",
            b"\x03\x01s\0\x01\0\0\0M\0\0\0\0\0\0\0",
            b"\x06\x01s\0\x03\0\0\0a.b\0\0\0\0\0",
            b"\x08\x01g\0\x02yt\0",
            b"\x09\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0",
        ]
        .concat();
        assert_eq!(bytes, esperado);
    }

    #[test]
    fn lee_lo_mismo_que_escribe() {
        let m = Mensaje { serie: 3, ..Mensaje::senal("/a", "b.c", "D", uno_de_cada()) };
        let bytes = m.a_bytes();
        assert_eq!(Mensaje::largo(&bytes).unwrap(), Some(bytes.len()));
        let leido = Mensaje::leer(&bytes, &mut VecDeque::new()).unwrap();
        assert_eq!(leido.cuerpo, uno_de_cada());
        assert_eq!((leido.tipo, leido.serie, leido.ruta.as_str()), (Tipo::Senal, 3, "/a"));
        assert!(leido.es("b.c", "D") && !leido.espera_respuesta());
        assert_eq!(firma_de(&uno_de_cada()), "ybnqiuxtdsogayaxas(y(xs))a{sv}v");
    }

    #[test]
    fn entiende_a_quien_escribe_los_numeros_al_reves() {
        let bytes = [
            &b"B\x04\x01\x01\0\0\0\x06\0\0\0\x07\0\0\0\x18"[..],
            b"\x01\x01o\0\0\0\0\x01/\0\0\0\0\0\0\0",
            b"\x08\x01g\0\x02in\0",
            b"\0\0\0\x05\xFF\xFE",
        ]
        .concat();
        assert_eq!(Mensaje::largo(&bytes).unwrap(), Some(bytes.len()));
        let m = Mensaje::leer(&bytes, &mut VecDeque::new()).unwrap();
        assert_eq!((m.serie, m.ruta.as_str()), (7, "/"));
        assert_eq!(m.cuerpo, [Valor::I32(5), Valor::I16(-2)]);
    }

    #[test]
    fn habla_con_un_bus_de_verdad() {
        let s = Servidor::nuevo();
        let (mut a, mut b) = (s.conectar(), s.conectar());
        let mi_nombre = a.respuesta(1).cuerpo[0].texto().unwrap().to_string();
        assert!(mi_nombre.starts_with(':'));
        b.bus.escuchar("type='signal',interface='prueba.Senales'");
        a.tomar_nombre("prueba.Eco");

        let llamada = b.mandar(Mensaje::llamada("prueba.Eco", "/x", "prueba.Eco", "Eco", uno_de_cada()));
        let m = a.oir(|m| m.es("prueba.Eco", "Eco"));
        assert_eq!((&m.cuerpo, m.espera_respuesta()), (&uno_de_cada(), true));
        a.mandar(m.respuesta(Ok(vec!["listo".into()])));
        a.mandar(Mensaje::senal("/x", "prueba.Senales", "Paso", vec![Valor::I32(1)]));
        let m = b.respuesta(llamada);
        assert_eq!((m.tipo, m.cuerpo, m.remitente), (Tipo::Respuesta, vec!["listo".into()], mi_nombre));
        assert_eq!(b.oir(|m| m.es("prueba.Senales", "Paso")).cuerpo, [Valor::I32(1)]);

        let nadie = b.mandar(Mensaje::llamada("no.existe", "/", "a.b", "C", vec![]).sin_arrancar());
        let m = b.respuesta(nadie);
        assert_eq!((m.tipo, m.error.as_str()), (Tipo::Error, "org.freedesktop.DBus.Error.NameHasNoOwner"));
    }

    #[test]
    fn se_entiende_con_otra_biblioteca() {
        let s = Servidor::nuevo();
        let mut a = s.conectar();
        a.tomar_nombre("prueba.Eco");
        let mut a = a.bus;
        let argumentos = [
            "byte 7",
            "true",
            "int16 -300",
            "@a{sv} {'a': <int32 1>, 'b': <{'c': <(byte 1, 'x', int64 -2)>}>}",
            "[(int32 5, uint32 6), (7, 8)]",
            "objectpath '/a/b'",
            "0.25",
            "'Ñandú'",
            "@as []",
        ];
        let mut hijo = Command::new("gdbus")
            .args(["call", "-a", &s.direccion, "-d", "prueba.Eco", "-o", "/", "-m", "prueba.Eco.Eco"])
            .args(argumentos)
            .env("LC_ALL", "C.UTF-8")
            .stdout(Stdio::piped())
            .spawn()
            .expect("falta instalar gdbus");
        let hasta = Instant::now() + Duration::from_secs(5);
        while hijo.try_wait().unwrap().is_none() {
            assert!(Instant::now() < hasta, "gdbus no terminó");
            for m in a.recibir().unwrap() {
                if m.espera_respuesta() {
                    let eco = m.miembro == "Eco";
                    a.mandar(m.respuesta(if eco { Ok(m.cuerpo.clone()) } else { Err(Negativa::Metodo) }));
                }
            }
            a.enviar().unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut salida = String::new();
        hijo.stdout.take().unwrap().read_to_string(&mut salida).unwrap();
        assert_eq!(
            salida.trim(),
            "(byte 0x07, true, int16 -300, {'a': <1>, 'b': <{'c': <(byte 0x01, 'x', int64 -2)>}>}, \
             [(5, uint32 6), (7, 8)], objectpath '/a/b', 0.25, 'Ñandú', @as [])"
        );
    }

    #[test]
    fn contesta_las_consultas_de_cualquier_objeto() {
        let propiedades = |i: &str| match i {
            "a.b" => vec![("Uno", Valor::I32(1)), ("Dos", "dos".into())],
            _ => vec![],
        };
        let pedir = |miembro: &str, cuerpo: Vec<Valor>| {
            consultar(&Mensaje::llamada("", "/", PROPIEDADES, miembro, cuerpo), propiedades)
        };
        let valor = |v: Valor| Some(Ok(vec![v.variante()]));
        assert_eq!(pedir("Get", vec!["a.b".into(), "Dos".into()]), valor("dos".into()));
        assert_eq!(pedir("Get", vec!["a.b".into(), "Tres".into()]), Some(Err(Negativa::Propiedad)));
        assert_eq!(pedir("Get", vec!["a.c".into(), "Uno".into()]), Some(Err(Negativa::Propiedad)));
        let poner = vec!["a.b".into(), "Uno".into(), Valor::I32(2).variante()];
        assert_eq!(pedir("Set", poner), Some(Err(Negativa::SoloLectura)));
        assert_eq!(pedir("GetAll", vec!["a.b".into()]), Some(Ok(vec![Valor::ficha(propiedades("a.b"))])));
        assert_eq!(pedir("GetAll", vec![]), Some(Err(Negativa::Metodo)));
        assert_eq!(consultar(&Mensaje::llamada("", "/", "a.b", "Get", vec![]), propiedades), None);

        let m = cambiaron("/x", "a.b", vec![("Uno", Valor::I32(1))]);
        assert_eq!(firma_de(&m.cuerpo), "sa{sv}as");
        let falla = Mensaje { remitente: ":1.5".into(), serie: 9, ..m }.respuesta(Err(Negativa::Metodo));
        assert_eq!((falla.tipo, falla.contesta, falla.destino.as_str()), (Tipo::Error, 9, ":1.5"));
        assert_eq!(falla.error, "org.freedesktop.DBus.Error.UnknownMethod");
    }

    #[test]
    fn recibe_descriptores_y_mensajes_a_pedazos() {
        let (mut bus, otro) = con_socket();
        let mut datos = b"OK 1234\r\nAGREE_UNIX_FD\r\n".to_vec();
        datos.extend(con_descriptor(&Mensaje::senal("/", "a.b", "Con", vec![Valor::Descriptor(0)])));
        datos.extend(Mensaje::senal("/", "a.b", "Sin", vec!["fin".into()]).a_bytes());

        let (mut lee, escribe) = io::pipe().unwrap();
        let escribe = OwnedFd::from(escribe);
        // El descriptor viaja con el primer byte y el resto llega de a poco.
        mandar_descriptor(&otro, &datos[..1], &escribe);
        drop(escribe);
        let mut llegaron = Vec::new();
        for trozo in datos[1..].chunks(7) {
            { &otro }.write_all(trozo).unwrap();
            llegaron.extend(bus.recibir().unwrap());
        }
        assert_eq!(llegaron.iter().map(|m| m.miembro.as_str()).collect::<Vec<_>>(), ["Con", "Sin"]);
        assert_eq!(llegaron[0].cuerpo, [Valor::Descriptor(0)]);
        let fd = llegaron[0].descriptores.pop().unwrap();
        std::fs::File::from(fd).write_all(b"hola").unwrap();
        let mut texto = String::new();
        lee.read_to_string(&mut texto).unwrap();
        assert_eq!(texto, "hola");
        drop(otro);
        // Si otra prueba está abriendo un programa, ese tiene por un instante una copia del enchufe y todavía no se corta.
        let limite = Instant::now() + Duration::from_secs(5);
        while bus.recibir().is_ok() {
            assert!(Instant::now() < limite, "no se enteró de que se cortó");
        }
    }

    #[test]
    fn no_entra_si_lo_rechazan() {
        let (mut bus, otro) = con_socket();
        { &otro }.write_all(b"REJECTED EXTERNAL\r\n").unwrap();
        assert!(bus.recibir().is_err());
    }

    #[test]
    fn la_basura_no_lo_bota() {
        let original = Mensaje { serie: 3, ..Mensaje::senal("/a", "b.c", "D", uno_de_cada()) }.a_bytes();
        let mut azar = 0x9E37_79B9_7F4A_7C15u64;
        let mut siguiente = |tope: usize| {
            azar ^= azar << 13;
            azar ^= azar >> 7;
            azar ^= azar << 17;
            (azar % tope as u64) as usize
        };
        let mut leidos = 0;
        for _ in 0..30_000 {
            let mut m = original.clone();
            for _ in 0..1 + siguiente(3) {
                let en = siguiente(m.len());
                m[en] = siguiente(256) as u8;
            }
            m.truncate(16.max(m.len() - siguiente(20)));
            leidos += usize::from(Mensaje::leer(&m, &mut VecDeque::new()).is_some());
            let _ = Mensaje::largo(&m);
        }
        assert!(leidos > 100, "hay cambios que no estorban: {leidos}");
        // Uno que se anida sin fin, y uno que dice ser enorme.
        let hondo = "a".repeat(200) + "y";
        assert!(tipos(&hondo).is_none() && tipos("(i").is_none() && tipos("()").is_some());
        assert!(Mensaje::largo(b"l\x01\0\x01\xFF\xFF\xFF\x7F\x01\0\0\0\0\0\0\0").is_err());
        let mut variantes = Escritor::default();
        (0..200).for_each(|_| variantes.firma("v"));
        variantes.firma("y");
        assert!(Lector { datos: &variantes.0, en: 0, al_reves: false }.valor("v", 0).is_none());
    }

    #[test]
    fn un_bus_colgado_no_lo_detiene() {
        let (mut bus, _otro) = con_socket();
        for _ in 0..100 {
            bus.mandar(Mensaje::senal("/", "a.b", "C", vec![Valor::Bytes(vec![0; 10_000])]));
            bus.enviar().unwrap();
        }
        assert_ne!(bus.oido().events & libc::POLLOUT, 0, "avisa que quedó algo por mandar");
        let mucho = (0..500).try_for_each(|_| {
            bus.mandar(Mensaje::senal("/", "a.b", "C", vec![Valor::Bytes(vec![0; 10_000])]));
            bus.enviar()
        });
        assert!(mucho.is_err());
    }

    #[test]
    fn encuentra_el_bus_por_su_direccion() {
        let carpeta = std::env::temp_dir().join(format!("sonus dbus {}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        let ruta = carpeta.join("bus");
        let _puerta = std::os::unix::net::UnixListener::bind(&ruta).unwrap();
        let escrita = ruta.to_str().unwrap().replace(' ', "%20");
        assert!(Bus::en(&format!("unix:path=/no/existe;unix:path={escrita},guid=12")).is_some());
        assert!(Bus::en("tcp:host=localhost,port=1").is_none());
        assert!(Bus::en("unix:tmpdir=/tmp").is_none());
        std::fs::remove_dir_all(carpeta).unwrap();
    }
}
