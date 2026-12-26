//! Todo lo que toca Windows. Las decisiones están en `nucleo`; aquí solo se ejecutan.

mod anfitrion;
mod archivos;
mod bandeja;
mod blindaje;
mod buzon;
mod cripto;
mod dibujo;
mod http;
mod instalacion;
mod instalador;
mod memoria;
mod motor;
mod proceso;
mod red;
mod sesion;
mod sistema;
mod ventana;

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
        Some(instalacion::DESINSTALAR) => instalacion::desinstalar(argumento(1)),
        otro => {
            let en_bandeja = otro == Some("--bandeja");
            if !instalacion::ceder(en_bandeja) {
                anfitrion::correr(en_bandeja, otro.and_then(instalacion::novedad));
            }
        }
    }
}
