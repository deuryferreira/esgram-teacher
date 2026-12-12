//! API pública del hook de entrada de Windows (solo lectura).

mod apps;
pub use apps::{OpenApp, open_apps};
mod caret;
pub use caret::{ScreenRect, locate as locate_caret};
mod hook;
mod inject;
mod uia;
mod unicode;

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel, sync_channel};
use std::thread::JoinHandle;

use esgram_engine::InputEvent;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};

use crate::keys::{RawEvent, RawKey};
use crate::plan::{HeldMods, InputDesc};
use crate::translate::Translator;
use unicode::WinCharSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookError {
    AlreadyStarted,
    /// Código de `GetLastError` al instalar un hook.
    Install(u32),
    ThreadDied,
}

impl std::fmt::Display for HookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HookError::AlreadyStarted => write!(f, "el hook ya está activo"),
            HookError::Install(code) => write!(f, "no se pudo instalar el hook (error {code})"),
            HookError::ThreadDied => write!(f, "el hilo del hook terminó inesperadamente"),
        }
    }
}

impl std::error::Error for HookError {}

/// Un evento crudo ya traducido. `key` es la tecla real si lo era; si `key.suppressed`, el
/// consumidor **debe** reproducirla (con `inject` + `build_plan`) pase lo que pase.
#[derive(Debug, Clone)]
pub struct HookItem {
    pub events: Vec<InputEvent>,
    pub key: Option<RawKey>,
}

/// Termina de procesar un evento contado (`key.counted`). Llamar exactamente una vez por ítem,
/// después de inyectar.
pub fn settle() {
    hook::settle();
}

/// Despierta al bucle del consumidor desde otro hilo.
pub fn wake() {
    hook::wake();
}

/// ¿Está activa la autocorrección? (lectura desde cualquier hilo)
pub fn is_active() -> bool {
    hook::ACTIVE.load(Ordering::SeqCst)
}

/// ¿Está excluido el primer plano o el campo enfocado?
pub fn is_excluded() -> bool {
    hook::EXCLUDED.load(Ordering::SeqCst)
}

/// Motivo de la exclusión actual (vacío si no hay). Nunca incluye lo que se escribe.
pub fn exclusion_reason() -> String {
    hook::REASON.lock().map(|r| r.clone()).unwrap_or_default()
}

/// Impide una segunda instancia (dos hooks corregirían dos veces). El guard cierra el handle.
pub struct InstanceGuard(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: un handle de mutex del sistema puede cerrarse desde cualquier hilo.
unsafe impl Send for InstanceGuard {}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        // SAFETY: el handle es válido y propio.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// ¿Hay un corrector residente en ejecución? (mira el mutex de `single_instance`, sin tomarlo).
pub fn is_running() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::OpenMutexW;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let name: Vec<u16> = "Local\\ESGRAM-instancia\0".encode_utf16().collect();
    // SAFETY: cadena UTF-16 terminada en nul; el handle, si existe, se cierra enseguida.
    unsafe {
        let h = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        if h.is_null() {
            return false;
        }
        CloseHandle(h);
        true
    }
}

/// `None` si ya hay otra instancia en ejecución.
pub fn single_instance() -> Option<InstanceGuard> {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "Local\\ESGRAM-instancia\0".encode_utf16().collect();
    // SAFETY: `name` es una cadena UTF-16 terminada en nul que vive durante la llamada.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    // SAFETY: llamada sin punteros.
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if handle.is_null() || already {
        if !handle.is_null() {
            // SAFETY: handle válido recién creado.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
        }
        return None;
    }
    Some(InstanceGuard(handle))
}

/// Apaga el gate al instante (para el manejador de Ctrl+C de la consola).
pub fn disable_gate() {
    hook::ACTIVE.store(false, Ordering::SeqCst);
    hook::HOTKEYS.store(false, Ordering::SeqCst);
}

/// Hook global de teclado y mouse. Entrega `InputEvent` ya traducidos; no modifica nada.
pub struct InputHook {
    rx: Receiver<RawEvent>,
    thread_id: u32,
    join: Option<JoinHandle<()>>,
    translator: Translator,
    source: WinCharSource,
    queue: VecDeque<InputEvent>,
    buf: Vec<InputEvent>,
}

/// En una ventana o campo excluido el motor no debe ver ningún carácter: solo `Reset`.
fn hide_if_excluded(raw: RawEvent, buf: &mut Vec<InputEvent>) {
    if let RawEvent::Key(k) = raw
        && k.excluded
        && !buf.is_empty()
    {
        buf.clear();
        buf.push(InputEvent::Reset);
    }
}

/// Instala el hook. Solo puede haber uno activo.
pub fn start() -> Result<InputHook, HookError> {
    if hook::STARTED.swap(true, Ordering::SeqCst) {
        return Err(HookError::AlreadyStarted);
    }
    for (slot, h) in hook::TABLE.iter().zip(crate::hotkeys::defaults()) {
        slot.store(h.pack(), Ordering::SeqCst);
    }
    let (tx, rx) = channel();
    if let Ok(mut slot) = hook::TX.lock() {
        *slot = Some(tx);
    }
    hook::start_worker();
    let (ready_tx, ready_rx) = sync_channel(1);
    let join = std::thread::spawn(move || hook::run_hook_thread(ready_tx));
    match ready_rx.recv() {
        Ok(Ok(thread_id)) => Ok(InputHook {
            rx,
            thread_id,
            join: Some(join),
            translator: Translator::default(),
            source: WinCharSource,
            queue: VecDeque::new(),
            buf: Vec::new(),
        }),
        other => {
            let _ = join.join();
            if let Ok(mut slot) = hook::TX.lock() {
                *slot = None;
            }
            hook::STARTED.store(false, Ordering::SeqCst);
            hook::stop_worker();
            Err(match other {
                Ok(Err(e)) => e,
                _ => HookError::ThreadDied,
            })
        }
    }
}

