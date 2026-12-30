//! El icono de la bandeja y su menú, en el idioma de Plasma y de casi todos los paneles: `StatusNotifierItem` para el
//! icono y `dbusmenu` para el menú. El dibujo del menú lo pone el escritorio.

use super::dbus::{Contestacion, Mensaje, Negativa, Propiedades, Valor, consultar};
use super::enlace::Encargo;
use super::sistema::ID;
use crate::nucleo::app::{Comando, NOMBRE, Opcion};
use crate::nucleo::iconos::placa;

/// Quien lleva la lista de los iconos.
pub const PORTERO: &str = "org.kde.StatusNotifierWatcher";
pub const RUTA_ICONO: &str = "/StatusNotifierItem";
pub const RUTA_MENU: &str = "/MenuBar";
const ICONO: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
/// Tamaños en que se manda dibujado. Son los que usan los paneles, a escala normal y al doble.
const LADOS: [i32; 5] = [16, 22, 32, 48, 64];

pub struct Bandeja {
    leyenda: String,
    opciones: Vec<Opcion>,
    /// Número del menú vigente.
    revision: u32,
    /// Plasma escribe la canción en grande y sus autores debajo. Otros paneles tropiezan con el segundo texto.
    en_dos: bool,
    /// Para traer la ventana adelante. Llega justo antes del clic.
    permiso: Option<String>,
}

/// Pide un lugar en la bandeja. Falla si el escritorio no tiene.
pub fn pedir_lugar() -> Mensaje {
    let cuerpo = vec![RUTA_ICONO.into()];
    Mensaje::llamada(PORTERO, "/StatusNotifierWatcher", PORTERO, "RegisterStatusNotifierItem", cuerpo)
        .sin_arrancar()
}

impl Bandeja {
    pub fn nueva(en_dos: bool) -> Self {
        Self { leyenda: NOMBRE.into(), opciones: Vec::new(), revision: 0, en_dos, permiso: None }
    }

    /// Anota cómo está la app y devuelve los avisos de lo que cambió.
    pub fn actualizar(&mut self, leyenda: String, opciones: Vec<Opcion>) -> Vec<Mensaje> {
        let mut avisos = Vec::new();
        if leyenda != self.leyenda {
            self.leyenda = leyenda;
            avisos.push(Mensaje::senal(RUTA_ICONO, ICONO, "NewToolTip", vec![]));
        }
        if opciones != self.opciones {
            self.opciones = opciones;
            self.revision += 1;
            let cuerpo = vec![Valor::U32(self.revision), Valor::I32(0)];
            avisos.push(Mensaje::senal(RUTA_MENU, MENU, "LayoutUpdated", cuerpo));
        }
        avisos
    }

