//! Traduce las teclas a lo que significan en la distribución de teclado de la persona.
//!
//! Wayland y X11 describen el teclado con el mismo mapa, XKB. Los acentos se arman con la misma tabla que usan
//! las demás aplicaciones, que se lee solo si hace falta.

use kbvm::lookup::LookupTable;
use kbvm::xkb::compose::{ComposeTable, FeedResult, State};
use kbvm::xkb::diagnostic::{Diagnostic, DiagnosticHandler, DiagnosticKind};
use kbvm::xkb::{Context, Keymap};
use kbvm::{Components, GroupIndex, Keycode, Keysym, ModifierMask, syms};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modos {
    pub ctrl: bool,
    pub alt: bool,
    pub mayus: bool,
    pub logo: bool,
}

/// Qué tecla es, sin importar en qué distribución.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Simbolo {
    Arriba,
    Abajo,
    Izquierda,
    Derecha,
    PaginaArriba,
    PaginaAbajo,
    Inicio,
    Fin,
    Intro,
    Espacio,
    Tabulador,
    Escape,
    Retroceso,
    Suprimir,
    Insertar,
    Recargar,
    Atras,
    Menu,
    Alternar,
    Detener,
    Siguiente,
    Anterior,
    /// Letra o número de la tecla, para los atajos.
    Letra(char),
    Otro,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulsacion {
    pub simbolo: Simbolo,
    /// Lo que escribe, si escribe algo.
    pub texto: String,
    pub modos: Modos,
    pub repetida: bool,
}

/// Los avisos sobre un mapa mal escrito no le sirven a nadie aquí.
struct Callado;

impl DiagnosticHandler for Callado {
    fn filter(&self, _: DiagnosticKind, _: bool) -> bool {
        false
    }

    fn handle(&mut self, _: Diagnostic) {}
}

pub struct Teclado {
    tabla: LookupTable,
    estado: Components,
    union: Option<Union>,
}

/// Un acento o una secuencia a medio escribir.
struct Union {
    /// La del sistema. En un equipo que no la tenga se arman solo los acentos comunes.
    tabla: Option<(ComposeTable, State)>,
    espera: Vec<Keysym>,
}

enum Paso {
    Sigue,
    Escribe(String),
    /// Lo que se esperaba no calza con esta tecla.
    Corta,
}

impl Teclado {
    /// Con el mapa que entrega el compositor de Wayland.
    pub fn leer(mapa: &[u8]) -> Option<Self> {
        let mapa = Context::default().keymap_from_bytes(Callado, None, mapa).ok()?;
        Some(Self::nuevo(&mapa))
    }

    pub fn nuevo(mapa: &Keymap) -> Self {
        Self { tabla: mapa.to_builder().build_lookup_table(), estado: Components::default(), union: None }
    }

    /// Teclas de modo pulsadas, por soltar y fijas, y la distribución activa.
    pub fn modos(&mut self, pulsados: u32, pegados: u32, fijos: u32, grupo: u32) {
        self.estado.mods_pressed = ModifierMask(pulsados);
        self.estado.mods_latched = ModifierMask(pegados);
        self.estado.mods_locked = ModifierMask(fijos);
        self.estado.group_locked = GroupIndex(grupo);
        self.estado.update_effective();
    }

    /// Lo que está pulsado ahora, para la rueda y el ratón.
    pub fn modos_actuales(&self) -> Modos {
        let hay = |m| self.estado.mods.contains(m);
        Modos {
            ctrl: hay(ModifierMask::CONTROL),
            alt: hay(ModifierMask::MOD1),
            mayus: hay(ModifierMask::SHIFT),
            logo: hay(ModifierMask::MOD4),
        }
    }

    /// Verdadero si la tecla se repite al mantenerla pulsada. `codigo` es el del núcleo de Linux.
    pub fn repite(&self, codigo: u32) -> bool {
        self.tabla.repeats(Keycode::from_evdev(codigo))
    }

