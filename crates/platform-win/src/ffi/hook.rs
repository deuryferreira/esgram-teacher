//! Hilo del hook: instala los hooks, bombea mensajes y encola eventos crudos.
//! Los callbacks solo construyen un `RawEvent` y lo envían por el canal; nunca bloquean.
//! Son de solo lectura salvo con el gate activo (`ACTIVE`, apagado por defecto): entonces
//! pueden tragarse delimitadores (ver `gate.rs`) que el consumidor reproduce siempre.

use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, SyncSender};
use std::sync::{Mutex, OnceLock, RwLock};
use std::thread::Thread;
use std::time::Instant;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyboardLayout};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EVENT_OBJECT_FOCUS, EVENT_SYSTEM_FOREGROUND,
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, HC_ACTION, KBDLLHOOKSTRUCT,
    LLKHF_EXTENDED, LLKHF_INJECTED, LLKHF_UP, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    PeekMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN,
    WM_USER, WM_XBUTTONDOWN,
};

use super::HookError;
use crate::ESGRAM_EXTRA_INFO;
use crate::exclusions::ExclusionList;
use crate::gate::{GateInput, Verdict, decide};
use crate::hotkeys::{Hotkey, MAX_HOTKEYS, ModMask, find};
use crate::keys::{RawEvent, RawKey, Swallow};

pub(crate) static TX: Mutex<Option<Sender<RawEvent>>> = Mutex::new(None);
pub(crate) static STARTED: AtomicBool = AtomicBool::new(false);

/// El gate (supresión de delimitadores) solo actúa si está activo.
pub(crate) static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Los atajos globales funcionan (aunque la autocorrección `ACTIVE` esté apagada).
pub(crate) static HOTKEYS: AtomicBool = AtomicBool::new(false);
/// Tabla de atajos (`Hotkey::pack`; 0 = vacío). Sin bloqueos: el callback no puede esperar.
pub(crate) static TABLE: [AtomicU32; MAX_HOTKEYS] = [const { AtomicU32::new(0) }; MAX_HOTKEYS];
/// VK de un atajo ya disparado cuyo *up* aún no se ha visto (0 = ninguno).
pub(crate) static SWALLOWING: AtomicU16 = AtomicU16::new(0);
/// Ventana o campo excluido. Empieza en `true` y solo el hilo UIA lo baja (ante la duda, excluido).
pub(crate) static EXCLUDED: AtomicBool = AtomicBool::new(true);
/// Generación de la evaluación de foco: cada cambio la incrementa y descarta resultados viejos.
pub(crate) static GEN: AtomicU64 = AtomicU64::new(0);
/// El hilo UIA debe seguir vivo.
pub(crate) static RUNNING: AtomicBool = AtomicBool::new(false);
/// Último motivo de exclusión (vacío si no está excluido). Nunca contiene lo que se escribe.
pub(crate) static REASON: Mutex<String> = Mutex::new(String::new());
/// Programa en primer plano (nombre normalizado, p. ej. `slack.exe`), con un número de secuencia
/// que sube cada vez que se publica. Se publica **antes** de bajar `EXCLUDED`: así, mientras no
/// se sabe en qué programa se escribe, todo está excluido y no se corrige con el idioma de otro.
pub(crate) static FG_APP: Mutex<(u64, Option<String>)> = Mutex::new((0, None));
static LIST: RwLock<Option<ExclusionList>> = RwLock::new(None);
static WORKER: Mutex<Option<Thread>> = Mutex::new(None);

pub(crate) fn exclusion_list() -> ExclusionList {
    LIST.read().ok().and_then(|l| l.clone()).unwrap_or_default()
}

pub(crate) fn set_exclusion_list(list: ExclusionList) {
    if let Ok(mut l) = LIST.write() {
        *l = Some(list);
    }
    invalidate_focus();
}

/// Marca excluido y pide reevaluar. No bloquea: solo atómicos y `unpark` (apto para el hook).
pub(crate) fn invalidate_focus() {
    EXCLUDED.store(true, Ordering::SeqCst);
    GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(w) = WORKER.try_lock()
        && let Some(t) = w.as_ref()
    {
        t.unpark();
    }
}

pub(crate) fn start_worker() {
    RUNNING.store(true, Ordering::SeqCst);
    let handle = std::thread::Builder::new()
        .name("uia-worker".into())
        .spawn(super::uia::run_worker);
    if let Ok(h) = handle
        && let Ok(mut w) = WORKER.lock()
    {
        *w = Some(h.thread().clone());
    }
    invalidate_focus();
}

pub(crate) fn stop_worker() {
    RUNNING.store(false, Ordering::SeqCst);
    if let Ok(mut w) = WORKER.lock()
        && let Some(t) = w.take()
    {
        t.unpark();
    }
}

