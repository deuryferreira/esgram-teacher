//! Efecto visual: una píldora animada junto al cursor al reemplazar una palabra y al deshacer.
//!
//! Es una capa aparte (ventana superpuesta): ESGRAM corrige inyectando teclas, así que el texto
//! real no se puede animar. Todo el efecto vive en su propio hilo; el corrector solo envía un
//! mensaje por un canal acotado y nunca espera.

pub mod anim;
pub mod caret;
pub mod paint;
pub mod sprite;
pub mod text;
pub mod theme;
#[cfg(windows)]
mod window;

#[cfg(windows)]
pub use handle::{FxHandle, spawn};

/// Para la demo, que corre sin el hook: ignora el estado de exclusión.
#[cfg(windows)]
pub fn ignore_exclusion(on: bool) {
    window::IGNORE_EXCLUSION.store(on, std::sync::atomic::Ordering::Relaxed);
}

use esgram_platform_win::effect::Effect;

/// Mensajes hacia el hilo del efecto.
#[derive(Debug)]
pub(crate) enum FxMsg {
    Show(Effect),
    Config(esgram_platform_win::config::EffectsCfg),
    Quit,
}

#[cfg(windows)]
mod handle {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::mpsc::{SyncSender, sync_channel};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use esgram_platform_win::config::EffectsCfg;
    use esgram_platform_win::effect::Effect;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

    use super::{FxMsg, window};

    /// Extremo de envío: barato de clonar y sin bloqueos.
    #[derive(Clone)]
    pub struct FxHandle {
        tx: SyncSender<FxMsg>,
        hwnd: Arc<AtomicIsize>,
        thread: Arc<std::sync::Mutex<Option<JoinHandle<()>>>>,
    }

    /// Arranca el hilo del efecto. Si no se puede crear la ventana, los envíos no hacen nada.
    pub fn spawn(cfg: EffectsCfg) -> FxHandle {
        let (tx, rx) = sync_channel(8);
        let (ready_tx, ready_rx) = sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("esgram-fx".into())
            .spawn(move || window::thread_main(rx, cfg, ready_tx))
            .ok();
        let hwnd = ready_rx.recv_timeout(Duration::from_secs(2)).unwrap_or(0);
        FxHandle {
            tx,
            hwnd: Arc::new(AtomicIsize::new(hwnd)),
            thread: Arc::new(std::sync::Mutex::new(thread)),
        }
    }

    impl FxHandle {
        fn send(&self, msg: FxMsg) {
            let hwnd = self.hwnd.load(Ordering::SeqCst);
            if hwnd == 0 {
                return;
            }
            if self.tx.try_send(msg).is_ok() {
                // SAFETY: el mensaje no lleva punteros; solo despierta el bucle del hilo.
                unsafe { PostMessageW(hwnd as _, WM_APP + 1, 0, 0) };
            }
        }

        /// Pide mostrar un efecto (con la cola llena se descarta).
        pub fn show(&self, effect: Effect) {
            self.send(FxMsg::Show(effect));
        }

        /// Aplica una configuración nueva en caliente.
        pub fn set_config(&self, cfg: EffectsCfg) {
            self.send(FxMsg::Config(cfg));
        }

        /// Detiene el hilo y espera (acotado) a que termine.
        pub fn shutdown(&self) {
            let hwnd = self.hwnd.load(Ordering::SeqCst);
            if hwnd == 0 {
                return;
            }
            let _ = self.tx.send(FxMsg::Quit);
            // SAFETY: igual que en `send`.
            unsafe { PostMessageW(hwnd as _, WM_APP + 1, 0, 0) };
            if let Some(t) = self.thread.lock().ok().and_then(|mut g| g.take()) {
                let _ = t.join();
            }
        }
    }
}
