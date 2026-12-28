//! Cuando el cortafuegos del equipo no deja entrar al celular.
//!
//! La primera vez, la app de Spotify del celular busca al motor en la red de la casa y lo llama para entregarle la
//! cuenta. El motor atiende en un puerto distinto cada vez que parte, y no hay cómo fijarlo. En Windows el sistema
//! pregunta si lo deja pasar; aquí los cortafuegos lo bloquean callados, y CachyOS y openSUSE los traen encendidos.
//! Abrirles paso es cosa del administrador, así que la app arma la orden y la persona la pega en una terminal, donde
//! ve lo que hace.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use super::dbus::{Bus, Mensaje, Tipo, Valor};

const FIREWALLD: &str = "org.fedoraproject.FirewallD1";
/// Zonas de firewalld que ya dejan entrar por los puertos altos.
const ABIERTAS: [&str; 2] = ["FedoraWorkstation", "trusted"];
const PLAZO: Duration = Duration::from_secs(3);

/// Lo que hay que escribir en una terminal para que el celular pueda entrar, si algo se lo impide.
pub fn orden(procesos: &[u32]) -> Option<String> {
    orden_para(puerto(procesos)?, Path::new("/"), Bus::del_sistema)
}

/// En los dos casos el paso se cierra solo en una hora, o antes si el equipo se apaga: después de emparejar ya no hace
/// falta.
fn orden_para(puerto: u16, raiz: &Path, sistema: impl FnOnce() -> Option<Bus>) -> Option<String> {
    if ufw_bloquea(raiz) {
        // Lo que se abre con «ufw allow» queda guardado, y nadie lo cerraría si el equipo se apaga antes de la hora. Esta
        // regla va en el mismo lugar que las de ufw, pero solo en la memoria. Pegarla otra vez la alarga: cada cierre
        // quita una sola copia. Primero se deja anotado el cierre: si eso no se pudiera, tampoco se abre.
        let regla = format!("ufw-user-input -p tcp --dport {puerto} -j ACCEPT");
        return Some(format!(
            "sudo sh -c 'systemd-run --on-active=1h iptables -D {regla} && iptables -I {regla}'"
        ));
    }
    let zona = zona_de_firewalld(sistema()?)?;
    // A diferencia de ufw, tampoco deja pasar la pregunta que hace el celular para encontrar al motor.
    (!ABIERTAS.contains(&zona.as_str()))
        .then(|| format!("sudo firewall-cmd --timeout=1h --add-port=5353/udp --add-port={puerto}/tcp"))
}

/// El puerto por el que el motor recibe al celular: el que atiende a toda la red y no solo a este equipo.
fn puerto(procesos: &[u32]) -> Option<u16> {
    let abiertos = procesos.iter().filter_map(|id| fs::read_dir(format!("/proc/{id}/fd")).ok());
    let enchufes: Vec<u64> = abiertos
        .flatten()
        .flatten()
        .filter_map(|e| {
            let destino = fs::read_link(e.path()).ok()?;
            destino.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
        })
        .collect();
    let leer = |tabla| fs::read_to_string(tabla).unwrap_or_default();
    ["/proc/net/tcp", "/proc/net/tcp6"].into_iter().find_map(|t| en_tabla(&leer(t), &enchufes))
}

/// Busca en la tabla de conexiones del sistema el que está a la espera en todas las direcciones del equipo.
fn en_tabla(tabla: &str, enchufes: &[u64]) -> Option<u16> {
    const A_LA_ESPERA: &str = "0A";
    tabla.lines().find_map(|linea| {
        let datos: Vec<_> = linea.split_whitespace().collect();
        let (direccion, puerto) = datos.get(1)?.split_once(':')?;
        let suyo = enchufes.contains(&datos.get(9)?.parse().ok()?);
        let para_todos = datos[3] == A_LA_ESPERA && direccion.bytes().all(|b| b == b'0');
        if suyo && para_todos { u16::from_str_radix(puerto, 16).ok() } else { None }
    })
}

