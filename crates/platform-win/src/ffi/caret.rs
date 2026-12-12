//! Posición del cursor de texto en pantalla (para el efecto visual). Primero el cursor clásico de
//! Win32 (`GetGUIThreadInfo`); si la app no lo expone (Chromium, Electron, WinUI), UI Automation
//! en un hilo propio con plazo: si tarda, se responde `None` y quien llama usa otra referencia.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, SyncSender, channel, sync_channel};
use std::time::Duration;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, CUIAutomation8, IAccessible, IUIAutomation, IUIAutomation2,
    IUIAutomationTextPattern2, IUIAutomationTextRange, TextPatternRangeEndpoint_Start,
    TextUnit_Character, UIA_TextPattern2Id,
};
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::HiDpi::LogicalToPhysicalPointForPerMonitorDPI;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetWindowRect,
    GetWindowThreadProcessId,
};

use crate::caret_pick::{CaretCache, Source, choose};

/// Rectángulo en píxeles físicos de pantalla: (izquierda, arriba, derecha, abajo).
pub type ScreenRect = [i32; 4];

/// Ventana con el foco de teclado del hilo en primer plano (o la propia ventana en primer plano).
fn focus_hwnd() -> HWND {
    // SAFETY: estructura local inicializada.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return fg;
        }
        let tid = GetWindowThreadProcessId(fg, std::ptr::null_mut());
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut info) != 0 && !info.hwndFocus.is_null() {
            info.hwndFocus
        } else {
            fg
        }
    }
}

/// Marco visible de la ventana en primer plano, en píxeles físicos.
fn fg_frame(fg: HWND) -> Option<ScreenRect> {
    if fg.is_null() {
        return None;
    }
    // SAFETY: estructura local; `fg` es un HWND de esta sesión.
    unsafe {
        let mut r: windows_sys::Win32::Foundation::RECT = std::mem::zeroed();
        let hr = windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute(
            fg,
            windows_sys::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut r as *mut windows_sys::Win32::Foundation::RECT).cast(),
            std::mem::size_of::<windows_sys::Win32::Foundation::RECT>() as u32,
        );
        if hr < 0 && GetWindowRect(fg, &mut r) == 0 {
            return None;
        }
        Some([r.left, r.top, r.right, r.bottom])
    }
}

/// Cursor de texto vía MSAA (`OBJID_CARET`): lo exponen Word, Outlook y varias apps antiguas.
fn msaa_caret(focus: isize) -> Option<ScreenRect> {
    if focus == 0 {
        return None;
    }
    // SAFETY: COM en este hilo; el puntero devuelto lo toma `IAccessible` (se libera al soltar).
    unsafe {
        let mut p: *mut std::ffi::c_void = std::ptr::null_mut();
        AccessibleObjectFromWindow(
            windows::Win32::Foundation::HWND(focus as *mut _),
            windows::Win32::UI::WindowsAndMessaging::OBJID_CARET.0 as u32,
            &<IAccessible as windows::core::Interface>::IID,
            &mut p,
        )
        .ok()?;
        if p.is_null() {
            return None;
        }
        let acc: IAccessible = windows::core::Interface::from_raw(p);
        let (mut l, mut t, mut w, mut h) = (0, 0, 0, 0);
        acc.accLocation(
            &mut l,
            &mut t,
            &mut w,
            &mut h,
            &windows::Win32::System::Variant::VARIANT::from(0i32),
        )
        .ok()?;
        (w >= 0 && h > 0).then_some([l, t, l + w.max(1), t + h])
    }
}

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

/// Lee el SAFEARRAY de rectángulos (x, y, ancho, alto)* de un rango y devuelve el último.
fn last_rect(range: &IUIAutomationTextRange) -> Option<[f64; 4]> {
    // SAFETY: SAFEARRAY devuelto por UIA; se bloquea, se copia y se desbloquea.
    unsafe {
        let sa = range.GetBoundingRectangles().ok()?;
        let lb = SafeArrayGetLBound(sa, 1).ok()?;
        let ub = SafeArrayGetUBound(sa, 1).ok()?;
        if ub < lb + 3 {
            return None;
        }
        let mut data: *mut std::ffi::c_void = std::ptr::null_mut();
        SafeArrayAccessData(sa, &mut data).ok()?;
        let v = std::slice::from_raw_parts(data as *const f64, (ub - lb + 1) as usize);
        let n = v.len() / 4 * 4;
        let out = [v[n - 4], v[n - 3], v[n - 2], v[n - 1]];
        let _ = SafeArrayUnaccessData(sa);
        Some(out)
    }
}

