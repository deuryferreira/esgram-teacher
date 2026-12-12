//! Las excepciones curadas de en-US deben ser coherentes con el léxico real.
//! Se omite (con aviso) si no se ha generado `data/build/en-US.esgdict`.

use std::path::PathBuf;

use esgram_dictionary::{Dictionary, Language, Lookup, Overrides, Rule};

fn load() -> Option<Dictionary> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/build/en-US.esgdict");
    match Dictionary::load(&path) {
        Ok(d) => Some(d.with_language(Language::EnUs)),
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
    for (key, rule) in Overrides::builtin_en_us().iter() {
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
            // Se compara sin mayúsculas: el léxico trae `i` (número romano) y `I'm`, y la regla fija `I`.
            if !valid.contains(&form.to_lowercase()) {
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
fn las_reglas_auto_redundantes_se_avisan() {
    // Si el índice ya autocorrige a la misma forma, la entrada `auto` sobra: se avisa (no falla).
    let Some(base) = load() else { return };
    // `base` no lleva excepciones: es el comportamiento del índice solo.
    for (key, rule) in Overrides::builtin_en_us().iter() {
        if let Rule::Auto(form) = rule
            && base.lookup(key) == Lookup::Unambiguous(form.clone())
        {
            eprintln!("AVISO: `{key}` → `{form}` ya lo hace el índice; `auto` es un seguro");
        }
    }
}
