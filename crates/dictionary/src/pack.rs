//! Paquetes de diccionario (S19): un formato abierto, en texto, para compartir palabras por nicho
//! (medicina, derecho, tecnología…).
//!
//! Un paquete **es** un `nombres.txt` con una cabecera de comentarios, así que se puede leer,
//! editar y revisar a mano, y un programa que no conozca el formato lo ignora sin romperse:
//!
//! ```text
//! # esgram-pack 1
//! # nombre: Medicina
//! # idioma: es-419
//! # descripción: Términos clínicos frecuentes
//! # --
//! Bradicardia
//! hipertension -> hipertensión
//! ```
//!
//! Importar **suma**: lo que el usuario ya tiene manda y nunca se pisa.

use std::fmt;

use crate::names::{Names, NamesError};

/// Versión del formato que se entiende.
pub const FORMAT_VERSION: u32 = 1;
/// Tope de entradas por paquete (un paquete no es un diccionario completo).
pub const MAX_ENTRIES: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub name: String,
    pub language: String,
    pub description: String,
    /// El cuerpo, en el formato de `nombres.txt` (ya validado).
    pub body: String,
    pub entries: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackError {
    /// Falta la cabecera `# esgram-pack N`.
    NotAPack,
    /// Versión del formato que esta versión no entiende.
    Version(u32),
    /// Sin `# nombre:`.
    NoName,
    /// Idioma distinto de es-419 (por ahora el archivo personal es solo del español).
    Language(String),
    TooBig(usize),
    Body(NamesError),
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackError::NotAPack => {
                write!(f, "no es un paquete de ESGRAM (falta `# esgram-pack 1`)")
            }
            PackError::Version(v) => write!(
                f,
                "el paquete es de la versión {v} del formato; actualiza ESGRAM"
            ),
            PackError::NoName => write!(f, "el paquete no tiene `# nombre:`"),
            PackError::Language(l) => {
                write!(f, "el paquete es de «{l}»; por ahora solo se admite es-419")
            }
            PackError::TooBig(n) => {
                write!(f, "el paquete tiene {n} entradas (máximo {MAX_ENTRIES})")
            }
            PackError::Body(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PackError {}

/// Resultado de importar: qué se añadió y qué ya estaba.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    pub added: usize,
    pub skipped: usize,
}

fn header_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.trim_start_matches('#').trim();
    let rest = rest.strip_prefix(key)?.strip_prefix(':')?;
    Some(rest.trim())
}

/// Lee y valida un paquete.
pub fn parse_pack(text: &str) -> Result<Pack, PackError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines().peekable();
    // Cabecera: la primera línea con contenido debe ser `# esgram-pack N`.
    let first = lines
        .by_ref()
        .find(|l| !l.trim().is_empty())
        .ok_or(PackError::NotAPack)?;
    let version = first
        .trim_start_matches('#')
        .trim()
        .strip_prefix("esgram-pack")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|_| first.trim_start().starts_with('#'))
        .ok_or(PackError::NotAPack)?;
    if version > FORMAT_VERSION {
        return Err(PackError::Version(version));
    }
    let (mut name, mut language, mut description) = (String::new(), String::new(), String::new());
    let mut body = String::new();
    let mut in_header = true;
    for line in lines {
        if in_header && line.trim_start().starts_with('#') {
            if let Some(v) = header_value(line, "nombre") {
                name = v.to_string();
            } else if let Some(v) = header_value(line, "idioma") {
                language = v.to_string();
            } else if let Some(v) = header_value(line, "descripción") {
                description = v.to_string();
            } else if line.trim_start_matches('#').trim() == "--" {
                in_header = false;
            }
            continue;
        }
        in_header = false;
        body.push_str(line);
        body.push('\n');
    }
    if name.is_empty() {
        return Err(PackError::NoName);
    }
    if language.is_empty() {
        language = "es-419".into();
    }
    if language != "es-419" {
        return Err(PackError::Language(language));
    }
    let names = Names::parse_user(&body).map_err(PackError::Body)?;
    if names.len() > MAX_ENTRIES {
        return Err(PackError::TooBig(names.len()));
    }
    Ok(Pack {
        name,
        language,
        description,
        entries: names.len(),
        body,
    })
}

/// Una entrada como línea de `nombres.txt`.
fn line_of(key: &str, form: &str, keep: bool) -> String {
    if keep {
        form.to_string()
    } else {
        format!("{key} -> {form}")
    }
}

