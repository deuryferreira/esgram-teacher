//! Icono de la bandeja, menú, avisos y recarga de `config.toml` (hilo principal).
//! Todo el estado vive en este hilo (`thread_local`); el corrector corre en otro hilo y solo
//! habla por canal (`Control`) y por mensajes de ventana (`WM_NOTICE`, `WM_DIED`).

use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant, UNIX_EPOCH};

use esgram_desktop::fx::FxHandle;
use esgram_platform_win::config::{self, Config, ReloadState};
use esgram_platform_win::learn::LearnHandles;
use esgram_platform_win::runner::Control;
use esgram_platform_win::{disable_gate, exclusion_reason, is_active, is_excluded, wake};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, GetDC, ReleaseDC,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    HICON, ICONINFO, IDYES, KillTimer, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MF_CHECKED,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, MessageBoxW, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SW_SHOWNORMAL, SetForegroundWindow,
    SetTimer, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE,
    WM_DESTROY, WM_ENDSESSION, WM_LBUTTONDBLCLK, WM_NULL, WM_QUERYENDSESSION, WM_RBUTTONUP,
    WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
};

use crate::autostart;
use crate::icon::{IconState, icon_rgba};

pub const WM_TRAY: u32 = WM_APP + 1;
pub const WM_NOTICE: u32 = WM_APP + 2;
pub const WM_DIED: u32 = WM_APP + 3;

/// Códigos de `WM_NOTICE` (wParam).
pub const NOTICE_OFF: usize = 0;
pub const NOTICE_ON: usize = 1;
pub const NOTICE_FAILSAFE: usize = 2;
pub const NOTICE_INJECT_FAILED: usize = 3;
pub const NOTICE_RESTART: usize = 4;
pub const NOTICE_LEARN_FAILED: usize = 5;
pub const NOTICE_LANG_ES: usize = 6;
pub const NOTICE_LANG_EN: usize = 7;

/// ¿El idioma activo es inglés? (lo publica el bucle con `Notice::Language`.)
static LANG_EN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn lang_en() -> bool {
    LANG_EN.load(std::sync::atomic::Ordering::SeqCst)
}

const TIMER_ID: usize = 1;
const ID_AUTO: usize = 1;
const ID_CONFIG: usize = 2;
const ID_FOLDER: usize = 3;
const ID_QUIT: usize = 4;
const ID_FORGET: usize = 5;
const ID_NAMES: usize = 6;
const ID_RESTART: usize = 7;
const ID_SETTINGS: usize = 8;
const ID_LANGUAGE: usize = 9;
const ERROR_ICON_SECS: u64 = 5;

struct App {
    tx: Sender<Control>,
    learn: LearnHandles,
    fx: FxHandle,
    config: Config,
    config_path: PathBuf,
    reload: ReloadState,
    names_path: PathBuf,
    names_reload: ReloadState,
    shown: Option<(IconState, String)>,
    error_until: Option<Instant>,
    taskbar_msg: u32,
    tick: u32,
    quitting: bool,
    icon: HICON,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide<const N: usize>(dst: &mut [u16; N], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(N - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

fn stamp(path: &std::path::Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((t.as_millis() as u64, m.len()))
}

/// Crea un icono de bandeja desde píxeles RGBA (DIB de 32 bits).
fn make_icon(state: IconState) -> HICON {
    // SAFETY: FFI de GDI con estructuras locales; los objetos temporales se liberan.
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16) as usize;
        let rgba = icon_rgba(state, size);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32), // de arriba abajo
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let dc = GetDC(null_mut());
        let mut bits: *mut core::ffi::c_void = null_mut();
        let color = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        ReleaseDC(null_mut(), dc);
        if color.is_null() || bits.is_null() {
            return null_mut();
        }
        let dst = std::slice::from_raw_parts_mut(bits.cast::<u8>(), size * size * 4);
        let (dst_px, _) = dst.as_chunks_mut::<4>();
        let (src_px, _) = rgba.as_chunks::<4>();
        for (d, s) in dst_px.iter_mut().zip(src_px) {
            // RGBA → BGRA premultiplicado
            let a = u32::from(s[3]);
            d[0] = (u32::from(s[2]) * a / 255) as u8;
            d[1] = (u32::from(s[1]) * a / 255) as u8;
            d[2] = (u32::from(s[0]) * a / 255) as u8;
            d[3] = s[3];
        }
        let mask_bytes = vec![0u8; size * size.div_ceil(16) * 2];
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, mask_bytes.as_ptr().cast());
        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&icon_info);
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

