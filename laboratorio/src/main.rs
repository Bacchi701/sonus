//! De paso: por qué salta la memoria en Windows al tocar algo, y qué forma de bajarla conviene.

#[path = "../../src/plataforma/memoria.rs"]
#[allow(dead_code)]
mod memoria;

mod comparar;
#[allow(dead_code)]
mod imitador;
mod nt;
mod sistema;

fn main() {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    memoria::habilitar_limites();
    match argumentos[0].as_str() {
        "motor" => imitador::por_consola(&argumentos[1]),
        "quieto" => sistema::quieto(),
        "comparar" => comparar::comparar(&argumentos[1], &argumentos[2]),
        "sistema" => sistema::sistema(),
        "apretado" => sistema::apretado(),
        otra => panic!("no conozco {otra}"),
    }
}
