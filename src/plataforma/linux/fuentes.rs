//! Los archivos de letra del sistema: cuál usa el escritorio y cuál tiene los signos que a esa le faltan.
//!
//! Se le pregunta a `fc-match`, que viene con todo escritorio y responde en unos milisegundos. Los archivos no
//! se copian a memoria: se comparten con los demás programas que usan la misma letra.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::sync::Arc;

use harfrust::{Script, unicode};
use skrifa::font::glyph::bitmap::BitmapSource;
use skrifa::{Font, Tag};

use super::escritorio;
use super::sistema::{carpeta_xdg, casa};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Peso {
    Normal,
    Fuerte,
    Negrita,
}

impl Peso {
    pub const TODOS: [Self; 3] = [Self::Normal, Self::Fuerte, Self::Negrita];

    /// En la escala de los archivos de letra, donde 400 es la normal.
    fn grosor(self) -> f32 {
        [400.0, 600.0, 700.0][self as usize]
    }

    /// Lo mismo en la escala de fontconfig.
    fn en_fontconfig(self) -> u32 {
        [80, 180, 200][self as usize]
    }
}

/// Un signo que hay que encontrar, con lo que ayuda a elegir de qué letra sacarlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Signo {
    pub letra: char,
    /// Se prefiere a color, como un emoji.
    pub dibujo: bool,
    /// Un mismo signo chino se dibuja distinto en Japón, Corea y China.
    pub idioma: Option<&'static str>,
}

#[cfg(test)]
impl Signo {
    pub const fn simple(letra: char) -> Self {
        Self { letra, dibujo: false, idioma: None }
    }
}

/// Idioma que delatan los signos de un texto. El chino a secas no se distingue y queda a criterio del sistema.
pub fn idioma(texto: &str) -> Option<&'static str> {
    texto.chars().find_map(|c| match c {
        '\u{3041}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' | '\u{FF66}'..='\u{FF9D}' => Some("ja"),
        '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{AC00}'..='\u{D7A3}' => Some("ko"),
        '\u{3105}'..='\u{312F}' => Some("zh-tw"),
        _ => None,
    })
}

/// Una letra abierta, en un peso.
pub struct Cara {
    pub fuente: Font,
    /// Trae dibujos a color en vez de contornos.
    pub color: bool,
    ruta: PathBuf,
    indice: u32,
    /// `None` si el archivo trae un solo peso y sirve para cualquiera.
    peso: Option<Peso>,
}

impl Cara {
    pub fn tiene(&self, letra: char) -> bool {
        self.fuente.charmap().map_unicode(letra).is_some()
    }
}

struct Respaldo {
    peso: Peso,
    dibujo: bool,
    idioma: Option<&'static str>,
    cara: usize,
}

pub struct Fuentes {
    caras: Vec<Cara>,
    principales: [usize; 3],
    respaldos: Vec<Respaldo>,
    /// Lo que no tiene ninguna letra instalada, para no volver a preguntar.
    ausentes: HashSet<(Peso, Signo)>,
    /// Signos buscados sin suerte en cada escritura. Con unos pocos basta para saber que no está.
    fracasos: HashMap<Script, usize>,
    buscador: fn(&[String]) -> Vec<Option<Hallazgo>>,
    preguntas: usize,
}

impl Fuentes {
    /// `None` si en el equipo no hay ninguna letra que sirva.
    pub fn nuevas() -> Option<Self> {
        let mut f = Self {
            caras: Vec::new(),
            principales: [0; 3],
            respaldos: Vec::new(),
            ausentes: HashSet::new(),
            fracasos: HashMap::new(),
            buscador: preguntar,
            preguntas: 0,
        };
        let familias = escritorio::familias();
        let hallazgos = preguntar(&Peso::TODOS.map(|p| patron(&familias, p)));
        for (peso, hallazgo) in Peso::TODOS.into_iter().zip(hallazgos) {
            let sirve = |f: &mut Self, h: Hallazgo| f.abrir(h, peso).filter(|c| f.cara(*c).tiene('a'));
            let cara = match hallazgo.and_then(|h| sirve(&mut f, h)) {
                Some(c) => c,
                None => sirve(&mut f, en_carpetas(&carpetas(), peso)?)?,
            };
            f.principales[peso as usize] = cara;
        }
        Some(f)
    }