fn notify(hwnd: HWND, msg: u32, icon: HICON, tip: &str, info: Option<(&str, &str, bool)>) {
    // SAFETY: estructura local inicializada; `hwnd` es nuestra ventana.
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = icon;
        copy_wide(&mut nid.szTip, tip);
        if let Some((title, text, warning)) = info {
            nid.uFlags |= NIF_INFO;
            copy_wide(&mut nid.szInfoTitle, title);
            copy_wide(&mut nid.szInfo, text);
            nid.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        }
        Shell_NotifyIconW(msg, &nid);
    }
}

fn balloon(hwnd: HWND, title: &str, text: &str, warning: bool) {
    APP.with(|a| {
        if let Some(app) = a.borrow().as_ref() {
            let tip = app
                .shown
                .as_ref()
                .map_or("ESGRAM", |s| s.1.as_str())
                .to_string();
            notify(
                hwnd,
                NIM_MODIFY,
                app.icon,
                &tip,
                Some((title, text, warning)),
            );
        }
    });
}

fn current_state(app: &App) -> (IconState, String) {
    let (state, tip) = current_state_text(app);
    // La versión va en el tooltip: «ESGRAM 1.1.0: activo».
    let tip = tip.replacen("ESGRAM:", &format!("ESGRAM {}:", esgram_engine::VERSION), 1);
    (state, tip)
}

fn current_state_text(app: &App) -> (IconState, String) {
    if app.error_until.is_some_and(|t| t > Instant::now()) {
        return (IconState::Error, "ESGRAM: error en config.toml".into());
    }
    if !is_active() {
        return (IconState::Paused, "ESGRAM: pausado".into());
    }
    if is_excluded() {
        let reason = exclusion_reason();
        let tip = if reason.is_empty() {
            "ESGRAM: comprobando…".to_string()
        } else {
            format!("ESGRAM: {reason}")
        };
        return (IconState::Excluded, tip);
    }
    let tip = if lang_en() {
        "ESGRAM: activo · English (US)"
    } else {
        "ESGRAM: activo"
    };
    (IconState::Active, tip.into())
}

/// Redibuja el icono solo si cambió el estado o el texto.
fn refresh(hwnd: HWND, force_add: bool) {
    APP.with(|a| {
        let mut guard = a.borrow_mut();
        let Some(app) = guard.as_mut() else { return };
        let now = current_state(app);
        if !force_add && app.shown.as_ref() == Some(&now) {
            return;
        }
        let icon = make_icon(now.0);
        if icon.is_null() {
            return;
        }
        let old = std::mem::replace(&mut app.icon, icon);
        notify(
            hwnd,
            if force_add { NIM_ADD } else { NIM_MODIFY },
            icon,
            &now.1,
            None,
        );
        // SAFETY: `old` es un icono propio, ya sustituido en la bandeja.
        if !old.is_null() {
            unsafe { DestroyIcon(old) };
        }
        app.shown = Some(now);
    });
}

fn send(control: Control) {
    APP.with(|a| {
        if let Some(app) = a.borrow().as_ref() {
            let _ = app.tx.send(control);
        }
    });
    wake();
}

fn open_path(path: &std::path::Path) {
    let p = wide(&path.display().to_string());
    let verb = wide("open");
    // SAFETY: cadenas UTF-16 terminadas en nul vigentes durante la llamada.
    let rc = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            p.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if (rc as isize) <= 32 {
        let notepad = wide("notepad.exe");
        // SAFETY: igual que arriba.
        unsafe {
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                notepad.as_ptr(),
                p.as_ptr(),
                null(),
                SW_SHOWNORMAL,
            )
        };
    }
}