/// Sus reglas solo las puede leer el administrador, pero no si está encendido ni qué hace con lo que llega.
fn ufw_bloquea(raiz: &Path) -> bool {
    let vale = |ruta: &str, nombre: &str, esperado: &str| {
        let texto = fs::read_to_string(raiz.join(ruta)).unwrap_or_default();
        let ultimo = texto.lines().rev().find_map(|l| l.strip_prefix(nombre)?.strip_prefix('='));
        ultimo.is_some_and(|v| v.trim().trim_matches(['"', '\'']).eq_ignore_ascii_case(esperado))
    };
    vale("etc/ufw/ufw.conf", "ENABLED", "yes") && !vale("etc/default/ufw", "DEFAULT_INPUT_POLICY", "accept")
}

/// La zona que aplica a las redes que no tienen una propia, o nada si firewalld no está encendido. Preguntarle por
/// los puertos abiertos sería más directo, pero en algunas distribuciones eso le pide la clave a la persona.
fn zona_de_firewalld(mut bus: Bus) -> Option<String> {
    let ruta = "/org/fedoraproject/FirewallD1";
    let pregunta = Mensaje::llamada(FIREWALLD, ruta, FIREWALLD, "getDefaultZone", vec![]);
    let serie = bus.mandar(pregunta.sin_arrancar());
    let limite = Instant::now() + PLAZO;
    loop {
        bus.enviar().ok()?;
        if let Some(m) = bus.recibir().ok()?.into_iter().find(|m| m.contesta == serie) {
            return match m.cuerpo.into_iter().next() {
                Some(Valor::Texto(zona)) if m.tipo == Tipo::Respuesta => Some(zona),
                _ => None,
            };
        }
        let queda = limite.checked_duration_since(Instant::now())?;
        unsafe { libc::poll(&mut bus.oido(), 1, queda.as_millis() as i32 + 1) };
    }
}

#[cfg(test)]
mod pruebas {
    use std::net::{Ipv4Addr, TcpListener};
    use std::path::PathBuf;
    use std::thread;

    use super::*;
    use crate::plataforma::dbus::pruebas::Servidor;

    /// Una raíz con lo que ufw deja a la vista de cualquiera.
    fn con_ufw(nombre: &str, conf: Option<&str>, defecto: Option<&str>) -> PathBuf {
        let raiz = std::env::temp_dir().join(format!("sonus-ufw-{nombre}-{}", std::process::id()));
        for (ruta, texto) in [("etc/ufw/ufw.conf", conf), ("etc/default/ufw", defecto)] {
            let ruta = raiz.join(ruta);
            fs::create_dir_all(ruta.parent().unwrap()).unwrap();
            if let Some(texto) = texto {
                fs::write(ruta, texto).unwrap();
            }
        }
        raiz
    }

    #[test]
    fn encuentra_el_puerto_que_atiende_a_toda_la_red() {
        // El motor tiene los dos: por uno recibe al celular y por el otro habla con la app.
        let [red, propio] =
            [Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST].map(|d| TcpListener::bind((d, 0)).unwrap());
        let yo = std::process::id();
        assert_eq!(puerto(&[yo]), Some(red.local_addr().unwrap().port()));
        assert_eq!(puerto(&[]), None, "de otros programas no se habla");
        drop(red);
        assert_eq!(puerto(&[yo]), None);
        drop(propio);
    }

    #[test]
    fn distingue_en_la_tabla_del_sistema_a_quien_espera() {
        let tabla = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000:14E9 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 11 1 0 100 0 0 10 0
   1: 0100007F:B51B 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 12 1 0 100 0 0 10 0
   2: 00000000:0016 0B01A8C0:D431 01 00000000:00000000 02:000A7A5A 00000000  1000        0 13 1 0 100 0 0 10 0
   3: 00000000:A6A9 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 14 1 0 100 0 0 10 0\n";
        assert_eq!(en_tabla(tabla, &[12, 13, 14]), Some(42_665));
        assert_eq!(en_tabla(tabla, &[12, 13]), None, "ni el que habla con la app ni una conexión ya hecha");
        let de_seis = "   0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 0:0 0:0 0 1000 0 21 1
   1: 00000000000000000000000000000000:A6AA 00000000000000000000000000000000:0000 0A 0:0 0:0 0 1000 0 22 1\n";
        assert_eq!(en_tabla(de_seis, &[21, 22]), Some(42_666));
        assert_eq!(en_tabla("cualquier cosa\n\n1: 2 3\n", &[1]), None);
    }