    pub fn cara(&self, i: usize) -> &Cara {
        &self.caras[i]
    }

    pub fn principal(&self, peso: Peso) -> usize {
        self.principales[peso as usize]
    }

    #[cfg(test)]
    fn preguntas(&self) -> usize {
        self.preguntas
    }

    /// De qué letra sacar un signo. `None` si no lo tiene ninguna.
    pub fn para(&mut self, peso: Peso, signo: Signo) -> Option<usize> {
        let principal = self.principal(peso);
        if !signo.dibujo && self.cara(principal).tiene(signo.letra) {
            return Some(principal);
        }
        let conocida = self.respaldos.iter().find(|r| {
            (r.peso, r.dibujo, r.idioma) == (peso, signo.dibujo, signo.idioma)
                && self.cara(r.cara).tiene(signo.letra)
        });
        if let Some(r) = conocida {
            return Some(r.cara);
        }
        if self.ausentes.insert((peso, signo))
            && let Some(cara) = self.buscar(peso, signo)
        {
            self.ausentes.remove(&(peso, signo));
            self.respaldos.push(Respaldo { peso, dibujo: signo.dibujo, idioma: signo.idioma, cara });
            return Some(cara);
        }
        // Sin letra de dibujos, el mismo signo en un color.
        if signo.dibujo { self.para(peso, Signo { dibujo: false, ..signo }) } else { None }
    }

    fn buscar(&mut self, peso: Peso, signo: Signo) -> Option<usize> {
        let escritura = unicode::script(signo.letra as u32);
        // Los símbolos sueltos no comparten letra: que falte uno no dice nada de los demás.
        let paciencia = if [Script::COMMON, Script::UNKNOWN].contains(&escritura) { 40 } else { 3 };
        if self.fracasos.get(&escritura).is_some_and(|f| *f >= paciencia) {
            return None;
        }
        for patron in patrones(peso, signo) {
            self.preguntas += 1;
            let hallazgo = (self.buscador)(&[patron]).pop().flatten();
            let cara = hallazgo.and_then(|h| self.abrir(h, peso));
            if let Some(i) = cara.filter(|i| {
                let c = self.cara(*i);
                c.color == signo.dibujo && c.tiene(signo.letra)
            }) {
                return Some(i);
            }
        }
        if !signo.dibujo {
            *self.fracasos.entry(escritura).or_default() += 1;
        }
        None
    }

    fn abrir(&mut self, h: Hallazgo, peso: Peso) -> Option<usize> {
        let misma = |c: &&Cara| c.ruta == h.ruta && c.indice == h.indice;
        if let Some(i) = self.caras.iter().position(|c| misma(&c) && c.peso.is_none_or(|p| p == peso)) {
            return Some(i);
        }
        let base = match self.caras.iter().find(misma) {
            Some(c) => c.fuente.clone(),
            None => Font::new(Mapa::abrir(&h.ruta)? as Arc<dyn AsRef<[u8]> + Send + Sync>, h.indice)?,
        };
        let variable = base.axes().get_by_tag(Tag::new(b"wght")).is_some();
        let fuente = match variable {
            true => base.instance_builder().variations([("wght", peso.grosor())]).build(),
            false => base,
        };
        let color = matches!(fuente.bitmap_strikes().source(), Some(BitmapSource::Cbdt | BitmapSource::Sbix));
        let peso = variable.then_some(peso);
        self.caras.push(Cara { fuente, color, ruta: h.ruta, indice: h.indice, peso });
        Some(self.caras.len() - 1)
    }
}

