//! Frases reales en inglés con el diccionario en-US completo y sus excepciones curadas.
//! Se omite (con aviso) si no se ha generado `data/build/en-US.esgdict`.

use std::path::PathBuf;

use esgram_dictionary::{Dictionary, Language, Overrides};
use esgram_engine::{Engine, EngineConfig, TyposMode, sim};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

#[test]
fn frases_en_us() {
    let dict_path = repo("data/build/en-US.esgdict");
    if !dict_path.exists() {
        eprintln!("AVISO: falta {dict_path:?}; frases en-US omitidas");
        return;
    }
    let cases = std::fs::read_to_string(repo("data/en-US/frases.tsv")).unwrap();
    let mut failures = Vec::new();
    let mut total = 0;
    for line in cases
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let (input, expected) = line.split_once('\t').expect("línea sin TAB");
        let dict = Dictionary::load(&dict_path)
            .unwrap()
            .with_language(Language::EnUs)
            .with_overrides(Overrides::builtin_en_us());
        // Se piden `¿¡` y typos a propósito: el motor debe ignorarlos fuera de es-419.
        let config = EngineConfig {
            typos: TyposMode::Auto,
            auto_close: true,
            retro_open: true,
        };
        let mut engine = Engine::with_config(dict, config);
        let actual = sim::run_script(&mut engine, input).matching(expected);
        total += 1;
        if actual != expected {
            failures.push(format!(
                "  {input:?}\n      esperado {expected:?}\n      obtenido {actual:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} de {total} frases fallan:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("frases en-US: {total} casos OK");
}
