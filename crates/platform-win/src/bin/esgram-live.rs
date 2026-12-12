//! ESGRAM en vivo (S7): corrige tildes mientras escribes en cualquier aplicación.
//!
//! Se traga los delimitadores (espacio, puntuación, Retroceso...) y los reproduce tras la
//! corrección; si algo falla, el teclado vuelve a la normalidad (watchdog y Ctrl+C).
//! Ctrl+Shift+F9 activa o desactiva la corrección. Ctrl+C en esta consola sale.
//! No guarda ni envía nada de lo que escribes.
//!
//! Uso: `cargo run --release -p esgram-platform-win --bin esgram-live -- [--dict ruta]
//! [--no-retro] [--auto-close] [--verbose]`

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    live::run_live()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("esgram-live solo funciona en Windows");
    std::process::ExitCode::FAILURE
}

#[cfg(windows)]
mod live {
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::sync::mpsc::channel;

    use esgram_dictionary::{Dictionary, Overrides};
    use esgram_engine::Engine;
    use esgram_platform_win::config::Config;
    use esgram_platform_win::runner::{Notice, run};
    use esgram_platform_win::{disable_gate, single_instance, start};
    use esgram_store::Writer;
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    unsafe extern "system" fn on_ctrl(_kind: u32) -> i32 {
        disable_gate(); // el teclado vuelve a la normalidad al instante
        0 // FALSE: que el sistema siga con el manejador por defecto (terminar)
    }

    struct Options {
        dict: PathBuf,
        retro: bool,
        auto_close: bool,
        verbose: bool,
        /// Ruta de la base de aprendizaje; `None` = no aprender.
        learn_db: Option<PathBuf>,
    }

    fn parse() -> Options {
        let mut o = Options {
            dict: PathBuf::from("data/build/es-419.esgdict"),
            retro: true,
            auto_close: false,
            verbose: false,
            learn_db: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--dict" => {
                    if let Some(p) = args.next() {
                        o.dict = PathBuf::from(p);
                    }
                }
                "--no-retro" => o.retro = false,
                "--auto-close" => o.auto_close = true,
                "--verbose" => o.verbose = true,
                "--learn" => o.learn_db = esgram_store::default_path(),
                "--learn-db" => o.learn_db = args.next().map(PathBuf::from),
                _ => {}
            }
        }
        o
    }

    pub fn run_live() -> ExitCode {
        let o = parse();
        let Some(_instance) = single_instance() else {
            eprintln!(
                "ESGRAM ya está en ejecución (revisa la bandeja o cierra la otra instancia)."
            );
            return ExitCode::FAILURE;
        };
        let dictionary = match Dictionary::load(&o.dict) {
            Ok(d) => d
                .with_overrides(Overrides::builtin_es_419())
                .with_names(esgram_dictionary::Names::builtin_es_419()),
            Err(e) => {
                eprintln!(
                    "no se pudo cargar el diccionario {:?}: {e}\n\
                     Genéralo con `esgram-dict fetch` y `esgram-dict build`.",
                    o.dict
                );
                return ExitCode::FAILURE;
            }
        };
        let config = Config {
            learn: o.learn_db.is_some(),
            retro_open: o.retro,
            auto_close: o.auto_close,
            ..Config::default()
        };
        let engine = Engine::with_config(dictionary, config.engine_config());
        // SAFETY: `on_ctrl` es un manejador válido `extern "system"` durante todo el proceso.
        unsafe { SetConsoleCtrlHandler(Some(on_ctrl), 1) };
        let hook = match start() {
            Ok(h) => h,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        println!(
            "ESGRAM activo (apertura ¿ retroactiva: {}, autocierre: {}).\n\
             Ctrl+Shift+Espacio corrige/cicla · Ctrl+Shift+Retroceso deshace ·\n\
             Ctrl+Shift+F9 activa/desactiva la autocorrección · Ctrl+C aquí para salir.",
            o.retro, o.auto_close
        );
        let (_tx, rx) = channel();
        let writer = o.learn_db.clone().map(|p| {
            Writer::spawn(p, |e| {
                eprintln!("aviso: no se pudo guardar lo aprendido: {e}")
            })
        });
        let learn = writer.as_ref().map(Writer::handle);
        if let Some(p) = &o.learn_db {
            println!(
                "Aprendizaje activo (solo palabras sueltas) en {}",
                p.display()
            );
        }
        run(
            hook,
            engine,
            config,
            rx,
            o.verbose,
            |n| match n {
                Notice::Toggled(on) => println!(
                    "autocorrección {}",
                    if on { "activada" } else { "desactivada" }
                ),
                Notice::Failsafe => eprintln!(
                    "aviso: el sistema tardó en responder; corrección desactivada (Ctrl+Shift+F9 la reactiva)."
                ),
                Notice::InjectFailed(code) => eprintln!("aviso: SendInput falló (error {code})"),
                Notice::NeedsRestart | Notice::Language(_) => {}
            },
            |_language, record| {
                if o.verbose {
                    println!("aprendizaje: {record:?}");
                }
                if let Some(h) = &learn {
                    h.send(record);
                }
            },
            |effect| {
                if o.verbose {
                    println!("efecto: {effect:?}");
                }
            },
        );
        drop(writer);
        ExitCode::SUCCESS
    }
}
