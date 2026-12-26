#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    chincol::plataforma::principal();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Chincol solo funciona en Windows.");
}
