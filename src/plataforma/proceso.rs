//! Lanzar otros programas sin ventana, dentro de un grupo que Windows cierra junto con la app.

use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
    PROCESS_SYNCHRONIZE, STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

use super::sistema::{ancho, ancho_ruta};
use crate::nucleo::codificar::linea_de_ordenes;

/// Grupo de procesos. Si la app termina de cualquier forma, Windows cierra todo lo que haya dentro.
pub struct Trabajo {
    mango: OwnedHandle,
}

impl Trabajo {
    pub fn nuevo() -> io::Result<Self> {
        unsafe {
            let h = CreateJobObjectW(null(), null());
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            let trabajo = Self { mango: OwnedHandle::from_raw_handle(h) };
            let mut limites = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limites.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let bien = SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &limites as *const _ as _,
                size_of_val(&limites) as u32,
            );
            if bien == 0 { Err(io::Error::last_os_error()) } else { Ok(trabajo) }
        }
    }

    /// Cierra todo el grupo. Windows tarda un momento en desarmar cada proceso y mientras tanto sus
    /// archivos siguen tomados: lo que devuelve sirve para esperarlos.
    pub fn terminar(&self) -> Salientes {
        let abrir = |id| unsafe {
            let p = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
            (!p.is_null()).then(|| OwnedHandle::from_raw_handle(p))
        };
        let salientes = Salientes(self.procesos().into_iter().filter_map(abrir).collect());
        unsafe { TerminateJobObject(self.mango.as_raw_handle(), 0) };
        salientes
    }

    /// Procesos que siguen vivos dentro del grupo.
    pub fn procesos(&self) -> Vec<u32> {
        // Dos números de 32 bits y después la lista.
        let mut buf = [0_usize; 33];
        let bien = unsafe {
            QueryInformationJobObject(
                self.mango.as_raw_handle(),
                JobObjectBasicProcessIdList,
                buf.as_mut_ptr() as _,
                size_of_val(&buf) as u32,
                null_mut(),
            )
        };
        if bien == 0 {
            return Vec::new();
        }
        let cuantos = (buf[0] >> 32).min(buf.len() - 1);
        buf[1..=cuantos].iter().map(|id| *id as u32).collect()
    }
}

/// Procesos a los que ya se les ordenó terminar.
#[derive(Default)]
pub struct Salientes(Vec<OwnedHandle>);

impl Salientes {
    /// Espera a que desaparezcan y suelten sus archivos. Falso si alguno no alcanzó.
    pub fn esperar(&mut self, plazo: Duration) -> bool {
        let limite = Instant::now() + plazo;
        self.0.retain(|p| {
            let resto = limite.saturating_duration_since(Instant::now()).as_millis() as u32;
            unsafe { WaitForSingleObject(p.as_raw_handle(), resto) != WAIT_OBJECT_0 }
        });
        self.0.is_empty()
    }
}

/// Programa de consola sin consola a la vista.
pub const SIN_CONSOLA: u32 = windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub struct Orden<'a> {
    pub exe: &'a Path,
    pub argumentos: &'a [&'a str],
    pub carpeta: &'a Path,
    pub trabajo: &'a Trabajo,
    /// Se le va a escribir por la entrada estándar.
    pub con_entrada: bool,
    /// Se va a leer lo que imprima. Si no, va a `registro`, y si tampoco hay, se pierde.
    pub con_salida: bool,
    pub registro: Option<File>,
    pub banderas: u32,
}

pub struct Proceso {
    mango: OwnedHandle,
    pub id: u32,
    pub entrada: Option<File>,
    pub salida: Option<File>,
}

impl Proceso {
    /// Código con el que terminó, o `None` si no terminó en ese plazo.
    pub fn esperar(&self, ms: u32) -> Option<u32> {
        unsafe {
            if WaitForSingleObject(self.mango.as_raw_handle(), ms) != WAIT_OBJECT_0 {
                return None;
            }
            let mut codigo = 0;
            GetExitCodeProcess(self.mango.as_raw_handle(), &mut codigo);
            Some(codigo)
        }
    }
}

/// Crea un tubo y devuelve (extremo de lectura, extremo de escritura).
fn tubo() -> io::Result<(File, File)> {
    let (mut lee, mut escribe) = (null_mut(), null_mut());
    let atributos = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 0,
    };
    unsafe {
        if CreatePipe(&mut lee, &mut escribe, &atributos, 0) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((File::from_raw_handle(lee), File::from_raw_handle(escribe)))
    }
}

struct Atributos {
    // `usize` para que quede alineado.
    memoria: Vec<usize>,
}

