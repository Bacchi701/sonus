//! Lo que el escritorio pone alrededor de la ventana: el icono de la bandeja, los controles multimedia, los avisos, los
//! colores y el descanso del equipo.
//!
//! Nada de esto es obligatorio. Lo que el escritorio no tenga simplemente no está, y la app sigue con lo demás.

use std::io;
use std::os::fd::OwnedFd;

use super::archivos;
use super::bandeja::{self, Bandeja, PORTERO};
use super::dbus::{BUS, Bus, Mensaje, Negativa, Tipo, Valor};
use super::escritorio;
use super::mpris::{self, Mpris};
use super::sistema::ID;
use crate::nucleo::app::{App, Comando, NOMBRE};
use crate::nucleo::reproduccion::Reloj;

const NOTAS: &str = "org.freedesktop.Notifications";
const DE_LAS_NOTAS: &str = "type='signal',interface='org.freedesktop.Notifications'";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const GUSTOS: &str = "org.freedesktop.portal.Settings";
const APARIENCIA: &str = "org.freedesktop.appearance";
const COLORES: &str = "color-scheme";
const GUSTOS_DE_KDE: &str = "org.kde.KGlobalSettings";
const LOGIND: &str = "org.freedesktop.login1";
const SESIONES: &str = "org.freedesktop.login1.Manager";

/// Algo que le piden a la app desde fuera de su ventana.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Encargo {
    /// Ver la ventana, con el permiso para traerla adelante si lo hay.
    Mostrar(Option<String>),
    Comando(Comando),
    /// El escritorio cambió de colores. A veces dice si ahora son oscuros; si no, hay que ir a mirar.
    Colores(Option<bool>),
    /// El equipo se va a dormir, y espera a que se llame a `a_dormir`.
    Dormir,
    Despertar,
}

/// Quien decide cuándo se duerme el equipo por falta de uso.
struct Guardian {
    nombre: &'static str,
    ruta: &'static str,
    interfaz: &'static str,
    soltar: &'static str,
}

/// El primero está en Plasma y XFCE. El segundo, en GNOME, Cinnamon y MATE.
const GUARDIANES: [Guardian; 2] = [
    Guardian {
        nombre: "org.freedesktop.PowerManagement",
        ruta: "/org/freedesktop/PowerManagement/Inhibit",
        interfaz: "org.freedesktop.PowerManagement.Inhibit",
        soltar: "UnInhibit",
    },
    Guardian {
        nombre: "org.gnome.SessionManager",
        ruta: "/org/gnome/SessionManager",
        interfaz: "org.gnome.SessionManager",
        soltar: "Uninhibit",
    },
];

/// Mientras suena música, el equipo no se duerme por falta de uso.
enum Vigilia {
    Ninguna,
    Pedida,
    /// Quién la dio y con qué número se devuelve.
    Tomada(usize, u32),
    /// Nadie la da. No se insiste hasta que la música pare y vuelva.
    Negada,
}

enum Pregunta {
    Lugar,
    Nota,
    Colores,
    Vigilia(usize),
}

pub struct Enlace {
    sesion: Option<Bus>,
    sueno: Option<Sueno>,
    kde: bool,
    /// Lo que se preguntó y todavía no contestan.
    preguntas: Vec<(u32, Pregunta)>,
    bandeja: Bandeja,
    con_bandeja: bool,
    mpris: Mpris,
    controles: bool,
    /// La nota que está a la vista, y el permiso que llega justo antes de que la pulsen.
    nota: Option<(u32, Option<String>)>,
    vigilia: Vigilia,
    colores_vigilados: bool,
    /// Hay algo que contar aunque la app no haya cambiado.
    atrasado: bool,
}

impl Enlace {
    pub fn nuevo(controles: bool) -> Self {
        Self::con(Bus::de_la_sesion(), Bus::del_sistema(), escritorio::es_kde(), controles)
    }

