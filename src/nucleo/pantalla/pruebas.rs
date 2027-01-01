//! Comprobaciones sobre las escenas: que nada se salga, se encime ni quede sin poder pulsarse.

use super::*;
use crate::nucleo::ajustes::Ajustes;
use crate::nucleo::api::{Asunto, Datos, FallaApi};
use crate::nucleo::app::cuadro::BotonCuadro;
use crate::nucleo::app::{AvisoMotor, BotonAsistente, Comando, Efecto, EstadoMotor, Opcion, Sesion};
use crate::nucleo::biblioteca::Seccion;
use crate::nucleo::consumo::Medicion;
use crate::nucleo::distribucion::Columna;
use crate::nucleo::escena::MedidorSimple;
use crate::nucleo::modelo::{Ficha, Imagenes, Pagina, Resultados};
use crate::nucleo::soloist::{Ancla, Calidad, Entidad, Foto, Marcha, Suceso};
use crate::nucleo::tema;
use crate::nucleo::uri::Uri;

const RELOJ: Reloj = Reloj { mono: 5000, epoca: 1_798_300_000_000 };

fn preparada(m: Medidas) -> App {
    let ajustes = Ajustes {
        id_cliente: "0123456789abcdef0123456789abcdef".into(),
        motor_fecha: 1_798_200_000,
        emparejado: true,
        ..Default::default()
    };
    let mut app = App::nueva(ajustes, true, true, RELOJ);
    app.abrir_ventana(m, RELOJ);
    app
}

fn sonando(app: &mut App) {
    app.aviso_motor(AvisoMotor::Suceso(Suceso::Sesion { conectado: true, activo: Some(true) }), RELOJ);
    let foto = Foto {
        marcha: Marcha::Sonando,
        pista: Entidad {
            uri: format!("spotify:track:{:022}", 1),
            nombre: "Un nombre de canción larguísimo que no va a caber en ninguna ventana angosta".into(),
            duracion_ms: 222_000,
            ..Default::default()
        },
        ancla: Ancla { posicion_ms: 84_000, momento_ms: RELOJ.epoca, velocidad: 1.0 },
        activo: Some(true),
        volumen: Some(60),
        ..Default::default()
    };
    app.aviso_motor(AvisoMotor::Suceso(Suceso::Foto(Box::new(foto))), RELOJ);
}

fn tamanos() -> Vec<Medidas> {
    let mut salida = Vec::new();
    for escala in [1.0, 1.25, 1.5, 2.0] {
        for (an, al) in [(420, 480), (719, 600), (720, 480), (903, 600), (904, 600), (980, 700), (1920, 1080)]
        {
            salida.push(Medidas { an: (an as f32 * escala) as i32, al: (al as f32 * escala) as i32, escala });
        }
    }
    salida
}

fn ver(app: &App) -> Escena {
    let escala = app.medidas.unwrap().escala;
    componer(app, &tema::CLARO, &MedidorSimple(escala), RELOJ).unwrap()
}

fn revisar(e: &Escena) {
    let ventana = Rect::nuevo(0, 0, e.d.m.an, e.d.m.al);
    for z in &e.zonas {
        assert!(!z.r.vacio(), "zona vacía {z:?}");
        assert_eq!(z.r.cruce(&ventana), z.r, "zona fuera de la ventana {z:?} en {:?}", e.d.m);
    }
    if let Some(c) = e.campo {
        assert_eq!(c.r.cruce(&ventana), c.r, "campo fuera de la ventana");
    }
}

#[test]
fn todas_las_pantallas_caben_en_todos_los_tamanos() {
    for m in tamanos() {
        let mut app = preparada(m);
        sonando(&mut app);
        revisar(&ver(&app));
        for a in [Accion::Consumo, Accion::Ajustes, Accion::VerCola, Accion::Atras] {
            app.accionar(a, RELOJ);
            revisar(&ver(&app));
        }
        app.escribio(Cual::Buscador, "algo", RELOJ);
        let e = ver(&app);
        assert_eq!(e.campo.unwrap().cual, Cual::Buscador);
        revisar(&e);
    }
}

