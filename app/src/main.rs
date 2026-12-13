//! `esgram-settings`: ventana de configuración (Tauri). Es otro proceso que edita `config.toml`;
//! el corrector residente (`esgram`) recarga el archivo solo. El archivo es el contrato.

// Sin consola en release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use esgram_platform_win::config::{self, DEFAULT_TOML};
use esgram_platform_win::config_edit::{self, Change};
use esgram_platform_win::{exclusions, paths};
use serde::Serialize;

type Stamp = (u64, u64);

/// Fecha de modificación (ms) y tamaño: detecta cambios hechos fuera de la ventana.
fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((t.as_millis() as u64, m.len()))
}

/// Escribe `text` en `path` de forma atómica (archivo temporal + renombrar).
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text).map_err(|e| format!("no se pudo escribir: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("no se pudo reemplazar config.toml: {e}")
    })
}

/// Lee `config.toml`; si no existe, lo crea con la plantilla.
fn read_or_create(path: &Path) -> Result<String, String> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        write_atomic(path, DEFAULT_TOML)?;
    }
    std::fs::read_to_string(path).map_err(|e| format!("no se pudo leer config.toml: {e}"))
}

/// Valores efectivos: la plantilla de fábrica con lo que haya en el archivo por encima.
fn effective_values(text: &str) -> serde_json::Value {
    fn merge(base: &mut toml::Table, over: toml::Table) {
        for (k, v) in over {
            match (base.get_mut(&k), v) {
                (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
                (_, v) => {
                    base.insert(k, v);
                }
            }
        }
    }
    let mut base: toml::Table = toml::from_str(DEFAULT_TOML).unwrap_or_default();
    if let Ok(user) = toml::from_str::<toml::Table>(text) {
        merge(&mut base, user);
    }
    serde_json::to_value(base).unwrap_or(serde_json::Value::Null)
}

#[derive(Serialize)]
struct State {
    /// Valores efectivos del archivo (sobre los de fábrica).
    values: serde_json::Value,
    /// `Some(mensaje)` si el archivo no es válido: la UI queda en solo lectura.
    error: Option<String>,
    stamp: Stamp,
    default_exclusions: Vec<String>,
    config_path: String,
    names_path: String,
    learn_path: String,
    version: String,
    /// Idiomas que ESGRAM conoce y si su diccionario está instalado.
    languages: Vec<LanguageInfo>,
}

#[derive(Serialize)]
struct LanguageInfo {
    code: &'static str,
    label: &'static str,
    available: bool,
}

fn languages() -> Vec<LanguageInfo> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    [
        (
            esgram_dictionary::Language::Es419,
            "Español (Latinoamérica)",
        ),
        (esgram_dictionary::Language::EnUs, "English (US)"),
    ]
    .into_iter()
    .map(|(language, label)| {
        let cfg = config::parse(&format!("language = \"{}\"", language.code())).unwrap_or_default();
        let available = cfg
            .dictionary_candidates(&exe_dir, &paths::config_dir())
            .iter()
            .any(|p| p.is_file());
        LanguageInfo {
            code: language.code(),
            label,
            available,
        }
    })
    .collect()
}

fn build_state(path: &Path) -> Result<State, String> {
    let text = read_or_create(path)?;
    Ok(State {
        values: effective_values(&text),
        error: config::parse(&text).err().map(|e| e.to_string()),
        stamp: stamp(path).unwrap_or((0, 0)),
        default_exclusions: exclusions::default_names()
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        config_path: path.display().to_string(),
        names_path: paths::names_path().display().to_string(),
        learn_path: paths::learn_path(current_language()).display().to_string(),
        version: esgram_engine::VERSION.to_string(),
        languages: languages(),
    })
}

/// Idioma de la configuración actual (es-419 si el archivo falta o no es válido).
fn current_language() -> esgram_dictionary::Language {
    std::fs::read_to_string(paths::config_path())
        .ok()
        .and_then(|t| config::parse(&t).ok())
        .map(|c| c.language)
        .unwrap_or_default()
}

#[tauri::command]
fn get_state() -> Result<State, String> {
    build_state(&paths::config_path())
}

