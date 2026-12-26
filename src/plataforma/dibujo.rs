//! Letras y pintura con GDI, que ya está cargado en cualquier programa con ventana.
//!
//! La ventana se dibuja por franjas sobre un búfer pequeño que se reutiliza: guardarla completa
//! ocuparía 33 MB en una pantalla 4K.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{COLORREF, HWND, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;

use super::sistema::ancho as utf16;
use crate::nucleo::escena::{Fuente, Lado, Medidor, Trazada};
use crate::nucleo::geometria::{Color, Rect};
use crate::nucleo::lienzo::Lienzo;
use crate::nucleo::pantalla::Escena;

const ALTO: i32 = 64;
/// Hasta aquí, todas las letras que se usan tienen todos los signos.
const LATINO: u16 = 0x250;

pub fn colorref(c: Color) -> COLORREF {
    (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF
}

pub fn a_rect(r: Rect) -> RECT {
    RECT { left: r.x, top: r.y, right: r.derecha(), bottom: r.abajo() }
}

pub fn de_rect(r: &RECT) -> Rect {
    Rect::nuevo(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

struct Letra {
    normal: HFONT,
    /// Para los signos que la normal no tiene, como los del japonés. Nula si no hace falta.
    respaldo: HFONT,
}

/// Familia, peso y familia de respaldo de cada letra.
fn familias(f: Fuente) -> (&'static str, i32, Option<(&'static str, i32)>) {
    const SEMI: Option<(&str, i32)> = Some(("Segoe UI Semibold", 600));
    match f {
        Fuente::Titulo | Fuente::Subtitulo => ("Bahnschrift SemiBold", 600, SEMI),
        Fuente::Dial => ("Bahnschrift", 400, Some(("Segoe UI", 400))),
        Fuente::CuerpoFuerte => ("Segoe UI Semibold", 600, None),
        Fuente::Cuerpo | Fuente::Menuda => ("Segoe UI", 400, None),
    }
}

/// Las letras a una escala, y el búfer donde se arma cada franja.
pub struct Taller {
    dc: HDC,
    letras: [Letra; 6],
    puesta: Cell<HFONT>,
    letra_original: HGDIOBJ,
    mapa: HBITMAP,
    mapa_original: HGDIOBJ,
    pixeles: *mut Color,
    ancho: i32,
}

impl Taller {
    pub fn nuevo(escala: f32) -> Self {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            SetBkMode(dc, TRANSPARENT as i32);
            let letra_original = GetCurrentObject(dc, OBJ_FONT as u32);
            let mapa_original = GetCurrentObject(dc, OBJ_BITMAP as u32);
            let letras = Fuente::TODAS.map(|f| {
                let alto = (f.alto() as f32 * escala).round() as i32;
                let (familia, peso, respaldo) = familias(f);
                let normal = crear_letra(familia, alto, peso);
                let Some((otra, peso)) = respaldo else { return Letra { normal, respaldo: null_mut() } };
                let otra = crear_letra(otra, alto, peso);
                if es_de(dc, normal, familia) {
                    return Letra { normal, respaldo: otra };
                }
                // Este Windows no trae la primera.
                DeleteObject(normal);
                Letra { normal: otra, respaldo: null_mut() }
            });
            SelectObject(dc, letra_original);
            Self {
                dc,
                letras,
                puesta: Cell::new(null_mut()),
                letra_original,
                mapa: null_mut(),
                mapa_original,
                pixeles: null_mut(),
                ancho: 0,
            }
        }
    }

    pub fn letra(&self, f: Fuente) -> HFONT {
        self.letras[f as usize].normal
    }

    /// Elige la letra que tenga todos los signos del texto.
    fn poner(&self, f: Fuente, texto: &[u16]) {
        let l = &self.letras[f as usize];
        self.usar(l.normal);
        if l.respaldo.is_null() || texto.iter().all(|u| *u < LATINO) {
            return;
        }
        let mut signos = vec![0_u16; texto.len()];
        let largo = texto.len() as i32;
        unsafe {
            GetGlyphIndicesW(
                self.dc,
                texto.as_ptr(),
                largo,
                signos.as_mut_ptr(),
                GGI_MARK_NONEXISTING_GLYPHS,
            );
        }
        if signos.contains(&0xFFFF) {
            self.usar(l.respaldo);
        }
    }

    fn usar(&self, letra: HFONT) {
        if self.puesta.replace(letra) != letra {
            unsafe { SelectObject(self.dc, letra) };
        }
    }

    /// Prepara el búfer para una ventana de este ancho.
    pub fn ajustar(&mut self, ancho: i32) {
        // De a saltos, para no rehacerlo con cada píxel al cambiar el tamaño de la ventana.
        let ancho = (ancho.max(1) + 127) & !127;
        if ancho == self.ancho {
            return;
        }
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = ancho;
        info.bmiHeader.biHeight = -ALTO;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut pixeles: *mut c_void = null_mut();
        unsafe {
            let mapa = CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut pixeles, null_mut(), 0);
            if mapa.is_null() {
                return;
            }
            SelectObject(self.dc, mapa);
            if !self.mapa.is_null() {
                DeleteObject(self.mapa);
            }
            self.mapa = mapa;
        }
        self.pixeles = pixeles as *mut Color;
        self.ancho = ancho;
    }

    /// Dibuja la parte `sucia` de la escena en `destino`.
    pub fn pintar(&mut self, destino: HDC, escena: &Escena, sucia: Rect) {
        if self.mapa.is_null() {
            return;
        }
        let mut y = sucia.y;
        while y < sucia.abajo() {
            let franja = Rect::nuevo(sucia.x, y, sucia.an, ALTO.min(sucia.abajo() - y));
            self.franja(escena, franja);
            unsafe {
                BitBlt(
                    destino, franja.x, franja.y, franja.an, franja.al, self.dc, franja.x, franja.y, SRCCOPY,
                );
            }
            y += ALTO;
        }
    }

    fn franja(&mut self, escena: &Escena, franja: Rect) {
        let bufer = Rect::nuevo(0, franja.y, self.ancho, ALTO);
        // Así las coordenadas del búfer son las mismas de la ventana.
        unsafe { SetViewportOrgEx(self.dc, 0, -franja.y, null_mut()) };
        let mut zona = bufer;
        let mut limite: Option<Rect> = None;
        let mut con_letras = false;
        for t in &escena.trazadas {
            if let Trazada::Recorte(r) = t {
                zona = *r;
                continue;
            }
            let visible = zona.cruce(&franja);
            if visible.vacio() || t.caja().is_some_and(|c| !c.toca(&visible)) {
                continue;
            }
            if let Trazada::Texto { r, texto, fuente, color, lado } = t {
                // Solo hace falta un límite si el texto asoma fuera de su columna.
                let nuevo = Some(zona).filter(|z| z.cruce(r) != *r);
                if nuevo != limite {
                    limite = nuevo;
                    self.limitar(limite);
                }
                self.escribir(*r, texto, *fuente, *color, *lado);
                con_letras = true;
                continue;
            }
            if std::mem::take(&mut con_letras) {
                // GDI trabaja por lotes: antes de tocar los píxeles hay que esperarlo.
                unsafe { GdiFlush() };
            }
            let pixeles =
                unsafe { std::slice::from_raw_parts_mut(self.pixeles, (self.ancho * ALTO) as usize) };
            let mut lienzo = Lienzo::nuevo(pixeles, bufer);
            lienzo.recortar(visible);
            t.pintar(&mut lienzo);
        }
        if limite.is_some() {
            self.limitar(None);
        }
    }

    fn limitar(&self, limite: Option<Rect>) {
        unsafe {
            SelectClipRgn(self.dc, null_mut());
            if let Some(r) = limite {
                IntersectClipRect(self.dc, r.x, r.y, r.derecha(), r.abajo());
            }
        }
    }

    fn escribir(&self, r: Rect, texto: &str, fuente: Fuente, color: Color, lado: Lado) {
        let letras: Vec<u16> = texto.encode_utf16().collect();
        self.poner(fuente, &letras);
        let hacia = match lado {
            Lado::Izquierda => DT_LEFT,
            Lado::Centro => DT_CENTER,
            Lado::Derecha => DT_RIGHT,
        };
        let estilo = hacia | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
        unsafe {
            SetTextColor(self.dc, colorref(color));
            DrawTextW(self.dc, letras.as_ptr(), letras.len() as i32, &mut a_rect(r), estilo);
        }
    }
}