#[test]
fn el_asistente_se_puede_completar_en_todos_los_tamanos() {
    for m in tamanos() {
        let mut app = App::nueva(Ajustes::default(), false, false, RELOJ);
        app.abrir_ventana(m, RELOJ);
        for boton in [BotonAsistente::Entrar, BotonAsistente::Instalar, BotonAsistente::CambiarClave] {
            // Aunque el texto no quepa entero, se llega a todo desplazando.
            let mut visto = false;
            let mut campo = boton == BotonAsistente::CambiarClave;
            for _ in 0..12 {
                let e = ver(&app);
                revisar(&e);
                visto |= e.zonas.iter().any(|z| z.accion == Accion::Asistente(boton) && z.r.al == m.p(36));
                campo |= e.campo.is_some();
                app.rueda(m.an / 2, m.al / 2, -0.6, RELOJ);
            }
            assert!(visto && campo, "no se alcanza {boton:?} en {m:?}");
            match boton {
                BotonAsistente::Entrar => {
                    app.accionar(Accion::Asistente(BotonAsistente::SinBiblioteca), RELOJ)
                }
                BotonAsistente::Instalar => {
                    app.escribio(Cual::Clave, "una-clave-larga", RELOJ);
                    app.accionar(Accion::Asistente(boton), RELOJ);
                    assert!(matches!(app.motor, EstadoMotor::Instalando { .. }));
                    revisar(&ver(&app));
                    app.aviso_motor(AvisoMotor::Instalado { fecha: 1 }, RELOJ);
                    app.aviso_motor(AvisoMotor::ClaveGuardada, RELOJ);
                }
                _ => {}
            }
        }
    }
}

/// Todo lo que está escrito, en el orden en que se dibuja.
fn escrito(e: &Escena) -> String {
    let textos = e.trazadas.iter().filter_map(|t| match t {
        Trazada::Texto { texto, .. } => Some(&**texto),
        _ => None,
    });
    textos.collect::<Vec<_>>().join(" ")
}

/// El asistente en su último paso, esperando a que elijan Sonus en el celular.
fn emparejando(m: Medidas) -> App {
    let ajustes = Ajustes { con_biblioteca: false, motor_fecha: 1, ..Default::default() };
    let mut app = App::nueva(ajustes, true, false, RELOJ);
    app.abrir_ventana(m, RELOJ);
    app.aviso_motor(AvisoMotor::Suceso(Suceso::Sesion { conectado: false, activo: Some(false) }), RELOJ);
    app
}

/// Recorre el asistente y devuelve lo que dice. Tiene que haber un botón para copiar la orden.
fn con_boton_de_copiar(mut app: App, m: Medidas) -> String {
    let (mut textos, mut boton) = (String::new(), false);
    for _ in 0..12 {
        let e = ver(&app);
        revisar(&e);
        textos += &escrito(&e);
        let copiar = Accion::Asistente(BotonAsistente::CopiarOrden);
        boton |= e.zonas.iter().any(|z| z.accion == copiar && z.r.al == m.p(36));
        app.rueda(m.an / 2, m.al / 2, -0.6, RELOJ);
    }
    assert!(boton, "no se alcanza el botón en {m:?}");
    textos
}

#[test]
fn si_el_cortafuegos_estorba_el_asistente_da_la_orden_entera() {
    let orden = "sudo sh -c 'systemd-run --on-active=1h iptables -D ufw-user-input -p tcp --dport 42665 -j ACCEPT && iptables -I ufw-user-input -p tcp --dport 42665 -j ACCEPT'";
    for m in tamanos() {
        let mut app = emparejando(m);
        app.aviso_motor(AvisoMotor::Cortafuegos(Some(orden.into())), RELOJ);
        let textos = con_boton_de_copiar(app, m);
        assert!(textos.contains(orden), "falta parte de la orden en {m:?}: {textos}");
        assert!(textos.contains("por una hora"), "{textos}");
    }
}