/// Aplica un parche. Si el archivo cambió por fuera (`stamp` distinto) o el resultado no es
/// válido, no escribe nada y devuelve el motivo.
#[tauri::command]
fn save(patch: Vec<Change>, stamp_seen: Stamp) -> Result<State, String> {
    let path = paths::config_path();
    if stamp(&path).unwrap_or((0, 0)) != stamp_seen {
        return Err("conflicto: config.toml cambió fuera de esta ventana".into());
    }
    let text = read_or_create(&path)?;
    let new = config_edit::apply_patch(&text, &patch).map_err(|e| e.to_string())?;
    if new != text {
        write_atomic(&path, &new)?;
    }
    build_state(&path)
}

/// Guarda una copia (`config.toml.bak`) y vuelve a los valores de fábrica.
#[tauri::command]
fn reset_defaults() -> Result<State, String> {
    let path = paths::config_path();
    if path.exists() {
        let mut bak = path.as_os_str().to_owned();
        bak.push(".bak");
        let _ = std::fs::copy(&path, PathBuf::from(bak));
    }
    write_atomic(&path, DEFAULT_TOML)?;
    build_state(&path)
}

#[tauri::command]
fn open_config_editor() -> Result<(), String> {
    std::process::Command::new("notepad.exe")
        .arg(paths::config_path())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_config_folder() -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg(paths::config_dir())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct AppInfo {
    exe: String,
    title: String,
}

/// Aplicaciones con ventana visible, para el selector de exclusiones.
#[tauri::command]
fn list_open_apps() -> Vec<AppInfo> {
    esgram_platform_win::open_apps()
        .into_iter()
        .map(|a| AppInfo {
            exe: a.exe,
            title: a.title,
        })
        .collect()
}

/// Normaliza lo que el usuario escribe (`Code`, `C:\\x\\code.exe`) al nombre que guarda el archivo.
#[tauri::command]
fn normalize_exe(text: String) -> Option<String> {
    exclusions::normalize(&text)
}

#[derive(Serialize, Default)]
struct LearnedView {
    /// La base existe (si no, las listas salen vacías y no se crea nada).
    exists: bool,
    /// (escrita, corregida): correcciones que ya no se aplican.
    exceptions: Vec<(String, String)>,
    /// Palabras propias que se respetan.
    known: Vec<String>,
}

fn learn_thresholds() -> esgram_store::Thresholds {
    std::fs::read_to_string(paths::config_path())
        .ok()
        .and_then(|t| config::parse(&t).ok())
        .map(|c| esgram_platform_win::learn::thresholds(&c.learning))
        .unwrap_or_default()
}

#[tauri::command]
fn get_learned() -> Result<LearnedView, String> {
    let path = paths::learn_path(current_language());
    if !path.exists() {
        return Ok(LearnedView::default());
    }
    let store = esgram_store::Store::open(&path).map_err(|e| e.to_string())?;
    let l = store
        .learned(&learn_thresholds())
        .map_err(|e| e.to_string())?;
    Ok(LearnedView {
        exists: true,
        exceptions: l.exceptions,
        known: l.known,
    })
}

/// Olvida lo aprendido de una palabra. El residente lo aplica en menos de un minuto.
#[tauri::command]
fn forget_word(word: String) -> Result<usize, String> {
    let path = paths::learn_path(current_language());
    if !path.exists() {
        return Ok(0);
    }
    let mut store = esgram_store::Store::open(&path).map_err(|e| e.to_string())?;
    store.forget(&word).map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_learned() -> Result<(), String> {
    let path = paths::learn_path(current_language());
    if !path.exists() {
        return Ok(());
    }
    let mut store = esgram_store::Store::open(&path).map_err(|e| e.to_string())?;
    store.clear().map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct NamesFile {
    text: String,
    stamp: Stamp,
}

/// `nombres.txt` (o la plantilla si todavía no existe; no se crea hasta guardar).
#[tauri::command]
fn read_names() -> Result<NamesFile, String> {
    let path = paths::names_path();
    let text = if path.exists() {
        std::fs::read_to_string(&path).map_err(|e| format!("no se pudo leer nombres.txt: {e}"))?
    } else {
        config::NAMES_TEMPLATE.to_string()
    };
    Ok(NamesFile {
        text,
        stamp: stamp(&path).unwrap_or((0, 0)),
    })
}

/// Valida con el mismo parser del corrector y guarda de forma atómica.
#[tauri::command]
fn save_names(text: String, stamp_seen: Stamp) -> Result<NamesFile, String> {
    let path = paths::names_path();
    if stamp(&path).unwrap_or((0, 0)) != stamp_seen {
        return Err("conflicto: nombres.txt cambió fuera de esta ventana".into());
    }
    esgram_dictionary::Names::parse_user(&text).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    write_atomic(&path, &text)?;
    read_names()
}

#[derive(Serialize)]
struct PackImport {
    file: NamesFile,
    name: String,
    added: usize,
    skipped: usize,
}

/// Importa un paquete de diccionario (S19): suma sus entradas a `nombres.txt` sin pisar las
/// del usuario. Valida todo antes de escribir; si algo falla no se toca el archivo.
#[tauri::command]
fn import_pack(text: String, stamp_seen: Stamp) -> Result<PackImport, String> {
    let pack = esgram_dictionary::pack::parse_pack(&text).map_err(|e| e.to_string())?;
    let path = paths::names_path();
    if stamp(&path).unwrap_or((0, 0)) != stamp_seen {
        return Err("conflicto: nombres.txt cambió fuera de esta ventana".into());
    }
    let existing = if path.exists() {
        std::fs::read_to_string(&path).map_err(|e| format!("no se pudo leer nombres.txt: {e}"))?
    } else {
        config::NAMES_TEMPLATE.to_string()
    };
    let merged =
        esgram_dictionary::pack::merge_into(&existing, &pack).map_err(|e| e.to_string())?;
    if merged.added > 0 {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        write_atomic(&path, &merged.text)?;
    }
    Ok(PackImport {
        file: read_names()?,
        name: pack.name,
        added: merged.added,
        skipped: merged.skipped,
    })
}

/// Escribe un paquete con lo que hay ahora en `nombres.txt` (para compartirlo).
#[tauri::command]
fn export_pack(name: String, description: String) -> Result<String, String> {
    if name.trim().is_empty() {
        return Err("el paquete necesita un nombre".into());
    }
    let names = read_names()?;
    esgram_dictionary::pack::export_pack(&name, &description, &names.text)
        .map_err(|e| e.to_string())
}

#[derive(Serialize, Default)]
struct StatsView {
    exists: bool,
    corrections: u64,
    accepted: u64,
    undone: u64,
    unknown: u64,
    top_undone: Vec<(String, String, u64)>,
    top_unknown: Vec<(String, u64)>,
}

#[tauri::command]
fn get_stats() -> Result<StatsView, String> {
    let path = paths::learn_path(current_language());
    if !path.exists() {
        return Ok(StatsView::default());
    }
    let store = esgram_store::Store::open(&path).map_err(|e| e.to_string())?;
    let s = store.stats(10).map_err(|e| e.to_string())?;
    Ok(StatsView {
        exists: true,
        corrections: s.corrections,
        accepted: s.accepted,
        undone: s.undone,
        unknown: s.unknown,
        top_undone: s.top_undone,
        top_unknown: s.top_unknown,
    })
}

/// ¿Está el corrector residente en marcha? (para avisar de que los cambios no se aplican).
#[tauri::command]
fn engine_running() -> bool {
    esgram_platform_win::is_running()
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_state,
            save,
            reset_defaults,
            open_config_editor,
            open_config_folder,
            list_open_apps,
            normalize_exe,
            get_learned,
            forget_word,
            clear_learned,
            read_names,
            save_names,
            import_pack,
            export_pack,
            get_stats,
            engine_running
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar la ventana de configuración");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valores_efectivos_mezclan_fabrica_y_archivo() {
        let v = effective_values("[engine]\nauto_close = true\n");
        assert_eq!(v["engine"]["auto_close"], true);
        assert_eq!(
            v["engine"]["retro_open"], true,
            "lo no escrito sale de fábrica"
        );
        assert_eq!(v["hotkeys"]["correct"], "Ctrl+Shift+Space");
    }

    #[test]
    fn archivo_roto_no_rompe_la_lectura() {
        let v = effective_values("[engine\n");
        assert_eq!(v["typos"]["mode"], "suggest");
    }

    #[test]
    fn escritura_atomica_y_conflicto() {
        let dir = std::env::temp_dir().join(format!("esgram-app-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.toml");
        write_atomic(&p, DEFAULT_TOML).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), DEFAULT_TOML);
        assert!(!dir.join("config.toml.tmp").exists());
        assert!(stamp(&p).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
