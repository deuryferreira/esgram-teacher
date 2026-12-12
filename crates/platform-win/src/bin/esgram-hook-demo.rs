//! Demo de S6: imprime en consola los eventos y las palabras que escribes en cualquier app.
//!
//! Es un registrador de teclado **solo local**: no escribe a disco ni envía nada. No modifica
//! lo que escribes (el hook es de solo lectura). Termina con Ctrl+C.
//!
//! Uso: `cargo run -p esgram-platform-win --bin esgram-hook-demo [-- --quiet]`

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use esgram_engine::InputEvent;
    use esgram_platform_win::echo::WordEcho;

    let quiet = std::env::args().any(|a| a == "--quiet");
    let mut hook = match esgram_platform_win::start() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("error: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    println!("ESGRAM hook activo. Escribe en el Bloc de notas; Ctrl+C aquí para salir.");
    let mut echo = WordEcho::default();
    while let Some(ev) = hook.recv() {
        if !quiet {
            println!("ev: {ev:?}");
        }
        let was_reset = matches!(ev, InputEvent::Reset | InputEvent::ResetAtStart);
        if let Some(word) = echo.feed(ev) {
            println!("palabra: «{word}»");
        }
        if was_reset {
            println!("[reset]");
        }
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("esgram-hook-demo solo funciona en Windows");
    std::process::ExitCode::FAILURE
}