    fn con(sesion: Option<Bus>, sistema: Option<Bus>, kde: bool, controles: bool) -> Self {
        let mut e = Self {
            sesion,
            sueno: sistema.map(Sueno::nuevo),
            kde,
            preguntas: Vec::new(),
            bandeja: Bandeja::nueva(kde),
            con_bandeja: false,
            mpris: Mpris::default(),
            controles: false,
            nota: None,
            vigilia: Vigilia::Ninguna,
            colores_vigilados: false,
            atrasado: true,
        };
        if let Some(bus) = &mut e.sesion {
            // El panel puede llegar después que la app, o reiniciarse.
            let portero = format!("type='signal',sender='{BUS}',member='NameOwnerChanged',arg0='{PORTERO}'");
            bus.escuchar(&portero);
            if kde {
                bus.escuchar(&format!("type='signal',interface='{GUSTOS_DE_KDE}'"));
            }
        }
        e.preguntar(bandeja::pedir_lugar(), Pregunta::Lugar);
        e.poner_controles(controles);
        e
    }

    /// Dónde escuchar.
    pub fn oidos(&self) -> impl Iterator<Item = libc::pollfd> {
        self.sesion.iter().chain(self.sueno.as_ref().map(|s| &s.bus)).map(Bus::oido)
    }

    /// El icono está en la bandeja, así que la app se puede encontrar sin ventana.
    pub fn con_bandeja(&self) -> bool {
        self.con_bandeja
    }

    // ---- Lo que la app cuenta y pide -----------------------------------------------------------

    /// Pone al día lo que se ve de la app desde fuera y manda todo lo pendiente.
    pub fn actualizar(&mut self, app: &App, ahora: u64, cambios: bool) {
        if std::mem::take(&mut self.atrasado) || cambios {
            let mut novedades = self.bandeja.actualizar(app.leyenda(), app.menu_bandeja());
            if self.controles {
                novedades.extend(self.mpris.actualizar(app, ahora));
            }
            if let Some(bus) = &mut self.sesion {
                novedades.into_iter().for_each(|m| _ = bus.mandar(m));
            }
            self.velar(app.rep.en_marcha());
        }
        if let Some(Err(e)) = self.sesion.as_mut().map(Bus::enviar) {
            self.sin_sesion(&e);
        }
        if self.sueno.as_mut().is_some_and(|s| s.bus.enviar().is_err()) {
            self.sueno = None;
        }
    }

    /// Las teclas multimedia y el control que ofrece el escritorio.
    pub fn poner_controles(&mut self, si: bool) {
        if si == self.controles {
            return;
        }
        self.controles = si;
        let Some(bus) = &mut self.sesion else { return };
        if si {
            // Si otra copia de la app ya tiene el nombre, se queda con él.
            const SIN_FILA: Valor = Valor::U32(4);
            bus.pedir("RequestName", vec![mpris::EN_EL_BUS.into(), SIN_FILA]);
            self.mpris = Mpris::default();
            self.atrasado = true;
        } else {
            bus.pedir("ReleaseName", vec![mpris::EN_EL_BUS.into()]);
        }
    }

    /// Muestra una nota del escritorio. Al pulsarla se abre la ventana.
    pub fn avisar(&mut self, titulo: &str, texto: &str) {
        let Some(bus) = &mut self.sesion else { return };
        bus.escuchar(DE_LAS_NOTAS);
        let cuerpo = vec![
            NOMBRE.into(),
            Valor::U32(0),
            ID.into(),
            titulo.into(),
            texto.into(),
            Valor::textos(&["default", "Abrir Sonus"]),
            Valor::ficha(vec![("desktop-entry", ID.into()), ("suppress-sound", Valor::Si(true))]),
            Valor::I32(-1),
        ];
        let nota = Mensaje::llamada(NOTAS, "/org/freedesktop/Notifications", NOTAS, "Notify", cuerpo);
        self.preguntar(nota, Pregunta::Nota);
    }

    /// Pregunta si el escritorio prefiere lo oscuro, y desde entonces avisa cuando cambie. En Plasma no hace falta:
    /// está en sus archivos.
    pub fn vigilar_colores(&mut self) {
        if self.kde || std::mem::replace(&mut self.colores_vigilados, true) {
            return;
        }
        let Some(bus) = &mut self.sesion else { return };
        bus.escuchar(&format!("type='signal',interface='{GUSTOS}',arg0='{APARIENCIA}'"));
        let cuerpo = vec![APARIENCIA.into(), COLORES.into()];
        let consulta = Mensaje::llamada(PORTAL, "/org/freedesktop/portal/desktop", GUSTOS, "Read", cuerpo);
        self.preguntar(consulta, Pregunta::Colores);
    }

