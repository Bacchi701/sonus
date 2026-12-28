//! Protecciones que Linux ofrece y que cada programa tiene que pedir.

/// Se llama antes que nada.
pub fn activar() {
    // Si la app se cae, el sistema no guarda en el disco una copia de su memoria, donde estaría el permiso de
    // Spotify. Vale también para el motor, que hereda el límite.
    let nada = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    unsafe { libc::setrlimit(libc::RLIMIT_CORE, &nada) };
}
