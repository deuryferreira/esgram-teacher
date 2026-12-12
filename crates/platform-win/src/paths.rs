//! Rutas de ESGRAM: `%APPDATA%\esgram\config.toml`.

use std::path::PathBuf;

use esgram_dictionary::Language;

pub fn config_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("esgram")
}

/// Base de aprendizaje de un idioma. La de es-419 conserva su nombre original (`learn.db`)
/// para no perder lo ya aprendido; las demás llevan el código: `learn-en-US.db`.
pub fn learn_path(language: Language) -> PathBuf {
    match language {
        Language::Es419 => config_dir().join("learn.db"),
        other => config_dir().join(format!("learn-{}.db", other.code())),
    }
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn names_path() -> PathBuf {
    config_dir().join("nombres.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aprendizaje_por_idioma_sin_tocar_es() {
        assert!(learn_path(Language::Es419).ends_with("learn.db"));
        assert!(learn_path(Language::EnUs).ends_with("learn-en-US.db"));
    }
}
