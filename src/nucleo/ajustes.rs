//! Lo que la app recuerda entre un día y otro. Aquí no se guarda ninguna clave ni permiso.

use super::consumo::Consumo;
use super::json::{Escritor, Lector, Resultado};
use super::reproduccion::Retorno;
use super::tema::ModoTema;

/// Posición de la ventana en la pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marco {
    pub x: i32,
    pub y: i32,
    pub an: i32,
    pub al: i32,
    pub maximizada: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ajustes {
    pub id_cliente: String,
    /// Falso si eligió usar la app sin biblioteca.
    pub con_biblioteca: bool,
    /// Identificador de la cuenta en Spotify. Sirve para saber cuáles playlists son suyas.
    pub usuario: String,
    /// Al entrar aceptó que Sonus cambie sus playlists. Antes de la 1.4.0 no se pedía.
    pub cambia_listas: bool,
    pub volumen: u8,
    pub tema: ModoTema,
    pub teclas_multimedia: bool,
    pub igualar_volumen: bool,
    /// Ya se le avisó que al cerrar la ventana la música sigue en la bandeja.
    pub bandeja_avisada: bool,
    pub marco: Option<Marco>,
    /// Lista que estaba abierta.
    pub destino: String,
    pub retorno: Option<Retorno>,
    /// Segundos desde 1970 de la versión instalada del motor. Cero si no hay motor.
    pub motor_fecha: i64,
    pub emparejado: bool,
    pub consumo: Consumo,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self {
            id_cliente: String::new(),
            con_biblioteca: true,
            usuario: String::new(),
            cambia_listas: false,
            volumen: 50,
            tema: ModoTema::Sistema,
            teclas_multimedia: true,
            igualar_volumen: true,
            bandeja_avisada: false,
            marco: None,
            destino: String::new(),
            retorno: None,
            motor_fecha: 0,
            emparejado: false,
            consumo: Consumo::default(),
        }
    }
}

/// Un Client ID de Spotify son 32 cifras hexadecimales.
pub fn id_cliente_valido(texto: &str) -> bool {
    texto.len() == 32 && texto.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Ajustes {
    pub fn a_json(&self) -> String {
        let mut e = Escritor::nuevo()
            .texto("id_cliente", &self.id_cliente)
            .logico("con_biblioteca", self.con_biblioteca)
            .texto("usuario", &self.usuario)
            .logico("cambia_listas", self.cambia_listas)
            .numero("volumen", self.volumen as i64)
            .texto("tema", self.tema.como_texto())
            .logico("teclas_multimedia", self.teclas_multimedia)
            .logico("igualar_volumen", self.igualar_volumen)
            .logico("bandeja_avisada", self.bandeja_avisada)
            .texto("destino", &self.destino)
            .numero("motor_fecha", self.motor_fecha)
            .logico("emparejado", self.emparejado)
            .crudo("consumo", &self.consumo.a_json());
        if let Some(m) = self.marco {
            let marco = Escritor::nuevo()
                .numero("x", m.x as i64)
                .numero("y", m.y as i64)
                .numero("an", m.an as i64)
                .numero("al", m.al as i64)
                .logico("maximizada", m.maximizada);
            e = e.crudo("marco", &marco.fin());
        }
        if let Some(r) = &self.retorno {
            e = e.crudo("retorno", &r.a_json());
        }
        e.fin()
    }

    /// Un archivo dañado no impide abrir la app: se parte de los valores de fábrica.
    pub fn leer(datos: &[u8]) -> Self {
        let mut l = Lector::nuevo(datos);
        Self::de_json(&mut l).unwrap_or_default()
    }

    fn de_json(l: &mut Lector) -> Resultado<Self> {
        let mut a = Self::default();
        l.objeto(|l, clave| {
            match clave {
                "id_cliente" => {
                    a.id_cliente =
                        Some(l.texto()?.into_owned()).filter(|t| id_cliente_valido(t)).unwrap_or_default()
                }
                "con_biblioteca" => a.con_biblioteca = l.logico()?,
                "usuario" => a.usuario = l.texto()?.into_owned(),
                "cambia_listas" => a.cambia_listas = l.logico()?,
                "volumen" => a.volumen = l.natural()?.min(100) as u8,
                "tema" => a.tema = ModoTema::leer(&l.texto()?),
                "teclas_multimedia" => a.teclas_multimedia = l.logico()?,
                "igualar_volumen" => a.igualar_volumen = l.logico()?,
                "bandeja_avisada" => a.bandeja_avisada = l.logico()?,
                "destino" => a.destino = l.texto()?.into_owned(),
                "motor_fecha" => a.motor_fecha = l.numero()?.unwrap_or(0.0) as i64,
                "emparejado" => a.emparejado = l.logico()?,
                "consumo" => a.consumo = Consumo::de_json(l)?,
                "retorno" => a.retorno = Some(Retorno::de_json(l)?),
                "marco" => {
                    let mut m = Marco { x: 0, y: 0, an: 0, al: 0, maximizada: false };
                    l.objeto(|l, clave| {
                        match clave {
                            "x" => m.x = l.numero()?.unwrap_or(0.0) as i32,
                            "y" => m.y = l.numero()?.unwrap_or(0.0) as i32,
                            "an" => m.an = l.numero()?.unwrap_or(0.0) as i32,
                            "al" => m.al = l.numero()?.unwrap_or(0.0) as i32,
                            "maximizada" => m.maximizada = l.logico()?,
                            _ => l.saltar()?,
                        }
                        Ok(())
                    })?;
                    a.marco = Some(m).filter(|m| m.an > 0 && m.al > 0);
                }
                _ => l.saltar()?,
            }
            Ok(())
        })?;
        Ok(a)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let a = Ajustes {
            id_cliente: "0123456789abcdef0123456789abcdef".into(),
            usuario: "violeta".into(),
            cambia_listas: true,
            volumen: 62,
            tema: ModoTema::Oscuro,
            marco: Some(Marco { x: -1200, y: 40, an: 980, al: 680, maximizada: true }),
            destino: "spotify:album:4aawyAB9vmqN3uQ7FjRGTy".into(),
            retorno: Some(Retorno { posicion_ms: 12_345, ..Default::default() }),
            motor_fecha: 1_798_221_707,
            emparejado: true,
            ..Default::default()
        };
        assert_eq!(Ajustes::leer(a.a_json().as_bytes()), a);
    }

    #[test]
    fn un_archivo_roto_vuelve_a_los_valores_de_fabrica() {
        for malo in ["", "{", "[]", "null", "{\"volumen\":}", "\0\0\0"] {
            assert_eq!(Ajustes::leer(malo.as_bytes()), Ajustes::default(), "{malo}");
        }
        let raro =
            Ajustes::leer(br#"{"volumen":900,"id_cliente":"no soy un id","marco":{"an":0},"nuevo":[1]}"#);
        assert_eq!((raro.volumen, raro.id_cliente.as_str(), raro.marco), (100, "", None));
    }
}
