//! ESGRAM residente: corrector con icono en la bandeja (sin consola). El corrector corre en
//! un hilo propio; este hilo atiende la bandeja y recarga `config.toml`.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod paths;
#[cfg(windows)]
mod tray;

#[cfg(not(windows))]
fn main() {
    eprintln!("esgram solo funciona en Windows");
}

#[cfg(windows)]
fn main() {
    app::run_app();
}

#[cfg(windows)]
mod app {
    use std::path::{Path, PathBuf};
    use std::ptr::null_mut;
    use std::sync::mpsc::channel;

    use esgram_dictionary::{Dictionary, Language, Overrides};
    use esgram_engine::Engine;
    use esgram_platform_win::config::{self, Config, DEFAULT_TOML, NAMES_TEMPLATE};
    use esgram_platform_win::runner::{Control, Notice, run};
    use esgram_platform_win::{disable_gate, single_instance, start, wake};
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    use crate::{autostart, paths, tray};
    use esgram_store::Writer;
    use std::sync::atomic::AtomicBool;

    /// El escritor avisa de un fallo de disco desde su hilo; el runner lo reenvía a la bandeja.
    static LEARN_FAILED: AtomicBool = AtomicBool::new(false);

    fn message_box(text: &str) {
        let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let c: Vec<u16> = "ESGRAM".encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: cadenas UTF-16 terminadas en nul vigentes durante la llamada.
        unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONERROR) };
    }

    /// Lee la config; si no existe la crea con la plantilla. Si es inválida, usa los valores
    /// por defecto y devuelve el error para avisar.
    fn load_config(path: &Path) -> (Config, Option<String>) {
        if !path.exists() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .and_then(|mut f| std::io::Write::write_all(&mut f, DEFAULT_TOML.as_bytes()));
        }
        match std::fs::read_to_string(path) {
            Ok(text) => match config::parse(&text) {
                Ok(c) => (c, None),
                Err(e) => (Config::default(), Some(e.to_string())),
            },
            Err(e) => (Config::default(), Some(format!("no se pudo leer: {e}"))),
        }
    }

    /// Lee `nombres.txt` (lo crea con una plantilla comentada si no existe). Si tiene errores,
    /// arranca sin él y devuelve el aviso.
    fn load_names(path: &Path) -> (esgram_dictionary::Names, Option<String>) {
        if !path.exists() {
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .and_then(|mut f| std::io::Write::write_all(&mut f, NAMES_TEMPLATE.as_bytes()));
        }
        match std::fs::read_to_string(path) {
            Ok(text) => match esgram_dictionary::Names::parse_user(&text) {
                Ok(n) => (n, None),
                Err(e) => (esgram_dictionary::Names::new(), Some(e.to_string())),
            },
            Err(_) => (esgram_dictionary::Names::new(), None),
        }
    }

    const LANGUAGES: [Language; 2] = [Language::Es419, Language::EnUs];

    /// Carga un diccionario con sus excepciones (y los nombres propios curados, solo en es-419).
    fn load_pack(language: Language, path: &Path) -> Result<Dictionary, String> {
        let d = Dictionary::load(path)
            .map_err(|e| e.to_string())?
            .with_language(language);
        Ok(match language {
            Language::Es419 => d
                .with_overrides(Overrides::builtin_es_419())
                .with_names(esgram_dictionary::Names::builtin_es_419()),
            Language::EnUs => d.with_overrides(Overrides::builtin_en_us()),
        })
    }

    /// Carga en segundo plano los demás idiomas instalados y se los pasa al bucle: así se puede
    /// cambiar de idioma sin reiniciar y el arranque no espera. Si falta o falla, se omite.
    fn load_other_languages(
        config: &Config,
        config_dir: &Path,
        tx: &std::sync::mpsc::Sender<Control>,
    ) {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
            .unwrap_or_default();
        for language in LANGUAGES.into_iter().filter(|l| *l != config.language) {
            let candidates = config.dictionary_candidates_for(language, &exe_dir, config_dir);
            let tx = tx.clone();
            let _ = std::thread::Builder::new()
                .name("esgram-dict".into())
                .spawn(move || {
                    if let Some(path) = candidates.iter().find(|p| p.is_file())
                        && let Ok(d) = load_pack(language, path)
                    {
                        let _ = tx.send(Control::AddDictionary(Box::new(d)));
                    }
                });
        }
    }

    fn find_dictionary(config: &Config, config_dir: &Path) -> Result<PathBuf, Vec<PathBuf>> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
            .unwrap_or_default();
        let candidates = config.dictionary_candidates(&exe_dir, config_dir);
        candidates
            .iter()
            .find(|p| p.is_file())
            .cloned()
            .ok_or(candidates)
    }

    /// `--restart-after=<pid>`: esta copia es un reinicio; espera (hasta 15 s) a que la anterior
    /// termine y libere la instancia única y la base de aprendizaje.
    fn wait_for_previous() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        let Some(pid) = std::env::args()
            .find_map(|a| a.strip_prefix("--restart-after=").map(str::to_owned))
            .and_then(|p| p.parse::<u32>().ok())
        else {
            return;
        };
        // SAFETY: se abre un identificador con permiso solo de espera y se cierra siempre.
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                WaitForSingleObject(h, 15_000);
                CloseHandle(h);
            }
        }
    }

    /// `--quit`: pide a la instancia en ejecución que termine (la usa el instalador) y espera
    /// hasta 10 s a que libere la instancia única. Sin instancia, no hace nada.
    fn quit_running() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
        let class: Vec<u16> = "ESGRAM_TRAY\0".encode_utf16().collect();
        // SAFETY: cadena UTF-16 terminada en nul; el HWND se usa al momento.
        unsafe {
            let hwnd = FindWindowW(class.as_ptr(), std::ptr::null());
            if !hwnd.is_null() {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
        for _ in 0..100 {
            if !esgram_platform_win::is_running() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    /// `--autostart-on`: lo usa el instalador. Crea `config.toml` si falta y deja
    /// `[startup] enabled = true`; la clave Run la escribe luego `autostart::sync` al arrancar.
    fn enable_autostart() {
        use esgram_platform_win::config_edit::{self, Change, Value};
        let path = paths::config_path();
        let _ = load_config(&path); // crea la plantilla si no existe
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let patch = [Change {
            path: vec!["startup".into(), "enabled".into()],
            value: Value::Bool(true),
        }];
        if let Ok(new) = config_edit::apply_patch(&text, &patch)
            && new != text
        {
            let _ = std::fs::write(&path, new);
        }
    }

    pub fn run_app() {
        if std::env::args().any(|a| a == "--autostart-on") {
            enable_autostart();
            return;
        }
        if std::env::args().any(|a| a == "--quit") {
            quit_running();
            return;
        }
        wait_for_previous();
        let Some(_instance) = single_instance() else {
            message_box("ESGRAM ya está en ejecución (mira el icono de la bandeja).");
            return;
        };
        // SAFETY: llamada sin punteros; debe hacerse antes de crear ventanas.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        std::panic::set_hook(Box::new(|info| {
            disable_gate(); // un fallo nunca debe dejar el teclado retenido
            message_box(&format!("ESGRAM se detuvo por un error interno:\n{info}"));
        }));

        let config_path = paths::config_path();
        let config_dir = paths::config_dir();
        let (config, config_error) = load_config(&config_path);

        let dict_path = match find_dictionary(&config, &config_dir) {
            Ok(p) => p,
            Err(tried) => {
                let list: Vec<String> = tried.iter().map(|p| p.display().to_string()).collect();
                message_box(&format!(
                    "No se encontró el diccionario {}.\nRutas probadas:\n{}",
                    esgram_platform_win::config::dictionary_file(config.language),
                    list.join("\n")
                ));
                return;
            }
        };
        let dictionary = match load_pack(config.language, &dict_path) {
            Ok(d) => d,
            Err(e) => {
                message_box(&format!("No se pudo cargar {}:\n{e}", dict_path.display()));
                return;
            }
        };
        // `nombres.txt` es de es-419: el motor lo guarda aunque el idioma activo sea otro.
        let names_path = paths::names_path();
        let (user_names, names_error) = load_names(&names_path);
        let mut engine = Engine::with_config(dictionary, config.engine_config());
        engine.set_user_names_for(Language::Es419, std::sync::Arc::new(user_names));
        let hook = match start() {
            Ok(h) => h,
            Err(e) => {
                message_box(&format!("No se pudo instalar el hook de teclado: {e}"));
                return;
            }
        };

        if let Ok(exe) = std::env::current_exe() {
            autostart::sync(config.startup, &exe);
        }

        let (tx, rx) = channel();
        // El escritor del aprendizaje: la base solo se crea cuando hay algo que guardar.
        // Un escritor por idioma, cada uno con su base (`learn.db`, `learn-en-US.db`).
        let writers: Vec<(Language, Writer)> = LANGUAGES
            .into_iter()
            .map(|language| {
                let profile_tx = tx.clone();
                let writer = Writer::spawn_with(
                    paths::learn_path(language),
                    |_| {
                        // El aviso se pide tras crear la ventana (ver más abajo).
                        LEARN_FAILED.store(true, std::sync::atomic::Ordering::SeqCst);
                    },
                    move |learned| {
                        let _ = profile_tx.send(Control::SetProfile(
                            language,
                            std::sync::Arc::new(esgram_platform_win::learn::to_profile(learned)),
                        ));
                    },
                    esgram_platform_win::learn::thresholds(&config.learning),
                );
                (language, writer)
            })
            .collect();
        let learn = esgram_platform_win::learn::LearnHandles::new(
            writers.iter().map(|(l, w)| (*l, w.handle())).collect(),
        );
        load_other_languages(&config, &config_dir, &tx);
        let fx = esgram_desktop::fx::spawn(config.effects);
        let hwnd = tray::create(
            tx,
            learn.clone(),
            fx.clone(),
            config.clone(),
            config_path,
            names_path,
            match (config_error, names_error) {
                (Some(c), Some(n)) => Some(format!("{c}\n{n}")),
                (c, n) => c.or(n),
            },
        );
        let fx_runner = fx.clone();

        let runner = std::thread::spawn(move || {
            run(
                hook,
                engine,
                config,
                rx,
                false,
                |n| {
                    let code = match n {
                        Notice::Toggled(true) => tray::NOTICE_ON,
                        Notice::Toggled(false) => tray::NOTICE_OFF,
                        Notice::Failsafe => tray::NOTICE_FAILSAFE,
                        Notice::InjectFailed(_) => tray::NOTICE_INJECT_FAILED,
                        Notice::NeedsRestart => tray::NOTICE_RESTART,
                        Notice::Language(Language::EnUs) => tray::NOTICE_LANG_EN,
                        Notice::Language(Language::Es419) => tray::NOTICE_LANG_ES,
                    };
                    tray::post(hwnd, tray::WM_NOTICE, code);
                },
                |language, record| {
                    learn.send(language, record);
                    if LEARN_FAILED.swap(false, std::sync::atomic::Ordering::SeqCst) {
                        tray::post(hwnd, tray::WM_NOTICE, tray::NOTICE_LEARN_FAILED);
                    }
                },
                |effect| fx_runner.show(effect),
            );
            tray::post(hwnd, tray::WM_DIED, 0);
        });

        tray::message_loop();

        // Salida limpia: el teclado vuelve a la normalidad, se detiene el corrector.
        disable_gate();
        wake();
        let _ = runner.join();
        fx.shutdown();
        drop(writers); // vacía el lote pendiente y cierra las bases
    }
}