impl Atributos {
    fn nuevos(cuantos: u32) -> io::Result<Self> {
        let mut largo = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), cuantos, 0, &mut largo);
            let mut a = Self { memoria: vec![0; largo.div_ceil(size_of::<usize>())] };
            if InitializeProcThreadAttributeList(a.lista(), cuantos, 0, &mut largo) == 0 {
                let error = io::Error::last_os_error();
                // Sin iniciar no hay nada que deshacer.
                a.memoria.clear();
                return Err(error);
            }
            Ok(a)
        }
    }

    fn lista(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.memoria.as_mut_ptr() as _
    }

    /// `valores` tiene que seguir vivo hasta crear el proceso.
    fn poner(&mut self, atributo: u32, valores: &[HANDLE]) -> io::Result<()> {
        let bien = unsafe {
            UpdateProcThreadAttribute(
                self.lista(),
                0,
                atributo as usize,
                valores.as_ptr() as _,
                size_of_val(valores),
                null_mut(),
                null(),
            )
        };
        if bien == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
}

impl Drop for Atributos {
    fn drop(&mut self) {
        if !self.memoria.is_empty() {
            unsafe { DeleteProcThreadAttributeList(self.lista()) };
        }
    }
}

pub fn lanzar(orden: Orden) -> io::Result<Proceso> {
    let nada = || File::options().read(true).write(true).open("NUL");
    let (entrada_hijo, entrada) = if orden.con_entrada {
        let (lee, escribe) = tubo()?;
        (lee, Some(escribe))
    } else {
        (nada()?, None)
    };
    let (salida_hijo, salida) = if orden.con_salida {
        let (lee, escribe) = tubo()?;
        (escribe, Some(lee))
    } else {
        (orden.registro.map_or_else(nada, Ok)?, None)
    };

    // El hijo hereda solo estos dos, nada más de lo que tenga abierto la app.
    let heredados = [entrada_hijo.as_raw_handle(), salida_hijo.as_raw_handle()];
    for h in heredados {
        if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let trabajos = [orden.trabajo.mango.as_raw_handle()];
    let mut atributos = Atributos::nuevos(2)?;
    atributos.poner(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &heredados)?;
    atributos.poner(PROC_THREAD_ATTRIBUTE_JOB_LIST, &trabajos)?;

    let mut inicio = STARTUPINFOEXW::default();
    inicio.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    inicio.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    inicio.StartupInfo.hStdInput = heredados[0];
    inicio.StartupInfo.hStdOutput = heredados[1];
    inicio.StartupInfo.hStdError = heredados[1];
    inicio.lpAttributeList = atributos.lista();

    let exe = ancho_ruta(orden.exe);
    let nombre = orden.exe.to_string_lossy();
    let mut linea =
        ancho(&linea_de_ordenes(std::iter::once(&*nombre).chain(orden.argumentos.iter().copied())));
    let carpeta = ancho_ruta(orden.carpeta);
    let mut info = PROCESS_INFORMATION::default();
    unsafe {
        let bien = CreateProcessW(
            exe.as_ptr(),
            linea.as_mut_ptr(),
            null(),
            null(),
            1,
            orden.banderas | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            null(),
            carpeta.as_ptr(),
            &inicio.StartupInfo,
            &mut info,
        );
        if bien == 0 {
            return Err(io::Error::last_os_error());
        }
        drop(OwnedHandle::from_raw_handle(info.hThread));
        Ok(Proceso {
            mango: OwnedHandle::from_raw_handle(info.hProcess),
            id: info.dwProcessId,
            entrada,
            salida,
        })
    }
}

#[cfg(test)]
mod pruebas {
    use std::io::{Read, Write};

    use windows_sys::Win32::System::Threading::DETACHED_PROCESS;

    use super::*;
    use crate::plataforma::sistema::carpeta_de_windows;

    #[test]
    fn lanza_habla_y_termina() {
        let trabajo = Trabajo::nuevo().unwrap();
        let sort = carpeta_de_windows().join("sort.exe");
        let cmd = carpeta_de_windows().join("cmd.exe");
        // `sort` lee la entrada hasta el final y la devuelve ordenada.
        let orden = |exe, argumentos, con_entrada, con_salida| Orden {
            exe,
            argumentos,
            carpeta: Path::new("."),
            trabajo: &trabajo,
            con_entrada,
            con_salida,
            registro: None,
            banderas: DETACHED_PROCESS,
        };
        if sort.exists() {
            let mut p = lanzar(orden(&sort, &[], true, true)).unwrap();
            p.entrada.take().unwrap().write_all(b"pera\r\nmanzana\r\n").unwrap();
            let mut texto = String::new();
            p.salida.take().unwrap().read_to_string(&mut texto).unwrap();
            assert_eq!(texto, "manzana\r\npera\r\n");
            assert_eq!(p.esperar(5000), Some(0));
        }
        let p = lanzar(orden(&cmd, &["/c", "exit", "7"], false, false)).unwrap();
        assert_eq!(p.esperar(10_000), Some(7));

        // Uno que espera para siempre muere con el grupo.
        let mut p = lanzar(orden(&cmd, &["/k"], true, false)).unwrap();
        let entrada = p.entrada.take();
        assert_eq!(p.esperar(100), None);
        assert_eq!(trabajo.procesos(), [p.id]);
        assert!(trabajo.terminar().esperar(Duration::from_secs(5)));
        // Ya no hay nada que esperar: terminó del todo, no solo salió del grupo.
        assert_eq!(p.esperar(0), Some(0));
        assert!(trabajo.procesos().is_empty());
        drop(entrada);
    }
}
