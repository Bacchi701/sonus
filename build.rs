//! Mete en el ejecutable el icono, los datos de versión y el manifiesto de Windows.
//!
//! Se arma el archivo de recursos a mano, así compilar no depende de ninguna biblioteca ajena.

use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

const MANIFIESTO: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Chincol" version="VERSION" processorArchitecture="amd64"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#;

const ICONO: u16 = 3;
const GRUPO_DE_ICONOS: u16 = 14;
const VERSION: u16 = 16;
const MANIFIESTO_TIPO: u16 = 24;
const ESPANOL_DE_CHILE: u16 = 0x340A;

/// Rellena hasta el próximo múltiplo de 4, como piden estos formatos.
fn alinear(v: &mut Vec<u8>) {
    v.resize(v.len().next_multiple_of(4), 0);
}

fn utf16(texto: &str) -> Vec<u8> {
    texto.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// Agrega un recurso con el formato de los archivos .res.
fn recurso(res: &mut Vec<u8>, tipo: u16, numero: u16, datos: &[u8]) {
    alinear(res);
    res.extend((datos.len() as u32).to_le_bytes());
    res.extend(32_u32.to_le_bytes());
    for n in [0xFFFF, tipo, 0xFFFF, numero] {
        res.extend(n.to_le_bytes());
    }
    res.extend(0_u32.to_le_bytes());
    res.extend(0x1030_u16.to_le_bytes());
    res.extend(ESPANOL_DE_CHILE.to_le_bytes());
    res.extend([0; 8]);
    res.extend(datos);
}

/// Un bloque de los datos de versión: clave, valor y bloques que van dentro.
fn bloque(clave: &str, valor: &[u8], es_texto: bool, dentro: &[Vec<u8>]) -> Vec<u8> {
    let cuantos = if es_texto { valor.len() / 2 } else { valor.len() };
    let mut b = vec![0, 0];
    b.extend((cuantos as u16).to_le_bytes());
    b.extend((es_texto as u16).to_le_bytes());
    b.extend(utf16(clave));
    alinear(&mut b);
    b.extend(valor);
    for d in dentro {
        alinear(&mut b);
        b.extend(d);
    }
    let largo = b.len() as u16;
    b[..2].copy_from_slice(&largo.to_le_bytes());
    b
}

fn datos_de_version(version: &str) -> Vec<u8> {
    let n: Vec<u32> = version.split('.').map(|p| p.parse().unwrap()).collect();
    let (alta, baja) = (n[0] << 16 | n[1], n[2] << 16);
    let fijos = [0xFEEF_04BD, 0x0001_0000, alta, baja, alta, baja, 0x3F, 0, 0x0004_0004, 1, 0, 0, 0];
    let fijos: Vec<u8> = fijos.iter().flat_map(|n: &u32| n.to_le_bytes()).collect();
    let textos: Vec<_> = [
        ("FileDescription", "Chincol"),
        ("ProductName", "Chincol"),
        ("InternalName", "Chincol"),
        ("OriginalFilename", "Chincol.exe"),
        ("FileVersion", version),
        ("ProductVersion", version),
        ("Comments", "Reproductor ligero de Spotify, de uso personal. No es un producto de Spotify."),
    ]
    .iter()
    .map(|(clave, valor)| bloque(clave, &utf16(valor), true, &[]))
    .collect();
    let tabla = bloque("340A04B0", &[], true, &textos);
    let idioma: Vec<u8> = [ESPANOL_DE_CHILE, 0x04B0].iter().flat_map(|n| n.to_le_bytes()).collect();
    bloque(
        "VS_VERSION_INFO",
        &fijos,
        false,
        &[
            bloque("StringFileInfo", &[], true, &[tabla]),
            bloque("VarFileInfo", &[], true, &[bloque("Translation", &idioma, false, &[])]),
        ],
    )
}

/// Un .ico trae un índice con la posición de cada tamaño; dentro del ejecutable, el índice lleva en
/// cambio el número del recurso donde está.
fn iconos(res: &mut Vec<u8>, ico: &[u8]) {
    let cuantos = u16::from_le_bytes([ico[4], ico[5]]);
    let mut grupo = ico[..6].to_vec();
    for i in 0..cuantos {
        let entrada = &ico[6 + 16 * i as usize..][..16];
        let numero =
            |desde: usize| u32::from_le_bytes(entrada[desde..desde + 4].try_into().unwrap()) as usize;
        recurso(res, ICONO, i + 1, &ico[numero(12)..][..numero(8)]);
        grupo.extend(&entrada[..12]);
        grupo.extend((i + 1).to_le_bytes());
    }
    recurso(res, GRUPO_DE_ICONOS, 1, &grupo);
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=recursos/chincol.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    // Todo archivo .res parte con un recurso vacío.
    let mut res = Vec::new();
    for n in [0, 32, 0x0000_FFFF, 0x0000_FFFF, 0, 0, 0, 0_u32] {
        res.extend(n.to_le_bytes());
    }
    iconos(&mut res, &fs::read("recursos/chincol.ico").unwrap());
    recurso(&mut res, VERSION, 1, &datos_de_version(&version));
    let manifiesto = MANIFIESTO.replace("VERSION", &format!("{version}.0"));
    recurso(&mut res, MANIFIESTO_TIPO, 1, manifiesto.as_bytes());
    alinear(&mut res);

    let carpeta = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let archivo = carpeta.join("chincol.res");
    fs::write(&archivo, res).unwrap();
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins={}", archivo.display());
        println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
        return;
    }
    // El enlazador de MinGW no lee .res.
    let objeto = carpeta.join("chincol.o");
    let bien = Command::new("x86_64-w64-mingw32-windres")
        .args(["-J", "res", "-O", "coff"])
        .args([&archivo, &objeto])
        .status()
        .is_ok_and(|s| s.success());
    assert!(bien, "hace falta windres para compilar con MinGW");
    println!("cargo:rustc-link-arg-bins={}", objeto.display());
}