    pub fn atender(&mut self, m: &Mensaje) -> (Contestacion, Option<Encargo>) {
        if let Some(respuesta) = consultar(m, |interfaz| self.propiedades(interfaz)) {
            return (respuesta, None);
        }
        let mut encargo = None;
        let respuesta = match (m.miembro.as_str(), &m.cuerpo[..]) {
            ("ProvideXdgActivationToken", [Valor::Texto(permiso)]) => {
                self.permiso = Some(permiso.clone()).filter(|p| !p.is_empty());
                Ok(vec![])
            }
            ("Activate", _) => {
                encargo = Some(Encargo::Mostrar(self.permiso.take()));
                Ok(vec![])
            }
            ("SecondaryActivate", _) => {
                encargo = Some(Encargo::Comando(Comando::Alternar));
                Ok(vec![])
            }
            // La rueda no hace nada, y el menú lo abre el panel.
            ("Scroll" | "ContextMenu", _) => Ok(vec![]),
            ("GetLayout", [Valor::I32(id), Valor::I32(niveles), ..]) => {
                let nodo = self.nodo(*id, *niveles != 0).ok_or(Negativa::Objeto);
                nodo.map(|n| vec![Valor::U32(self.revision), n])
            }
            ("GetGroupProperties", [ids, ..]) => {
                let ids = numeros(ids);
                let todos = 0..=self.opciones.len() as i32;
                let ids = if ids.is_empty() { todos.collect() } else { ids };
                let rasgos = ids.into_iter().filter_map(|id| Some((id, self.rasgos(id)?)));
                let filas = rasgos.map(|(id, r)| Valor::Grupo(vec![Valor::I32(id), Valor::ficha(r)]));
                Ok(vec![Valor::Lista("(ia{sv})".into(), filas.collect())])
            }
            ("GetProperty", [Valor::I32(id), Valor::Texto(cual)]) => {
                let rasgos = self.rasgos(*id).unwrap_or_default();
                let valor = rasgos.into_iter().find(|(nombre, _)| nombre == cual);
                valor.map(|(_, v)| vec![v.variante()]).ok_or(Negativa::Propiedad)
            }
            ("Event", [Valor::I32(id), Valor::Texto(que), ..]) => {
                encargo = self.elegir(*id, que);
                Ok(vec![])
            }
            ("EventGroup", [Valor::Lista(_, sucesos)]) => {
                for s in sucesos {
                    if let Valor::Grupo(partes) = s
                        && let [Valor::I32(id), Valor::Texto(que), ..] = &partes[..]
                    {
                        encargo = self.elegir(*id, que).or(encargo);
                    }
                }
                Ok(vec![Valor::Lista("i".into(), vec![])])
            }
            // Los cambios ya se avisaron, así que el menú que tiene el escritorio está al día.
            ("AboutToShow", _) => Ok(vec![Valor::Si(false)]),
            ("AboutToShowGroup", _) => Ok(vec![Valor::Lista("i".into(), vec![]); 2]),
            _ => Err(Negativa::Metodo),
        };
        (respuesta, encargo)
    }

    fn elegir(&mut self, id: i32, que: &str) -> Option<Encargo> {
        if que != "clicked" {
            return None;
        }
        let permiso = self.permiso.take();
        match self.opcion(id)? {
            Opcion::Comando { comando: Comando::AbrirVentana, .. } => Some(Encargo::Mostrar(permiso)),
            Opcion::Comando { comando, activa: true, .. } => Some(Encargo::Comando(*comando)),
            _ => None,
        }
    }

    /// El cero es el menú mismo.
    fn opcion(&self, id: i32) -> Option<&Opcion> {
        self.opciones.get(usize::try_from(id).ok()?.checked_sub(1)?)
    }

    fn nodo(&self, id: i32, con_hijos: bool) -> Option<Valor> {
        let rasgos = Valor::ficha(self.rasgos(id)?);
        let hijos = if id == 0 && con_hijos { self.opciones.len() as i32 } else { 0 };
        let hijos = (1..=hijos).filter_map(|i| self.nodo(i, false)).map(Valor::variante).collect();
        Some(Valor::Grupo(vec![Valor::I32(id), rasgos, Valor::Lista("v".into(), hijos)]))
    }

    fn rasgos(&self, id: i32) -> Option<Propiedades> {
        if id == 0 {
            return Some(vec![("children-display", "submenu".into())]);
        }
        Some(match self.opcion(id)? {
            Opcion::Separador => vec![("type", "separator".into())],
            // El de la bandeja no tiene.
            Opcion::Submenu { texto, .. } => {
                vec![("label", Valor::Texto(texto.replace('_', "__"))), ("enabled", Valor::Si(false))]
            }
            Opcion::Comando { comando, texto, activa, marcada } => {
                // Una raya baja marcaría la letra que sigue como atajo.
                let texto = texto.replace('_', "__");
                let mut rasgos = vec![("label", Valor::Texto(texto)), ("enabled", Valor::Si(*activa))];
                if *comando == Comando::InicioConWindows {
                    rasgos.push(("toggle-type", "checkmark".into()));
                    rasgos.push(("toggle-state", Valor::I32((*marcada).into())));
                }
                rasgos
            }
        })
    }

