//! Nombres propios y apellidos (S12.5).
//!
//! Dos fuentes con el mismo tipo:
//! - **Lista curada** (`data/es-419/nombres.tsv`, generada de Wikidata/CC0 por `esgram-dict
//!   names`): `clave <TAB> forma <TAB> auto|ciclo`. Solo corrige sola con las salvaguardas de
//!   [`crate::Dictionary::lookup`].
//! - **Archivo del usuario** (`nombres.txt`): una palabra por línea. `Martínez` (esa forma),
//!   `jose → José` (también `->`) o `Jose` (sin tilde: respetar tal cual). Manda sobre todo.
//!
//! Las claves van en minúsculas y sin tildes.

use std::collections::HashMap;
use std::fmt;

use crate::strip_accents;

/// Lista curada embebida (datos CC0 de Wikidata, ver `LICENSES.md`).
const BUILTIN_ES_419: &str = include_str!("../../../data/es-419/nombres.tsv");

/// Una entrada: la forma correcta (con mayúscula inicial) y qué hacer con ella.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameEntry {
    pub form: String,
    /// Curada: puede corregir sola. Usuario: siempre.
    pub auto: bool,
    /// Usuario: la forma no lleva tilde, así que solo significa «respetar tal cual».
    pub keep: bool,
}

/// Qué hacer con una palabra del archivo del usuario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    Keep,
    Fix(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamesError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for NamesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "nombres, línea {}: {}", self.line, self.message)
    }
}

impl std::error::Error for NamesError {}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    map: HashMap<String, NameEntry>,
}

fn key_of(word: &str) -> String {
    strip_accents(&word.to_lowercase())
}

fn is_word(w: &str) -> bool {
    !w.is_empty() && w.chars().all(char::is_alphabetic)
}

impl Names {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn builtin_es_419() -> Self {
        Self::parse_curated(BUILTIN_ES_419).expect("nombres.tsv embebido debe ser válido")
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Las entradas (clave sin tildes en minúscula, entrada).
    pub fn entries(&self) -> impl Iterator<Item = (&str, &NameEntry)> {
        self.map.iter().map(|(k, e)| (k.as_str(), e))
    }

    /// Busca por clave ya normalizada (minúscula, sin tildes).
    pub fn get_key(&self, key: &str) -> Option<&NameEntry> {
        self.map.get(key)
    }

    pub fn get(&self, typed: &str) -> Option<&NameEntry> {
        if self.map.is_empty() {
            return None;
        }
        self.map.get(&key_of(typed))
    }

    /// Formato curado: `clave<TAB>forma<TAB>auto|ciclo` (`#` comenta).
    pub fn parse_curated(text: &str) -> Result<Self, NamesError> {
        let mut map = HashMap::new();
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            let content = raw.trim();
            if content.is_empty() || content.starts_with('#') {
                continue;
            }
            let err = |message: String| NamesError { line, message };
            let cols: Vec<&str> = content.split('\t').map(str::trim).collect();
            let [key, form, mode] = cols.as_slice() else {
                return Err(err("se esperan 3 columnas: clave, forma, auto|ciclo".into()));
            };
            let auto = match *mode {
                "auto" => true,
                "ciclo" => false,
                other => return Err(err(format!("modo desconocido `{other}`"))),
            };
            if !is_word(form) || key_of(form) != *key {
                return Err(err(format!("`{form}` no coincide con la clave `{key}`")));
            }
            let entry = NameEntry {
                form: (*form).to_string(),
                auto,
                keep: false,
            };
            if map.insert((*key).to_string(), entry).is_some() {
                return Err(err(format!("`{key}` repetida")));
            }
        }
        Ok(Self { map })
    }