#[test]
fn si_la_orden_que_copiaron_quedo_vieja_el_asistente_lo_dice() {
    let m = Medidas { an: 980, al: 700, escala: 1.0 };
    let mut app = emparejando(m);
    let vieja = "la orden que copiaste ya no sirve";
    app.aviso_motor(AvisoMotor::Cortafuegos(Some("sudo abrir 35919".into())), RELOJ);
    app.accionar(Accion::Asistente(BotonAsistente::CopiarOrden), RELOJ);
    assert!(!escrito(&ver(&app)).contains(vieja));
    app.aviso_motor(AvisoMotor::Cortafuegos(Some("sudo abrir 59563".into())), RELOJ);
    let textos = escrito(&ver(&app));
    assert!(textos.contains(vieja) && textos.contains("sudo abrir 59563"), "{textos}");
}

#[test]
fn el_asistente_dice_que_revisar_si_el_celular_no_lo_muestra() {
    for m in tamanos() {
        let mut app = emparejando(m);
        let mut textos = String::new();
        for _ in 0..12 {
            let e = ver(&app);
            revisar(&e);
            textos += &escrito(&e);
            app.rueda(m.an / 2, m.al / 2, -0.6, RELOJ);
        }
        // Los permisos se llaman así en los ajustes de Android y de iPhone.
        for parte in ["«Dispositivos cercanos»", "«Red local»", "VPN", "la app de Spotify de este computador"]
        {
            assert!(textos.contains(parte), "falta {parte} en {m:?}: {textos}");
        }
    }
}

#[test]
fn si_falta_una_biblioteca_el_asistente_da_la_orden_entera() {
    let orden = "sudo zypper install libatomic1";
    for m in tamanos() {
        let mut app =
            App::nueva(Ajustes { con_biblioteca: false, ..Default::default() }, false, false, RELOJ);
        app.abrir_ventana(m, RELOJ);
        app.aviso_motor(AvisoMotor::FaltaBiblioteca(orden.into()), RELOJ);
        let textos = con_boton_de_copiar(app, m);
        assert!(textos.contains(orden), "falta parte de la orden en {m:?}: {textos}");
        assert!(textos.contains("le falta una biblioteca"), "{textos}");
    }
}

#[test]
fn los_pasos_para_emparejar_van_numerados() {
    let m = Medidas { an: 980, al: 700, escala: 1.0 };
    let mut app = emparejando(m);
    let numeros = |app: &App| {
        let textos = escrito(&ver(app));
        (1..=4).filter(|n| textos.contains(&format!("{n}. "))).collect::<Vec<_>>()
    };
    // Windows avisa él mismo de su firewall, y es el primer paso. En Linux solo si hay uno que estorbe.
    let previos = if cfg!(windows) { vec![1, 2, 3] } else { vec![1, 2] };
    assert_eq!(numeros(&app), previos);
    app.aviso_motor(AvisoMotor::Cortafuegos(Some("sudo algo".into())), RELOJ);
    assert_eq!(numeros(&app), [1, 2, 3]);
}

#[test]
fn cada_sistema_se_nombra_como_corresponde() {
    let m = Medidas { an: 980, al: 700, escala: 1.0 };
    let mut app = preparada(m);
    sonando(&mut app);
    let mut textos = String::new();
    for a in [Accion::Consumo, Accion::Ajustes] {
        app.accionar(a, RELOJ);
        for _ in 0..6 {
            textos += &escrito(&ver(&app));
            app.rueda(m.an / 2, m.al / 2, -0.6, RELOJ);
        }
    }
    for o in app.menu_bandeja() {
        if let Opcion::Comando { texto, .. } = o {
            textos += &texto;
        }
    }
    let mut nueva = App::nueva(Ajustes { con_biblioteca: false, ..Default::default() }, false, false, RELOJ);
    nueva.abrir_ventana(m, RELOJ);
    textos += &escrito(&ver(&nueva));
    nueva.motor = EstadoMotor::Instalando { hecho: 10, total: 10 };
    textos += &escrito(&ver(&nueva));
    textos += &escrito(&ver(&emparejando(m)));
    for (palabra, sistema) in [
        ("Windows", "windows"),
        ("firewall", "windows"),
        ("firma digital", "windows"),
        ("Administrador de tareas", "windows"),
        ("Iniciar con el sistema", "linux"),
        ("Monitor del sistema", "linux"),
    ] {
        assert_eq!(textos.contains(palabra), std::env::consts::OS == sistema, "«{palabra}» en {textos}");
    }
}

