//! Posición del cursor de texto en pantalla (para el efecto visual). Primero el cursor clásico de
//! Win32 (`GetGUIThreadInfo`); si la app no lo expone (Chromium, Electron, WinUI), UI Automation
//! en un hilo propio con plazo: si tarda, se responde `None` y quien llama usa otra referencia.

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, SyncSender, channel, sync_channel};
use std::time::Duration;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationTextPattern2, UIA_TextPattern2Id,
};
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::HiDpi::LogicalToPhysicalPointForPerMonitorDPI;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
};

/// Rectángulo en píxeles físicos de pantalla: (izquierda, arriba, derecha, abajo).
pub type ScreenRect = [i32; 4];

/// Cursor clásico de Win32 de la ventana en primer plano.
fn classic() -> Option<ScreenRect> {
    // SAFETY: estructura local inicializada; punteros a variables locales.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return None;
        }
        let tid = GetWindowThreadProcessId(fg, std::ptr::null_mut());
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut info) == 0 || info.hwndCaret.is_null() {
            return None;
        }
        let r = info.rcCaret;
        if r.right <= r.left && r.bottom <= r.top {
            return None;
        }
        let to_screen = |hwnd: HWND, x: i32, y: i32| -> POINT {
            let mut p = POINT { x, y };
            ClientToScreen(hwnd, &mut p);
            LogicalToPhysicalPointForPerMonitorDPI(hwnd, &mut p);
            p
        };
        let a = to_screen(info.hwndCaret, r.left, r.top);
        let b = to_screen(info.hwndCaret, r.right.max(r.left + 1), r.bottom);
        Some([a.x, a.y, b.x, b.y])
    }
}

/// Cursor de texto vía UI Automation (`TextPattern2.GetCaretRange`).
fn uia_caret(uia: &IUIAutomation) -> Option<ScreenRect> {
    // SAFETY: llamadas COM sobre interfaces válidas de este hilo; el SAFEARRAY se desbloquea.
    unsafe {
        let element = uia.GetFocusedElement().ok()?;
        let pattern: IUIAutomationTextPattern2 =
            element.GetCurrentPatternAs(UIA_TextPattern2Id).ok()?;
        let mut active = windows::core::BOOL(0);
        let range = pattern.GetCaretRange(&mut active).ok()?;
        let sa = range.GetBoundingRectangles().ok()?;
        let lb = SafeArrayGetLBound(sa, 1).ok()?;
        let ub = SafeArrayGetUBound(sa, 1).ok()?;
        if ub < lb + 3 {
            return None;
        }
        let mut data: *mut std::ffi::c_void = std::ptr::null_mut();
        SafeArrayAccessData(sa, &mut data).ok()?;
        let v = std::slice::from_raw_parts(data as *const f64, (ub - lb + 1) as usize);
        let rect = [
            v[0] as i32,
            v[1] as i32,
            (v[0] + v[2]).max(v[0] + 1.0) as i32,
            (v[1] + v[3]) as i32,
        ];
        let _ = SafeArrayUnaccessData(sa);
        Some(rect)
    }
}

type Request = SyncSender<Option<ScreenRect>>;

fn worker() -> &'static Sender<Request> {
    static TX: OnceLock<Sender<Request>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel::<Request>();
        let _ = std::thread::Builder::new()
            .name("esgram-caret".into())
            .spawn(move || {
                // SAFETY: COM en MTA en este hilo, una sola instancia.
                let uia: Option<IUIAutomation> = unsafe {
                    CoInitializeEx(None, COINIT_MULTITHREADED)
                        .ok()
                        .ok()
                        .and_then(|()| {
                            let u: IUIAutomation =
                                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                                    .ok()?;
                            if let Ok(u2) = windows::core::Interface::cast::<IUIAutomation2>(&u) {
                                let _ = u2.SetConnectionTimeout(300);
                                let _ = u2.SetTransactionTimeout(300);
                            }
                            Some(u)
                        })
                };
                while let Ok(reply) = rx.recv() {
                    let _ = reply.try_send(uia.as_ref().and_then(uia_caret));
                }
            });
        tx
    })
}

/// Rectángulo del cursor de texto en píxeles físicos, o `None` si no se pudo averiguar en
/// `timeout` (entonces conviene usar el puntero del ratón).
pub fn caret_rect(timeout: Duration) -> Option<ScreenRect> {
    if let Some(r) = classic() {
        return Some(r);
    }
    let (reply_tx, reply_rx) = sync_channel(1);
    worker().send(reply_tx).ok()?;
    reply_rx.recv_timeout(timeout).ok().flatten()
}
