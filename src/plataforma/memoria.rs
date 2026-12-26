//! Cuánta memoria ocupa cada proceso y cómo devolver la que ya no se usa.
//!
//! La cifra que cuenta es la columna Memoria del Administrador de tareas: el conjunto de trabajo
//! privado, o sea la RAM que nadie más podría estar usando.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Memory::{
    HeapOptimizeResources, HeapSetInformation, QUOTA_LIMITS_HARDWS_MAX_ENABLE,
    QUOTA_LIMITS_HARDWS_MIN_DISABLE, SetProcessWorkingSetSizeEx,
};
use windows_sys::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2, QueryWorkingSet,
};
use windows_sys::Win32::System::SystemServices::{
    HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_VM_READ,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Medida {
    /// Lo que muestra el Administrador de tareas.
    pub privada: u64,
    /// Contando también las bibliotecas de Windows que se comparten con otros programas.
    pub total: u64,
    /// Lo que el proceso tiene pedido, esté o no en la RAM.
    pub reservada: u64,
}

impl std::ops::AddAssign for Medida {
    fn add_assign(&mut self, otra: Self) {
        self.privada += otra.privada;
        self.total += otra.total;
        self.reservada += otra.reservada;
    }
}

fn medir(proceso: HANDLE) -> Option<Medida> {
    let mut c = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    let largo = c.cb;
    if unsafe { GetProcessMemoryInfo(proceso, &mut c as *mut _ as _, largo) } != 0
        && c.PrivateWorkingSetSize > 0
    {
        return Some(Medida {
            privada: c.PrivateWorkingSetSize as u64,
            total: c.WorkingSetSize as u64,
            reservada: c.PrivateUsage as u64,
        });
    }
    // Antes de Windows 10 22H2 ese dato no viene incluido y hay que contar las páginas una por una.
    let corto = std::mem::offset_of!(PROCESS_MEMORY_COUNTERS_EX2, PrivateWorkingSetSize) as u32;
    c.cb = corto;
    if unsafe { GetProcessMemoryInfo(proceso, &mut c as *mut _ as _, corto) } == 0 {
        return None;
    }
    let total = c.WorkingSetSize as u64;
    Some(Medida {
        privada: contar_privadas(proceso).unwrap_or(total),
        total,
        reservada: c.PrivateUsage as u64,
    })
}

const PAGINA: u64 = 4096;
/// Bit que marca una página que otros procesos podrían compartir.
const COMPARTIDA: usize = 1 << 8;

fn contar_privadas(proceso: HANDLE) -> Option<u64> {
    let mut entradas = vec![0_usize; 32 * 1024];
    for _ in 0..4 {
        let largo = (entradas.len() * size_of::<usize>()) as u32;
        let bien = unsafe { QueryWorkingSet(proceso, entradas.as_mut_ptr() as _, largo) };
        let cuantas = entradas[0];
        if bien != 0 {
            let paginas = entradas.get(1..=cuantas)?;
            let privadas = paginas.iter().filter(|p| **p & COMPARTIDA == 0).count() as u64;
            // Ningún proceso tiene cero: Windows no quiso responder.
            return Some(privadas * PAGINA).filter(|p| *p > 0);
        }
        // Dice cuántas hacían falta, pero entre una pregunta y otra pueden aparecer más.
        entradas.resize(cuantas.max(entradas.len()) + 4096, 0);
    }
    None
}

pub fn propia() -> Medida {
    medir(unsafe { GetCurrentProcess() }).unwrap_or_default()
}

/// Suma de los procesos indicados. Los que ya terminaron no cuentan.
pub fn de_procesos(ids: &[u32]) -> Medida {
    let mut suma = Medida::default();
    for &id in ids {
        con_proceso(id, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, |p| {
            if let Some(m) = medir(p) {
                suma += m;
            }
        });
    }
    suma
}

fn con_proceso(id: u32, permisos: u32, f: impl FnOnce(HANDLE)) {
    unsafe {
        let p = OpenProcess(permisos | PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if !p.is_null() {
            f(p);
            CloseHandle(p);
        }
    }
}

/// Saca de la RAM las páginas de este proceso que no se estén usando. Las que hagan falta vuelven
/// solas al tocarlas.
pub fn adelgazar() {
    let info =
        HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, Flags: 0 };
    unsafe {
        // Primero se devuelve de verdad lo que el montón guardaba por si acaso.
        HeapSetInformation(null_mut(), HeapOptimizeResources, &info as *const _ as _, size_of_val(&info));
        SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
    }
}

pub fn adelgazar_procesos(ids: &[u32]) {
    for &id in ids {
        con_proceso(id, PROCESS_SET_QUOTA, |p| unsafe {
            SetProcessWorkingSetSizeEx(p, usize::MAX, usize::MAX, 0);
        });
    }
}

/// Le pide a Windows que este proceso nunca pase de `maximo` bytes de RAM. Al llegar al tope,
/// Windows saca la página que lleva más tiempo sin usarse; el proceso no se entera.
pub fn limitar(id: u32, maximo: usize) -> bool {
    let mut listo = false;
    con_proceso(id, PROCESS_SET_QUOTA, |p| {
        let banderas = QUOTA_LIMITS_HARDWS_MIN_DISABLE | QUOTA_LIMITS_HARDWS_MAX_ENABLE;
        listo = unsafe { SetProcessWorkingSetSizeEx(p, 1024 * 1024, maximo, banderas) } != 0;
    });
    listo
}

/// Permite pedir límites mayores que el tamaño actual. Todas las cuentas tienen este privilegio,
/// pero viene apagado.
pub fn habilitar_limites() -> bool {
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GetLastError, LUID};
    use windows_sys::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_INC_WORKING_SET_NAME,
        SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::OpenProcessToken;
    unsafe {
        let mut ficha: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut ficha) == 0 {
            return false;
        }
        let mut id = LUID::default();
        let mut listo = LookupPrivilegeValueW(null(), SE_INC_WORKING_SET_NAME, &mut id) != 0;
        if listo {
            let cambio = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }],
            };
            AdjustTokenPrivileges(ficha, 0, &cambio, 0, null_mut(), null_mut());
            listo = GetLastError() == ERROR_SUCCESS;
        }
        CloseHandle(ficha);
        listo
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_mide_a_si_misma() {
        let antes = propia();
        assert!(antes.privada > 0 && antes.privada <= antes.total);
        let mb = 1024 * 1024;
        let bloque = std::hint::black_box(vec![1_u8; 24 * mb]);
        let con = propia();
        assert!(con.privada >= antes.privada + 20 * mb as u64, "{antes:?} {con:?}");
        assert_eq!(de_procesos(&[std::process::id()]).total / (8 * mb as u64), con.total / (8 * mb as u64));
        drop(bloque);
        adelgazar();
        assert!(propia().privada < con.privada - 20 * mb as u64);
    }
}