    /// Ya se hizo lo que había que hacer antes de dormir.
    pub fn a_dormir(&mut self) {
        if let Some(s) = &mut self.sueno {
            s.demora = None;
        }
    }

    /// La app se va. El icono desaparece de inmediato.
    pub fn cortar(&mut self) {
        // Quien pidió salir espera su respuesta.
        self.sesion.as_mut().map(Bus::enviar);
        (self.sesion, self.sueno, self.con_bandeja) = (None, None, false);
    }

    fn preguntar(&mut self, mensaje: Mensaje, pregunta: Pregunta) {
        if let Some(bus) = &mut self.sesion {
            self.preguntas.push((bus.mandar(mensaje), pregunta));
        }
    }

    fn velar(&mut self, si: bool) {
        match self.vigilia {
            Vigilia::Ninguna if si => self.pedir_vigilia(0),
            Vigilia::Tomada(quien, numero) if !si => {
                let Guardian { nombre, ruta, interfaz, soltar } = GUARDIANES[quien];
                let devolver = Mensaje::llamada(nombre, ruta, interfaz, soltar, vec![Valor::U32(numero)]);
                if let Some(bus) = &mut self.sesion {
                    bus.mandar(devolver.sin_respuesta());
                }
                self.vigilia = Vigilia::Ninguna;
            }
            Vigilia::Negada if !si => self.vigilia = Vigilia::Ninguna,
            _ => {}
        }
    }

    fn pedir_vigilia(&mut self, quien: usize) {
        let Some(Guardian { nombre, ruta, interfaz, .. }) = GUARDIANES.get(quien) else {
            self.vigilia = Vigilia::Negada;
            return;
        };
        const MOTIVO: &str = "Suena música";
        const QUE_NO_SE_SUSPENDA: Valor = Valor::U32(4);
        let cuerpo = match quien {
            0 => vec![NOMBRE.into(), MOTIVO.into()],
            _ => vec![ID.into(), Valor::U32(0), MOTIVO.into(), QUE_NO_SE_SUSPENDA],
        };
        self.vigilia = Vigilia::Pedida;
        let pedido = Mensaje::llamada(nombre, ruta, interfaz, "Inhibit", cuerpo).sin_arrancar();
        self.preguntar(pedido, Pregunta::Vigilia(quien));
    }

    // ---- Lo que llega --------------------------------------------------------------------------

    /// Recibe lo que dicen los demás. Los comandos se cumplen de inmediato, para que el siguiente mensaje encuentre a la
    /// app al día. Lo demás le toca a quien llama.
    pub fn atender(&mut self, app: &mut App, reloj: Reloj) -> Vec<Encargo> {
        let mut encargos = Vec::new();
        match self.sesion.as_mut().map(Bus::recibir) {
            Some(Ok(mensajes)) => {
                for m in mensajes {
                    let encargo = match m.tipo {
                        Tipo::Llamada => self.contestar(&m, app, reloj.mono),
                        Tipo::Senal => self.senal(&m),
                        Tipo::Respuesta | Tipo::Error => self.contestaron(&m),
                    };
                    match encargo {
                        Some(Encargo::Comando(c)) => app.comando(c, reloj),
                        otro => encargos.extend(otro),
                    }
                }
            }
            Some(Err(e)) => self.sin_sesion(&e),
            None => {}
        }
        match self.sueno.as_mut().map(Sueno::recibir) {
            Some(Ok(mas)) => encargos.extend(mas),
            Some(Err(_)) => self.sueno = None,
            None => {}
        }
        encargos
    }

    fn contestar(&mut self, m: &Mensaje, app: &App, ahora: u64) -> Option<Encargo> {
        let (respuesta, encargo) = match m.ruta.as_str() {
            bandeja::RUTA_ICONO | bandeja::RUTA_MENU => self.bandeja.atender(m),
            mpris::RUTA => self.mpris.atender(m, app, ahora),
            _ if m.es("org.freedesktop.DBus.Peer", "Ping") => (Ok(vec![]), None),
            _ => (Err(Negativa::Objeto), None),
        };
        if m.espera_respuesta()
            && let Some(bus) = &mut self.sesion
        {
            bus.mandar(m.respuesta(respuesta));
        }
        encargo
    }