    fn propiedades(&self, interfaz: &str) -> Propiedades {
        let sin_dibujos = || Valor::Lista("(iiay)".into(), vec![]);
        match interfaz {
            ICONO => {
                let partes = self.leyenda.split_once('\n').filter(|_| self.en_dos);
                let (titulo, detalle) = partes.unwrap_or((&self.leyenda, ""));
                let leyenda = vec!["".into(), sin_dibujos(), titulo.into(), detalle.into()];
                vec![
                    ("Category", "ApplicationStatus".into()),
                    ("Id", ID.into()),
                    ("Title", NOMBRE.into()),
                    ("Status", "Active".into()),
                    ("WindowId", Valor::I32(0)),
                    // Con el nombre del instalado, algunos no mirarían el dibujo aunque no lo encuentren.
                    ("IconName", "".into()),
                    ("IconPixmap", Valor::Lista("(iiay)".into(), LADOS.map(dibujo).into())),
                    ("IconThemePath", "".into()),
                    ("OverlayIconName", "".into()),
                    ("OverlayIconPixmap", sin_dibujos()),
                    ("AttentionIconName", "".into()),
                    ("AttentionIconPixmap", sin_dibujos()),
                    ("AttentionMovieName", "".into()),
                    ("ToolTip", Valor::Grupo(leyenda)),
                    ("ItemIsMenu", Valor::Si(false)),
                    ("Menu", Valor::Ruta(RUTA_MENU.into())),
                ]
            }
            MENU => vec![
                ("Version", Valor::U32(3)),
                ("TextDirection", "ltr".into()),
                ("Status", "normal".into()),
                ("IconThemePath", Valor::textos(&[])),
            ],
            _ => vec![],
        }
    }
}

/// Ancho, alto y los píxeles con el canal más alto primero.
fn dibujo(lado: i32) -> Valor {
    let bytes = placa(lado).into_iter().flat_map(u32::to_be_bytes).collect();
    Valor::Grupo(vec![Valor::I32(lado), Valor::I32(lado), Valor::Bytes(bytes)])
}

