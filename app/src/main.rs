//! Binario de ESGRAM: ventana de configuración (Tauri) y, más adelante, bandeja y motor.

// Sin consola en release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[tauri::command]
fn engine_version() -> &'static str {
    esgram_engine::VERSION
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![engine_version])
        .run(tauri::generate_context!())
        .expect("error al iniciar ESGRAM");
}