    fn contestaron(&mut self, m: &Mensaje) -> Option<Encargo> {
        let i = self.preguntas.iter().position(|(numero, _)| *numero == m.contesta)?;
        let valor = m.cuerpo.first().filter(|_| m.tipo == Tipo::Respuesta);
        match (self.preguntas.swap_remove(i).1, valor) {
            (Pregunta::Lugar, _) => self.con_bandeja = m.tipo == Tipo::Respuesta,
            (Pregunta::Colores, Some(v)) => return Some(Encargo::Colores(son_oscuros(v))),
            (Pregunta::Colores, None) => {}
            (Pregunta::Nota, Some(Valor::U32(numero))) => self.nota = Some((*numero, None)),
            (Pregunta::Nota, _) => self.olvidar_nota(),
            (Pregunta::Vigilia(quien), Some(Valor::U32(numero))) => {
                self.vigilia = Vigilia::Tomada(quien, *numero);
                // La música pudo haber parado mientras tanto.
                self.atrasado = true;
            }
            (Pregunta::Vigilia(quien), _) => self.pedir_vigilia(quien + 1),
        }
        None
    }

    fn senal(&mut self, m: &Mensaje) -> Option<Encargo> {
        match (m.interfaz.as_str(), m.miembro.as_str(), &m.cuerpo[..]) {
            (BUS, "NameOwnerChanged", [Valor::Texto(quien), ..]) if quien == PORTERO => {
                self.con_bandeja = false;
                self.preguntar(bandeja::pedir_lugar(), Pregunta::Lugar);
            }
            (GUSTOS_DE_KDE, "notifyChange", _) => return Some(Encargo::Colores(None)),
            (GUSTOS, "SettingChanged", [_, Valor::Texto(cual), valor]) if cual == COLORES => {
                return Some(Encargo::Colores(son_oscuros(valor)));
            }
            (NOTAS, que, [Valor::U32(numero), dato]) => {
                let (nuestra, permiso) = self.nota.as_mut()?;
                match (que, dato) {
                    _ if nuestra != numero => {}
                    ("ActivationToken", Valor::Texto(p)) => *permiso = Some(p.clone()),
                    ("ActionInvoked", _) => return Some(Encargo::Mostrar(permiso.take())),
                    ("NotificationClosed", _) => self.olvidar_nota(),
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }

    /// Las señales de las notas son de todos los programas: se dejan de oír apenas se puede.
    fn olvidar_nota(&mut self) {
        self.nota = None;
        if let Some(bus) = &mut self.sesion {
            bus.pedir("RemoveMatch", vec![DE_LAS_NOTAS.into()]);
        }
    }

    fn sin_sesion(&mut self, motivo: &io::Error) {
        archivos::anotar(&format!("se cortó la conexión con el escritorio: {motivo}"));
        self.sesion = None;
        self.con_bandeja = false;
        self.preguntas.clear();
    }
}

/// Lo que contesta el portal: 1 es oscuro y 2 es claro. El 0 es que no lo sabe.
fn son_oscuros(respuesta: &Valor) -> Option<bool> {
    match respuesta.dentro() {
        Valor::U32(1) => Some(true),
        Valor::U32(2) => Some(false),
        _ => None,
    }
}

// ---- El descanso del equipo ----------------------------------------------------------------------

/// Se entera de que el equipo se va a dormir, y lo hace esperar un momento.
struct Sueno {
    bus: Bus,
    pregunta: u32,
    /// Quién avisa. A este bus le puede escribir cualquier usuario del equipo.
    portavoz: String,
    /// Mientras exista, el equipo espera antes de dormirse.
    demora: Option<OwnedFd>,
}

impl Sueno {
    fn nuevo(mut bus: Bus) -> Self {
        bus.escuchar(&format!(
            "type='signal',sender='{LOGIND}',interface='{SESIONES}',member='PrepareForSleep'"
        ));
        let mut s = Self { bus, pregunta: 0, portavoz: String::new(), demora: None };
        s.pedir_demora();
        s
    }

    fn pedir_demora(&mut self) {
        let cuerpo = vec!["sleep".into(), NOMBRE.into(), "Pausar la música".into(), "delay".into()];
        let pedido = Mensaje::llamada(LOGIND, "/org/freedesktop/login1", SESIONES, "Inhibit", cuerpo);
        self.pregunta = self.bus.mandar(pedido);
    }

    fn recibir(&mut self) -> io::Result<Vec<Encargo>> {
        let mut encargos = Vec::new();
        for mut m in self.bus.recibir()? {
            if m.contesta == self.pregunta {
                self.portavoz = std::mem::take(&mut m.remitente);
                self.demora = m.descriptores.pop();
            } else if m.es(SESIONES, "PrepareForSleep") && m.remitente == self.portavoz {
                let se_duerme = m.cuerpo == [Valor::Si(true)];
                if !se_duerme {
                    self.pedir_demora();
                }
                encargos.push(if se_duerme { Encargo::Dormir } else { Encargo::Despertar });
            }
        }
        Ok(encargos)
    }
}

#[cfg(test)]
mod pruebas {
    use std::io::Read;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::nucleo::app::Efecto;
    use crate::nucleo::soloist::{Marcha, Suceso};
    use crate::plataforma::dbus::PROPIEDADES;
    use crate::plataforma::dbus::pruebas::{Otro, Servidor};
    use crate::plataforma::mpris::pruebas::{app_sonando, contar, reloj};

    /// La app y el escritorio en un bus de verdad, propio de cada prueba.
    struct Banco {
        servidor: Servidor,
        e: Enlace,
        app: App,
        efectos: Vec<Efecto>,
        encargos: Vec<Encargo>,
    }

    impl Banco {
        fn nuevo(kde: bool) -> Self {
            let servidor = Servidor::nuevo();
            let bus = || Bus::en(&servidor.direccion);
            let e = Enlace::con(bus(), bus(), kde, true);
            Self { servidor, e, app: app_sonando(true), efectos: vec![], encargos: vec![] }
        }

        fn pasar(&mut self) {
            self.efectos.extend(self.app.efectos());
            let cambios = self.app.por_dibujar().0 != 0;
            self.e.actualizar(&self.app, 1000, cambios);
            let mut oidos: Vec<_> = self.e.oidos().collect();
            unsafe { libc::poll(oidos.as_mut_ptr(), oidos.len() as _, 5) };
            self.encargos.extend(self.e.atender(&mut self.app, reloj(1000)));
        }

        fn hasta<T>(&mut self, mut listo: impl FnMut(&mut Self) -> Option<T>) -> T {
            let fin = Instant::now() + Duration::from_secs(5);
            loop {
                self.pasar();
                if let Some(t) = listo(self) {
                    return t;
                }
                assert!(Instant::now() < fin, "no pasó. Encargos: {:?}", self.encargos);
            }
        }

        /// Espera a que un programa reciba algo.
        fn llega(&mut self, otro: &mut Otro, miembro: &str) -> Mensaje {
            self.hasta(|_| otro.llego(|m| m.miembro == miembro))
        }

        fn respuesta(&mut self, otro: &mut Otro, serie: u32) -> Mensaje {
            self.hasta(|_| otro.llego(|m| m.contesta == serie))
        }

        fn encargo(&mut self) -> Encargo {
            self.hasta(|b| b.encargos.pop())
        }

        /// Un programa del escritorio que atiende por un nombre.
        fn programa(&self, nombre: &str) -> Otro {
            let mut otro = self.servidor.conectar();
            otro.tomar_nombre(nombre);
            otro
        }

        /// Da tiempo a que llegue algo que no debería llegar.
        fn nada_mas(&mut self, otro: &mut Otro, miembro: &str) {
            for _ in 0..20 {
                self.pasar();
                assert!(otro.llego(|m| m.miembro == miembro).is_none(), "llegó {miembro}");
            }
        }

        fn marcha(&mut self, marcha: Marcha) {
            contar(&mut self.app, Suceso::Marcha(marcha), 1000);
        }
    }

    #[test]
    fn el_icono_aparece_cuando_aparece_la_bandeja() {
        let mut b = Banco::nuevo(true);
        for vuelta in 0..2 {
            assert!(!b.e.con_bandeja());
            let mut panel = b.programa(PORTERO);
            let registro = b.llega(&mut panel, "RegisterStatusNotifierItem");
            assert!(!b.e.con_bandeja(), "todavía no contesta");
            panel.mandar(registro.respuesta(Ok(vec![])));
            b.hasta(|b| b.e.con_bandeja().then_some(()));

            let icono = |miembro: &str, interfaz: &str, cuerpo| {
                Mensaje::llamada(&registro.remitente, bandeja::RUTA_ICONO, interfaz, miembro, cuerpo)
            };
            let todo = panel.mandar(icono("GetAll", PROPIEDADES, vec!["org.kde.StatusNotifierItem".into()]));
            let todo = format!("{:?}", b.respuesta(&mut panel, todo).cuerpo);
            assert!(todo.contains("Ñandú & Co"), "sabe lo que suena: {todo}");
            panel.mandar(icono("Activate", "org.kde.StatusNotifierItem", vec![Valor::I32(0); 2]));
            assert_eq!(b.encargo(), Encargo::Mostrar(None), "vuelta {vuelta}");

            // El panel se cayó. Vuelve en la vuelta siguiente.
            drop(panel);
            b.hasta(|b| (!b.e.con_bandeja()).then_some(()));
        }
    }

    #[test]
    fn una_bandeja_que_no_quiere_al_icono_es_como_si_no_estuviera() {
        let mut b = Banco::nuevo(false);
        let mut panel = b.programa(PORTERO);
        let registro = b.llega(&mut panel, "RegisterStatusNotifierItem");
        panel.mandar(registro.respuesta(Err(Negativa::Metodo)));
        b.nada_mas(&mut panel, "RegisterStatusNotifierItem");
        assert!(!b.e.con_bandeja());
    }

    #[test]
    fn las_teclas_multimedia_llegan_mientras_se_quieran() {
        let mut b = Banco::nuevo(true);
        let mut plasma = b.servidor.conectar();
        plasma.bus.escuchar("type='signal',path='/org/mpris/MediaPlayer2'");
        let pausar = || {
            let reproductor = "org.mpris.MediaPlayer2.Player";
            Mensaje::llamada(mpris::EN_EL_BUS, mpris::RUTA, reproductor, "PlayPause", vec![]).sin_arrancar()
        };
        b.pasar();
        b.efectos.clear();
        let serie = plasma.mandar(pausar());
        assert_eq!(b.respuesta(&mut plasma, serie).tipo, Tipo::Respuesta);
        assert!(b.efectos.iter().any(|e| matches!(e, Efecto::Motor(_))), "le habló al motor");

        b.marcha(Marcha::Pausada);
        // Con el equipo ocupado, antes puede llegar lo que la app cuenta al aparecer.
        while !format!("{:?}", b.llega(&mut plasma, "PropertiesChanged").cuerpo).contains("Paused") {}

        b.e.poner_controles(false);
        b.pasar();
        let serie = plasma.mandar(pausar());
        let m = b.respuesta(&mut plasma, serie);
        assert_eq!((m.tipo, m.error.as_str()), (Tipo::Error, "org.freedesktop.DBus.Error.NameHasNoOwner"));
        b.marcha(Marcha::Sonando);
        b.nada_mas(&mut plasma, "PropertiesChanged");

        b.e.poner_controles(true);
        let cambio = b.llega(&mut plasma, "PropertiesChanged");
        assert!(format!("{:?}", cambio.cuerpo).contains("CanControl"), "lo cuenta todo de nuevo");
    }

    #[test]
    fn dos_ordenes_seguidas_no_se_pisan() {
        let mut b = Banco::nuevo(true);
        let mut plasma = b.servidor.conectar();
        b.hasta(|_| plasma.llego(|m| m.contesta == 1));
        let quien = plasma.bus.pedir("GetNameOwner", vec![mpris::EN_EL_BUS.into()]);
        b.respuesta(&mut plasma, quien);
        for _ in 0..2 {
            let cinco_segundos = vec![Valor::I64(5_000_000)];
            let reproductor = "org.mpris.MediaPlayer2.Player";
            plasma.mandar(Mensaje::llamada(
                mpris::EN_EL_BUS,
                mpris::RUTA,
                reproductor,
                "Seek",
                cinco_segundos,
            ));
        }
        let serie = plasma.bus.pedir("GetId", vec![]);
        plasma.oir(|m| m.contesta == serie);
        b.pasar();
        assert_eq!(b.app.posicion(1000), 21_000, "iba en el segundo 11");
    }

    #[test]
    fn otros_objetos_no_existen() {
        let mut b = Banco::nuevo(true);
        let mut otro = b.servidor.conectar();
        b.hasta(|_| otro.llego(|m| m.contesta == 1));
        let mut preguntar = |ruta: &str, interfaz: &str, miembro: &str| {
            let serie = otro.mandar(Mensaje::llamada(mpris::EN_EL_BUS, ruta, interfaz, miembro, vec![]));
            b.respuesta(&mut otro, serie).error
        };
        assert_eq!(preguntar("/x", "org.freedesktop.DBus.Peer", "Ping"), "");
        assert_eq!(preguntar("/x", "a.b", "C"), "org.freedesktop.DBus.Error.UnknownObject");
        assert_eq!(preguntar(mpris::RUTA, "a.b", "C"), "org.freedesktop.DBus.Error.UnknownMethod");
    }

    #[test]
    fn la_nota_abre_la_ventana_al_pulsarla() {
        let mut b = Banco::nuevo(true);
        let mut plasma = b.programa(NOTAS);
        b.e.avisar("Sigue", "Aquí");
        let m = b.llega(&mut plasma, "Notify");
        assert_eq!((&m.cuerpo[3], &m.cuerpo[4]), (&"Sigue".into(), &"Aquí".into()));
        plasma.mandar(m.respuesta(Ok(vec![Valor::U32(7)])));
        b.hasta(|b| b.e.nota.is_some().then_some(()));
        let mut dice = |miembro: &str, numero: u32, dato: Valor| {
            let cuerpo = vec![Valor::U32(numero), dato];
            plasma.mandar(Mensaje::senal("/org/freedesktop/Notifications", NOTAS, miembro, cuerpo));
        };
        dice("ActivationToken", 6, "ajeno".into());
        dice("ActionInvoked", 6, "default".into());
        dice("ActivationToken", 7, "permiso".into());
        dice("ActionInvoked", 7, "default".into());
        dice("NotificationClosed", 7, Valor::U32(2));
        b.hasta(|b| b.e.nota.is_none().then_some(()));
        assert_eq!(b.encargos, [Encargo::Mostrar(Some("permiso".into()))]);
    }

    #[test]
    fn mientras_suena_el_equipo_no_se_duerme_solo() {
        let mut b = Banco::nuevo(true);
        // La primera vez no hay a quién pedírselo.
        b.hasta(|b| matches!(b.e.vigilia, Vigilia::Negada).then_some(()));
        let mut plasma = b.programa(GUARDIANES[0].nombre);
        for _ in 0..2 {
            b.marcha(Marcha::Pausada);
            b.pasar();
            b.marcha(Marcha::Sonando);
            let m = b.llega(&mut plasma, "Inhibit");
            assert_eq!(m.cuerpo, ["Sonus".into(), "Suena música".into()]);
            plasma.mandar(m.respuesta(Ok(vec![Valor::U32(5)])));
            b.nada_mas(&mut plasma, "Inhibit");
            b.marcha(Marcha::Pausada);
            assert_eq!(b.llega(&mut plasma, "UnInhibit").cuerpo, [Valor::U32(5)]);
        }
        // Se detuvo antes de que contestara.
        b.marcha(Marcha::Sonando);
        let m = b.llega(&mut plasma, "Inhibit");
        b.marcha(Marcha::Pausada);
        b.pasar();
        plasma.mandar(m.respuesta(Ok(vec![Valor::U32(6)])));
        assert_eq!(b.llega(&mut plasma, "UnInhibit").cuerpo, [Valor::U32(6)]);
    }

    #[test]
    fn en_gnome_la_vigilia_se_pide_en_otra_parte() {
        let mut b = Banco::nuevo(false);
        let mut gnome = b.programa(GUARDIANES[1].nombre);
        let m = b.llega(&mut gnome, "Inhibit");
        assert_eq!(m.cuerpo, ["sonus".into(), Valor::U32(0), "Suena música".into(), Valor::U32(4)]);
        gnome.mandar(m.respuesta(Ok(vec![Valor::U32(5)])));
        b.marcha(Marcha::Pausada);
        assert_eq!(b.llega(&mut gnome, "Uninhibit").cuerpo, [Valor::U32(5)]);
    }

    #[test]
    fn el_equipo_espera_a_la_musica_antes_de_dormirse() {
        let mut b = Banco::nuevo(true);
        let mut logind = b.programa(LOGIND);
        let (mut avisa, demora) = io::pipe().unwrap();
        let demora = OwnedFd::from(demora);
        let m = b.llega(&mut logind, "Inhibit");
        assert_eq!((&m.cuerpo[0], &m.cuerpo[3]), (&"sleep".into(), &"delay".into()));
        logind.mandar_con(m.respuesta(Ok(vec![Valor::Descriptor(0)])), &demora);
        drop(demora);
        b.hasta(|b| b.e.sueno.as_ref().unwrap().demora.is_some().then_some(()));

        let dormir =
            |si| Mensaje::senal("/org/freedesktop/login1", SESIONES, "PrepareForSleep", vec![Valor::Si(si)]);
        let mut intruso = b.servidor.conectar();
        let mut falso = dormir(true);
        falso.destino = m.remitente.clone();
        intruso.mandar(falso);
        b.nada_mas(&mut intruso, "nada");
        assert_eq!(b.encargos, [], "eso no lo dijo logind");

        logind.mandar(dormir(true));
        assert_eq!(b.encargo(), Encargo::Dormir);
        let espera = |avisa: &io::PipeReader| {
            let mut fd = super::super::superficie::oido(std::os::fd::AsRawFd::as_raw_fd(avisa), false);
            unsafe { libc::poll(&mut fd, 1, 0) == 0 }
        };
        assert!(espera(&avisa), "todavía no se ha dicho que puede");
        b.e.a_dormir();
        assert_eq!(avisa.read(&mut [0]).unwrap(), 0, "la demora se soltó");

        logind.mandar(dormir(false));
        assert_eq!(b.encargo(), Encargo::Despertar);
        b.llega(&mut logind, "Inhibit");
    }

    #[test]
    fn sigue_los_colores_de_plasma() {
        let mut b = Banco::nuevo(true);
        let mut plasma = b.servidor.conectar();
        b.e.vigilar_colores();
        b.pasar();
        plasma.oir(|m| m.contesta == 1);
        plasma.mandar(Mensaje::senal(
            "/KGlobalSettings",
            GUSTOS_DE_KDE,
            "notifyChange",
            vec![Valor::I32(0); 2],
        ));
        assert_eq!(b.encargo(), Encargo::Colores(None));
    }

    #[test]
    fn sigue_los_colores_de_los_demas() {
        let mut b = Banco::nuevo(false);
        let mut portal = b.programa(PORTAL);
        for _ in 0..2 {
            b.e.vigilar_colores();
        }
        let m = b.llega(&mut portal, "Read");
        assert_eq!(m.cuerpo, [APARIENCIA.into(), COLORES.into()]);
        portal.mandar(m.respuesta(Ok(vec![Valor::U32(1).variante().variante()])));
        assert_eq!(b.encargo(), Encargo::Colores(Some(true)));
        b.nada_mas(&mut portal, "Read");
        for (cual, valor, esperado) in [("contrast", 1, None), (COLORES, 2, Some(false)), (COLORES, 0, None)]
        {
            let cuerpo = vec![APARIENCIA.into(), cual.into(), Valor::U32(valor).variante()];
            portal.mandar(Mensaje::senal(
                "/org/freedesktop/portal/desktop",
                GUSTOS,
                "SettingChanged",
                cuerpo,
            ));
            if cual == COLORES {
                assert_eq!(b.encargo(), Encargo::Colores(esperado));
            }
        }
        assert_eq!(b.encargos, []);
    }

    #[test]
    fn sin_escritorio_no_pasa_nada() {
        let mut app = app_sonando(true);
        let mut solo = Enlace::con(None, None, true, true);
        solo.avisar("a", "b");
        solo.vigilar_colores();
        solo.poner_controles(false);
        solo.a_dormir();
        solo.actualizar(&app, 0, true);
        assert_eq!((solo.atender(&mut app, reloj(0)), solo.oidos().count()), (vec![], 0));
        assert!(!solo.con_bandeja());

        // Y si se corta a medio camino, tampoco.
        let mut b = Banco::nuevo(true);
        let mut panel = b.programa(PORTERO);
        let registro = b.llega(&mut panel, "RegisterStatusNotifierItem");
        panel.mandar(registro.respuesta(Ok(vec![])));
        b.hasta(|b| b.e.con_bandeja().then_some(()));
        assert_eq!(b.e.oidos().count(), 2);
        b.servidor.matar();
        b.hasta(|b| (b.e.oidos().count() == 0).then_some(()));
        assert!(!b.e.con_bandeja());
    }
}