fn numeros(lista: &Valor) -> Vec<i32> {
    let Valor::Lista(_, valores) = lista else { return vec![] };
    valores.iter().filter_map(|v| if let Valor::I32(n) = v { Some(*n) } else { None }).collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::plataforma::dbus::PROPIEDADES;

    fn opcion(comando: Comando, texto: &str, activa: bool, marcada: bool) -> Opcion {
        Opcion::Comando { comando, texto: texto.into(), activa, marcada }
    }

    fn bandeja(en_dos: bool) -> Bandeja {
        let mut b = Bandeja::nueva(en_dos);
        let opciones = vec![
            opcion(Comando::AbrirVentana, "Abrir Sonus", true, false),
            Opcion::Separador,
            opcion(Comando::Alternar, "Pausar", true, false),
            opcion(Comando::Siguiente, "Siguiente", false, false),
            opcion(Comando::InicioConWindows, "Iniciar con_algo", true, true),
        ];
        b.actualizar("En pausa: Canción\nUno, Otro & Más".into(), opciones);
        b
    }

    fn llamar(b: &mut Bandeja, miembro: &str, cuerpo: Vec<Valor>) -> (Contestacion, Option<Encargo>) {
        b.atender(&Mensaje::llamada("", RUTA_MENU, MENU, miembro, cuerpo))
    }

    fn propiedad(b: &mut Bandeja, cual: &str) -> Valor {
        let m = Mensaje::llamada("", RUTA_ICONO, PROPIEDADES, "Get", vec![ICONO.into(), cual.into()]);
        b.atender(&m).0.unwrap()[0].dentro().clone()
    }

    fn clic(id: i32) -> Vec<Valor> {
        vec![Valor::I32(id), "clicked".into(), Valor::Variante(Box::new("".into())), Valor::U32(0)]
    }

    #[test]
    fn el_icono_lleva_la_leyenda_como_la_entiende_cada_panel() {
        let leyenda = |b: &mut Bandeja| {
            let Valor::Grupo(partes) = propiedad(b, "ToolTip") else { panic!() };
            (partes[2].texto().unwrap().to_string(), partes[3].texto().unwrap().to_string())
        };
        let en_plasma = ("En pausa: Canción".into(), "Uno, Otro & Más".into());
        assert_eq!(leyenda(&mut bandeja(true)), en_plasma);
        assert_eq!(leyenda(&mut bandeja(false)), ("En pausa: Canción\nUno, Otro & Más".into(), "".into()));
        assert_eq!(leyenda(&mut Bandeja::nueva(true)), ("Sonus".into(), "".into()));
        assert_eq!(
            propiedad(&mut bandeja(true), "ItemIsMenu"),
            Valor::Si(false),
            "el clic normal es para la app"
        );
    }

    #[test]
    fn el_icono_va_dibujado_y_sin_nombre() {
        // La bandeja de Ubuntu, si le dan un nombre, no mira el dibujo aunque el nombre no esté en ninguna parte.
        assert_eq!(propiedad(&mut bandeja(true), "IconName"), "".into());
        let Valor::Lista(_, dibujos) = propiedad(&mut bandeja(true), "IconPixmap") else { panic!() };
        let lado = |d: &Valor| if let Valor::Grupo(p) = d { p[0].clone() } else { panic!() };
        assert_eq!(dibujos.iter().map(lado).collect::<Vec<_>>(), LADOS.map(Valor::I32));
        let Valor::Grupo(partes) = &dibujos[1] else { panic!() };
        let [Valor::I32(22), Valor::I32(22), Valor::Bytes(b)] = &partes[..] else { panic!("{partes:?}") };
        assert_eq!(b.len(), 22 * 22 * 4);
        let pixel = |x: usize, y: usize| &b[(y * 22 + x) * 4..][..4];
        assert_eq!(pixel(0, 0)[0], 0, "la esquina deja ver el panel");
        assert_eq!(pixel(11, 1), placa(22)[22 + 11].to_be_bytes(), "primero la opacidad");
    }

    #[test]
    fn el_menu_lleva_las_opciones_de_la_app() {
        let mut b = bandeja(true);
        let r =
            llamar(&mut b, "GetLayout", vec![Valor::I32(0), Valor::I32(-1), Valor::textos(&[])]).0.unwrap();
        assert_eq!(r[0], Valor::U32(1));
        let Valor::Grupo(raiz) = &r[1] else { panic!() };
        let Valor::Lista(tipo, hijos) = &raiz[2] else { panic!() };
        assert_eq!((tipo.as_str(), hijos.len()), ("v", 5));
        let rasgos = |i: usize| {
            let Valor::Grupo(p) = hijos[i].dentro() else { panic!() };
            assert_eq!(p[0], Valor::I32(i as i32 + 1));
            p[1].clone()
        };
        assert_eq!(
            rasgos(0),
            Valor::ficha(vec![("label", "Abrir Sonus".into()), ("enabled", Valor::Si(true))])
        );
        assert_eq!(rasgos(1), Valor::ficha(vec![("type", "separator".into())]));
        assert_eq!(
            rasgos(3),
            Valor::ficha(vec![("label", "Siguiente".into()), ("enabled", Valor::Si(false))])
        );
        let casilla = vec![
            ("label", "Iniciar con__algo".into()),
            ("enabled", Valor::Si(true)),
            ("toggle-type", "checkmark".into()),
            ("toggle-state", Valor::I32(1)),
        ];
        assert_eq!(rasgos(4), Valor::ficha(casilla));

        let solo_raiz = llamar(&mut b, "GetLayout", vec![Valor::I32(0), Valor::I32(0)]).0.unwrap();
        let Valor::Grupo(raiz) = &solo_raiz[1] else { panic!() };
        assert_eq!(raiz[2], Valor::Lista("v".into(), vec![]));
        assert!(llamar(&mut b, "GetLayout", vec![Valor::I32(9), Valor::I32(-1)]).0.is_err());
    }

    #[test]
    fn otros_paneles_preguntan_opcion_por_opcion() {
        let mut b = bandeja(true);
        let ids = Valor::Lista("i".into(), vec![Valor::I32(3), Valor::I32(77)]);
        let r = llamar(&mut b, "GetGroupProperties", vec![ids, Valor::textos(&[])]).0.unwrap();
        let Valor::Lista(tipo, filas) = &r[0] else { panic!() };
        assert_eq!((tipo.as_str(), filas.len()), ("(ia{sv})", 1));
        let todas = vec![Valor::Lista("i".into(), vec![]), Valor::textos(&[])];
        let r = llamar(&mut b, "GetGroupProperties", todas).0.unwrap();
        assert!(matches!(&r[0], Valor::Lista(_, filas) if filas.len() == 6));
        let r = llamar(&mut b, "GetProperty", vec![Valor::I32(3), "label".into()]).0;
        assert_eq!(r, Ok(vec![Valor::from("Pausar").variante()]));
        assert_eq!(llamar(&mut b, "AboutToShow", vec![Valor::I32(0)]).0, Ok(vec![Valor::Si(false)]));
        assert_eq!(llamar(&mut b, "Inventado", vec![]).0, Err(Negativa::Metodo));
    }

    #[test]
    fn un_clic_abre_la_ventana_con_su_permiso() {
        let mut b = bandeja(true);
        let xy = || vec![Valor::I32(5), Valor::I32(6)];
        assert_eq!(llamar(&mut b, "ProvideXdgActivationToken", vec!["pase".into()]), (Ok(vec![]), None));
        assert_eq!(
            llamar(&mut b, "Activate", xy()),
            (Ok(vec![]), Some(Encargo::Mostrar(Some("pase".into()))))
        );
        assert_eq!(llamar(&mut b, "Activate", xy()).1, Some(Encargo::Mostrar(None)), "vale una vez");
        assert_eq!(llamar(&mut b, "SecondaryActivate", xy()).1, Some(Encargo::Comando(Comando::Alternar)));
        assert_eq!(llamar(&mut b, "Scroll", vec![Valor::I32(120), "Vertical".into()]), (Ok(vec![]), None));
    }

    #[test]
    fn elegir_en_el_menu_da_la_orden() {
        let mut b = bandeja(true);
        assert_eq!(llamar(&mut b, "Event", clic(3)).1, Some(Encargo::Comando(Comando::Alternar)));
        assert_eq!(llamar(&mut b, "Event", clic(4)).1, None, "está apagada");
        for id in [2, 0, 6, -1, i32::MIN] {
            assert_eq!(llamar(&mut b, "Event", clic(id)).1, None, "{id}");
        }
        assert_eq!(llamar(&mut b, "ProvideXdgActivationToken", vec!["pase".into()]), (Ok(vec![]), None));
        assert_eq!(llamar(&mut b, "Event", clic(1)).1, Some(Encargo::Mostrar(Some("pase".into()))));
        let abrir = vec![Valor::I32(0), "opened".into(), Valor::Variante(Box::new("".into())), Valor::U32(0)];
        assert_eq!(llamar(&mut b, "Event", abrir.clone()).1, None);
        let varios = Valor::Lista("(isvu)".into(), vec![Valor::Grupo(clic(3)), Valor::Grupo(abrir)]);
        let r = llamar(&mut b, "EventGroup", vec![varios]);
        assert_eq!(
            r,
            (Ok(vec![Valor::Lista("i".into(), vec![])]), Some(Encargo::Comando(Comando::Alternar)))
        );
    }

    #[test]
    fn avisa_solo_lo_que_cambio() {
        let mut b = bandeja(true);
        let nombres = |v: Vec<Mensaje>| v.into_iter().map(|m| (m.miembro, m.cuerpo)).collect::<Vec<_>>();
        let (leyenda, opciones) = (b.leyenda.clone(), b.opciones.clone());
        assert!(b.actualizar(leyenda, opciones.clone()).is_empty());
        let r = nombres(b.actualizar("Otra\nAlguien".into(), opciones));
        assert_eq!(r, [("NewToolTip".into(), vec![])]);
        let r = nombres(b.actualizar("Otra\nAlguien".into(), vec![Opcion::Separador]));
        assert_eq!(r, [("LayoutUpdated".into(), vec![Valor::U32(2), Valor::I32(0)])]);
    }
}