#[test]
fn cada_control_responde_donde_se_ve() {
    let m = Medidas { an: 980, al: 700, escala: 1.0 };
    let mut app = preparada(m);
    sonando(&mut app);
    let e = ver(&app);
    let centro = |r: Rect| (r.x + r.an / 2, r.y + r.al / 2);
    for (r, accion) in [
        (e.d.alternar, Accion::Alternar),
        (e.d.siguiente, Accion::Siguiente),
        (e.d.anterior, Accion::Anterior),
        (e.d.aleatorio, Accion::Aleatorio),
        (e.d.repetir, Accion::Repetir),
        (e.d.cola, Accion::VerCola),
        (e.d.spotify, Accion::EnSpotify),
        (e.d.altavoz, Accion::Silencio),
        (e.d.volumen, Accion::Volumen),
        (e.d.caratula, Accion::VerAlbum),
    ] {
        let (x, y) = centro(r);
        assert_eq!(e.en(x, y), Some(accion));
    }
    // Donde no hay nada más, la barra entera mueve la canción.
    assert_eq!(e.en(700, e.d.banda.y + 4), Some(Accion::Avance));
    assert_eq!(e.en(250, e.d.banda.abajo() - 4), Some(Accion::Avance));
    assert_eq!(e.en(100, 130), Some(Accion::FilaBiblioteca(0)));
    assert_eq!(e.en(40, 75), Some(Accion::Pestana(Seccion::Listas)));
}

#[test]
fn los_botones_de_la_lista_no_quedan_cortados() {
    for m in tamanos() {
        let mut app = preparada(m);
        app.columna = Columna::Panel;
        let e = ver(&app);
        for accion in [Accion::ReproducirTodo, Accion::TodoAleatorio, Accion::PanelEnSpotify] {
            let r = e.zonas.iter().find(|z| z.accion == accion).expect("falta un botón").r;
            assert!(r.an >= m.p(36) && r.al == m.p(36), "{accion:?} cortado en {m:?}: {r:?}");
        }
    }
}

#[test]
fn la_cifra_de_memoria_se_lee_completa() {
    for m in tamanos() {
        let mut app = preparada(m);
        app.ajustes.consumo.ahora = Medicion { app: 14 << 20, motor: 56 << 20, cuando: 0 };
        let e = ver(&app);
        let (r, texto, fuente) = e
            .trazadas
            .iter()
            .find_map(|t| match t {
                Trazada::Texto { r, texto, fuente, .. } if texto.ends_with("la app") => {
                    Some((r, texto, *fuente))
                }
                _ => None,
            })
            .expect("no está la cifra");
        assert!(MedidorSimple(m.escala).ancho(texto, fuente) <= r.an, "«{texto}» cortado en {m:?}");
    }
}

#[test]
fn el_aviso_de_que_hay_que_volver_a_entrar_se_lee_completo() {
    for m in tamanos() {
        let mut app = preparada(m);
        app.sesion = Sesion::Vencida;
        let e = ver(&app);
        let Some(boton) = e.zonas.iter().find(|z| z.accion == Accion::VolverAEntrar) else {
            assert!(e.d.biblioteca.is_none(), "falta el botón en {m:?}");
            continue;
        };
        let (texto, fuente) = e
            .trazadas
            .iter()
            .find_map(|t| match t {
                Trazada::Texto { r, texto, fuente, .. } if *r == boton.r => Some((texto, *fuente)),
                _ => None,
            })
            .unwrap();
        assert!(texto.ends_with("Volver a entrar"));
        assert!(MedidorSimple(m.escala).ancho(texto, fuente) <= boton.r.an, "«{texto}» cortado en {m:?}");
    }
}

