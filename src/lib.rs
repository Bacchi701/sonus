pub mod nucleo;
#[cfg(any(windows, target_os = "linux"))]
pub mod plataforma;