impl Medidor for Taller {
    fn ancho(&self, texto: &str, fuente: Fuente) -> i32 {
        let letras: Vec<u16> = texto.encode_utf16().collect();
        self.poner(fuente, &letras);
        let mut medida = SIZE::default();
        unsafe { GetTextExtentPoint32W(self.dc, letras.as_ptr(), letras.len() as i32, &mut medida) };
        medida.cx
    }
}

impl Drop for Taller {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.letra_original);
            SelectObject(self.dc, self.mapa_original);
            DeleteDC(self.dc);
            DeleteObject(self.mapa);
            for l in &self.letras {
                DeleteObject(l.normal);
                DeleteObject(l.respaldo);
            }
        }
    }
}

fn crear_letra(familia: &str, alto: i32, peso: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -alto,
            0,
            0,
            0,
            peso,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            utf16(familia).as_ptr(),
        )
    }
}

/// Si una letra no está instalada, GDI entrega otra parecida sin avisar.
unsafe fn es_de(dc: HDC, letra: HFONT, familia: &str) -> bool {
    SelectObject(dc, letra);
    let mut nombre = [0_u16; 64];
    let n = GetTextFaceW(dc, nombre.len() as i32, nombre.as_mut_ptr()) as usize;
    String::from_utf16_lossy(&nombre[..n.saturating_sub(1).min(nombre.len())]).eq_ignore_ascii_case(familia)
}

/// Sugerencia gris dentro de un campo de texto vacío.
pub unsafe fn sugerencia(campo: HWND, letra: HFONT, texto: &str, color: Color, r: &mut RECT) {
    let letras: Vec<u16> = texto.encode_utf16().collect();
    let dc = GetDC(campo);
    let antes = SelectObject(dc, letra);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, colorref(color));
    let estilo = DT_SINGLELINE | DT_LEFT | DT_TOP | DT_NOPREFIX | DT_END_ELLIPSIS;
    DrawTextW(dc, letras.as_ptr(), letras.len() as i32, r, estilo);
    SelectObject(dc, antes);
    ReleaseDC(campo, dc);
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_colores_se_dan_vuelta() {
        assert_eq!(colorref(0x112233), 0x332211);
    }

    #[test]
    fn mide_y_crece_con_la_escala() {
        let (uno, dos) = (Taller::nuevo(1.0), Taller::nuevo(2.0));
        for f in Fuente::TODAS {
            let (a, b) = (uno.ancho("Gracias a la vida", f), dos.ancho("Gracias a la vida", f));
            assert!(a > 40 && b > a * 3 / 2, "{f:?} {a} {b}");
            assert_eq!(uno.ancho("", f), 0);
        }
        // Lo que no está en la letra principal igual se mide.
        assert!(uno.ancho("さくら", Fuente::Titulo) > 0);
    }
}