/// El watchdog desactivó el gate porque el consumidor tardó demasiado.
pub(crate) static FAILSAFE: AtomicBool = AtomicBool::new(false);
/// La ventana en primer plano tiene más privilegios que nosotros: no se suprime nada.
pub(crate) static FG_ELEVATED: AtomicBool = AtomicBool::new(true);
/// Eventos contados que el consumidor aún no ha terminado de procesar.
pub(crate) static INFLIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static LAST_PROGRESS_MS: AtomicU64 = AtomicU64::new(0);
static EPOCH: OnceLock<Instant> = OnceLock::new();
/// Si el consumidor no avanza en este tiempo con eventos retenidos, se apaga el gate.
const WATCHDOG_MS: u64 = 250;

pub(crate) fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Resta uno a `INFLIGHT` sin pasar de cero (el watchdog puede haberlo puesto a 0).
pub(crate) fn settle() {
    let _ = INFLIGHT.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
    LAST_PROGRESS_MS.store(now_ms(), Ordering::SeqCst);
}

/// Latido del consumidor: está vivo aunque aún no haya terminado la tecla (p. ej. inyectando una
/// corrección larga con pausas). Sin esto, escribir mientras se inyecta disparaba el watchdog.
pub(crate) fn touch() {
    LAST_PROGRESS_MS.store(now_ms(), Ordering::SeqCst);
}

/// Pide al consumidor que despierte (`next_item` devuelve un ítem vacío).
pub(crate) fn wake() {
    let _ = send(RawEvent::Wake);
}

fn send(ev: RawEvent) -> bool {
    if let Ok(guard) = TX.try_lock()
        && let Some(tx) = guard.as_ref()
    {
        return tx.send(ev).is_ok();
    }
    false
}

fn pressed(vk: i32) -> bool {
    // SAFETY: llamada sin punteros.
    unsafe { GetAsyncKeyState(vk) < 0 }
}

fn held_mask() -> ModMask {
    ModMask {
        ctrl: pressed(0x11),
        shift: pressed(0x10),
        alt: pressed(0x12),
        win: pressed(0x5B) || pressed(0x5C),
    }
}

fn load_table() -> Vec<Hotkey> {
    TABLE
        .iter()
        .filter_map(|t| Hotkey::unpack(t.load(Ordering::SeqCst)))
        .collect()
}

/// Ctrl solo, Alt solo o Win (AltGr = Ctrl+Alt no cuenta).
fn shortcut_mods() -> bool {
    let (ctrl, alt) = (pressed(0x11), pressed(0x12));
    (ctrl ^ alt) || pressed(0x5B) || pressed(0x5C)
}

unsafe extern "system" fn kb_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: con HC_ACTION, `l` apunta a un KBDLLHOOKSTRUCT válido durante el callback.
        let info = unsafe { &*(l as *const KBDLLHOOKSTRUCT) };
        let injected = info.flags & LLKHF_INJECTED != 0;
        let own = injected && info.dwExtraInfo == ESGRAM_EXTRA_INFO;
        let up = info.flags & LLKHF_UP != 0;
        let vk = info.vkCode as u16;

        if !own && !up && vk == 0x09 {
            invalidate_focus(); // Tab cambia el campo enfocado
        }
        let mut counted = false;
        let mut verdict = Verdict::Pass;
        let auto = ACTIVE.load(Ordering::SeqCst);
        if !own && (auto || HOTKEYS.load(Ordering::SeqCst)) {
            let now = now_ms();
            let stuck = INFLIGHT.load(Ordering::SeqCst) > 0
                && now.saturating_sub(LAST_PROGRESS_MS.load(Ordering::SeqCst)) > WATCHDOG_MS;
            if stuck {
                // El consumidor no responde: soltar todo y dejar pasar el teclado.
                FAILSAFE.store(true, Ordering::SeqCst);
                ACTIVE.store(false, Ordering::SeqCst);
                HOTKEYS.store(false, Ordering::SeqCst);
                SWALLOWING.store(0, Ordering::SeqCst);
                INFLIGHT.store(0, Ordering::SeqCst);
            } else {
                let prev = INFLIGHT.fetch_add(1, Ordering::SeqCst);
                if prev == 0 {
                    LAST_PROGRESS_MS.store(now, Ordering::SeqCst);
                }
                counted = true;
                let hotkey = if HOTKEYS.load(Ordering::SeqCst) {
                    find(&load_table(), vk, held_mask())
                } else {
                    None
                };
                let swallowing = SWALLOWING.load(Ordering::SeqCst);
                verdict = decide(&GateInput {
                    vk,
                    up,
                    own,
                    inflight_before: prev,
                    shortcut_mods: shortcut_mods(),
                    fg_elevated: FG_ELEVATED.load(Ordering::SeqCst),
                    auto,
                    hotkey,
                    swallowing: (swallowing != 0).then_some(swallowing),
                    excluded: EXCLUDED.load(Ordering::SeqCst),
                });
                match verdict {
                    Verdict::Swallow(Swallow::Fire(_)) => SWALLOWING.store(vk, Ordering::SeqCst),
                    Verdict::Swallow(Swallow::Release) => SWALLOWING.store(0, Ordering::SeqCst),
                    _ => {}
                }
            }
        }
        let mut suppress = verdict != Verdict::Pass;

        // SAFETY: llamadas sin punteros de entrada; el HKL se captura aquí, en el momento.
        let hkl = unsafe {
            GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), null_mut()))
        } as usize;
        let sent = send(RawEvent::Key(RawKey {
            vk,
            scan: info.scanCode as u16,
            extended: info.flags & LLKHF_EXTENDED != 0,
            up,
            injected,
            own,
            hkl,
            counted,
            suppressed: verdict == Verdict::Hold,
            excluded: EXCLUDED.load(Ordering::SeqCst),
            swallow: match verdict {
                Verdict::Swallow(sw) => Some(sw),
                _ => None,
            },
        }));
        if !sent {
            // Nadie recibirá el evento: no se puede reproducir, así que no se traga.
            if counted {
                settle();
            }
            suppress = false;
        }
        if suppress {
            return 1;
        }
    }
    // SAFETY: reenvío de los mismos argumentos a la cadena de hooks.
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}