    pub fn pulsar(&mut self, codigo: u32, repetida: bool) -> Pulsacion {
        let consulta = self.tabla.lookup(self.estado.group, self.estado.mods, Keycode::from_evdev(codigo));
        let modos = self.modos_actuales();
        // Con Ctrl, un teclado de otro alfabeto responde con la letra latina si tiene una distribución así.
        let tecla = consulta.into_iter().next().map_or(syms::NoSymbol, |p| p.keysym());
        let mut simbolo = simbolo_de(tecla, codigo, modos.mayus);
        let mut texto = String::new();
        if !(modos.ctrl || modos.alt || modos.logo) {
            let consulta = consulta.with_ctrl_transform(false).with_ctrl_fallback(false);
            texto.extend(consulta.into_iter().filter_map(|p| p.char()).filter(|c| !c.is_control()));
            match self.unir(tecla) {
                Some(Paso::Sigue) => (simbolo, texto) = (Simbolo::Otro, String::new()),
                Some(Paso::Escribe(unida)) => (simbolo, texto) = (Simbolo::Otro, unida),
                Some(Paso::Corta) => {
                    let espera =
                        self.union.as_mut().map(|u| std::mem::take(&mut u.espera)).unwrap_or_default();
                    if matches!(simbolo, Simbolo::Escape | Simbolo::Retroceso) {
                        simbolo = Simbolo::Otro;
                    }
                    let sueltos: String = espera.iter().filter_map(|k| acento(*k)).map(|a| a.solo).collect();
                    // De una secuencia con la tecla Componer no queda nada; el acento se escribe suelto.
                    if sueltos.is_empty() || texto.is_empty() {
                        texto.clear();
                    } else {
                        texto.insert_str(0, &sueltos);
                    }
                }
                None => {}
            }
        }
        Pulsacion { simbolo, texto, modos, repetida }
    }

    /// `None` si la tecla no tiene que ver con ningún acento.
    fn unir(&mut self, tecla: Keysym) -> Option<Paso> {
        let empieza = es_acento(tecla) || tecla == syms::Multi_key;
        if tecla.is_modifier() || !empieza && self.union.as_ref().is_none_or(|u| u.espera.is_empty()) {
            return None;
        }
        self.union.get_or_insert_with(Union::nueva).seguir(tecla)
    }

    /// Suelta un acento a medio escribir y la tabla, que ocupa memoria.
    pub fn olvidar(&mut self) {
        self.union = None;
    }
}

impl Union {
    fn nueva() -> Self {
        let tabla = Context::default().compose_table_builder().build(Callado);
        let tabla = tabla.map(|t| {
            let estado = t.create_state();
            (t, estado)
        });
        Self { tabla, espera: Vec::new() }
    }

    fn seguir(&mut self, tecla: Keysym) -> Option<Paso> {
        let paso = match &mut self.tabla {
            Some((tabla, estado)) => match tabla.feed(estado, tecla) {
                Some(FeedResult::Pending) => Paso::Sigue,
                Some(FeedResult::Composed { string, keysym }) => {
                    let suelta = || keysym.and_then(|k| k.char()).map(String::from);
                    Paso::Escribe(string.map(String::from).or_else(suelta).unwrap_or_default())
                }
                Some(FeedResult::Aborted) => Paso::Corta,
                None if self.espera.is_empty() => return None,
                None => Paso::Corta,
            },
            None => match (self.espera.first().and_then(|k| acento(*k)), tecla.char()) {
                (None, _) if acento(tecla).is_some() => Paso::Sigue,
                (None, _) => return None,
                (Some(a), _) if acento(tecla) == Some(a) => Paso::Escribe(a.solo.into()),
                (Some(a), Some(' ')) => Paso::Escribe(a.con_espacio.into()),
                (Some(a), letra) => letra
                    .and_then(|c| harfrust::unicode::compose(c as u32, a.marca as u32))
                    .and_then(char::from_u32)
                    .map_or(Paso::Corta, |c| Paso::Escribe(c.into())),
            },
        };
        match paso {
            Paso::Sigue => self.espera.push(tecla),
            Paso::Escribe(_) => self.espera.clear(),
            // La espera la vacía quien llama, que necesita saber qué había.
            Paso::Corta => {}
        }
        Some(paso)
    }
}

