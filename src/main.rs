#![windows_subsystem = "windows"]

#[cfg(any(windows, target_os = "linux"))]
fn main() {
    sonus::plataforma::principal();
}

#[cfg(not(any(windows, target_os = "linux")))]
fn main() {
    eprintln!("Sonus funciona en Windows y en Linux.");
}
