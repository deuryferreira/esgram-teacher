//! Integración con Windows: hook de teclado y mouse, `SendInput`, app en primer plano.
//!
//! La lógica de traducción de teclas (`keys`, `mods`, `dead`, `translate`, `echo`) es **pura**
//! y se prueba en cualquier sistema; solo `ffi` toca la API de Windows.

pub mod caret_pick;
pub mod config;
pub mod config_edit;
pub mod dead;
pub mod echo;
pub mod effect;
pub mod exclusions;
pub mod gate;
pub mod hotkeys;
pub mod keys;
pub mod learn;
pub mod mods;
pub mod paths;
pub mod plan;
pub mod translate;

#[cfg(windows)]
mod ffi;
pub use ffi::{
    HookError, HookItem, InputHook, InstanceGuard, disable_gate, exclusion_reason, is_active,
    is_excluded, settle, single_instance, start, wake,
};
#[cfg(windows)]
pub use ffi::{OpenApp, ScreenRect, is_running, locate_caret, open_apps};
#[cfg(windows)]
pub mod runner;

/// Marca (`dwExtraInfo`, "ESGR") de los eventos que inyecta ESGRAM; el hook los ignora.
pub const ESGRAM_EXTRA_INFO: usize = 0x4553_4752;
