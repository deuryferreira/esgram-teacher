//! `esgram-cli`: demostración y diagnóstico del motor sin tocar el sistema operativo.
//!
//! ```text
//! esgram-cli corregir "la informacion del camion"
//! esgram-cli consultar publico
//! opciones: --dict <archivo.esgdict>   (por defecto data/build/es-419.esgdict)
//!           --toy                        (diccionario de juguete embebido)
//!           --retro                      (abrir ¿ ¡ al escribir ? !)
//!
//! esgram-cli stats [--db learn.db]         (lo aprendido: solo palabras sueltas)
//! esgram-cli aprendido [--db learn.db]      (excepciones, palabras propias y orden al ciclar)
//! esgram-cli olvidar <palabra> [--db ...]   (olvida lo aprendido de esa palabra)
//! esgram-cli clear [--db learn.db] [--yes] (borra todo lo aprendido)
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
    let mut db: Option<PathBuf> = None;
    let mut yes = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dict" => dict_path = args.next().ok_or("falta la ruta de --dict")?.into(),
            "--toy" => toy = true,
            "--retro" => config.retro_open = true,
            "--db" => db = Some(args.next().ok_or("falta la ruta de --db")?.into()),
            "--yes" => yes = true,
            _ => positional.push(arg),
        }
    }
    let db_path = || {
        db.clone()
            .or_else(esgram_store::default_path)
            .ok_or("no se pudo determinar la ruta de la base (usa --db)")
    };
    if let [command] = positional.as_slice()
        && matches!(command.as_str(), "stats" | "clear" | "aprendido")
    {
        return learned(command, &db_path()?, yes);
    }
    if let [command, word] = positional.as_slice()
        && command == "olvidar"
    {
        return forget(&db_path()?, word);
    }
    let [command, text] = positional.as_slice() else {
        return Err(usage());
    };

    let dictionary = if toy {
        Dictionary::toy_es()
    } else {
        let started = Instant::now();
        let dict = Dictionary::load(&dict_path)
            .map(|d| {
                d.with_overrides(Overrides::builtin_es_419())
                    .with_names(esgram_dictionary::Names::builtin_es_419())
            })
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
    "uso: esgram-cli <corregir|consultar> \"texto\" [--dict archivo] [--toy] [--retro]\n     esgram-cli <stats|aprendido|clear> [--db learn.db] [--yes]\n     esgram-cli olvidar <palabra> [--db learn.db]"
        .into()
}

/// `stats` y `clear` sobre la base de aprendizaje.
fn learned(command: &str, path: &std::path::Path, yes: bool) -> Result<(), String> {
    if !path.exists() {
        println!("No hay nada aprendido todavía ({}).", path.display());
        return Ok(());
    }
    let mut store = esgram_store::Store::open(path).map_err(|e| e.to_string())?;
    if command == "stats" {
        let s = store.stats(20).map_err(|e| e.to_string())?;
        println!("Base: {}", path.display());
        println!(
            "Correcciones distintas: {} (aceptadas {}, deshechas {}) · palabras desconocidas: {}",
            s.corrections, s.accepted, s.undone, s.unknown
        );
        if !s.top_undone.is_empty() {
            println!("Más deshechas:");
            for (typed, fixed, n) in &s.top_undone {
                println!("  {typed} → {fixed}  ×{n}");
            }
        }
        if !s.top_unknown.is_empty() {
            println!("Desconocidas más frecuentes:");
            for (word, n) in &s.top_unknown {
                println!("  {word}  ×{n}");
            }
        }
        return Ok(());
    }
    if command == "aprendido" {
        let l = store
            .learned(&esgram_store::Thresholds::default())
            .map_err(|e| e.to_string())?;
        println!("Excepciones (ya no se autocorrigen):");
        if l.exceptions.is_empty() {
            println!("  —");
        }
        for (typed, fixed) in &l.exceptions {
            println!("  {typed} → {fixed}");
        }
        println!("Palabras tuyas (se respetan):");
        if l.known.is_empty() {
            println!("  —");
        }
        for w in &l.known {
            println!("  {w}");
        }
        println!("Orden personal al ciclar:");
        if l.picks.is_empty() {
            println!("  —");
        }
        for (typed, form, n) in &l.picks {
            println!("  {typed} → {form}  (+{n})");
        }
        println!("Contexto (según la palabra anterior):");
        if l.ctx_order.is_empty() && l.ctx_auto.is_empty() {
            println!("  —");
        }
        for (prev, typed, form, n) in &l.ctx_order {
            let auto = l
                .ctx_auto
                .iter()
                .any(|(p, t, f)| p == prev && t == typed && f == form);
            println!(
                "  {prev} {typed} → {form}  (+{n}{})",
                if auto { ", se autocorrige" } else { "" }
            );
        }
        for (prev, typed, form) in &l.ctx_auto {
            if !l
                .ctx_order
                .iter()
                .any(|(p, t, f, _)| p == prev && t == typed && f == form)
            {
                println!("  {prev} {typed} → {form}  (se autocorrige)");
            }
        }
        println!("(con los umbrales por defecto; los de tu config.toml pueden variar)");
        return Ok(());
    }
    if !yes {
        eprint!("¿Borrar todo lo aprendido en {}? [s/N] ", path.display());
        let mut answer = String::new();
        std::io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        if !matches!(
            answer.trim().to_lowercase().as_str(),
            "s" | "si" | "sí" | "y"
        ) {
            println!("Cancelado.");
            return Ok(());
        }
    }
    store.clear().map_err(|e| e.to_string())?;
    println!("Borrado.");
    Ok(())
}

/// `olvidar <palabra>`: borra lo aprendido de esa palabra (correcciones y desconocida).
fn forget(path: &std::path::Path, word: &str) -> Result<(), String> {
    if !path.exists() {
        println!("No hay nada aprendido todavía ({}).", path.display());
        return Ok(());
    }
    let mut store = esgram_store::Store::open(path).map_err(|e| e.to_string())?;
    let n = store.forget(word).map_err(|e| e.to_string())?;
    println!("Olvidado: {n} registro(s) de «{word}». Se aplica en unos segundos.");
    Ok(())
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
