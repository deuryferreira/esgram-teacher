//! Herramienta de construcción de diccionarios de ESGRAM (Slice 2).
//!
//! Uso: `esgram-dict <fetch|build|...> [--lang es-419|en-US] [--root <ruta>] [--out <archivo>]`

mod build;
mod fetch;
mod hunspell;
mod lang;
mod names;

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let mut root = PathBuf::from(".");
    let mut out: Option<PathBuf> = None;
    let mut lang_code = String::from("es-419");
    while let Some(arg) = args.next() {
        if arg == "--root" {
            match args.next() {
                Some(path) => root = PathBuf::from(path),
                None => return usage("falta la ruta de --root"),
            }
        } else if arg == "--lang" {
            match args.next() {
                Some(code) => lang_code = code,
                None => return usage("falta el código de --lang"),
            }
        } else if arg == "--out" {
            match args.next() {
                Some(path) => out = Some(PathBuf::from(path)),
                None => return usage("falta la ruta de --out"),
            }
        }
    }

    let spec = match lang::Spec::find(&lang_code) {
        Ok(spec) => spec,
        Err(e) => return usage(&e),
    };
    let names_only_es = |run: fn(&std::path::Path) -> Result<(), Box<dyn std::error::Error>>| {
        if spec.language == esgram_dictionary::Language::Es419 {
            run(&root)
        } else {
            Err("los nombres propios solo existen para es-419".into())
        }
    };

    let result = match command.as_deref() {
        Some("fetch") => fetch::run(&root, &spec),
        Some("expand") => expand_report(&root, &spec),
        Some("names-fetch") => names_only_es(names::fetch),
        Some("names") => names_only_es(names::build),
        Some("build") => {
            let out = out.unwrap_or_else(|| root.join(spec.default_out()));
            build::run(&root, &out, &spec)
        }
        Some(other) => return usage(&format!("comando desconocido: {other}")),
        None => return usage("falta el comando"),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Expande el léxico RLA-ES y muestra estadísticas (diagnóstico del paso 3).
fn expand_report(
    root: &std::path::Path,
    spec: &lang::Spec,
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = root.join("data/build");
    let aff = std::fs::read_to_string(dir.join(spec.aff))?;
    let dic = std::fs::read_to_string(dir.join(spec.dic))?;
    let started = std::time::Instant::now();
    let h = hunspell::Hunspell::parse(&aff, &dic)?;
    let mut forms = h.expand_all();
    let total = forms.len();
    forms.sort_unstable();
    forms.dedup();
    println!(
        "raíces: {} · formas generadas: {total} · únicas: {} · {:.1?}",
        h.stem_count(),
        forms.len(),
        started.elapsed()
    );
    Ok(())
}

fn usage(problem: &str) -> ExitCode {
    eprintln!(
        "{problem}\nuso: esgram-dict <fetch|expand|build> [--lang es-419|en-US] [--root <ruta>] [--out <archivo>]"
    );
    ExitCode::FAILURE
}