    #[test]
    fn sabe_si_ufw_cierra_el_paso() {
        let (si, cierra) =
            (Some("# al partir\nENABLED=yes\n"), Some("IPV6=yes\nDEFAULT_INPUT_POLICY=\"DROP\"\n"));
        for (i, (conf, defecto, bloquea)) in [
            (si, cierra, true),
            (si, Some("DEFAULT_INPUT_POLICY=\"REJECT\"\n"), true),
            (si, None, true),
            (si, Some("DEFAULT_INPUT_POLICY=\"ACCEPT\"\n"), false),
            (Some("# ENABLED=yes\nENABLED=no\n"), cierra, false),
            (None, None, false),
        ]
        .into_iter()
        .enumerate()
        {
            let raiz = con_ufw(&i.to_string(), conf, defecto);
            assert_eq!(ufw_bloquea(&raiz), bloquea, "{conf:?} {defecto:?}");
            fs::remove_dir_all(raiz).unwrap();
        }
    }

    #[test]
    fn a_firewalld_le_pregunta_solo_lo_que_contesta_sin_pedir_la_clave() {
        let s = Servidor::nuevo();
        assert_eq!(zona_de_firewalld(s.conectar().bus), None, "no está encendido");
        let mut f = s.conectar();
        f.tomar_nombre(FIREWALLD);
        let hilo = thread::spawn(move || {
            let m = f.oir(|m| m.espera_respuesta());
            f.mandar(m.respuesta(Ok(vec!["public".into()])));
            (m.interfaz, m.miembro, m.ruta)
        });
        assert_eq!(zona_de_firewalld(s.conectar().bus).as_deref(), Some("public"));
        let pedido = (FIREWALLD.into(), "getDefaultZone".into(), "/org/fedoraproject/FirewallD1".into());
        assert_eq!(hilo.join().unwrap(), pedido);
    }

    #[test]
    fn arma_la_orden_segun_el_cortafuegos() {
        let raiz = con_ufw("orden", Some("ENABLED=yes\n"), None);
        assert_eq!(
            orden_para(42_665, &raiz, || None).as_deref(),
            Some(concat!(
                "sudo sh -c 'systemd-run --on-active=1h iptables -D ufw-user-input -p tcp --dport 42665 -j ACCEPT",
                " && iptables -I ufw-user-input -p tcp --dport 42665 -j ACCEPT'"
            ))
        );
        fs::remove_dir_all(&raiz).unwrap();
        assert_eq!(orden_para(42_665, &raiz, || None), None, "sin cortafuegos no hay nada que hacer");

        let s = Servidor::nuevo();
        for (zona, orden) in [
            ("public", Some("sudo firewall-cmd --timeout=1h --add-port=5353/udp --add-port=42665/tcp")),
            // Deja entrar por los puertos altos.
            ("FedoraWorkstation", None),
            ("trusted", None),
        ] {
            let mut f = s.conectar();
            f.tomar_nombre(FIREWALLD);
            let hilo = thread::spawn(move || {
                let m = f.oir(|m| m.espera_respuesta());
                f.mandar(m.respuesta(Ok(vec![zona.into()])));
                let serie = f.bus.pedir("ReleaseName", vec![FIREWALLD.into()]);
                f.respuesta(serie);
            });
            assert_eq!(orden_para(42_665, &raiz, || Some(s.conectar().bus)).as_deref(), orden, "{zona}");
            hilo.join().unwrap();
        }
    }
}
