//! Hilo y ventana del efecto: ventana superpuesta transparente, siempre encima, sin foco y
//! transparente al ratón. En reposo el hilo duerme en `GetMessageW` (0 % de CPU).

use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use esgram_platform_win::config::EffectsCfg;
use esgram_platform_win::effect::{Effect, FxKind};
use esgram_platform_win::{caret_rect, is_excluded};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ReleaseDC,
    SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
    ULW_ALPHA, UpdateLayeredWindow, WM_QUIT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use super::FxMsg;
use super::anim::Timeline;
use super::caret::place;
use super::sprite::{Sprite, build};
use super::theme;

/// Solo para la demo (sin hook no hay estado de exclusión): no consultar `is_excluded`.
pub(super) static IGNORE_EXCLUSION: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Espera tras `SendInput` antes de leer la posición del cursor (el cursor aún no se movió).
const CARET_SETTLE: Duration = Duration::from_millis(30);
const CARET_TIMEOUT: Duration = Duration::from_millis(80);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// DIB de un fotograma, reutilizado mientras dura el efecto.
struct Surface {
    dc: *mut std::ffi::c_void,
    bmp: *mut std::ffi::c_void,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Surface {
    fn new(w: i32, h: i32) -> Option<Self> {
        // SAFETY: GDI con objetos propios que `Drop` libera; el DIB es de 32 bits `w × h`.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits: *mut std::ffi::c_void = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            SelectObject(dc, bmp);
            Some(Self {
                dc,
                bmp,
                bits: bits.cast(),
                w,
                h,
            })
        }
    }

    fn present(&self, hwnd: HWND, pos: (i32, i32), bgra: &[u8]) {
        debug_assert_eq!(bgra.len(), (self.w * self.h * 4) as usize);
        // SAFETY: `bits` apunta a `w * h * 4` bytes vivos mientras exista la superficie; las
        // estructuras de ULW son locales.
        unsafe {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), self.bits, bgra.len());
            let screen = GetDC(null_mut());
            let dst = POINT { x: pos.0, y: pos.1 };
            let size = SIZE {
                cx: self.w,
                cy: self.h,
            };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hwnd, screen, &dst, &size, self.dc, &src, 0, &blend, ULW_ALPHA,
            );
            ReleaseDC(null_mut(), screen);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: objetos creados en `new`.
        unsafe {
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

struct Active {
    sprite: Sprite,
    surface: Surface,
    timeline: Timeline,
    pos: (i32, i32),
    start: Instant,
}

impl Active {
    fn now_ms(&self) -> f32 {
        self.start.elapsed().as_secs_f32() * 1000.0
    }
}

/// Área útil y escala del monitor que contiene `p`.
fn monitor_at(p: POINT) -> ([i32; 4], f32) {
    // SAFETY: estructuras locales con `cbSize` correcto.
    unsafe {
        let mon = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let work = if GetMonitorInfoW(mon, &mut info) != 0 {
            let r: RECT = info.rcWork;
            [r.left, r.top, r.right, r.bottom]
        } else {
            [0, 0, 1920, 1080]
        };
        let (mut dx, mut dy) = (96u32, 96u32);
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) != 0 {
            dx = 96;
        }
        (work, dx.max(96) as f32 / 96.0)
    }
}

/// ¿Hay algo a pantalla completa, una presentación o el modo «no molestar» de Windows?
fn user_busy() -> bool {
    let mut state = 0;
    // SAFETY: puntero a variable local.
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    hr >= 0 && matches!(state, 2..=4) // QUNS_BUSY, D3D a pantalla completa, presentación
}

fn cursor_rect() -> [i32; 4] {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: puntero a variable local.
    unsafe { GetCursorPos(&mut p) };
    [p.x, p.y, p.x + 1, p.y + 18]
}

