//! Todo lo que toca el sistema operativo. Las decisiones están en `nucleo`; aquí solo se ejecutan.
//!
//! Los módulos con dos archivos ofrecen lo mismo en cada sistema: el de Windows está en esta carpeta y el de
//! Linux en `linux`. Los demás son comunes.

mod archivos;
mod buzon;
mod http;
mod instalador;
mod motor;
mod red;
mod sesion;

#[cfg_attr(target_os = "linux", path = "linux/anfitrion.rs")]
mod anfitrion;
#[cfg_attr(target_os = "linux", path = "linux/bandeja.rs")]
mod bandeja;
#[cfg_attr(target_os = "linux", path = "linux/blindaje.rs")]
mod blindaje;
#[cfg_attr(target_os = "linux", path = "linux/cripto.rs")]
mod cripto;
#[cfg_attr(target_os = "linux", path = "linux/dibujo.rs")]
mod dibujo;
#[cfg_attr(target_os = "linux", path = "linux/instalacion.rs")]
mod instalacion;
#[cfg_attr(target_os = "linux", path = "linux/memoria.rs")]
mod memoria;
#[cfg_attr(target_os = "linux", path = "linux/paquete.rs")]
mod paquete;
#[cfg_attr(target_os = "linux", path = "linux/proceso.rs")]
mod proceso;
#[cfg_attr(target_os = "linux", path = "linux/sistema.rs")]
mod sistema;
#[cfg_attr(target_os = "linux", path = "linux/ventana.rs")]
mod ventana;

// Solo de Linux: en Windows lo resuelve el sistema.
#[cfg(target_os = "linux")]
#[path = "linux/campo.rs"]
mod campo;
#[cfg(target_os = "linux")]
#[path = "linux/cortafuegos.rs"]
mod cortafuegos;
#[cfg(target_os = "linux")]
#[path = "linux/cursores.rs"]
mod cursores;
#[cfg(target_os = "linux")]
#[path = "linux/dbus.rs"]
mod dbus;
#[cfg(target_os = "linux")]
#[path = "linux/enlace.rs"]
mod enlace;
#[cfg(target_os = "linux")]
#[path = "linux/escritorio.rs"]
mod escritorio;
#[cfg(target_os = "linux")]
#[path = "linux/fuentes.rs"]
mod fuentes;
#[cfg(target_os = "linux")]
#[path = "linux/letras.rs"]
mod letras;
#[cfg(target_os = "linux")]
#[path = "linux/llavero.rs"]
mod llavero;
#[cfg(target_os = "linux")]
#[path = "linux/marco.rs"]
mod marco;
#[cfg(target_os = "linux")]
#[path = "linux/menu.rs"]
mod menu;
#[cfg(target_os = "linux")]
#[path = "linux/mpris.rs"]
mod mpris;
#[cfg(target_os = "linux")]
#[path = "linux/pantalla.rs"]
mod pantalla;
#[cfg(target_os = "linux")]
#[path = "linux/pregunta.rs"]
mod pregunta;
#[cfg(target_os = "linux")]
#[path = "linux/superficie.rs"]
mod superficie;
#[cfg(target_os = "linux")]
#[path = "linux/teclado.rs"]
mod teclado;
#[cfg(target_os = "linux")]
#[path = "linux/unica.rs"]
mod unica;
#[cfg(target_os = "linux")]
#[path = "linux/wayland.rs"]
mod wayland;
#[cfg(target_os = "linux")]
#[path = "linux/x11.rs"]
mod x11;

use crate::nucleo::instalacion::{DESINSTALAR, novedad};

/// Lo que hace el ejecutable según cómo lo abrieron.
pub fn principal() {
    blindaje::activar();
    std::panic::set_hook(Box::new(|p| {
        let lugar = p.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        archivos::anotar(&format!("error interno en {lugar}: {}", p.payload_as_str().unwrap_or_default()));
    }));
    let argumentos: Vec<String> = std::env::args().skip(1).take(2).collect();
    let argumento = |i: usize| argumentos.get(i).map(String::as_str);
    match argumento(0) {
        Some(instalador::ARGUMENTO) => instalador::correr(),
        Some(DESINSTALAR) => instalacion::desinstalar(argumento(1)),
        #[cfg(target_os = "linux")]
        Some(instalacion::SALIR) => _ = unica::llamar(&unica::Recado::Salir),
        otro => {
            let en_bandeja = otro == Some("--bandeja");
            if !instalacion::ceder(en_bandeja) {
                anfitrion::correr(en_bandeja, otro.and_then(novedad));
            }
        }
    }
}
