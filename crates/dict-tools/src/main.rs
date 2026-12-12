//! Herramienta de construcción de diccionarios de ESGRAM (Slice 2).
//!
//! Uso: `esgram-dict <fetch|...> [--root <ruta>]`

mod build;
mod fetch;
mod hunspell;
mod names;

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let mut root = PathBuf::from(".");
    let mut out: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        if arg == "--root" {
            match args.next() {
                Some(path) => root = PathBuf::from(path),
                None => return usage("falta la ruta de --root"),
            }
        } else if arg == "--out" {
            match args.next() {
                Some(path) => out = Some(PathBuf::from(path)),
                None => return usage("falta la ruta de --out"),
            }
        }
    }

    let result = match command.as_deref() {
        Some("fetch") => fetch::run(&root),
        Some("expand") => expand_report(&root),
        Some("names-fetch") => names::fetch(&root),
        Some("names") => names::build(&root),
        Some("build") => {
            let out = out.unwrap_or_else(|| root.join("data/build/es-419.esgdict"));
            build::run(&root, &out)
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
fn expand_report(root: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let dir = root.join("data/build/rla-es");
    let aff = std::fs::read_to_string(dir.join("es.aff"))?;
    let dic = std::fs::read_to_string(dir.join("es.dic"))?;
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
    eprintln!("{problem}\nuso: esgram-dict <fetch|expand|build> [--root <ruta>] [--out <archivo>]");
    ExitCode::FAILURE
}