/// Un archivo mapeado: el sistema trae a memoria solo las partes que se usan, y las comparte.
struct Mapa {
    base: *mut c_void,
    largo: usize,
}

unsafe impl Send for Mapa {}
unsafe impl Sync for Mapa {}

impl Mapa {
    fn abrir(ruta: &PathBuf) -> Option<Arc<Self>> {
        let archivo = File::open(ruta).ok()?;
        let largo = archivo.metadata().ok().filter(|m| m.is_file() && m.len() > 0)?.len() as usize;
        let (leer, propio) = (libc::PROT_READ, libc::MAP_PRIVATE);
        let base = unsafe { libc::mmap(null_mut(), largo, leer, propio, archivo.as_raw_fd(), 0) };
        (base != libc::MAP_FAILED).then(|| Arc::new(Self { base, largo }))
    }
}

impl AsRef<[u8]> for Mapa {
    fn as_ref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.base.cast(), self.largo) }
    }
}

impl Drop for Mapa {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.base, self.largo) };
    }
}

// ---- Búsqueda ------------------------------------------------------------------------------------

#[derive(Debug)]
struct Hallazgo {
    ruta: PathBuf,
    indice: u32,
}

/// Escribe un nombre de familia sin que sus signos se confundan con los del pedido. Por ejemplo, lo que sigue a un
/// guion sería el tamaño, y fontconfig deja de leer ahí si no lo entiende.
fn escapar(familia: &str) -> String {
    let mut salida = String::with_capacity(familia.len());
    for c in familia.chars() {
        if matches!(c, '\\' | '-' | ':' | ',') {
            salida.push('\\');
        }
        salida.push(c);
    }
    salida
}

fn patron(familias: &[String; 2], peso: Peso) -> String {
    let [primera, segunda] = familias.each_ref().map(|f| escapar(f));
    format!("{primera},{segunda}:weight={}:outline=true", peso.en_fontconfig())
}

/// Cómo pedir un signo que falta, de la mejor manera a la última.
fn patrones(peso: Peso, s: Signo) -> Vec<String> {
    let (peso, letra) = (peso.en_fontconfig(), s.letra as u32);
    if s.dibujo {
        return vec![format!("emoji:weight={peso}:charset={letra:x}:color=true")];
    }
    let idioma = s.idioma.map(|i| format!(":lang={i}")).unwrap_or_default();
    // Según cómo esté configurado el equipo, pedir una familia puede pesar más que tener el signo.
    [r"sans\-serif", ""].map(|f| format!("{f}:weight={peso}:charset={letra:x}{idioma}")).into()
}

/// Hace todas las preguntas a la vez.
fn preguntar(patrones: &[String]) -> Vec<Option<Hallazgo>> {
    let lanzadas: Vec<_> = patrones
        .iter()
        .map(|p| {
            Command::new("fc-match")
                .args(["-f", "%{file}\n%{index}\n%{color}", p])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        })
        .collect();
    let respuesta = |hijo: std::io::Result<std::process::Child>| {
        let salida = hijo.ok()?.wait_with_output().ok()?;
        interpretar(std::str::from_utf8(&salida.stdout).ok()?)
    };
    lanzadas.into_iter().map(respuesta).collect()
}

fn interpretar(respuesta: &str) -> Option<Hallazgo> {
    let mut lineas = respuesta.split('\n');
    let ruta = PathBuf::from(lineas.next()?);
    let indice: i64 = lineas.next()?.trim().parse().ok()?;
    // La parte alta dice cuál de las variantes ya preparadas es; aquí se arma con el peso exacto.
    ruta.is_absolute().then_some(Hallazgo { ruta, indice: (indice & 0xFFFF) as u32 })
}

fn carpetas() -> Vec<PathBuf> {
    let mut c = vec![carpeta_xdg("XDG_DATA_HOME", ".local/share").join("fonts"), casa().join(".fonts")];
    c.extend(
        ["/usr/share/fonts", "/usr/local/share/fonts", "/run/current-system/sw/share/X11/fonts"]
            .map(PathBuf::from),
    );
    c
}