#[test]
fn los_ajustes_se_leen_completos_a_tamano_normal() {
    let mut app = preparada(Medidas { an: 980, al: 700, escala: 1.0 });
    sonando(&mut app);
    app.rep.calidad = Calidad::SinPerdida(16);
    app.accionar(Accion::Ajustes, RELOJ);
    let e = ver(&app);
    let ajustes = e.trazadas.iter().filter_map(|t| match t {
        Trazada::Texto { r, texto, fuente, .. } if r.x > e.d.panel.unwrap().x => Some((r, texto, *fuente)),
        _ => None,
    });
    for (r, texto, fuente) in ajustes {
        assert!(MedidorSimple(1.0).ancho(texto, fuente) <= r.an, "«{texto}» no cabe");
    }
}

#[test]
fn siempre_que_suena_algo_esta_la_marca_de_spotify() {
    for m in tamanos() {
        let mut app = preparada(m);
        sonando(&mut app);
        let e = ver(&app);
        let marca = e.trazadas.iter().find_map(|t| match t {
            Trazada::Figura(Icono::Spotify, r, c) if r.y >= e.d.banda.y => Some((*r, *c)),
            _ => None,
        });
        let (r, color) = marca.expect("falta el logo");
        assert!(r.an >= m.p(21), "el icono mide al menos 21 puntos");
        assert_eq!(color, tema::CLARO.tinta);
    }
}

#[test]
fn todo_boton_sin_texto_dice_su_nombre() {
    use Accion::*;
    for m in tamanos() {
        let mut app = preparada(m);
        sonando(&mut app);
        app.escribio(Cual::Buscador, "algo", RELOJ);
        app.rotulo = true;
        let ventana = Rect::nuevo(0, 0, m.an, m.al);
        for accion in [
            Alternar,
            Siguiente,
            Anterior,
            Aleatorio,
            Repetir,
            VerCola,
            EnSpotify,
            Silencio,
            Volumen,
            LimpiarBusqueda,
        ] {
            app.encima = Some(accion);
            let e = ver(&app);
            let boton = e.zonas.iter().find(|z| z.accion == accion).expect("no está el botón").r;
            let r = e.rotulo.unwrap_or_else(|| panic!("{accion:?} no dice su nombre en {m:?}"));
            assert_eq!(r.cruce(&ventana), r, "se sale de la ventana: {accion:?} en {m:?}");
            assert!(!r.toca(&boton), "tapa el botón: {accion:?} en {m:?}");
        }
        app.encima = Some(Avance);
        assert_eq!(ver(&app).rotulo, None);
    }
}

/// La app con una playlist propia en la biblioteca, y esta opción de su clic derecho ya elegida.
fn preguntando(m: Medidas, nombre: &str, comando: Comando) -> App {
    let mut app = preparada(m);
    sonando(&mut app);
    app.ajustes.usuario = "violeta".into();
    app.ajustes.cambia_listas = true;
    let ficha = Ficha {
        uri: Uri::leer("spotify:playlist:3cEYpjA9oz9GiPac4AsH4n").unwrap(),
        nombre: nombre.into(),
        detalle: "De Violeta, 3 canciones".into(),
        imagenes: Imagenes::default(),
        total: 3,
        dueno: "violeta".into(),
        compartida: false,
    };
    let estante = |e: Efecto| match e {
        Efecto::Api(a @ Asunto::Estante { seccion: Seccion::Listas, .. }, _) => Some(a),
        _ => None,
    };
    let asunto = app.efectos().into_iter().find_map(estante).unwrap();
    app.respuesta(asunto, Ok(Datos::Fichas(Pagina::de(vec![ficha], 1))), RELOJ);
    app.menu(Some(Accion::FilaBiblioteca(1)));
    app.comando(comando, RELOJ);
    app
}

