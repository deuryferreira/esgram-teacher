//! Hilo y ventana del efecto: ventana superpuesta transparente, siempre encima, sin foco y
//! transparente al ratón. En reposo el hilo duerme en `GetMessageW` (0 % de CPU).

use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use esgram_platform_win::caret_pick::CaretCache;
use esgram_platform_win::config::{EffectsCfg, FxMotion};
use esgram_platform_win::effect::{Effect, FxKind, clock_ms, last_typed_ms};
use esgram_platform_win::{is_excluded, locate_caret};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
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
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_EXSTYLE,
    GetForegroundWindow, GetMessageW, GetWindowLongPtrW, MSG, MsgWaitForMultipleObjects, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SetWindowLongPtrW,
    ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_QUIT,
    WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use super::FxMsg;
use super::anim::{Timeline, effective_motion, frame_ms};
use super::caret::place;
use super::sprite::{Sprite, build};
use super::theme;

/// Solo para la demo (sin hook no hay estado de exclusión): no consultar `is_excluded`.
pub(super) static IGNORE_EXCLUSION: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Espera tras `SendInput` antes de leer la posición del cursor (el cursor aún no se movió).
const CARET_SETTLE: Duration = Duration::from_millis(30);
const CARET_TIMEOUT: Duration = Duration::from_millis(80);
/// Cada cuánto, en la permanencia, se mira si el usuario siguió escribiendo (sin pintar nada).
const HOLD_POLL_MS: f32 = 40.0;
/// Cuánto espera una pregunta la respuesta (se va antes si el usuario sigue escribiendo).
const ASK_HOLD_MS: f32 = 3500.0;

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

    /// Copia el fotograma (BGRA premultiplicado) al DIB.
    fn bake(&self, bgra: &[u8]) {
        debug_assert_eq!(bgra.len(), (self.w * self.h * 4) as usize);
        // SAFETY: `bits` apunta a `w * h * 4` bytes vivos mientras exista la superficie.
        unsafe { std::ptr::copy_nonoverlapping(bgra.as_ptr(), self.bits, bgra.len()) };
    }

    /// Muestra la ventana en `pos` con el alfa constante `alpha`. Con `upload` también vuelve a
    /// subir el bitmap; sin él solo se mueve o se atenúa (no se toca ningún píxel).
    fn show(&self, hwnd: HWND, pos: (i32, i32), alpha: u8, upload: bool) {
        // SAFETY: las estructuras de ULW son locales y el DC es el de esta superficie.
        unsafe {
            let dst = POINT { x: pos.0, y: pos.1 };
            let size = SIZE {
                cx: self.w,
                cy: self.h,
            };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            if upload {
                let screen = GetDC(null_mut());
                UpdateLayeredWindow(
                    hwnd, screen, &dst, &size, self.dc, &src, 0, &blend, ULW_ALPHA,
                );
                ReleaseDC(null_mut(), screen);
            } else {
                UpdateLayeredWindow(
                    hwnd,
                    null_mut(),
                    &dst,
                    null(),
                    null_mut(),
                    null(),
                    0,
                    &blend,
                    ULW_ALPHA,
                );
            }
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
    /// Es una pregunta (`FxKind::Ask`): con `clickable` recibe clics.
    ask: bool,
    sprite: Sprite,
    surface: Surface,
    timeline: Timeline,
    pos: (i32, i32),
    start: Instant,
    /// Ventana en primer plano al crearse (para reutilizar la posición en ráfagas).
    fg: isize,
    /// Correcciones seguidas que resume esta píldora.
    count: u32,
    /// `clock_ms` al crearse: una pulsación posterior la hace salir antes.
    born_ms: u64,
    dismissed: bool,
    scale: f32,
    /// Milisegundos entre fotogramas. Las muestras dependen del reloj, no del número de
    /// fotograma, así que perder alguno no atrasa el efecto.
    frame_ms: u32,
    /// Subrayado (en 1/32) que contiene el bitmap del DIB; `None` = aún sin pintar.
    baked: Option<u8>,
    /// Última posición vertical y alfa mostrados.
    shown: Option<(i32, u8)>,
    trace: Option<Trace>,
}

/// Medidas de un efecto (solo con `ESGRAM_FX_TRACE=1`): al terminar se añade una línea a
/// `%TEMP%\esgram-fx-trace.log`.
struct Trace {
    prepare_ms: f32,
    paint_us: Vec<u32>,
    skipped: u32,
    cpu_start: u64,
}

impl Trace {
    fn start(prepare_ms: f32) -> Option<Self> {
        std::env::var_os("ESGRAM_FX_TRACE").map(|_| Self {
            prepare_ms,
            paint_us: Vec::new(),
            skipped: 0,
            cpu_start: thread_cpu_us(),
        })
    }

    fn finish(mut self, total_ms: f32) {
        use std::io::Write;
        self.paint_us.sort_unstable();
        let n = self.paint_us.len();
        let p95 = self
            .paint_us
            .get((n * 95 / 100).min(n.saturating_sub(1)))
            .copied()
            .unwrap_or(0);
        let cpu_ms = thread_cpu_us().saturating_sub(self.cpu_start) as f32 / 1000.0;
        let line = format!(
            "efecto {total_ms:.0} ms · preparar {:.1} ms · pintados {n} · omitidos {} · p95 {p95} µs · CPU del hilo {cpu_ms:.1} ms\n",
            self.prepare_ms, self.skipped
        );
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::temp_dir().join("esgram-fx-trace.log"))
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// Microsegundos de CPU (kernel + usuario) que lleva el hilo actual.
fn thread_cpu_us() -> u64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let z = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut c, mut e, mut k, mut u) = (z, z, z, z);
    // SAFETY: punteros a variables locales; el seudo-manejador del hilo actual siempre es válido.
    unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) };
    let t = |f: FILETIME| ((u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)) / 10;
    t(k) + t(u)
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

