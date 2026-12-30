//! Lo que Windows solo cuenta por `NtQuerySystemInformation`.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQuerySystemInformation(clase: i32, donde: *mut c_void, largo: u32, dio: *mut u32) -> i32;
}

pub fn privilegio(nombre: &str) {
    let nombre: Vec<u16> = nombre.encode_utf16().chain([0]).collect();
    unsafe {
        let mut ficha: HANDLE = null_mut();
        assert_ne!(OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut ficha), 0);
        let mut id = LUID::default();
        LookupPrivilegeValueW(null(), nombre.as_ptr(), &mut id);
        let cambio = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }],
        };
        AdjustTokenPrivileges(ficha, 0, &cambio, 0, null_mut(), null_mut());
        CloseHandle(ficha);
    }
}

/// SYSTEM_MEMORY_LIST_INFORMATION, en páginas.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Listas {
    pub en_cero: usize,
    pub libres: usize,
    pub modificadas: usize,
    pub modificadas_sin_escribir: usize,
    malas: usize,
    pub en_espera: [usize; 8],
    pub reusadas: [usize; 8],
    pub modificadas_de_programas: usize,
}

pub fn listas() -> Listas {
    let mut l = Listas::default();
    let r = unsafe { NtQuerySystemInformation(80, &mut l as *mut _ as _, size_of::<Listas>() as u32, null_mut()) };
    assert_eq!(r, 0, "{r:x}");
    l
}

/// Páginas que se han traído de los discos y las que se han escrito al archivo de paginación, desde que partió el equipo.
pub fn disco() -> (u32, u32) {
    let mut b = [0_u32; 256];
    let mut dio = 0;
    let r = unsafe { NtQuerySystemInformation(2, b.as_mut_ptr() as _, size_of_val(&b) as u32, &mut dio) };
    assert_eq!(r, 0, "{r:x}");
    (b[0x50 / 4], b[0x60 / 4])
}

#[derive(Clone, Debug, Default)]
pub struct Proceso {
    pub id: u32,
    pub nombre: String,
    pub privada: u64,
    pub total: u64,
    /// Veces que tuvo que ir a buscar algo al disco.
    pub duras: u32,
    pub fallas: u32,
    /// Procesador, en milisegundos.
    pub uso: f64,
}

pub fn procesos() -> Vec<Proceso> {
    let mut b = vec![0_u64; 256 * 1024];
    let mut dio = 0;
    let r = unsafe { NtQuerySystemInformation(5, b.as_mut_ptr() as _, (b.len() * 8) as u32, &mut dio) };
    assert_eq!(r, 0, "{r:x}");
    let base = b.as_ptr() as usize;
    let (mut hallados, mut desde) = (Vec::new(), base);
    let leer = |donde: usize| unsafe { (donde as *const u64).read_unaligned() };
    let corto = |donde: usize| unsafe { (donde as *const u32).read_unaligned() };
    loop {
        // SYSTEM_PROCESS_INFORMATION
        let largo = corto(desde + 0x38) as usize & 0xFFFF;
        let letras = leer(desde + 0x40) as *const u16;
        let nombre = if letras.is_null() {
            String::new()
        } else {
            String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(letras, largo / 2) })
        };
        hallados.push(Proceso {
            id: leer(desde + 0x50) as u32,
            nombre,
            privada: leer(desde + 0x08),
            total: leer(desde + 0x90),
            duras: corto(desde + 0x10),
            fallas: corto(desde + 0x80),
            uso: (leer(desde + 0x28) + leer(desde + 0x30)) as f64 / 1e4,
        });
        match corto(desde) as usize {
            0 => return hallados,
            sigue => desde += sigue,
        }
    }
}