fn show_menu(hwnd: HWND) {
    // SAFETY: menú propio creado y destruido aquí; el cursor se lee en un POINT local.
    unsafe {
        let menu = CreatePopupMenu();
        let auto = wide("Autocorrección");
        let settings = wide("Configuración…");
        let cfg = wide("Editar config.toml…");
        let folder = wide("Abrir carpeta de configuración");
        let forget = wide("Borrar lo aprendido…");
        let names_label = wide("Editar nombres…");
        let language_label = wide(if lang_en() {
            "Cambiar a español"
        } else {
            "Cambiar a English (US)"
        });
        let restart_label = wide("Reiniciar ESGRAM");
        let quit_label = wide("Salir");
        let flags = if is_active() {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let title = wide(&format!("ESGRAM v{}", esgram_engine::VERSION));
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, title.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, flags, ID_AUTO, auto.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, ID_LANGUAGE, language_label.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_SETTINGS, settings.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_CONFIG, cfg.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_FOLDER, folder.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_NAMES, names_label.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_FORGET, forget.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, ID_RESTART, restart_label.as_ptr());
        AppendMenuW(menu, MF_STRING, ID_QUIT, quit_label.as_ptr());
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd); // sin esto el menú no se cierra al hacer clic fuera
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match cmd as usize {
            ID_AUTO => send(Control::SetAuto(!is_active())),
            ID_LANGUAGE => send(Control::ToggleLanguage),
            ID_SETTINGS => open_settings(),
            ID_CONFIG => {
                if let Some(p) = APP.with(|a| a.borrow().as_ref().map(|x| x.config_path.clone())) {
                    open_path(&p);
                }
            }
            ID_FOLDER => {
                if let Some(p) = APP.with(|a| {
                    a.borrow()
                        .as_ref()
                        .and_then(|x| x.config_path.parent().map(std::path::Path::to_path_buf))
                }) {
                    open_path(&p);
                }
            }
            ID_NAMES => {
                if let Some(p) = APP.with(|a| a.borrow().as_ref().map(|x| x.names_path.clone())) {
                    open_path(&p);
                }
            }
            ID_FORGET => forget_learned(hwnd),
            ID_RESTART => restart(hwnd),
            ID_QUIT => quit(hwnd),
            _ => {}
        }
    }
}

/// «Borrar lo aprendido…»: pide confirmación y vacía el almacén de aprendizaje.
fn forget_learned(hwnd: HWND) {
    let text = wide(
        "¿Borrar todo lo que ESGRAM ha aprendido (palabras corregidas, deshechas y desconocidas)?\n\nNo se puede deshacer.",
    );
    let caption = wide("ESGRAM");
    // SAFETY: cadenas UTF-16 terminadas en nul vigentes durante la llamada.
    let answer = unsafe {
        MessageBoxW(
            hwnd,
            text.as_ptr(),
            caption.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        )
    };
    if answer == IDYES
        && let Some(handle) = APP.with(|a| a.borrow().as_ref().map(|x| x.learn.clone()))
    {
        handle.clear();
        balloon(hwnd, "ESGRAM", "Se borró lo aprendido.", false);
    }
}

/// Título de la ventana de ajustes (el mismo de `app/tauri.conf.json`).
const SETTINGS_TITLE: &str = "ESGRAM · Configuración";

/// Abre la ventana de ajustes: si ya existe la trae al frente; si no, lanza `esgram-settings.exe`
/// (junto a este ejecutable). Sin él, abre `config.toml` en el editor como antes.
fn open_settings() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SW_RESTORE, ShowWindow,
    };
    let title = wide(SETTINGS_TITLE);
    // SAFETY: cadena UTF-16 terminada en nul; el HWND devuelto se usa al momento.
    unsafe {
        let existing = FindWindowW(null(), title.as_ptr());
        if !existing.is_null() {
            if IsIconic(existing) != 0 {
                ShowWindow(existing, SW_RESTORE);
            }
            SetForegroundWindow(existing);
            return;
        }
    }
    let exe = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("esgram-settings.exe")));
    match exe {
        Some(p) if p.is_file() => {
            let _ = std::process::Command::new(p).spawn();
        }
        _ => {
            if let Some(p) = APP.with(|a| a.borrow().as_ref().map(|x| x.config_path.clone())) {
                open_path(&p);
            }
        }
    }
}