/// ¿Sesión de escritorio remoto? (pintar capas translúcidas por RDP es caro).
fn remote_session() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics;
    const SM_REMOTESESSION: i32 = 0x1000;
    // SAFETY: consulta sin punteros.
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}

/// ¿Ahorro de batería activado en Windows?
fn battery_saver() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: estructura local que la llamada rellena.
    unsafe {
        let mut st: SYSTEM_POWER_STATUS = std::mem::zeroed();
        GetSystemPowerStatus(&mut st) != 0 && st.SystemStatusFlag & 1 != 0
    }
}

/// Prepara un efecto: lee preferencias, ancla al cursor y construye el sprite. `shows`: cuántos
/// efectos llegaron juntos (cada uno cuenta como una corrección).
fn prepare(
    effect: &Effect,
    cfg: &EffectsCfg,
    previous: Option<&Active>,
    cache: &mut CaretCache,
    shows: u32,
) -> Option<Active> {
    // Si el usuario sigue escribiendo mientras se prepara (la pregunta ya caducó), se despide.
    let received_ms = clock_ms();
    let ignore = IGNORE_EXCLUSION.load(std::sync::atomic::Ordering::Relaxed);
    if (!ignore && is_excluded()) || user_busy() {
        return None;
    }
    let undo = effect.kind == FxKind::Undo;
    // SAFETY: llamada sin argumentos.
    let fg = unsafe { GetForegroundWindow() } as isize;
    // Un efecto sobre otro ya visible en la misma ventana: no se vuelve a buscar el cursor (ni
    // se bloquea el hilo); la píldora se queda donde está.
    let reuse =
        previous.filter(|p| p.fg == fg && p.timeline.retarget(p.now_ms(), undo).skips_entry());
    let pal = theme::pick(
        theme::system_light(),
        theme::high_contrast(),
        cfg.style,
        effect.kind,
    );
    let count = reuse.map_or(0, |p| p.count) + shows.max(1);
    let t0 = Instant::now();
    // Un solo `build`: al colocar se mide el sprite y es el mismo que se pinta.
    let (pos, scale, sprite) = match reuse {
        Some(p) => (p.pos, p.scale, build(effect, &pal, p.scale, count)),
        None => {
            std::thread::sleep(CARET_SETTLE);
            let (caret, _source) = locate_caret(CARET_TIMEOUT, false, cache, clock_ms());
            let (work, scale) = monitor_at(POINT {
                x: caret[0],
                y: caret[1],
            });
            let sprite = build(effect, &pal, scale, count);
            let gap = (6.0 * scale).round() as i32;
            let pos = place(caret, sprite.pill, sprite.margin, gap, work);
            (pos, scale, sprite)
        }
    };
    let surface = Surface::new(sprite.canvas.w as i32, sprite.canvas.h as i32)?;
    let motion = effective_motion(cfg.motion, remote_session(), battery_saver());
    let reduced = theme::motion_reduced() || motion == FxMotion::Static;
    let start = Instant::now();
    let timeline = match previous {
        // Un efecto sobre otro: se reutiliza la permanencia si el anterior ya se veía.
        Some(prev) => prev.timeline.retarget(prev.now_ms(), undo).rebased(0.0),
        None => Timeline::new(0.0, undo, reduced),
    }
    .with_hold(if effect.kind == FxKind::Ask {
        ASK_HOLD_MS
    } else {
        0.0
    });
    Some(Active {
        ask: effect.kind == FxKind::Ask,
        sprite,
        surface,
        timeline,
        pos,
        start,
        fg,
        count,
        born_ms: received_ms,
        dismissed: false,
        scale,
        frame_ms: frame_ms(motion, cfg.fps),
        baked: None,
        shown: None,
        trace: Trace::start(t0.elapsed().as_secs_f32() * 1000.0),
    })
}

