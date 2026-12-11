//! Consistencia de `data/es-419/overrides.tsv` con el diccionario real.
//! Se omite (con aviso) si no se ha generado `data/build/es-419.esgdict`.

use std::path::PathBuf;

use esgram_dictionary::{Dictionary, Lookup, Overrides, Rule};

fn load() -> Option<Dictionary> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/build/es-419.esgdict");
    match Dictionary::load(&path) {
        Ok(dict) => Some(dict),
        Err(_) => {
            eprintln!("AVISO: falta {path:?}; prueba omitida");
            None
        }
    }
}

#[test]
fn cada_forma_curada_existe_en_el_lexico() {
    let Some(base) = load() else { return };
    let mut problems = Vec::new();
    for (key, rule) in Overrides::builtin_es_419().iter() {
        let valid: Vec<String> = base
            .forms(key)
            .into_iter()
            .map(|f| f.text.to_lowercase())
            .collect();
        let forms: Vec<&String> = match rule {
            Rule::Auto(f) => vec![f],
            Rule::Cycle(fs) => fs.iter().collect(),
            Rule::Never => vec![],
        };
        for form in forms {
            if !valid.contains(form) {
                problems.push(format!("`{key}`: `{form}` no está en el léxico {valid:?}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "formas curadas inexistentes:\n  {}",
        problems.join("\n  ")
    );
}

#[test]
fn las_reglas_auto_no_son_redundantes() {
    // Si la base ya autocorrige a la misma forma, la entrada `auto` sobra: se avisa (no falla).
    let Some(base) = load() else { return };
    for (key, rule) in Overrides::builtin_es_419().iter() {
        if let Rule::Auto(form) = rule
            && base.lookup(key) == Lookup::Unambiguous(form.clone())
        {
            eprintln!(
                "AVISO: `{key}` → `{form}` ya lo hace la base; la entrada `auto` es redundante"
            );
        }
    }
}
