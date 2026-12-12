//! Con la detección de idioma activa y los dos diccionarios reales, las baterías de frases de
//! cada idioma no cambian: la detección no debe provocar ningún falso positivo en texto normal.
//! Se omite (con aviso) si faltan los índices en `data/build/`.

use std::path::PathBuf;

use esgram_dictionary::{Dictionary, Language, Overrides};
use esgram_engine::{Engine, EngineConfig, TyposMode, sim};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn engine(default: Language, config: EngineConfig) -> Option<Engine> {
    let es = repo("data/build/es-419.esgdict");
    let en = repo("data/build/en-US.esgdict");
    if !es.exists() || !en.exists() {
        eprintln!("AVISO: faltan los índices es-419/en-US; prueba omitida");
        return None;
    }
    let es = Dictionary::load(&es)
        .unwrap()
        .with_overrides(Overrides::builtin_es_419());
    let en = Dictionary::load(&en)
        .unwrap()
        .with_language(Language::EnUs)
        .with_overrides(Overrides::builtin_en_us());
    let (first, second) = match default {
        Language::Es419 => (es, en),
        Language::EnUs => (en, es),
    };
    let mut e = Engine::with_config(first, config);
    e.add_dictionary(second);
    e.set_detect(true);
    Some(e)
}

fn battery(file: &str, default: Language, config: EngineConfig) {
    let cases = std::fs::read_to_string(repo(file)).unwrap();
    let mut failures = Vec::new();
    let mut total = 0;
    for line in cases
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let (input, expected) = line.split_once('\t').expect("línea sin TAB");
        let expected = expected.replace("\\n", "\n").replace("{enter}", "\n");
        let Some(mut e) = engine(default, config) else {
            return;
        };
        let actual = sim::run_script(&mut e, input).matching(&expected);
        total += 1;
        if actual != expected {
            failures.push(format!(
                "  {input:?}\n      esperado {expected:?}\n      obtenido {actual:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{file}: {} de {total} frases cambian con la detección:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("{file}: {total} casos OK con detección");
}

#[test]
fn las_frases_en_espanol_no_cambian_con_la_deteccion() {
    let off = EngineConfig {
        typos: TyposMode::Off,
        auto_close: false,
        retro_open: false,
    };
    battery("data/es-419/frases.tsv", Language::Es419, off);
    battery(
        "data/es-419/frases_retro.tsv",
        Language::Es419,
        EngineConfig {
            retro_open: true,
            ..off
        },
    );
}

#[test]
fn las_frases_en_ingles_no_cambian_con_la_deteccion() {
    let on = EngineConfig {
        typos: TyposMode::Auto,
        auto_close: true,
        retro_open: true,
    };
    battery("data/en-US/frases.tsv", Language::EnUs, on);
}

#[test]
fn how_are_you_en_modo_espanol_no_recibe_apertura() {
    let config = EngineConfig {
        retro_open: true,
        ..EngineConfig::default()
    };
    let Some(mut e) = engine(Language::Es419, config) else {
        return;
    };
    let out = sim::run_script(&mut e, "how are you? ").matching("how are you? ");
    assert_eq!(out, "how are you? ");
    assert_eq!(e.language(), Language::EnUs);
}