impl InputHook {
    /// Espera el siguiente evento; `None` si el hook terminó.
    pub fn recv(&mut self) -> Option<InputEvent> {
        loop {
            if let Some(ev) = self.queue.pop_front() {
                return Some(ev);
            }
            let raw = self.rx.recv().ok()?;
            self.translate(raw);
        }
    }

    pub fn try_recv(&mut self) -> Option<InputEvent> {
        loop {
            if let Some(ev) = self.queue.pop_front() {
                return Some(ev);
            }
            let raw = self.rx.try_recv().ok()?;
            self.translate(raw);
        }
    }

    /// Siguiente evento crudo traducido, con la tecla original (API del ejecutor; no mezclar con
    /// `recv`). El consumidor debe llamar a `settle` si `key.counted`.
    pub fn next_item(&mut self) -> Option<HookItem> {
        let raw = self.rx.recv().ok()?;
        if matches!(raw, RawEvent::Wake) {
            return Some(HookItem {
                events: Vec::new(),
                key: None,
            });
        }
        self.buf.clear();
        self.translator.feed(raw, &mut self.source, &mut self.buf);
        hide_if_excluded(raw, &mut self.buf);
        Some(HookItem {
            events: std::mem::take(&mut self.buf),
            key: match raw {
                RawEvent::Key(k) => Some(k),
                _ => None,
            },
        })
    }

    /// Activa o desactiva la supresión de delimitadores. Apagado por defecto (solo lectura).
    pub fn set_active(&self, on: bool) {
        if on {
            hook::FAILSAFE.store(false, Ordering::SeqCst);
            hook::INFLIGHT.store(0, Ordering::SeqCst);
        }
        hook::ACTIVE.store(on, Ordering::SeqCst);
    }

    /// Sustituye la tabla de atajos (máximo `MAX_HOTKEYS`; el resto se ignora).
    pub fn set_hotkeys(&self, table: &[crate::hotkeys::Hotkey]) {
        for (i, slot) in hook::TABLE.iter().enumerate() {
            slot.store(table.get(i).map_or(0, |h| h.pack()), Ordering::SeqCst);
        }
    }

    /// Pausa entre teclas al inyectar, en ms (0 = una sola ráfaga).
    pub fn set_inject_pace(&self, ms: u32) {
        inject::set_pace(ms);
    }

    /// Activa o desactiva los atajos globales (independiente de la autocorrección).
    pub fn set_hotkeys_enabled(&self, on: bool) {
        if on {
            hook::FAILSAFE.store(false, Ordering::SeqCst);
            hook::INFLIGHT.store(0, Ordering::SeqCst);
        }
        hook::HOTKEYS.store(on, Ordering::SeqCst);
    }

    /// Sustituye la lista de aplicaciones excluidas y fuerza una reevaluación.
    pub fn set_exclusions(&self, list: crate::exclusions::ExclusionList) {
        hook::set_exclusion_list(list);
    }

    /// ¿La ventana o el campo enfocado están excluidos ahora mismo?
    pub fn is_excluded(&self) -> bool {
        hook::EXCLUDED.load(Ordering::SeqCst)
    }

    /// Programa en primer plano (nombre normalizado) y su número de secuencia: el número sube
    /// con cada evaluación, así quien consulta sabe cuándo releer.
    pub fn foreground_app(&self) -> (u64, Option<String>) {
        hook::FG_APP.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Motivo de la última exclusión (vacío si no hay). Nunca incluye lo que se escribe.
    pub fn exclusion_reason(&self) -> String {
        hook::REASON.lock().map(|r| r.clone()).unwrap_or_default()
    }

    pub fn is_active(&self) -> bool {
        hook::ACTIVE.load(Ordering::SeqCst)
    }

    /// El watchdog apagó el gate porque el consumidor tardó demasiado.
    pub fn failsafe_tripped(&self) -> bool {
        hook::FAILSAFE.load(Ordering::SeqCst)
    }

    pub fn held_mods(&self) -> HeldMods {
        self.translator.modifiers().held()
    }

    pub fn pending_dead(&self) -> Option<char> {
        self.translator.pending_dead()
    }

    /// Inyecta las entradas con una sola llamada a `SendInput` (marcadas como propias).
    pub fn inject(&self, descs: &[InputDesc]) -> Result<(), u32> {
        inject::send_inputs(descs)
    }

    fn translate(&mut self, raw: RawEvent) {
        if let RawEvent::Key(k) = raw
            && k.counted
        {
            hook::settle(); // API de solo lectura: no hay trabajo que esperar
        }
        self.buf.clear();
        self.translator.feed(raw, &mut self.source, &mut self.buf);
        hide_if_excluded(raw, &mut self.buf);
        self.queue.extend(self.buf.drain(..));
    }

    /// Detiene el hilo y desinstala los hooks. Idempotente.
    pub fn stop(&mut self) {
        hook::stop_worker();
        if let Some(join) = self.join.take() {
            // SAFETY: llamada sin punteros; el hilo existe hasta el join.
            unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
            let _ = join.join();
        }
    }
}

impl Drop for InputHook {
    fn drop(&mut self) {
        self.stop();
    }
}
