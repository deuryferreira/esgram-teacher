//! Rutas de ESGRAM: `%APPDATA%\esgram\config.toml`.

use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("esgram")
}

pub fn learn_path() -> PathBuf {
    config_dir().join("learn.db")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn names_path() -> PathBuf {
    config_dir().join("nombres.txt")
}
