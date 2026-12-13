//! Formato binario `.esgdict`: índice de des-acentuación sobre un `fst::Map`.
//!
//! ```text
//! magic "ESGD" | versión u32 | fst_len u64 | blob_len u64 | fst | blob      (little endian)
//! ```
//!
//! Clave del fst: palabra en minúsculas sin tildes. Valor `u64`:
//! - bit 0 = 1 → **forma única igual a la clave**; bits 1..17 = rango de frecuencia (`u16`).
//! - bit 0 = 0 → bits 1.. = desplazamiento en el blob, que guarda `n:u8` y, por forma,
//!   `len:u8, bytes UTF-8, rango:u16`.
//!
//! Rango de frecuencia: 0 = la más frecuente; [`NO_RANK`] = sin dato.

use std::fmt;

use fst::{Map, MapBuilder};

/// Rango de frecuencia de una forma que no aparece en la lista de frecuencias.
pub const NO_RANK: u16 = u16::MAX;

const MAGIC: &[u8; 4] = b"ESGD";
const VERSION: u32 = 1;
const HEADER_LEN: usize = 4 + 4 + 8 + 8;

/// Una forma válida con su rango de frecuencia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub text: String,
    pub rank: u16,
}

#[derive(Debug)]
pub enum FormatError {
    /// El archivo no es un `.esgdict` o está truncado.
    Invalid(&'static str),
    /// Las claves no llegaron ordenadas y sin repetir.
    Unsorted,
    /// Una forma o una lista excede los límites del formato.
    TooLarge(String),
    Fst(fst::Error),
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FormatError::Invalid(why) => write!(f, "esgdict inválido: {why}"),
            FormatError::Unsorted => write!(f, "las claves deben llegar ordenadas y sin repetir"),
            FormatError::TooLarge(what) => write!(f, "excede el formato: {what}"),
            FormatError::Fst(e) => write!(f, "fst: {e}"),
        }
    }
}

impl std::error::Error for FormatError {}

impl From<fst::Error> for FormatError {
    fn from(e: fst::Error) -> Self {
        FormatError::Fst(e)
    }
}