/// Escribe un paquete a partir del contenido de un `nombres.txt` (se normaliza y ordena).
pub fn export_pack(name: &str, description: &str, names_text: &str) -> Result<String, PackError> {
    let names = Names::parse_user(names_text).map_err(PackError::Body)?;
    let mut lines: Vec<String> = names
        .entries()
        .map(|(k, e)| line_of(k, &e.form, e.keep))
        .collect();
    lines.sort();
    let one_line = |s: &str| s.replace(['\n', '\r'], " ");
    let mut out = format!(
        "# esgram-pack {FORMAT_VERSION}\n# nombre: {}\n# idioma: es-419\n# descripción: {}\n# --\n",
        one_line(name.trim()),
        one_line(description.trim())
    );
    for l in lines {
        out.push_str(&l);
        out.push('\n');
    }
    Ok(out)
}

/// Suma un paquete al `nombres.txt` del usuario. Lo que ya existe (misma palabra, con o sin
/// tilde) no se toca: el usuario manda.
pub fn merge_into(existing: &str, pack: &Pack) -> Result<Merged, PackError> {
    let mine = Names::parse_user(existing).map_err(PackError::Body)?;
    let theirs = Names::parse_user(&pack.body).map_err(PackError::Body)?;
    let mut fresh: Vec<String> = Vec::new();
    let mut skipped = 0;
    for (key, e) in theirs.entries() {
        if mine.get_key(key).is_some() {
            skipped += 1;
        } else {
            fresh.push(line_of(key, &e.form, e.keep));
        }
    }
    fresh.sort();
    let added = fresh.len();
    let mut text = existing.to_string();
    if added > 0 {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!(
            "\n# --- Paquete: {} ---\n",
            pack.name.replace('\n', " ")
        ));
        for l in fresh {
            text.push_str(&l);
            text.push('\n');
        }
    }
    Ok(Merged {
        text,
        added,
        skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACK: &str = "# esgram-pack 1\n# nombre: Medicina\n# idioma: es-419\n# descripción: Clínica\n# --\nBradicardia\nhipertension -> hipertensión\n";

    #[test]
    fn lee_la_cabecera_y_valida_el_cuerpo() {
        let p = parse_pack(PACK).unwrap();
        assert_eq!(p.name, "Medicina");
        assert_eq!(p.description, "Clínica");
        assert_eq!(p.entries, 2);
        assert!(p.body.contains("hipertension"));
    }

    #[test]
    fn rechaza_lo_que_no_es_un_paquete() {
        assert_eq!(parse_pack("hola\n"), Err(PackError::NotAPack));
        assert_eq!(parse_pack(""), Err(PackError::NotAPack));
        assert!(matches!(
            parse_pack("# esgram-pack 9\n# nombre: x\n"),
            Err(PackError::Version(9))
        ));
        assert_eq!(
            parse_pack("# esgram-pack 1\nHola\n"),
            Err(PackError::NoName)
        );
        assert!(matches!(
            parse_pack("# esgram-pack 1\n# nombre: x\n# idioma: en-US\n"),
            Err(PackError::Language(_))
        ));
        assert!(matches!(
            parse_pack("# esgram-pack 1\n# nombre: x\n# --\nmal-formado\n"),
            Err(PackError::Body(_))
        ));
    }

    #[test]
    fn exportar_e_importar_da_lo_mismo() {
        let mine = "Martínez\njose -> José\nOscar\n";
        let text = export_pack("Mis nombres", "Los míos", mine).unwrap();
        let back = parse_pack(&text).unwrap();
        assert_eq!(back.name, "Mis nombres");
        assert_eq!(back.entries, 3);
        let a = Names::parse_user(mine).unwrap();
        let b = Names::parse_user(&back.body).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn importar_suma_y_no_pisa_lo_del_usuario() {
        let pack = parse_pack(PACK).unwrap();
        let existing = "hipertension -> hipertensión\nOscar\n";
        let m = merge_into(existing, &pack).unwrap();
        assert_eq!((m.added, m.skipped), (1, 1));
        assert!(m.text.starts_with(existing));
        assert!(m.text.contains("Paquete: Medicina"));
        let n = Names::parse_user(&m.text).unwrap();
        assert_eq!(n.len(), 3);
        // Importar dos veces no repite nada.
        let again = merge_into(&m.text, &pack).unwrap();
        assert_eq!((again.added, again.skipped), (0, 2));
        assert_eq!(again.text, m.text);
    }

    #[test]
    fn el_paquete_de_ejemplo_es_valido() {
        let p = parse_pack(include_str!("../../../data/packs/ejemplo-medico.esgpack")).unwrap();
        assert_eq!(p.entries, 5);
    }

    #[test]
    fn un_paquete_vacio_no_cambia_nada() {
        let p = parse_pack("# esgram-pack 1\n# nombre: Vacío\n# --\n").unwrap();
        let m = merge_into("Oscar\n", &p).unwrap();
        assert_eq!((m.added, m.skipped, m.text.as_str()), (0, 0, "Oscar\n"));
    }

    #[test]
    fn el_paquete_es_un_nombres_txt_valido() {
        assert!(
            Names::parse_user(PACK).is_ok(),
            "la cabecera son comentarios"
        );
    }
}
