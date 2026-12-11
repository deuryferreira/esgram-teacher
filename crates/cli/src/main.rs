//! `esgram-cli`: demostración y diagnóstico del motor sin tocar el sistema operativo.
//!
//! ```text
//! esgram-cli corregir "la informacion del camion"
//! esgram-cli consultar publico
//! opciones: --dict <archivo.esgdict>   (por defecto data/build/es-419.esgdict)
//!           --toy                        (diccionario de juguete embebido)
//!           --retro                      (abrir ¿ ¡ al escribir ? !)
//! ```

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use esgram_dictionary::{Dictionary, Overrides};
use esgram_engine::{Engine, EngineConfig, sim::Screen};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut dict_path = PathBuf::from("data/build/es-419.esgdict");
    let mut toy = false;
    let mut config = EngineConfig::default();
    let mut positional = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dict" => dict_path = args.next().ok_or("falta la ruta de --dict")?.into(),
            "--toy" => toy = true,
            "--retro" => config.retro_open = true,
            _ => positional.push(arg),
        }
    }
    let [command, text] = positional.as_slice() else {
        return Err(usage());
    };

    let dictionary = if toy {
        Dictionary::toy_es()
    } else {
        let started = Instant::now();
        let dict = Dictionary::load(&dict_path)
            .map(|d| d.with_overrides(Overrides::builtin_es_419()))
            .map_err(|e| {
                format!("{e}\n  genera el diccionario con: esgram-dict fetch && esgram-dict build")
            })?;
        eprintln!("(diccionario cargado en {:.0?})", started.elapsed());
        dict
    };

    match command.as_str() {
        "corregir" => {
            println!("{}", correct_text(dictionary, text, config));
            Ok(())
        }
        "consultar" => {
            println!("{:?}", dictionary.lookup(text));
            for form in dictionary.forms(text) {
                println!("  {:<20} rango {}", form.text, form.rank);
            }
            println!("  ciclo del atajo: {:?}", dictionary.cycle_forms(text));
            Ok(())
        }
        other => Err(format!("comando desconocido: {other}\n{}", usage())),
    }
}

fn usage() -> String {
    "uso: esgram-cli <corregir|consultar> \"texto\" [--dict archivo] [--toy] [--retro]".into()
}

/// Simula que el usuario teclea `text` en una aplicación y aplica las ediciones del motor.
fn correct_text(dictionary: Dictionary, text: &str, config: EngineConfig) -> String {
    let mut engine = Engine::with_config(dictionary, config);
    let mut screen = Screen::new();
    // Un espacio final fuerza el cierre de la última palabra; se quita al terminar.
    for c in text.chars().chain([' ']) {
        screen.type_char(&mut engine, c);
    }
    let mut out = screen.text();
    out.pop();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrige_frase_conservando_puntuacion_y_mayusculas() {
        let out = correct_text(
            Dictionary::toy_es(),
            "La informacion del camion, ACCION.",
            EngineConfig::default(),
        );
        assert_eq!(out, "La información del camión, ACCIÓN.");
    }

    #[test]
    fn apertura_retroactiva_opcional() {
        let retro = EngineConfig {
            retro_open: true,
            ..EngineConfig::default()
        };
        let out = correct_text(Dictionary::toy_es(), "como estas?", retro);
        assert_eq!(out, "¿cómo estás?");
    }

    #[test]
    fn texto_sin_errores_queda_igual() {
        let out = correct_text(
            Dictionary::toy_es(),
            "la casa esta bien",
            EngineConfig::default(),
        );
        assert_eq!(out, "la casa esta bien");
    }
}