    /// Formato del usuario (`nombres.txt`). Tolera un BOM inicial.
    pub fn parse_user(text: &str) -> Result<Self, NamesError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut map: HashMap<String, NameEntry> = HashMap::new();
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            let content = raw.split('#').next().unwrap_or("").trim();
            if content.is_empty() {
                continue;
            }
            let err = |message: String| NamesError { line, message };
            let pairs: Vec<(String, String)> = if let Some((l, r)) =
                content.split_once('→').or_else(|| content.split_once("->"))
            {
                vec![(l.trim().to_string(), r.trim().to_string())]
            } else {
                content
                    .split_whitespace()
                    .map(|w| (w.to_string(), w.to_string()))
                    .collect()
            };
            for (typed, form) in pairs {
                if !is_word(&typed) || !is_word(&form) {
                    return Err(err(format!(
                        "`{content}`: una palabra por entrada, solo letras (sin guiones ni apóstrofos)"
                    )));
                }
                if key_of(&typed) != key_of(&form) {
                    return Err(err(format!(
                        "`{typed} → {form}`: deben ser la misma palabra salvo tildes y mayúsculas"
                    )));
                }
                let keep = form == strip_accents(&form);
                let entry = NameEntry {
                    form,
                    auto: true,
                    keep,
                };
                if map.insert(key_of(&typed), entry).is_some() {
                    return Err(err(format!("`{typed}` repetida")));
                }
            }
        }
        Ok(Self { map })
    }

    /// Resolución para el archivo del usuario: respeta lo ya tildado y aplica la forma del
    /// archivo aunque se teclee en minúscula (`TODO MAYÚSCULAS` se conserva).
    pub fn resolve_user(&self, typed: &str) -> Option<Resolved> {
        let entry = self.get(typed)?;
        if entry.keep || strip_accents(typed) != typed {
            return Some(Resolved::Keep);
        }
        let letters = typed.chars().filter(|c| c.is_alphabetic()).count();
        let fixed = if letters > 1 && typed.chars().all(char::is_uppercase) {
            entry.form.to_uppercase()
        } else {
            entry.form.clone()
        };
        Some(Resolved::Fix(fixed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curada_basica_y_errores() {
        let n = Names::parse_curated("jose\tJosé\tauto\ntomas\tTomás\tciclo\n").unwrap();
        assert!(n.get("JOSE").unwrap().auto);
        assert!(!n.get("Tomas").unwrap().auto);
        assert!(n.get("pedro").is_none());
        let e = Names::parse_curated("# c\njose\tJosé\tauto\njose\tJosé\tauto\n").unwrap_err();
        assert_eq!(e.line, 3);
        assert!(Names::parse_curated("jose\tJosé\tquizá\n").is_err());
        assert!(Names::parse_curated("jose\tJuan\tauto\n").is_err());
    }

    #[test]
    fn usuario_tres_formatos_y_mayusculas() {
        let n = Names::parse_user(
            "\u{feff}# mis nombres\nMartínez\njose → José\nOscar  # sin tilde\nMaría Luisa\n",
        )
        .unwrap();
        assert_eq!(
            n.resolve_user("martinez"),
            Some(Resolved::Fix("Martínez".into()))
        );
        assert_eq!(
            n.resolve_user("MARTINEZ"),
            Some(Resolved::Fix("MARTÍNEZ".into()))
        );
        assert_eq!(n.resolve_user("Jose"), Some(Resolved::Fix("José".into())));
        assert_eq!(n.resolve_user("Oscar"), Some(Resolved::Keep));
        assert_eq!(n.resolve_user("Martínez"), Some(Resolved::Keep));
        assert_eq!(n.resolve_user("luisa"), Some(Resolved::Keep));
        assert!(n.get("maria").is_some() && n.get("luisa").is_some());
        assert!(n.resolve_user("pedro").is_none());
    }

    #[test]
    fn usuario_errores_con_linea() {
        let e = Names::parse_user("Ana\nO'Higgins\n").unwrap_err();
        assert_eq!(e.line, 2);
        let e = Names::parse_user("jose → Juan\n").unwrap_err();
        assert!(e.message.contains("misma palabra"));
        assert_eq!(Names::parse_user("Ana\nana\n").unwrap_err().line, 2);
        assert!(Names::parse_user("Ana-María\n").is_err());
    }
}
