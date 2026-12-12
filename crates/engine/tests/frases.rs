//! Baterías de frases reales con el diccionario es-419 completo y las excepciones curadas.
//! Cada archivo de `data/es-419/` fija su propia configuración del motor.
//! Se omiten (con aviso) si no se ha generado `data/build/es-419.esgdict`.

use std::path::PathBuf;

use esgram_dictionary::{Dictionary, Overrides};
use esgram_engine::{Engine, EngineConfig, sim};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

const OFF: EngineConfig = EngineConfig {
    typos: esgram_engine::TyposMode::Off,
    auto_close: false,
    retro_open: false,
};

fn run_suite(file: &str, config: EngineConfig) {
    let dict_path = repo("data/build/es-419.esgdict");
    if !dict_path.exists() {
        eprintln!(
            "AVISO: falta {dict_path:?} (ejecuta `esgram-dict fetch` y `esgram-dict build`); {file} omitido"
        );
        return;
    }
    let cases = std::fs::read_to_string(repo(&format!("data/es-419/{file}"))).unwrap();

    let mut failures = Vec::new();
    let mut total = 0;
    for line in cases
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let (input, expected) = line.split_once('\t').expect("línea sin TAB");
        let expected = expected.replace("\\n", "\n").replace("{enter}", "\n");
        let dict = Dictionary::load(&dict_path)
            .unwrap()
            .with_overrides(Overrides::builtin_es_419());
        let mut engine = Engine::with_config(dict, config);
        let actual = sim::run_script(&mut engine, input).matching(&expected);
        total += 1;
        if actual != expected {
            failures.push(format!(
                "  {input:?}\n      esperado {expected:?}\n      obtenido {actual:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{file}: {} de {total} frases fallan:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("{file}: {total} casos OK");
}

#[test]
fn frases_reales() {
    run_suite("frases.tsv", OFF);
}

#[test]
fn frases_apertura_retroactiva() {
    run_suite(
        "frases_retro.tsv",
        EngineConfig {
            typos: esgram_engine::TyposMode::Off,
            retro_open: true,
            ..OFF
        },
    );
}

#[test]
fn frases_autocierre() {
    run_suite(
        "frases_autocierre.tsv",
        EngineConfig {
            typos: esgram_engine::TyposMode::Off,
            auto_close: true,
            ..OFF
        },
    );
}

#[test]
fn frases_ambas_opciones() {
    run_suite(
        "frases_ambas.tsv",
        EngineConfig {
            typos: esgram_engine::TyposMode::Off,
            auto_close: true,
            retro_open: true,
        },
    );
}

/// Con los typos en `auto` las frases reales no cambian: sin falsos positivos en lo cotidiano.
#[test]
fn frases_reales_con_typos_en_auto() {
    run_suite(
        "frases.tsv",
        EngineConfig {
            typos: esgram_engine::TyposMode::Auto,
            ..OFF
        },
    );
}