/// Sin fontconfig: la más conocida de las letras que haya, por el nombre del archivo.
fn en_carpetas(raices: &[PathBuf], peso: Peso) -> Option<Hallazgo> {
    const CONOCIDAS: [&str; 9] = [
        "NotoSans-",
        "Inter",
        "AdwaitaSans",
        "Cantarell",
        "Ubuntu",
        "FiraSans-",
        "LiberationSans-",
        "DejaVuSans",
        "Roboto",
    ];
    let mut mejor: Option<((usize, bool), PathBuf)> = None;
    let mut pendientes: Vec<(PathBuf, u32)> = raices.iter().map(|r| (r.clone(), 0)).collect();
    while let Some((carpeta, hondura)) = pendientes.pop() {
        for entrada in fs::read_dir(&carpeta).into_iter().flatten().flatten() {
            let ruta = entrada.path();
            if entrada.file_type().is_ok_and(|t| t.is_dir()) {
                if hondura < 6 {
                    pendientes.push((ruta, hondura + 1));
                }
                continue;
            }
            let nombre = entrada.file_name().to_string_lossy().into_owned();
            let letra = nombre.ends_with(".ttf") || nombre.ends_with(".otf");
            if !letra || nombre.contains("Italic") || nombre.contains("Oblique") {
                continue;
            }
            let familia = CONOCIDAS.iter().position(|c| nombre.starts_with(c)).unwrap_or(CONOCIDAS.len());
            let nota = (familia, nombre.contains("Bold") != (peso != Peso::Normal));
            if mejor.as_ref().is_none_or(|(m, _)| nota < *m) {
                mejor = Some((nota, ruta));
            }
        }
    }
    mejor.map(|(_, ruta)| Hallazgo { ruta, indice: 0 })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_nombres_raros_no_cambian_el_pedido() {
        assert_eq!(escapar("Noto Sans"), "Noto Sans");
        assert_eq!(escapar(r"A-b:c,d\e"), r"A\-b\:c\,d\\e");
        assert_eq!(
            patron(&["Noto Sans", "sans-serif"].map(String::from), Peso::Normal),
            r"Noto Sans,sans\-serif:weight=80:outline=true"
        );
        let s = Signo { letra: 'さ', dibujo: false, idioma: Some("ja") };
        assert_eq!(
            patrones(Peso::Negrita, s),
            [r"sans\-serif:weight=200:charset=3055:lang=ja", ":weight=200:charset=3055:lang=ja"]
        );
        let s = Signo { letra: '🔥', dibujo: true, idioma: None };
        assert_eq!(patrones(Peso::Fuerte, s), ["emoji:weight=180:charset=1f525:color=true"]);
    }

    #[test]
    fn la_negrita_es_negrita_en_cualquier_escritorio() {
        for familias in [["Noto Sans", "sans-serif"], ["system-ui", "sans-serif"]] {
            let pesos = [Peso::Normal, Peso::Negrita].map(|p| {
                let pedido = patron(&familias.map(String::from), p);
                let h = preguntar(&[pedido]).remove(0).expect("hace falta fontconfig");
                let fuente = Font::new(fs::read(h.ruta).unwrap(), h.indice).unwrap();
                let variable = fuente.axes().get_by_tag(Tag::new(b"wght")).is_some();
                if variable { p.grosor() } else { fuente.default_attributes().weight.value() }
            });
            assert!(pesos[0] < 500.0 && pesos[1] >= 600.0, "{familias:?}: {pesos:?}");
        }
    }

    #[test]
    fn entiende_lo_que_responde_fontconfig() {
        let h = interpretar("/usr/share/fonts/a|b.ttf\n0\nFalse").unwrap();
        assert_eq!((h.ruta.to_str().unwrap(), h.indice), ("/usr/share/fonts/a|b.ttf", 0));
        // En una letra variable la parte alta del índice es otra cosa.
        assert_eq!(interpretar("/x.ttf\n-2147483647\nTrue").unwrap().indice, 1);
        assert_eq!(interpretar("/x.ttc\n65539\nTrue").unwrap().indice, 3);
        for mala in ["", "\n0\nFalse", "relativa.ttf\n0\nFalse", "/x.ttf\nx\nFalse", "/x.ttf"] {
            assert!(interpretar(mala).is_none(), "{mala:?}");
        }
    }

    #[test]
    fn el_idioma_se_nota_en_los_signos() {
        assert_eq!(idioma("夜に駆ける"), Some("ja"));
        assert_eq!(idioma("방탄소년단"), Some("ko"));
        assert_eq!(idioma("ㄅㄆ"), Some("zh-tw"));
        assert_eq!(idioma("Canción"), None);
        assert_eq!(idioma("月亮代表我的心"), None);
    }

    /// Con las letras de este equipo: hacen falta fontconfig y al menos una instalada.
    #[test]
    fn encuentra_y_abre_las_letras_del_sistema() {
        let mut f = Fuentes::nuevas().expect("hace falta fontconfig y una letra instalada");
        for peso in Peso::TODOS {
            let c = f.principal(peso);
            for letra in "aÁñÑ¿¡09…".chars() {
                assert!(f.cara(c).tiene(letra), "{peso:?} {letra}");
            }
            assert_eq!(f.para(peso, Signo::simple('a')), Some(c), "lo que tiene la principal no se busca");
        }
        // El último punto del plano 2 no es de nadie: se pregunta una vez y se recuerda.
        let nadie = Signo::simple('\u{2FFFE}');
        assert_eq!(f.para(Peso::Normal, nadie), None);
        let antes = f.preguntas();
        assert_eq!(f.para(Peso::Normal, nadie), None);
        assert_eq!(f.preguntas(), antes);
    }

    /// Una lista entera en una escritura que el equipo no tiene no puede costar una pregunta por letra.
    #[test]
    fn se_cansa_de_preguntar_por_una_escritura_que_no_esta() {
        let mut f = Fuentes::nuevas().expect("hace falta fontconfig y una letra instalada");
        f.buscador = |_| vec![None];
        for c in '\u{4E00}'..'\u{4F00}' {
            assert_eq!(f.para(Peso::Normal, Signo::simple(c)), None);
        }
        assert!(f.preguntas() <= 6, "{}", f.preguntas());
        // Otra escritura es otra cosa.
        let antes = f.preguntas();
        assert_eq!(f.para(Peso::Normal, Signo::simple('\u{E01}')), None);
        assert!(f.preguntas() > antes);
    }

    #[test]
    fn sin_fontconfig_busca_en_las_carpetas() {
        let raiz = std::env::temp_dir().join(format!("sonus-letras-{}", std::process::id()));
        let honda = raiz.join("a/b");
        std::fs::create_dir_all(&honda).unwrap();
        for n in ["Rara-Italic.ttf", "NotoSans-Bold.ttf", "NotoSans-Regular.ttf", "leeme.txt"] {
            std::fs::write(honda.join(n), "").unwrap();
        }
        let nombres =
            |p| en_carpetas(std::slice::from_ref(&raiz), p).map(|h| h.ruta.file_name().unwrap().to_owned());
        assert_eq!(nombres(Peso::Normal).unwrap(), "NotoSans-Regular.ttf");
        assert_eq!(nombres(Peso::Negrita).unwrap(), "NotoSans-Bold.ttf");
        assert_eq!(nombres(Peso::Fuerte).unwrap(), "NotoSans-Bold.ttf");
        std::fs::remove_dir_all(&raiz).unwrap();
        assert!(en_carpetas(&[raiz], Peso::Normal).is_none());
    }
}
