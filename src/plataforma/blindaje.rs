//! Protecciones que Windows ofrece y que cada programa tiene que pedir.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
use windows_sys::Win32::System::Memory::{HeapEnableTerminationOnCorruption, HeapSetInformation};
use windows_sys::Win32::System::Threading::{
    PROCESS_MITIGATION_POLICY, ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy,
    ProcessSignaturePolicy, SetProcessMitigationPolicy,
};

/// Se llama antes que nada. Si una versión de Windows no conoce alguna, simplemente no la aplica.
pub fn activar() {
    let politica = |cual: PROCESS_MITIGATION_POLICY, valor: u32| unsafe {
        SetProcessMitigationPolicy(cual, &valor as *const u32 as *const c_void, size_of::<u32>());
    };
    unsafe {
        HeapSetInformation(null_mut(), HeapEnableTerminationOnCorruption, std::ptr::null(), 0);
        // Las bibliotecas salen solo de System32, nunca de la carpeta donde se descargó la app.
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    // Nada desde la red ni de carpetas con permisos bajos, y System32 primero.
    politica(ProcessImageLoadPolicy, 0b111);
    // Sin complementos antiguos que se cuelan en todos los programas.
    politica(ProcessExtensionPointDisablePolicy, 1);
    // Solo bibliotecas firmadas por Microsoft. De paso evita que otros programas metan las suyas,
    // que además ocuparían memoria.
    politica(ProcessSignaturePolicy, 1);
}