/// Prepara un efecto: lee preferencias, ancla al cursor y construye el sprite.
fn prepare(effect: &Effect, cfg: &EffectsCfg, previous: Option<&Active>) -> Option<Active> {
    std::thread::sleep(CARET_SETTLE);
    let ignore = IGNORE_EXCLUSION.load(std::sync::atomic::Ordering::Relaxed);
    if (!ignore && is_excluded()) || user_busy() {
        return None;
    }
    let caret = caret_rect(CARET_TIMEOUT).unwrap_or_else(cursor_rect);
    let (work, scale) = monitor_at(POINT {
        x: caret[0],
        y: caret[1],
    });
    let pal = theme::pick(
        theme::system_light(),
        theme::high_contrast(),
        cfg.style,
        effect.kind,
    );
    let sprite = build(effect, &pal, scale);
    let gap = (6.0 * scale).round() as i32;
    let pos = place(caret, sprite.pill, sprite.margin, gap, work);
    let surface = Surface::new(sprite.canvas.w as i32, sprite.canvas.h as i32)?;
    let undo = effect.kind == FxKind::Undo;
    let reduced = theme::motion_reduced();
    let start = Instant::now();
    let timeline = match previous {
        // Un efecto sobre otro: se reutiliza la permanencia si el anterior ya se veía.
        Some(prev) => prev.timeline.retarget(prev.now_ms(), undo).rebased(0.0),
        None => Timeline::new(0.0, undo, reduced),
    };
    Some(Active {
        sprite,
        surface,
        timeline,
        pos,
        start,
    })
}

fn paint(hwnd: HWND, a: &Active) -> bool {
    let t = a.now_ms();
    let Some(f) = a.timeline.sample(t) else {
        return false;
    };
    let canvas = a.sprite.frame_canvas(f.underline);
    let scale_dpi = a.sprite.margin as f32 / 28.0;
    let bgra = canvas.to_bgra(a.sprite.anchor, f.scale, f.dy * scale_dpi, f.opacity);
    a.surface.present(hwnd, a.pos, &bgra);
    true
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    // SAFETY: delega en el procedimiento por defecto con los mismos argumentos.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

fn create_window() -> Option<HWND> {
    // SAFETY: registro de clase y ventana con cadenas UTF-16 terminadas en nul.
    unsafe {
        let class = wide("ESGRAM_FX");
        let hinst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("ESGRAM FX").as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        (!hwnd.is_null()).then_some(hwnd)
    }
}

/// Cuerpo del hilo. `ready` recibe el `HWND` (o 0 si no se pudo crear la ventana).
pub(super) fn thread_main(rx: Receiver<FxMsg>, mut cfg: EffectsCfg, ready: SyncSender<isize>) {
    let Some(hwnd) = create_window() else {
        let _ = ready.send(0);
        return;
    };
    let _ = ready.send(hwnd as isize);

    let mut active: Option<Active> = None;
    let mut visible = false;
    'main: loop {
        // SAFETY: bucle de mensajes estándar con una estructura local.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            if active.is_none() {
                if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                    break;
                }
                DispatchMessageW(&msg);
            }
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    break 'main;
                }
                DispatchMessageW(&msg);
            }
        }

        let mut latest: Option<Effect> = None;
        loop {
            match rx.try_recv() {
                Ok(FxMsg::Show(e)) => latest = Some(e),
                Ok(FxMsg::Config(c)) => cfg = c,
                Ok(FxMsg::Quit) | Err(TryRecvError::Disconnected) => break 'main,
                Err(TryRecvError::Empty) => break,
            }
        }
        if let Some(effect) = latest
            && cfg.enabled
        {
            match prepare(&effect, &cfg, active.as_ref()) {
                Some(next) => {
                    active = Some(next);
                    if !visible {
                        // SAFETY: `hwnd` es nuestra ventana.
                        unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
                        visible = true;
                    }
                }
                None => active = None,
            }
        }

        if let Some(a) = active.as_ref() {
            if !paint(hwnd, a) {
                active = None;
            } else {
                // Ritmo del vblank; si el DWM no responde (escritorio remoto), ~60 fps.
                // SAFETY: llamada sin argumentos.
                if unsafe { DwmFlush() } < 0 {
                    std::thread::sleep(Duration::from_millis(16));
                }
            }
        }
        if active.is_none() && visible {
            // SAFETY: `hwnd` es nuestra ventana.
            unsafe { ShowWindow(hwnd, SW_HIDE) };
            visible = false;
        }
    }
    // SAFETY: ventana creada en este hilo.
    unsafe { DestroyWindow(hwnd) };
}
