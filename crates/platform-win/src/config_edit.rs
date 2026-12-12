//! Edición de `config.toml` conservando comentarios y orden (S15). Lo usa la ventana de
//! ajustes: manda un parche (ruta + valor), este módulo lo aplica al texto y lo valida con
//! [`config::parse`], que sigue siendo la única fuente de verdad.

use serde::Deserialize;
use toml_edit::{Array, DocumentMut, Item, Table, Value as TomlValue};

use crate::config::{self, ConfigError};

/// Valor de un cambio. JSON `true`, `6`, `"auto"` o `["code.exe"]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Str(String),
    List(Vec<String>),
}

/// Un cambio: `path = ["engine", "auto_close"]`, `value = true`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Change {
    pub path: Vec<String>,
    pub value: Value,
}

/// Únicas rutas que la UI puede escribir.
const ALLOWED: &[(&str, &str)] = &[
    ("engine", "autocorrect"),
    ("engine", "retro_open"),
    ("engine", "auto_close"),
    ("engine", "inject_pace_ms"),
    ("hotkeys", "correct"),
    ("hotkeys", "undo"),
    ("hotkeys", "toggle"),
    ("exclusions", "apps"),
    ("exclusions", "remove"),
    ("startup", "enabled"),
    ("effects", "enabled"),
    ("effects", "style"),
    ("privacy", "learn"),
    ("typos", "mode"),
    ("learning", "apply"),
    ("learning", "exceptions_after"),
    ("learning", "known_after"),
    ("learning", "known_min_days"),
    ("learning", "personal_order"),
    ("learning", "context_order"),
    ("learning", "context_auto"),
    ("learning", "context_after"),
];

fn invalid(msg: impl Into<String>) -> ConfigError {
    ConfigError::Invalid(msg.into())
}

fn to_toml(value: &Value) -> TomlValue {
    match value {
        Value::Bool(b) => TomlValue::from(*b),
        Value::Int(n) => TomlValue::from(*n),
        Value::Str(s) => TomlValue::from(s.as_str()),
        Value::List(items) => {
            let mut a = Array::new();
            for i in items {
                a.push(i.as_str());
            }
            TomlValue::Array(a)
        }
    }
}

/// Aplica el parche al texto y devuelve el texto nuevo, ya validado. Si algo falla no hay
/// efecto: el llamador sigue teniendo el texto original.
pub fn apply_patch(text: &str, patch: &[Change]) -> Result<String, ConfigError> {
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| ConfigError::Syntax(e.to_string()))?;
    for change in patch {
        let [table, key] = change.path.as_slice() else {
            return Err(invalid("ruta de configuración no válida"));
        };
        if !ALLOWED.contains(&(table.as_str(), key.as_str())) {
            return Err(invalid(format!(
                "«{table}.{key}» no se puede cambiar desde aquí"
            )));
        }
        let entry = doc
            .entry(table)
            .or_insert_with(|| Item::Table(Table::new()));
        let t = entry
            .as_table_mut()
            .ok_or_else(|| invalid(format!("[{table}] no es una tabla")))?;
        let mut new = to_toml(&change.value);
        if let Some(old) = t.get(key).and_then(Item::as_value) {
            *new.decor_mut() = old.decor().clone(); // conserva el comentario de la línea
        }
        if let Some(item) = t.get_mut(key) {
            *item = Item::Value(new); // en su sitio: se conserva el alineado de la clave
        } else {
            t.insert(key, Item::Value(new));
        }
    }
    let out = doc.to_string();
    config::parse(&out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT_TOML;

    fn ch(table: &str, key: &str, value: Value) -> Change {
        Change {
            path: vec![table.into(), key.into()],
            value,
        }
    }

    #[test]
    fn conserva_comentarios_y_orden() {
        let out = apply_patch(
            DEFAULT_TOML,
            &[ch("engine", "auto_close", Value::Bool(true))],
        )
        .unwrap();
        assert!(
            out.contains("auto_close  = true  # «¿» o «¡» inserta también el cierre"),
            "{out}"
        );
        assert_eq!(out.lines().count(), DEFAULT_TOML.lines().count());
        assert!(out.starts_with("# ESGRAM: este archivo se recarga solo"));
        assert!(config::parse(&out).unwrap().auto_close);
    }

    #[test]
    fn ida_y_vuelta_sin_cambios() {
        let a = apply_patch(
            DEFAULT_TOML,
            &[ch("engine", "auto_close", Value::Bool(true))],
        )
        .unwrap();
        let b = apply_patch(&a, &[ch("engine", "auto_close", Value::Bool(false))]).unwrap();
        assert_eq!(b, DEFAULT_TOML);
    }

    #[test]
    fn crea_la_tabla_si_falta_y_escribe_listas() {
        let out = apply_patch(
            "version = 1\n",
            &[
                ch("typos", "mode", Value::Str("auto".into())),
                ch("exclusions", "apps", Value::List(vec!["code.exe".into()])),
            ],
        )
        .unwrap();
        let c = config::parse(&out).unwrap();
        assert_eq!(c.typos, esgram_engine::TyposMode::Auto);
        assert_eq!(c.exclusion_apps, ["code.exe"]);
    }

    #[test]
    fn acepta_crlf_y_conserva_los_comentarios() {
        let crlf = DEFAULT_TOML.replace('\n', "\r\n");
        let out = apply_patch(&crlf, &[ch("engine", "retro_open", Value::Bool(false))]).unwrap();
        assert!(out.contains("# estado al iniciar"));
        assert!(!config::parse(&out).unwrap().retro_open);
    }

    #[test]
    fn rechaza_lo_invalido_sin_escribir() {
        let bad = [
            ch("learning", "known_after", Value::Int(50)),
            ch("hotkeys", "correct", Value::Str("Ctrl+Alt+X".into())),
            ch("engine", "auto_close", Value::Int(3)),
            ch("typos", "mode", Value::Str("si".into())),
            ch("effects", "style", Value::Str("neon".into())),
        ];
        for c in bad {
            assert!(
                apply_patch(DEFAULT_TOML, std::slice::from_ref(&c)).is_err(),
                "{c:?}"
            );
        }
    }

    #[test]
    fn rechaza_atajos_duplicados_y_rutas_fuera_de_la_lista() {
        let dup = ch("hotkeys", "undo", Value::Str("Ctrl+Shift+Space".into()));
        assert!(apply_patch(DEFAULT_TOML, &[dup]).is_err());
        let ruta = ch("engine", "version", Value::Int(2));
        assert!(apply_patch(DEFAULT_TOML, &[ruta]).is_err());
        let larga = Change {
            path: vec!["engine".into()],
            value: Value::Bool(true),
        };
        assert!(apply_patch(DEFAULT_TOML, &[larga]).is_err());
        assert!(apply_patch("[engine\n", &[]).is_err(), "sintaxis rota");
    }

    #[test]
    fn un_atajo_vacio_lo_desactiva() {
        let out = apply_patch(
            DEFAULT_TOML,
            &[ch("hotkeys", "toggle", Value::Str(String::new()))],
        )
        .unwrap();
        assert_eq!(config::parse(&out).unwrap().hotkeys.len(), 2);
    }
}
