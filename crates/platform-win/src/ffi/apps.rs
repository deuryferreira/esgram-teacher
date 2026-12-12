//! Lista de aplicaciones con ventana visible (para el selector de la ventana de ajustes, S15b).

use std::collections::BTreeMap;

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

/// Una aplicación abierta: nombre del ejecutable (minúsculas) y título de su ventana.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenApp {
    pub exe: String,
    pub title: String,
}

fn exe_name(pid: u32) -> Option<String> {
    // SAFETY: FFI con búfer local válido; el handle se cierra.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        crate::exclusions::normalize(&String::from_utf16_lossy(&buf[..len as usize]))
    }
}

unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> i32 {
    // SAFETY: `lparam` es el puntero al mapa que `open_apps` mantiene vivo durante EnumWindows.
    let found = unsafe { &mut *(lparam as *mut BTreeMap<String, String>) };
    unsafe {
        if IsWindowVisible(hwnd) == 0 || GetWindowTextLengthW(hwnd) == 0 {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == GetCurrentProcessId() {
            return 1;
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        if let Some(exe) = exe_name(pid) {
            found
                .entry(exe)
                .or_insert_with(|| String::from_utf16_lossy(&buf[..n]));
        }
    }
    1
}

/// Aplicaciones con ventana visible y título, sin duplicados y sin este proceso, ordenadas por
/// nombre. Las ventanas de procesos elevados no exponen su ejecutable y se omiten.
pub fn open_apps() -> Vec<OpenApp> {
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    // SAFETY: el puntero al mapa vive hasta que EnumWindows termina.
    unsafe {
        EnumWindows(Some(visit), &mut found as *mut _ as LPARAM);
    }
    found
        .into_iter()
        .map(|(exe, title)| OpenApp { exe, title })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn lista_sin_duplicados() {
        let apps = super::open_apps();
        let mut names: Vec<_> = apps.iter().map(|a| a.exe.clone()).collect();
        let n = names.len();
        names.dedup();
        assert_eq!(n, names.len());
        assert!(
            apps.iter()
                .all(|a| a.exe.ends_with(".exe") && !a.title.is_empty())
        );
    }
}