#[test]
fn lo_que_se_pregunta_cabe_y_tapa_lo_de_atras() {
    let largo = "Una playlist con un nombre larguísimo ".repeat(3);
    for m in tamanos() {
        for (nombre, comando) in [
            ("Asado", Comando::Renombrar),
            (&*largo, Comando::Renombrar),
            ("Asado", Comando::Eliminar),
            (&*largo, Comando::Eliminar),
        ] {
            let app = preguntando(m, nombre, comando);
            let e = ver(&app);
            revisar(&e);
            let nombra = comando == Comando::Renombrar;
            assert_eq!(e.campo.map(|c| c.cual), nombra.then_some(Cual::Nombre), "hay un solo campo");
            // Solo responden los dos botones, y se ven enteros.
            let mut hallados = std::collections::HashSet::new();
            for y in (0..m.al).step_by(5) {
                for x in (0..m.an).step_by(5) {
                    let Some(Accion::Cuadro(b)) = e.en(x, y) else { panic!("({x}, {y}) en {m:?}") };
                    hallados.insert(format!("{b:?}"));
                }
            }
            assert_eq!(hallados.len(), 3, "falta un botón en {m:?}: {hallados:?}");
            let boton = |b| e.zonas.iter().find(|z| z.accion == Accion::Cuadro(b)).unwrap().r;
            let (cancelar, aceptar) = (boton(BotonCuadro::Cancelar), boton(BotonCuadro::Aceptar));
            assert!(!cancelar.toca(&aceptar) && cancelar.al == m.p(36) && aceptar.al == m.p(36));
            assert!(aceptar.abajo() < e.d.banda.y, "queda sobre la barra en {m:?}");
            if let Some(c) = e.campo {
                assert!(c.r.abajo() < cancelar.y && c.r.an > m.p(280), "{c:?} en {m:?}");
            }
            // Lo que dice cabe en su caja, sin puntos suspensivos.
            let velo = e.trazadas.iter().position(|t| matches!(t, Trazada::Velo(..))).unwrap();
            for t in &e.trazadas[velo..] {
                if let Trazada::Texto { r, texto, fuente, .. } = t {
                    let an = MedidorSimple(m.escala).ancho(texto, *fuente);
                    assert!(an <= r.an, "«{texto}» cortado en {m:?}");
                }
            }
        }
    }
}

#[test]
fn con_un_cuadro_abierto_el_buscador_sigue_diciendo_lo_mismo() {
    let m = Medidas { an: 980, al: 700, escala: 1.0 };
    let mut app = preguntando(m, "Asado", Comando::Renombrar);
    assert!(escrito(&ver(&app)).contains("Buscar en Spotify"));
    app.accionar(Accion::Cuadro(BotonCuadro::Cancelar), RELOJ);
    app.escribio(Cual::Buscador, "violeta parra", RELOJ);
    assert!(!escrito(&ver(&app)).contains("violeta parra"), "lo muestra el campo");
    app.menu(Some(Accion::FilaBiblioteca(1)));
    app.comando(Comando::Eliminar, RELOJ);
    assert!(escrito(&ver(&app)).contains("violeta parra"));
}

#[test]
fn sin_nombre_el_boton_se_ve_apagado() {
    let m = Medidas { an: 980, al: 700, escala: 1.0 };
    let mut app = preguntando(m, "Asado", Comando::Renombrar);
    let color = |app: &App| {
        let e = ver(app);
        let guardar = |t: &Trazada| match t {
            Trazada::Texto { texto, color, .. } if &**texto == "Guardar" => Some(*color),
            _ => None,
        };
        e.trazadas.iter().find_map(guardar).unwrap()
    };
    assert_eq!(color(&app), tema::CLARO.tinta);
    app.por_dibujar();
    app.escribio(Cual::Nombre, "Asado ", RELOJ);
    assert_eq!(app.por_dibujar().0, 0, "cada letra no redibuja la ventana");
    app.escribio(Cual::Nombre, " ", RELOJ);
    assert!(app.por_dibujar().0 != 0 && color(&app) != tema::CLARO.tinta);
}

#[test]
fn el_nombre_de_lo_abierto_tiene_menu_y_sus_botones_siguen_ahi() {
    for m in tamanos() {
        let mut app = preguntando(m, "Asado", Comando::Renombrar);
        app.accionar(Accion::Cuadro(BotonCuadro::Cancelar), RELOJ);
        app.accionar(Accion::FilaBiblioteca(1), RELOJ);
        let e = ver(&app);
        let r = e.zonas.iter().find(|z| z.accion == Accion::Cabecera).unwrap().r;
        assert_eq!(e.en(r.x + r.an / 2, r.y + 2), Some(Accion::Cabecera));
        for a in [Accion::ReproducirTodo, Accion::TodoAleatorio, Accion::PanelEnSpotify] {
            let boton = e.zonas.iter().find(|z| z.accion == a).unwrap().r;
            assert_eq!(e.en(boton.x + boton.an / 2, boton.y + boton.al / 2), Some(a));
        }
    }
}