/// Lanza una copia nueva (que espera a que esta termine) y cierra esta.
fn restart(hwnd: HWND) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(exe) = std::env::current_exe() else {
        balloon(
            hwnd,
            "ESGRAM",
            "No se pudo reiniciar: no se encontró el ejecutable.",
            true,
        );
        return;
    };
    let started = std::process::Command::new(exe)
        .arg(format!("--restart-after={}", std::process::id()))
        .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
        .spawn();
    match started {
        Ok(_) => quit(hwnd),
        Err(e) => balloon(hwnd, "ESGRAM", &format!("No se pudo reiniciar: {e}"), true),
    }
}

fn quit(hwnd: HWND) {
    disable_gate(); // el teclado vuelve a la normalidad al instante
    APP.with(|a| {
        if let Some(app) = a.borrow_mut().as_mut() {
            app.quitting = true;
        }
    });
    send(Control::Quit);
    // SAFETY: `hwnd` es nuestra ventana, destruida desde su propio hilo.
    unsafe { DestroyWindow(hwnd) };
}

/// Sondea `nombres.txt` y aplica los cambios válidos; si hay un error, avisa con la línea.
fn check_names(hwnd: HWND) {
    let outcome = APP.with(|a| {
        let mut guard = a.borrow_mut();
        let app = guard.as_mut()?;
        if !app.names_reload.tick(stamp(&app.names_path)) {
            return None;
        }
        let text = std::fs::read_to_string(&app.names_path).ok()?;
        Some(match esgram_dictionary::Names::parse_user(&text) {
            Ok(names) => {
                let _ = app.tx.send(Control::SetNames(std::sync::Arc::new(names)));
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        })
    });
    if let Some(Err(msg)) = outcome {
        balloon(
            hwnd,
            "Error en nombres.txt",
            &format!("{msg}\nSe conserva la lista anterior."),
            true,
        );
    }
}

/// Sondea `config.toml` (cada ~1 s) y aplica los cambios válidos.
fn check_reload(hwnd: HWND) {
    let outcome = APP.with(|a| {
        let mut guard = a.borrow_mut();
        let app = guard.as_mut()?;
        if !app.reload.tick(stamp(&app.config_path)) {
            return None;
        }
        let text = std::fs::read_to_string(&app.config_path).ok()?;
        Some(match config::parse(&text) {
            Ok(new) => {
                if new != app.config {
                    let _ = app.tx.send(Control::Apply(Box::new(new.clone())));
                    app.fx.set_config(new.effects);
                    if new.learning != app.config.learning {
                        app.learn
                            .set_thresholds(esgram_platform_win::learn::thresholds(&new.learning));
                    }
                    if new.startup != app.config.startup
                        && let Ok(exe) = std::env::current_exe()
                    {
                        autostart::sync(new.startup, &exe);
                    }
                    app.config = new;
                }
                Ok(())
            }
            Err(e) => {
                app.error_until = Some(Instant::now() + Duration::from_secs(ERROR_ICON_SECS));
                Err(e.to_string())
            }
        })
    });
    match outcome {
        Some(Ok(())) => wake(),
        Some(Err(msg)) => {
            balloon(
                hwnd,
                "Error en config.toml",
                &format!("{msg}\nSe conserva la configuración anterior."),
                true,
            );
        }
        None => {}
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            let check = APP.with(|a| {
                a.borrow_mut().as_mut().is_some_and(|app| {
                    app.tick = app.tick.wrapping_add(1);
                    app.tick % 2 == 0
                })
            });
            if check {
                check_reload(hwnd);
                check_names(hwnd);
            }
            refresh(hwnd, false);
            0
        }
        WM_TRAY => {
            match l as u32 {
                WM_RBUTTONUP => show_menu(hwnd),
                WM_LBUTTONDBLCLK => send(Control::SetAuto(!is_active())),
                _ => {}
            }
            0
        }
        WM_NOTICE => {
            match w {
                NOTICE_LANG_ES | NOTICE_LANG_EN => {
                    LANG_EN.store(w == NOTICE_LANG_EN, std::sync::atomic::Ordering::SeqCst);
                }
                NOTICE_FAILSAFE => balloon(
                    hwnd,
                    "ESGRAM en pausa",
                    "El sistema tardó en responder y la corrección se pausó. Actívala desde el menú.",
                    true,
                ),
                NOTICE_INJECT_FAILED => balloon(
                    hwnd,
                    "ESGRAM",
                    "No se pudo escribir en la aplicación activa (¿se ejecuta como administrador?).",
                    true,
                ),
                NOTICE_LEARN_FAILED => balloon(
                    hwnd,
                    "ESGRAM",
                    "No se pudo guardar lo aprendido; ESGRAM sigue corrigiendo con normalidad.",
                    false,
                ),
                NOTICE_RESTART => balloon(
                    hwnd,
                    "ESGRAM",
                    "El cambio de diccionario se aplicará al reiniciar ESGRAM.",
                    false,
                ),
                _ => {}
            }
            refresh(hwnd, false);
            0
        }
        WM_DIED => {
            let quitting = APP.with(|a| a.borrow().as_ref().is_none_or(|x| x.quitting));
            if !quitting {
                disable_gate();
                balloon(
                    hwnd,
                    "ESGRAM se detuvo",
                    "El corrector terminó inesperadamente.",
                    true,
                );
                APP.with(|a| {
                    if let Some(app) = a.borrow_mut().as_mut() {
                        app.error_until = Some(Instant::now() + Duration::from_secs(3600));
                    }
                });
                refresh(hwnd, false);
            }
            0
        }
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            disable_gate();
            0
        }
        WM_CLOSE => {
            quit(hwnd);
            0
        }
        WM_DESTROY => {
            // SAFETY: elimina nuestro icono y el temporizador; luego termina el bucle.
            unsafe {
                KillTimer(hwnd, TIMER_ID);
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd;
                nid.uID = 1;
                Shell_NotifyIconW(NIM_DELETE, &nid);
                PostQuitMessage(0);
            }
            0
        }
        _ => {
            let taskbar = APP.with(|a| a.borrow().as_ref().map_or(0, |x| x.taskbar_msg));
            if taskbar != 0 && msg == taskbar {
                refresh(hwnd, true); // el Explorador se reinició: volver a poner el icono
                return 0;
            }
            // SAFETY: reenvío estándar.
            unsafe { DefWindowProcW(hwnd, msg, w, l) }
        }
    }
}

