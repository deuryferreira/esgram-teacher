//! Hilo auxiliar que decide si la ventana o el campo enfocado están excluidos (S9).
//! COM/UI Automation pueden bloquear: nunca se llama desde el callback del hook, que solo
//! invalida (`EXCLUDED = true`, `GEN += 1`) y despierta a este hilo. Un resultado solo se
//! publica si `GEN` no cambió mientras se calculaba.

use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::atomic::Ordering;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{CUIAutomation8, IUIAutomation, IUIAutomation2};
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
    GetWindowLongPtrW, GetWindowThreadProcessId,
};

use super::hook::{EXCLUDED, FG_APP, GEN, REASON, RUNNING, exclusion_list};
use crate::exclusions::{Probe, excluded};

const ES_PASSWORD: isize = 0x20;
const UIA_TIMEOUT_MS: u32 = 300;

/// Ruta completa del ejecutable de un proceso (`None` si no se puede abrir).
fn exe_of(pid: u32) -> Option<String> {
    // SAFETY: FFI con búferes locales válidos; el handle se cierra.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Respaldo barato para controles Edit clásicos con `ES_PASSWORD` (sin enviar mensajes).
fn classic_password(fg: HWND) -> bool {
    // SAFETY: FFI con estructuras locales inicializadas.
    unsafe {
        let tid = GetWindowThreadProcessId(fg, null_mut());
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut info) == 0 || info.hwndFocus.is_null() {
            return false;
        }
        let mut class = [0u16; 32];
        let n = GetClassNameW(info.hwndFocus, class.as_mut_ptr(), class.len() as i32);
        let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        class.eq_ignore_ascii_case("Edit")
            && GetWindowLongPtrW(info.hwndFocus, GWL_STYLE) & ES_PASSWORD != 0
    }
}

struct Uia(IUIAutomation);

impl Uia {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: COM en MTA en este hilo; se crea una sola instancia.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(uia2) = windows::core::Interface::cast::<IUIAutomation2>(&uia) {
                let _ = uia2.SetConnectionTimeout(UIA_TIMEOUT_MS);
                let _ = uia2.SetTransactionTimeout(UIA_TIMEOUT_MS);
            }
            Ok(Self(uia))
        }
    }

    /// ¿El elemento enfocado (de la ventana `fg_pid`) es un campo de contraseña?
    fn focused_password(&self, fg_pid: u32) -> Probe {
        // SAFETY: llamadas COM sobre interfaces válidas de este hilo.
        unsafe {
            let Ok(element) = self.0.GetFocusedElement() else {
                return Probe::Unknown;
            };
            match element.CurrentProcessId() {
                Ok(pid) if pid as u32 == fg_pid => {}
                _ => return Probe::Unknown,
            }
            match element.CurrentIsPassword() {
                Ok(b) => Probe::Ok(b.as_bool()),
                Err(_) => Probe::Unknown,
            }
        }
    }
}

/// Evalúa el primer plano y devuelve (excluido, motivo, nombre normalizado del programa).
fn evaluate(uia: Option<&Uia>) -> (bool, String, Option<String>) {
    // SAFETY: llamadas sin punteros de entrada.
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() {
        return (true, "sin ventana en primer plano".into(), None);
    }
    let mut pid = 0u32;
    // SAFETY: `pid` es un puntero local válido.
    unsafe { GetWindowThreadProcessId(fg, &mut pid) };
    let exe = exe_of(pid);
    let list = exclusion_list();
    let probe = match uia {
        Some(u) => u.focused_password(pid),
        None => Probe::Unknown,
    };
    let classic = classic_password(fg);
    let name = exe.as_deref().and_then(crate::exclusions::normalize);
    let app = name.clone();
    let is_excluded = excluded(exe.as_deref(), &list, probe, classic);
    let reason = if !is_excluded {
        String::new()
    } else if exe.is_none() {
        "programa desconocido".into()
    } else if list.matches(exe.as_deref().unwrap_or("")) {
        format!("excluido: {}", name.unwrap_or_default())
    } else if probe == Probe::Ok(true) || classic {
        "campo de contraseña".into()
    } else {
        "no se pudo comprobar el campo".into()
    };
    (is_excluded, reason, app)
}

pub(crate) fn run_worker() {
    let uia = match Uia::new() {
        Ok(u) => Some(u),
        Err(e) => {
            eprintln!("aviso: UI Automation no disponible ({e}); se excluye todo por seguridad.");
            None
        }
    };
    let mut done = u64::MAX;
    while RUNNING.load(Ordering::SeqCst) {
        let gen_now = GEN.load(Ordering::SeqCst);
        if gen_now == done {
            std::thread::park();
            continue;
        }
        let (is_excluded, reason, app) = evaluate(uia.as_ref());
        done = gen_now;
        // Solo se publica si nada cambió mientras se calculaba.
        if GEN.load(Ordering::SeqCst) == gen_now {
            if let Ok(mut r) = REASON.lock() {
                *r = reason;
            }
            // El programa va antes que `EXCLUDED = false` (ver `FG_APP`).
            if let Ok(mut fg) = FG_APP.lock() {
                *fg = (fg.0 + 1, app);
            }
            EXCLUDED.store(is_excluded, Ordering::SeqCst);
        }
    }
}
