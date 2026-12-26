#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    sonus::plataforma::principal();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Sonus solo funciona en Windows.");
}