/// Teclas que esperan a la siguiente para ponerle un acento.
fn es_acento(tecla: Keysym) -> bool {
    (syms::dead_grave.0..=0xFE93).contains(&tecla.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Acento {
    /// El signo que se combina con la letra anterior.
    marca: char,
    solo: char,
    con_espacio: char,
}

/// Los acentos que se escriben solos o se arman sin la tabla del sistema.
fn acento(tecla: Keysym) -> Option<Acento> {
    let (marca, solo, con_espacio) = match tecla {
        syms::dead_grave => ('\u{300}', '`', '`'),
        syms::dead_acute => ('\u{301}', '´', '\''),
        syms::dead_circumflex => ('\u{302}', '^', '^'),
        syms::dead_tilde => ('\u{303}', '~', '~'),
        syms::dead_macron => ('\u{304}', '¯', '¯'),
        syms::dead_breve => ('\u{306}', '˘', '˘'),
        syms::dead_abovedot => ('\u{307}', '˙', '˙'),
        syms::dead_diaeresis => ('\u{308}', '¨', '"'),
        syms::dead_abovering => ('\u{30A}', '°', '°'),
        syms::dead_doubleacute => ('\u{30B}', '˝', '˝'),
        syms::dead_caron => ('\u{30C}', 'ˇ', 'ˇ'),
        syms::dead_cedilla => ('\u{327}', '¸', '¸'),
        syms::dead_ogonek => ('\u{328}', '˛', '˛'),
        _ => return None,
    };
    Some(Acento { marca, solo, con_espacio })
}

fn simbolo_de(tecla: Keysym, codigo: u32, mayus: bool) -> Simbolo {
    match tecla {
        syms::Up | syms::KP_Up => Simbolo::Arriba,
        syms::Down | syms::KP_Down => Simbolo::Abajo,
        syms::Left | syms::KP_Left => Simbolo::Izquierda,
        syms::Right | syms::KP_Right => Simbolo::Derecha,
        syms::Prior | syms::KP_Prior => Simbolo::PaginaArriba,
        syms::Next | syms::KP_Next => Simbolo::PaginaAbajo,
        syms::Home | syms::KP_Home => Simbolo::Inicio,
        syms::End | syms::KP_End => Simbolo::Fin,
        syms::Return | syms::KP_Enter => Simbolo::Intro,
        syms::space | syms::KP_Space => Simbolo::Espacio,
        syms::Tab | syms::ISO_Left_Tab | syms::KP_Tab => Simbolo::Tabulador,
        syms::Escape => Simbolo::Escape,
        syms::BackSpace => Simbolo::Retroceso,
        syms::Delete | syms::KP_Delete => Simbolo::Suprimir,
        syms::Insert | syms::KP_Insert => Simbolo::Insertar,
        syms::F5 | syms::XF86Refresh | syms::XF86Reload => Simbolo::Recargar,
        syms::XF86Back => Simbolo::Atras,
        syms::Menu => Simbolo::Menu,
        syms::F10 if mayus => Simbolo::Menu,
        syms::XF86AudioPlay | syms::XF86AudioPause => Simbolo::Alternar,
        syms::XF86AudioStop => Simbolo::Detener,
        syms::XF86AudioNext => Simbolo::Siguiente,
        syms::XF86AudioPrev => Simbolo::Anterior,
        _ => {
            let letra = tecla.char().map(|c| c.to_ascii_lowercase()).filter(char::is_ascii_alphanumeric);
            letra.or_else(|| letra_del_lugar(tecla, codigo)).map_or(Simbolo::Otro, Simbolo::Letra)
        }
    }
}

/// La letra que tiene esa tecla en un teclado de Estados Unidos. Es la que vale para los atajos cuando la
/// distribución activa escribe en otro alfabeto o pone los números con Mayúsculas.
fn letra_del_lugar(tecla: Keysym, codigo: u32) -> Option<char> {
    tecla.char()?;
    let (primera, fila) = match codigo {
        2..=11 => (2, "1234567890"),
        16..=25 => (16, "qwertyuiop"),
        30..=38 => (30, "asdfghjkl"),
        44..=50 => (44, "zxcvbnm"),
        _ => return None,
    };
    fila.chars().nth((codigo - primera) as usize)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use kbvm::xkb::rmlvo::Group;

    // Códigos del núcleo, según la tecla de un teclado de Estados Unidos.
    const ESC: u32 = 1;
    const N1: u32 = 2;
    const N2: u32 = 3;
    const RETROCESO: u32 = 14;
    const Q: u32 = 16;
    const E: u32 = 18;
    const CORCHETE: u32 = 26;
    const INTRO: u32 = 28;
    const A: u32 = 30;
    const F: u32 = 33;
    const PUNTO_Y_COMA: u32 = 39;
    const C: u32 = 46;
    const ESPACIO: u32 = 57;
    const F10: u32 = 68;
    const TECLADO_7: u32 = 71;
    const ARRIBA: u32 = 103;
    const MAYUS_IZQUIERDA: u32 = 42;

    const MAYUS: u32 = 1;
    const FIJA: u32 = 2;
    const CTRL: u32 = 4;
    const ALT: u32 = 8;
    const NUMEROS: u32 = 16;
    const LOGO: u32 = 64;
    const ALTGR: u32 = 128;

    /// Necesita los mapas de teclado del sistema (`xkeyboard-config`).
    fn con(mapas: &str, variantes: &str) -> Teclado {
        let grupos: Vec<_> = Group::from_layouts_and_variants(mapas, variantes).collect();
        let mapa = Context::default().keymap_from_names(Callado, None, None, Some(&grupos), None);
        // Ida y vuelta por el texto: así llega desde el compositor.
        Teclado::leer(format!("{}", mapa.format()).as_bytes()).unwrap()
    }

    fn texto(t: &mut Teclado, codigos: &[u32]) -> String {
        codigos.iter().map(|c| t.pulsar(*c, false).texto).collect()
    }

    #[test]
    fn escribe_segun_la_distribucion() {
        let mut t = con("latam", "");
        assert_eq!(texto(&mut t, &[A, PUNTO_Y_COMA, ESPACIO]), "añ ");
        t.modos(MAYUS, 0, 0, 0);
        assert_eq!(texto(&mut t, &[A, PUNTO_Y_COMA, N2]), "AÑ\"");
        t.modos(0, 0, FIJA, 0);
        assert_eq!(texto(&mut t, &[A, PUNTO_Y_COMA, N2]), "AÑ2");
        t.modos(ALTGR, 0, 0, 0);
        assert_eq!(texto(&mut t, &[Q]), "@");
        assert_eq!(t.modos_actuales(), Modos::default());
        // Las teclas que no escriben no dejan signos raros.
        t.modos(0, 0, 0, 0);
        assert_eq!(texto(&mut t, &[ESC, RETROCESO, INTRO, ARRIBA, F10, MAYUS_IZQUIERDA]), "");
        assert!(Teclado::leer(b"esto no es un mapa").is_none());
    }

    #[test]
    fn las_teclas_de_uso_se_reconocen() {
        let mut t = con("latam", "");
        let simbolos = |t: &mut Teclado, teclas: &[u32]| -> Vec<Simbolo> {
            teclas.iter().map(|c| t.pulsar(*c, false).simbolo).collect()
        };
        assert_eq!(
            simbolos(&mut t, &[ARRIBA, INTRO, ESC, RETROCESO, ESPACIO, TECLADO_7]),
            [
                Simbolo::Arriba,
                Simbolo::Intro,
                Simbolo::Escape,
                Simbolo::Retroceso,
                Simbolo::Espacio,
                Simbolo::Inicio
            ]
        );
        // Con Bloq Num, el teclado numérico escribe números.
        t.modos(0, 0, NUMEROS, 0);
        let siete = t.pulsar(TECLADO_7, false);
        assert_eq!((siete.simbolo, siete.texto.as_str()), (Simbolo::Letra('7'), "7"));
        t.modos(MAYUS, 0, 0, 0);
        assert_eq!(t.pulsar(F10, false).simbolo, Simbolo::Menu);
        assert!(t.repite(A) && t.repite(ARRIBA) && !t.repite(MAYUS_IZQUIERDA));
        assert!(t.pulsar(A, true).repetida);
    }

    #[test]
    fn los_atajos_sirven_en_cualquier_distribucion() {
        // En francés los números van con Mayúsculas, y en ruso la F escribe otra letra.
        for (mapas, variantes) in [("latam", ""), ("fr", ""), ("ru", ""), ("us,gr", ","), ("de", "")] {
            let mut t = con(mapas, variantes);
            t.modos(CTRL, 0, 0, mapas.matches(',').count() as u32);
            for (tecla, letra) in [(F, 'f'), (C, 'c'), (N1, '1')] {
                let p = t.pulsar(tecla, false);
                assert_eq!((p.simbolo, p.texto.as_str()), (Simbolo::Letra(letra), ""), "{mapas}");
                assert_eq!(p.modos, Modos { ctrl: true, ..Modos::default() });
            }
        }
        // En Dvorak manda lo que dice la tecla, no el lugar.
        let mut t = con("us", "dvorak");
        t.modos(CTRL | MAYUS, 0, 0, 0);
        let p = t.pulsar(F, false);
        assert_eq!(p.simbolo, Simbolo::Letra('u'));
        assert_eq!(p.modos, Modos { ctrl: true, mayus: true, ..Modos::default() });
        t.modos(ALT | LOGO, 0, 0, 0);
        let p = t.pulsar(A, false);
        assert_eq!((p.modos.alt, p.modos.logo, p.texto.as_str()), (true, true, ""));
    }

    #[test]
    fn los_acentos_se_juntan_con_su_letra() {
        let mut t = con("latam", "");
        // La tecla del corchete es el acento.
        assert_eq!(t.pulsar(CORCHETE, false).texto, "");
        assert_eq!(t.pulsar(E, false).texto, "é");
        assert_eq!(t.pulsar(E, false).texto, "e");
        t.modos(MAYUS, 0, 0, 0);
        assert_eq!(t.pulsar(CORCHETE, false).texto, "");
        // Pulsar Mayúsculas a medio camino no corta el acento.
        assert_eq!(t.pulsar(MAYUS_IZQUIERDA, false).texto, "");
        assert_eq!(t.pulsar(E, false).texto, "Ë");
        t.modos(0, 0, 0, 0);
        assert_eq!(texto(&mut t, &[CORCHETE, CORCHETE]), "´");
    }

    #[test]
    fn un_acento_que_no_calza_no_se_come_la_letra() {
        let mut t = con("latam", "");
        assert_eq!(texto(&mut t, &[CORCHETE, Q]), "´q");
        // Escape y Retroceso solo cancelan el acento; una flecha además se mueve.
        t.pulsar(CORCHETE, false);
        assert_eq!(t.pulsar(RETROCESO, false).simbolo, Simbolo::Otro);
        assert_eq!(t.pulsar(E, false).texto, "e");
        t.pulsar(CORCHETE, false);
        assert_eq!(t.pulsar(ARRIBA, false).simbolo, Simbolo::Arriba);
        assert_eq!(t.pulsar(E, false).texto, "e");
        t.pulsar(CORCHETE, false);
        t.olvidar();
        assert_eq!(t.pulsar(E, false).texto, "e");
    }

    /// En un equipo sin la tabla del sistema, los acentos comunes funcionan igual.
    #[test]
    fn sin_tabla_se_arman_los_acentos_comunes() {
        let mut t = con("latam", "");
        t.union = Some(Union { tabla: None, espera: Vec::new() });
        assert_eq!(texto(&mut t, &[CORCHETE, E, E]), "ée");
        t.modos(MAYUS, 0, 0, 0);
        assert_eq!(texto(&mut t, &[CORCHETE, A]), "Ä");
        t.modos(0, 0, 0, 0);
        assert_eq!(texto(&mut t, &[CORCHETE, Q]), "´q");
        assert_eq!(texto(&mut t, &[CORCHETE, ESPACIO]), "'");
        assert_eq!(texto(&mut t, &[CORCHETE, CORCHETE]), "´");
    }
}