/// Resultado de un paso de la animación.
enum Step {
    /// El efecto terminó.
    Done,
    /// Se actualizó la ventana.
    Painted,
    /// Nada cambió desde el último fotograma: no se tocó la ventana.
    Idle,
}

/// Un paso: el bitmap solo se rehace cuando cambia el subrayado; la opacidad va en el alfa
/// constante y el desplazamiento en la posición de la ventana. Si nada cambió, no hace nada.
fn paint(hwnd: HWND, a: &mut Active) -> Step {
    let t0 = Instant::now();
    let t = a.now_ms();
    let Some(f) = a.timeline.sample(t) else {
        return Step::Done;
    };
    let u = (f.underline * 32.0).round() as u8;
    let upload = a.baked != Some(u);
    if upload {
        let canvas = a.sprite.frame_canvas(f32::from(u) / 32.0);
        a.surface
            .bake(&canvas.to_bgra(a.sprite.anchor, 1.0, 0.0, 1.0));
        a.baked = Some(u);
    }
    let dpi = a.sprite.margin as f32 / 28.0;
    let y = a.pos.1 + (f.dy * dpi).round() as i32;
    let alpha = (f.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    if !upload && a.shown == Some((y, alpha)) {
        if let Some(tr) = a.trace.as_mut() {
            tr.skipped += 1;
        }
        return Step::Idle;
    }
    a.surface.show(hwnd, (a.pos.0, y), alpha, upload);
    a.shown = Some((y, alpha));
    if let Some(tr) = a.trace.as_mut() {
        tr.paint_us.push(t0.elapsed().as_micros() as u32);
    }
    Step::Painted
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    // Solo recibe ratón mientras una pregunta es clicable (si no, es transparente al ratón).
    match msg {
        WM_MOUSEACTIVATE => return 3, // MA_NOACTIVATE: el foco no se mueve
        WM_LBUTTONUP => {
            esgram_platform_win::effect::post_answer(true);
            return 0;
        }
        WM_RBUTTONUP => {
            esgram_platform_win::effect::post_answer(false);
            return 0;
        }
        _ => {}
    }
    // SAFETY: delega en el procedimiento por defecto con los mismos argumentos.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// Hace la ventana transparente al ratón (lo normal) o clicable (una pregunta con `clickable`).
fn set_click_through(hwnd: HWND, through: bool) {
    // SAFETY: `hwnd` es nuestra ventana; solo cambia un bit del estilo extendido.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let bit = WS_EX_TRANSPARENT as isize;
        let new = if through { style | bit } else { style & !bit };
        if new != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
        }
    }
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
    let mut clickable = false;
    let mut cache = CaretCache::default();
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
        let mut shows = 0u32;
        loop {
            match rx.try_recv() {
                Ok(FxMsg::Show(e)) => {
                    latest = Some(e);
                    shows += 1;
                }
                Ok(FxMsg::Config(c)) => cfg = c,
                Ok(FxMsg::Quit) | Err(TryRecvError::Disconnected) => break 'main,
                Err(TryRecvError::Empty) => break,
            }
        }
        if let Some(effect) = latest
            && cfg.enabled
        {
            match prepare(&effect, &cfg, active.as_ref(), &mut cache, shows) {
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

        if let Some(a) = active.as_mut()
            && !a.dismissed
            && last_typed_ms() > a.born_ms
        {
            a.timeline = a.timeline.dismiss(a.now_ms());
            a.dismissed = true;
        }
        if let Some(a) = active.as_mut() {
            match paint(hwnd, a) {
                Step::Done => {
                    if let Some(tr) = a.trace.take() {
                        tr.finish(a.now_ms());
                    }
                    active = None;
                }
                step => {
                    // Mientras el efecto se mueve, ~30 fps; en la permanencia no se pinta y solo
                    // se duerme hasta la salida (o un sondeo corto por si sigues escribiendo).
                    // Un mensaje nuevo (otro efecto) despierta la espera.
                    let wait = match (step, a.timeline.hold_remaining(a.now_ms())) {
                        (Step::Idle, Some(left)) => left.clamp(5.0, HOLD_POLL_MS) as u32,
                        _ => a.frame_ms,
                    };
                    // SAFETY: sin manejadores que esperar; solo duerme hasta un mensaje o el plazo.
                    unsafe {
                        MsgWaitForMultipleObjects(0, null(), 0, wait, QS_ALLINPUT);
                    }
                }
            }
        }
        let want_click = cfg.clickable
            && active
                .as_ref()
                .is_some_and(|a| a.ask && !a.dismissed && a.now_ms() < a.timeline.duration());
        if want_click != clickable {
            set_click_through(hwnd, !want_click);
            clickable = want_click;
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