/// Serializa entradas `(clave, formas)`. Las claves deben venir **ordenadas y únicas**, y las
/// formas de cada clave ya ordenadas por preferencia (más frecuente primero).
pub fn encode<I>(entries: I) -> Result<Vec<u8>, FormatError>
where
    I: IntoIterator<Item = (String, Vec<Form>)>,
{
    let mut builder = MapBuilder::memory();
    let mut blob: Vec<u8> = Vec::new();

    for (key, forms) in entries {
        if forms.is_empty() {
            return Err(FormatError::TooLarge(format!("`{key}` sin formas")));
        }
        let value = match forms.as_slice() {
            [only] if only.text == key => (u64::from(only.rank) << 1) | 1,
            _ => {
                let offset = blob.len() as u64;
                let n = u8::try_from(forms.len())
                    .map_err(|_| FormatError::TooLarge(format!("`{key}`: >255 formas")))?;
                blob.push(n);
                for form in &forms {
                    let len = u8::try_from(form.text.len()).map_err(|_| {
                        FormatError::TooLarge(format!("`{}`: >255 bytes", form.text))
                    })?;
                    blob.push(len);
                    blob.extend_from_slice(form.text.as_bytes());
                    blob.extend_from_slice(&form.rank.to_le_bytes());
                }
                offset << 1
            }
        };
        builder
            .insert(key.as_bytes(), value)
            .map_err(|_| FormatError::Unsorted)?;
    }

    let fst_bytes = builder.into_inner()?;
    let mut out = Vec::with_capacity(HEADER_LEN + fst_bytes.len() + blob.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(fst_bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(&(blob.len() as u64).to_le_bytes());
    out.extend_from_slice(&fst_bytes);
    out.extend_from_slice(&blob);
    Ok(out)
}

/// Índice cargado en memoria.
pub struct Index {
    map: Map<Vec<u8>>,
    blob: Vec<u8>,
}

impl fmt::Debug for Index {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Index")
            .field("keys", &self.map.len())
            .finish()
    }
}

impl Index {
    /// Valida la cabecera y separa fst y blob. No copia el fst si ya viene aparte.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, FormatError> {
        if bytes.len() < HEADER_LEN || &bytes[..4] != MAGIC {
            return Err(FormatError::Invalid("cabecera"));
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if version != VERSION {
            return Err(FormatError::Invalid("versión no soportada"));
        }
        let fst_len = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
        let blob_len = u64::from_le_bytes(bytes[16..24].try_into().unwrap()) as usize;
        if bytes.len() != HEADER_LEN + fst_len + blob_len {
            return Err(FormatError::Invalid("longitud"));
        }
        let blob = bytes[HEADER_LEN + fst_len..].to_vec();
        let mut fst_bytes = bytes;
        fst_bytes.truncate(HEADER_LEN + fst_len);
        fst_bytes.drain(..HEADER_LEN);
        Ok(Self {
            map: Map::new(fst_bytes)?,
            blob,
        })
    }

    /// Número de claves (palabras sin tildes distintas).
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Formas válidas para una clave (minúsculas, sin tildes), más frecuentes primero.
    /// Claves a distancia de Levenshtein ≤ `dist` de `key` (autómata sobre el `fst`: no recorre
    /// el diccionario). Se corta en `cap` resultados; sin resultados si el autómata no se puede
    /// construir (palabra enorme).
    pub fn fuzzy(&self, key: &str, dist: u32, cap: usize) -> Vec<String> {
        use fst::automaton::{Automaton, Str};
        use fst::{IntoStreamer, Streamer, automaton::Levenshtein};
        let Ok(lev) = Levenshtein::new(key, dist) else {
            return Vec::new();
        };
        // La primera letra se da por buena: es donde menos se falla, y fijarla poda el recorrido
        // del `fst` (sin ello, 1-6 ms por palabra).
        let first: String = key.chars().take(1).collect();
        let automaton = Str::new(&first).starts_with().intersection(lev);
        let mut stream = self.map.search(automaton).into_stream();
        let mut out = Vec::new();
        while let Some((k, _)) = stream.next() {
            if let Ok(k) = std::str::from_utf8(k) {
                out.push(k.to_string());
            }
            if out.len() >= cap {
                break;
            }
        }
        out
    }

    pub fn get(&self, key: &str) -> Option<Vec<Form>> {
        let value = self.map.get(key.as_bytes())?;
        if value & 1 == 1 {
            let rank = ((value >> 1) & 0xFFFF) as u16;
            return Some(vec![Form {
                text: key.to_string(),
                rank,
            }]);
        }
        self.read_blob((value >> 1) as usize)
    }

    fn read_blob(&self, mut at: usize) -> Option<Vec<Form>> {
        let n = *self.blob.get(at)? as usize;
        at += 1;
        let mut forms = Vec::with_capacity(n);
        for _ in 0..n {
            let len = *self.blob.get(at)? as usize;
            let text = std::str::from_utf8(self.blob.get(at + 1..at + 1 + len)?).ok()?;
            let r = self.blob.get(at + 1 + len..at + 3 + len)?;
            forms.push(Form {
                text: text.to_string(),
                rank: u16::from_le_bytes([r[0], r[1]]),
            });
            at += 3 + len;
        }
        Some(forms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(text: &str, rank: u16) -> Form {
        Form {
            text: text.into(),
            rank,
        }
    }

    fn sample() -> Vec<u8> {
        encode([
            ("accion".to_string(), vec![form("acción", 300)]),
            ("casa".to_string(), vec![form("casa", 120)]),
            (
                "esta".to_string(),
                vec![form("está", 20), form("esta", 25), form("ésta", NO_RANK)],
            ),
        ])
        .unwrap()
    }

    #[test]
    fn ida_y_vuelta() {
        let index = Index::from_bytes(sample()).unwrap();
        assert_eq!(index.len(), 3);
        assert_eq!(index.get("accion"), Some(vec![form("acción", 300)]));
        assert_eq!(index.get("casa"), Some(vec![form("casa", 120)]));
        assert_eq!(
            index.get("esta"),
            Some(vec![
                form("está", 20),
                form("esta", 25),
                form("ésta", NO_RANK)
            ])
        );
        assert_eq!(index.get("zzz"), None);
    }

    #[test]
    fn una_forma_igual_a_la_clave_no_usa_blob() {
        let bytes = encode([("casa".to_string(), vec![form("casa", 5)])]).unwrap();
        let blob_len = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
        assert_eq!(blob_len, 0);
    }

    #[test]
    fn la_salida_es_determinista() {
        assert_eq!(sample(), sample());
    }

    #[test]
    fn rechaza_claves_desordenadas() {
        let r = encode([
            ("b".to_string(), vec![form("b", 0)]),
            ("a".to_string(), vec![form("a", 0)]),
        ]);
        assert!(matches!(r, Err(FormatError::Unsorted)));
    }

    #[test]
    fn rechaza_archivos_corruptos() {
        let mut bytes = sample();
        assert!(Index::from_bytes(bytes[..10].to_vec()).is_err());
        bytes[0] = b'X';
        assert!(Index::from_bytes(bytes).is_err());
        let mut truncated = sample();
        truncated.pop();
        assert!(Index::from_bytes(truncated).is_err());
    }
}
