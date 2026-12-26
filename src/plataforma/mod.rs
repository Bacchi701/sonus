//! Todo lo que toca Windows. Las decisiones están en `nucleo`; aquí solo se ejecutan.

pub mod anfitrion;
pub mod archivos;
pub mod bandeja;
pub mod blindaje;
pub mod buzon;
pub mod cripto;
pub mod dibujo;
pub mod http;
pub mod instalador;
pub mod memoria;
pub mod motor;
pub mod proceso;
pub mod red;
pub mod sesion;
pub mod sistema;
pub mod ventana;

/// Lo que hace el ejecutable según cómo lo abrieron.
pub fn principal() {
    blindaje::activar();
    std::panic::set_hook(Box::new(|p| {
        let lugar = p.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        archivos::anotar(&format!("error interno en {lugar}: {}", p.payload_as_str().unwrap_or_default()));
    }));
    match std::env::args().nth(1).as_deref() {
        Some(instalador::ARGUMENTO) => instalador::correr(),
        otro => anfitrion::correr(otro == Some("--bandeja")),
    }
}