/// Una playlist propia mirada hasta el final, con canciones para agregar.
fn con_sugeridas(m: Medidas, hay: bool) -> App {
    use crate::nucleo::sugeridas::pruebas::{del_buscador, lista};
    let mut app = preparada(m);
    app.ajustes.usuario = "violeta".into();
    app.columna = Columna::Panel;
    let propia = Ficha {
        uri: Uri::leer("spotify:playlist:3cEYpjA9oz9GiPac4AsH4n").unwrap(),
        nombre: "Una playlist".into(),
        detalle: "Violeta".into(),
        imagenes: Imagenes::default(),
        total: 29,
        dueno: "violeta".into(),
        compartida: false,
    };
    let efectos = app.efectos();
    let Some(asunto) = efectos.into_iter().find_map(|e| match e {
        Efecto::Api(a @ Asunto::Estante { .. }, _) => Some(a),
        _ => None,
    }) else {
        panic!("no pidió las playlists")
    };
    app.respuesta(asunto, Ok(Datos::Fichas(Pagina::de(vec![propia], 1))), RELOJ);
    app.accionar(Accion::FilaBiblioteca(1), RELOJ);
    for _ in 0..4 {
        for e in app.efectos() {
            let Efecto::Api(asunto, _) = e else { continue };
            let datos = match &asunto {
                Asunto::Pistas { .. } => Ok(Datos::Pistas(lista(1..30))),
                Asunto::Sugeridas { .. } if !hay => Err(FallaApi::SinInternet),
                Asunto::Sugeridas { artista, desde, .. } => {
                    let pistas = del_buscador(*artista, *desde);
                    Ok(Datos::Resultados(Box::new(Resultados { pistas, ..Default::default() })))
                }
                _ => continue,
            };
            app.respuesta(asunto, datos, RELOJ);
        }
        app.rueda(m.an - m.p(40), m.al / 2, -500.0, RELOJ);
        app.tic(Reloj { mono: RELOJ.mono + 500, ..RELOJ });
    }
    app
}

#[test]
fn las_canciones_para_agregar_caben_y_se_pueden_pulsar() {
    for m in tamanos() {
        let app = con_sugeridas(m, true);
        let e = ver(&app);
        revisar(&e);
        let titulo = app.panel.donde_sugiere().unwrap();
        assert!(escrito(&e).contains("Más canciones de los artistas de esta playlist"), "{m:?}");
        for i in titulo + 1..titulo + 6 {
            let z = e.zonas.iter().rfind(|z| z.accion == Accion::AgregarSugerida(i));
            let Some(r) = z.map(|z| z.r) else {
                // En las ventanas bajas no caben todas a la vez.
                assert!(app.panel.arriba(i, &m) < app.panel.desplazamiento, "falta un botón en {m:?}");
                continue;
            };
            assert!(r.an >= m.p(60), "«Agregar» cortado en {m:?}: {r:?}");
            assert_eq!(e.en(r.x + r.an / 2, r.abajo() - 2), Some(Accion::AgregarSugerida(i)));
        }
        let ancho = |t: &str, f| MedidorSimple(m.escala).ancho(t, f);
        for t in &e.trazadas {
            if let Trazada::Texto { r, texto, fuente, .. } = t
                && ["Agregar", "Ver otras"].contains(&&**texto)
            {
                assert!(ancho(texto, *fuente) <= r.an, "«{texto}» cortado en {m:?}");
            }
        }
    }
}

#[test]
fn si_no_hay_canciones_para_agregar_lo_dice() {
    for m in tamanos() {
        let e = ver(&con_sugeridas(m, false));
        revisar(&e);
        let textos = escrito(&e);
        assert!(
            textos.contains("Reintentar") && textos.contains(&FallaApi::SinInternet.mensaje()),
            "{textos}"
        );
    }
}
