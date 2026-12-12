//! Inicio con Windows: valor `ESGRAM` en `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

use std::path::Path;

const VALUE_NAME: &str = "ESGRAM";

/// Línea de comando que se registra: la ruta del exe entre comillas.
pub fn run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

#[cfg(windows)]
pub use win::sync;

#[cfg(windows)]
mod win {
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegQueryValueExW, RegSetValueExW,
    };

    use super::{VALUE_NAME, run_value};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Registra o quita el inicio automático. Si se quita, solo se borra el valor si apunta a
    /// este mismo exe (no se pisa el de otra instalación).
    pub fn sync(enabled: bool, exe: &Path) -> bool {
        let key_name = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let name = wide(VALUE_NAME);
        let ours = wide(&run_value(exe));
        // SAFETY: FFI con búferes UTF-16 terminados en nul que viven durante las llamadas.
        unsafe {
            let mut key: HKEY = null_mut();
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key_name.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                null(),
                &mut key,
                null_mut(),
            );
            if rc != 0 {
                return false;
            }
            let ok = if enabled {
                RegSetValueExW(
                    key,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    ours.as_ptr().cast(),
                    (ours.len() * 2) as u32,
                ) == 0
            } else {
                let mut buf = vec![0u16; 1024];
                let mut len = (buf.len() * 2) as u32;
                let mut ty = 0u32;
                let rc = RegQueryValueExW(
                    key,
                    name.as_ptr(),
                    null(),
                    &mut ty,
                    buf.as_mut_ptr().cast(),
                    &mut len,
                );
                if rc != 0 {
                    true // no había valor
                } else {
                    let n = (len as usize / 2).min(buf.len());
                    let current = String::from_utf16_lossy(&buf[..n]);
                    let current = current.trim_end_matches('\0');
                    if current == run_value(exe) {
                        RegDeleteValueW(key, name.as_ptr()) == 0
                    } else {
                        true
                    }
                }
            };
            RegCloseKey(key);
            ok
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_ruta_va_entre_comillas_aunque_tenga_espacios() {
        let v = run_value(Path::new(r"C:\Program Files\ESGRAM\esgram.exe"));
        assert_eq!(v, r#""C:\Program Files\ESGRAM\esgram.exe""#);
    }
}