unsafe extern "system" fn mouse_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && matches!(
            w as u32,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        )
    {
        // SAFETY: con HC_ACTION, `l` apunta a un MSLLHOOKSTRUCT válido durante el callback.
        let info = unsafe { &*(l as *const MSLLHOOKSTRUCT) };
        let own = info.flags & LLMHF_INJECTED != 0 && info.dwExtraInfo == ESGRAM_EXTRA_INFO;
        if !own {
            invalidate_focus();
        }
        let _ = send(RawEvent::MouseDown { own });
    }
    // SAFETY: reenvío de los mismos argumentos a la cadena de hooks.
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if event == EVENT_OBJECT_FOCUS {
        invalidate_focus(); // el foco cambió de elemento dentro de la ventana
        return;
    }
    if event == EVENT_SYSTEM_FOREGROUND {
        update_fg_elevated();
        invalidate_focus();
        SWALLOWING.store(0, Ordering::SeqCst); // Win+L u otro cambio pudo perder el *up*
        let _ = send(RawEvent::Foreground);
    }
}

/// ¿El proceso `pid` corre elevado? `None` si no se puede consultar.
fn elevated(pid: u32) -> Option<bool> {
    // SAFETY: todo es FFI con punteros locales válidos; los handles se cierran.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut token = null_mut();
        let ok = OpenProcessToken(process, TOKEN_QUERY, &mut token);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        let mut info = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut info as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        (ok != 0).then_some(info.TokenIsElevated != 0)
    }
}

/// Recalcula si la ventana en primer plano tiene más privilegios que nosotros (UIPI): ahí
/// `SendInput` no llegaría y una tecla suprimida se perdería. Ante la duda, se asume que sí.
fn update_fg_elevated() {
    let mut pid = 0u32;
    // SAFETY: `pid` es un puntero local válido.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    // SAFETY: llamada sin punteros.
    let own_pid = unsafe { GetCurrentProcessId() };
    let blocked = if elevated(own_pid) == Some(true) {
        false
    } else {
        elevated(pid).unwrap_or(true)
    };
    FG_ELEVATED.store(blocked, Ordering::SeqCst);
}

/// Cuerpo del hilo: los hooks deben instalarse en el mismo hilo que bombea los mensajes.
pub(crate) fn run_hook_thread(ready: SyncSender<Result<u32, HookError>>) {
    // SAFETY: todo el bloque es FFI de Windows con punteros propios y válidos; los handles no
    // salen de este hilo.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        // Crea la cola de mensajes del hilo para que PostThreadMessage(WM_QUIT) funcione.
        PeekMessageW(&mut msg, null_mut(), WM_USER, WM_USER, PM_NOREMOVE);

        let module = GetModuleHandleW(null());
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), module, 0);
        if kb.is_null() {
            let _ = ready.send(Err(HookError::Install(GetLastError())));
            return;
        }
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
        if mouse.is_null() {
            let code = GetLastError();
            UnhookWindowsHookEx(kb);
            let _ = ready.send(Err(HookError::Install(code)));
            return;
        }
        let focus = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            null_mut(),
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        let item_focus = SetWinEventHook(
            EVENT_OBJECT_FOCUS,
            EVENT_OBJECT_FOCUS,
            null_mut(),
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        if focus.is_null() || item_focus.is_null() {
            let code = GetLastError();
            UnhookWindowsHookEx(mouse);
            UnhookWindowsHookEx(kb);
            let _ = ready.send(Err(HookError::Install(code)));
            return;
        }

        update_fg_elevated();
        let _ = ready.send(Ok(GetCurrentThreadId()));
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }

        UnhookWinEvent(item_focus);
        UnhookWinEvent(focus);
        UnhookWindowsHookEx(mouse);
        UnhookWindowsHookEx(kb);
    }
    // Soltar el emisor hace que el receptor vea la desconexión.
    if let Ok(mut tx) = TX.lock() {
        *tx = None;
    }
    ACTIVE.store(false, Ordering::SeqCst);
    HOTKEYS.store(false, Ordering::SeqCst);
    INFLIGHT.store(0, Ordering::SeqCst);
    STARTED.store(false, Ordering::SeqCst);
}
