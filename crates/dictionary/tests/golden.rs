//! Prueba de oro: el diccionario real debe comportarse como dicta `data/es-419/golden.tsv`.
//! Se omite (con aviso) si no se ha generado `data/build/es-419.esgdict`.

use std::path::PathBuf;

use esgram_dictionary::{Dictionary, Lookup, Names, Overrides};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

#[test]
fn diccionario_real_cumple_golden() {
    let dict_path = repo("data/build/es-419.esgdict");
    let Ok(dict) = Dictionary::load(&dict_path).map(|d| {
        d.with_overrides(Overrides::builtin_es_419())
            .with_names(Names::builtin_es_419())
    }) else {
        eprintln!(
            "AVISO: falta {dict_path:?} (ejecuta `esgram-dict fetch` y `esgram-dict build`); prueba omitida"
        );
        return;
    };
    let golden = std::fs::read_to_string(repo("data/es-419/golden.tsv")).unwrap();

    let mut failures = Vec::new();
    let mut total = 0;
    for line in golden
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let (typed, expected) = line.split_once('\t').expect("línea sin TAB en golden.tsv");
        total += 1;
        let actual = match dict.lookup(typed) {
            Lookup::Correct => "=".to_string(),
            Lookup::Unknown => "-".to_string(),
            Lookup::Ambiguous => "~".to_string(),
            Lookup::Unambiguous(fixed) => fixed,
        };
        if actual != expected {
            failures.push(format!(
                "  {typed:<14} esperado `{expected}` pero fue `{actual}`"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} de {total} casos fallan:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("golden: {total} casos OK");
}
