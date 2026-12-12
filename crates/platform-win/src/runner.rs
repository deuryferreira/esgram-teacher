//! Bucle del corrector: toma lo que entrega el hook, consulta al motor e inyecta las
//! ediciones. Lo comparten `esgram` (bandeja) y `esgram-live` (consola).

use std::sync::mpsc::{Receiver, TryRecvError};

use esgram_engine::{Command, EditAction, Engine, InputEvent};

use crate::config::Config;
use crate::ffi::{HookItem, InputHook, settle};
use crate::hotkeys::HotkeyAction;
use crate::keys::Swallow;
use crate::plan::{build_plan, fold_delimiter, sanitize};

/// Órdenes que recibe el bucle desde otro hilo (la bandeja).
pub enum Control {
    /// Nueva configuración ya validada.
    Apply(Box<Config>),
    /// Autocorrección para esta sesión (no reescribe el archivo).
    SetAuto(bool),
    Quit,
}

/// Avisos del bucle hacia quien lo ejecuta. Nunca llevan texto escrito por el usuario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Toggled(bool),
    Failsafe,
    InjectFailed(u32),
    /// Cambió algo que solo se aplica al reiniciar (el diccionario).
    NeedsRestart,
}

/// Garantiza `settle` exactamente una vez por evento contado, aunque haya un pánico.
struct SettleGuard(bool);

impl Drop for SettleGuard {
    fn drop(&mut self) {
        if self.0 {
            settle();
        }
    }
}

/// Aplica una configuración en caliente. Devuelve `true` si algo exige reiniciar.
fn apply(hook: &InputHook, engine: &mut Engine, old: &Config, new: &Config) -> bool {
    hook.set_hotkeys(&new.hotkeys);
    hook.set_exclusions(new.exclusion_list());
    if old.retro_open != new.retro_open || old.auto_close != new.auto_close {
        engine.set_config(new.engine_config());
    }
    old.dictionary != new.dictionary
}

fn set_auto(hook: &InputHook, engine: &mut Engine, on: bool) {
    hook.set_active(on);
    engine.set_auto(on);
    engine.on_event(InputEvent::Reset);
}

/// Ejecuta el corrector hasta `Control::Quit` o hasta que el hook termine.
pub fn run(
    mut hook: InputHook,
    mut engine: Engine,
    mut config: Config,
    ctrl: Receiver<Control>,
    verbose: bool,
    mut notify: impl FnMut(Notice),
) {
    engine.set_config(config.engine_config());
    set_auto(&hook, &mut engine, config.autocorrect);
    hook.set_hotkeys(&config.hotkeys);
    hook.set_exclusions(config.exclusion_list());
    hook.set_hotkeys_enabled(true);

    let mut warned = false;
    let mut last_reason = String::new();
    while let Some(item) = hook.next_item() {
        let guard = SettleGuard(item.key.is_some_and(|k| k.counted));
        process(&mut hook, &mut engine, item, verbose, &mut notify);
        drop(guard);
        loop {
            match ctrl.try_recv() {
                Ok(Control::Quit) | Err(TryRecvError::Disconnected) => return,
                Ok(Control::SetAuto(on)) => {
                    set_auto(&hook, &mut engine, on);
                    notify(Notice::Toggled(on));
                }
                Ok(Control::Apply(new)) => {
                    if apply(&hook, &mut engine, &config, &new) {
                        notify(Notice::NeedsRestart);
                    }
                    config = *new;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        if verbose {
            let reason = hook.exclusion_reason();
            if reason != last_reason {
                if !reason.is_empty() {
                    println!("{reason}");
                }
                last_reason = reason;
            }
        }
        if hook.failsafe_tripped() {
            if !warned {
                warned = true;
                notify(Notice::Failsafe);
            }
        } else {
            warned = false;
        }
    }
}

/// Ejecuta un comando explícito (ciclar/deshacer) sobre lo que haya antes del cursor.
fn run_command(
    hook: &mut InputHook,
    engine: &mut Engine,
    command: Command,
    verbose: bool,
    notify: &mut dyn FnMut(Notice),
) {
    if hook.is_excluded() {
        return;
    }
    if hook.pending_dead().is_some() {
        return; // la app tiene una composición a medias: no tocar
    }
    let actions = engine.on_command(command);
    let mods = hook.held_mods();
    let Ok(plan) = build_plan(&actions, mods, None, false) else {
        engine.on_event(InputEvent::Reset);
        return;
    };
    if plan.is_empty() {
        return;
    }
    if let Err(code) = hook.inject(&plan) {
        notify(Notice::InjectFailed(code));
        engine.on_event(InputEvent::Reset);
    } else if verbose {
        println!("{command:?}: {actions:?}");
    }
}

fn process(
    hook: &mut InputHook,
    engine: &mut Engine,
    item: HookItem,
    verbose: bool,
    notify: &mut dyn FnMut(Notice),
) {
    let suppressed = item.key.is_some_and(|k| k.suppressed);
    if verbose
        && let Some(k) = item.key
        && !k.excluded
    {
        println!(
            "tecla vk={:#04x} {} contada={} retenida={} eventos={:?}",
            k.vk,
            if k.up { "up  " } else { "down" },
            k.counted,
            k.suppressed,
            item.events
        );
    }

    // Atajos globales: el hook ya se tragó la tecla; aquí no se reproduce nunca.
    if let Some(sw) = item.key.and_then(|k| k.swallow) {
        match sw {
            Swallow::Repeat | Swallow::Release => {}
            Swallow::Fire(HotkeyAction::Toggle) => {
                let on = !hook.is_active();
                hook.set_active(on);
                engine.set_auto(on);
                engine.on_event(InputEvent::Reset);
                notify(Notice::Toggled(on));
            }
            Swallow::Fire(action) => {
                let command = if action == HotkeyAction::Undo {
                    Command::UndoLast
                } else {
                    Command::CorrectOrCycleLast
                };
                run_command(hook, engine, command, verbose, notify);
            }
        }
        return;
    }

    let mut actions: Vec<EditAction> = Vec::new();
    for ev in &item.events {
        actions.extend(engine.on_event(sanitize(*ev)));
    }

    // Nunca se inyecta en orden incierto: sin tecla retenida, con gate apagado o con una
    // tecla muerta pendiente, se olvida el contexto y solo se reproduce.
    if !actions.is_empty() && (!suppressed || !hook.is_active() || hook.pending_dead().is_some()) {
        engine.on_event(InputEvent::Reset);
        actions.clear();
    }

    let single = match item.events.as_slice() {
        [InputEvent::Char(d)] => Some(*d),
        _ => None,
    };
    let folded = single.and_then(|d| fold_delimiter(&actions, d));
    let replay = if suppressed { item.key } else { None };
    let mods = hook.held_mods();
    let plan = build_plan(
        folded.as_deref().unwrap_or(&actions),
        mods,
        replay,
        folded.is_some(),
    )
    .or_else(|_| {
        engine.on_event(InputEvent::Reset);
        actions.clear();
        build_plan(&[], mods, replay, false)
    })
    .unwrap_or_default();

    if plan.is_empty() {
        return;
    }
    if let Err(code) = hook.inject(&plan) {
        notify(Notice::InjectFailed(code));
        engine.on_event(InputEvent::Reset);
    } else if verbose && !actions.is_empty() {
        println!("corregido: {actions:?}");
    }
}