/// Rectángulo del cursor a partir de su rango. Un rango vacío (solo el cursor) suele no tener
/// rectángulos: entonces se mira el carácter anterior y se toma su borde derecho.
fn caret_from_range(range: &IUIAutomationTextRange) -> Option<ScreenRect> {
    if let Some(v) = last_rect(range)
        && v[3] > 0.0
    {
        return Some([
            v[0] as i32,
            v[1] as i32,
            (v[0] + v[2]).max(v[0] + 1.0) as i32,
            (v[1] + v[3]) as i32,
        ]);
    }
    // SAFETY: llamadas COM sobre un rango válido de este hilo.
    unsafe {
        let prev = range.Clone().ok()?;
        prev.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)
            .ok()?;
        let v = last_rect(&prev).filter(|v| v[3] > 0.0)?;
        let right = (v[0] + v[2]) as i32;
        Some([right, v[1] as i32, right + 1, (v[1] + v[3]) as i32])
    }
}

/// Cursor de texto vía UI Automation (`TextPattern2.GetCaretRange`, o la selección).
fn uia_caret(uia: &IUIAutomation) -> Option<ScreenRect> {
    // SAFETY: llamadas COM sobre interfaces válidas de este hilo.
    unsafe {
        let element = uia.GetFocusedElement().ok()?;
        if let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
        {
            let mut active = windows::core::BOOL(0);
            if let Ok(range) = pattern.GetCaretRange(&mut active)
                && let Some(r) = caret_from_range(&range)
            {
                return Some(r);
            }
        }
        let pattern: windows::Win32::UI::Accessibility::IUIAutomationTextPattern = element
            .GetCurrentPatternAs(windows::Win32::UI::Accessibility::UIA_TextPatternId)
            .ok()?;
        let sel = pattern.GetSelection().ok()?;
        let range = sel.GetElement(0).ok()?;
        caret_from_range(&range)
    }
}

struct Request {
    focus: isize,
    reply: SyncSender<Option<(ScreenRect, Source)>>,
}

/// Hay una consulta colgada en el hilo auxiliar: no se encola otra.
static BUSY: AtomicBool = AtomicBool::new(false);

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
                while let Ok(req) = rx.recv() {
                    let found = msaa_caret(req.focus)
                        .map(|r| (r, Source::Msaa))
                        .or_else(|| uia.as_ref().and_then(uia_caret).map(|r| (r, Source::Uia)));
                    BUSY.store(false, Ordering::SeqCst);
                    let _ = req.reply.try_send(found);
                }
            });
        tx
    })
}

fn mouse_pos() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: puntero a variable local.
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Dónde anclar el efecto, en píxeles físicos: cursor clásico, MSAA o UIA (estos dos en un hilo
/// auxiliar con plazo), la última posición buena de esa ventana o, si nada, la propia ventana.
/// Devuelve también de dónde salió. Con `quick` solo se mira lo barato (sin hilo auxiliar).
pub fn locate(
    timeout: Duration,
    quick: bool,
    cache: &mut CaretCache,
    now_ms: u64,
) -> (ScreenRect, Source) {
    // SAFETY: llamadas sin punteros.
    let fg = unsafe { GetForegroundWindow() };
    let frame = fg_frame(fg);
    // SAFETY: `fg` puede ser nulo: la API lo tolera y devuelve 0.
    let dpi = unsafe { GetDpiForWindow(fg) };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };

    let mut candidates: Vec<(ScreenRect, Source)> = Vec::new();
    if let Some(r) = classic() {
        candidates.push((r, Source::Classic));
    }
    let sane_now = |c: &[(ScreenRect, Source)]| {
        c.iter()
            .any(|(r, _)| crate::caret_pick::sane(*r, frame, scale))
    };
    if !quick && !sane_now(&candidates) && !BUSY.swap(true, Ordering::SeqCst) {
        let (tx, rx) = sync_channel(1);
        let req = Request {
            focus: focus_hwnd() as isize,
            reply: tx,
        };
        if worker().send(req).is_ok() {
            if let Ok(Some(found)) = rx.recv_timeout(timeout) {
                candidates.push(found);
            }
        } else {
            BUSY.store(false, Ordering::SeqCst);
        }
    }
    choose(
        &candidates,
        cache,
        fg as isize,
        mouse_pos(),
        frame,
        scale,
        now_ms,
    )
}