/// Crea la ventana oculta, el icono y el temporizador. Devuelve el `HWND` como entero.
pub fn create(
    tx: Sender<Control>,
    learn: LearnHandles,
    fx: FxHandle,
    config: Config,
    config_path: PathBuf,
    names_path: PathBuf,
    startup_error: Option<String>,
) -> isize {
    // SAFETY: registro de clase y ventana con cadenas UTF-16 vigentes.
    unsafe {
        let class = wide("ESGRAM_TRAY");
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
        let title = wide("ESGRAM");
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        let taskbar_msg = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        let mut reload = ReloadState::default();
        reload.mark_applied(stamp(&config_path));
        let mut names_reload = ReloadState::default();
        names_reload.mark_applied(stamp(&names_path));
        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                tx,
                learn,
                fx,
                config,
                config_path,
                reload,
                names_path,
                names_reload,
                shown: None,
                error_until: None,
                taskbar_msg,
                tick: 0,
                quitting: false,
                icon: null_mut(),
            });
        });
        refresh(hwnd, true);
        if let Some(err) = startup_error {
            APP.with(|a| {
                if let Some(app) = a.borrow_mut().as_mut() {
                    app.error_until = Some(Instant::now() + Duration::from_secs(ERROR_ICON_SECS));
                }
            });
            balloon(
                hwnd,
                "Error en config.toml",
                &format!("{err}\nSe usan los valores por defecto."),
                true,
            );
        }
        SetTimer(hwnd, TIMER_ID, 500, None);
        hwnd as isize
    }
}

/// Bucle de mensajes del hilo principal; termina cuando se destruye la ventana.
pub fn message_loop() {
    // SAFETY: bucle estándar de mensajes.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Publica un mensaje de la ventana desde otro hilo.
pub fn post(hwnd: isize, msg: u32, w: usize) {
    // SAFETY: `PostMessageW` es seguro entre hilos; si la ventana ya no existe, falla sin más.
    unsafe { PostMessageW(hwnd as HWND, msg, w, 0) };
}
