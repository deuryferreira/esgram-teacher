//! Bucle del corrector: toma lo que entrega el hook, consulta al motor e inyecta las
//! ediciones. Lo comparten `esgram` (bandeja) y `esgram-live` (consola).

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

use esgram_engine::{Command, EditAction, Engine, InputEvent};
use esgram_store::Record;

use crate::config::Config;
use crate::effect::{Effect, FxKind, word_effect};
use crate::ffi::{HookItem, InputHook, settle};
use crate::hotkeys::HotkeyAction;
use crate::keys::Swallow;
use crate::learn::{Quarantine, to_record};
use crate::plan::{build_plan, fold_delimiter, sanitize};

/// Órdenes que recibe el bucle desde otro hilo (la bandeja).
pub enum Control {
    /// Nueva configuración ya validada.
    Apply(Box<Config>),
    /// Autocorrección para esta sesión (no reescribe el archivo).
    SetAuto(bool),
    /// Perfil personal recalculado (excepciones, palabras propias, orden al ciclar).
    SetProfile(std::sync::Arc<esgram_engine::profile::PersonalProfile>),
    /// `nombres.txt` del usuario, recargado.
    SetNames(std::sync::Arc<esgram_dictionary::Names>),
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
    hook.set_inject_pace(new.inject_pace_ms);
    hook.set_exclusions(new.exclusion_list());
    if old.retro_open != new.retro_open
        || old.auto_close != new.auto_close
        || old.typos != new.typos
    {
        engine.set_config(new.engine_config());
    }
    old.dictionary != new.dictionary
}

fn set_auto(hook: &InputHook, engine: &mut Engine, on: bool) {
    hook.set_active(on);
    engine.set_auto(on);
    engine.on_event(InputEvent::Reset);
}

/// Recoge las señales del motor: con el aprendizaje apagado o en un campo excluido se
/// descartan (y se vacía la cuarentena); si no, pasan a `learn` cuando cumplen su plazo.
fn pump_learning(
    hook: &InputHook,
    engine: &mut Engine,
    learning: bool,
    quarantine: &mut Quarantine,
    learn: &mut impl FnMut(Record),
) {
    let signals = engine.drain_signals();
    if !learning || hook.is_excluded() {
        quarantine.clear();
        return;
    }
    let now = Instant::now();
    for s in signals {
        quarantine.push(now, s);
    }
    for s in quarantine.release(now) {
        learn(to_record(s));
    }
}

/// Ejecuta el corrector hasta `Control::Quit` o hasta que el hook termine.
///
/// `learn` recibe los registros de aprendizaje (solo palabras sueltas) ya pasada la cuarentena.
#[allow(clippy::too_many_arguments)] // el hook, el motor y los cuatro canales del bucle
pub fn run(
    mut hook: InputHook,
    mut engine: Engine,
    mut config: Config,
    ctrl: Receiver<Control>,
    verbose: bool,
    mut notify: impl FnMut(Notice),
    mut learn: impl FnMut(Record),
    mut on_effect: impl FnMut(Effect),
) {
    engine.set_config(config.engine_config());
    set_auto(&hook, &mut engine, config.autocorrect);
    hook.set_hotkeys(&config.hotkeys);
    hook.set_inject_pace(config.inject_pace_ms);
    hook.set_exclusions(config.exclusion_list());
    hook.set_hotkeys_enabled(true);

    // Último perfil recibido (se conserva por si `[learning] apply` se apaga y se vuelve a encender).
    let mut profile: std::sync::Arc<esgram_engine::profile::PersonalProfile> =
        std::sync::Arc::default();
    let mut warned = false;
    let mut last_reason = String::new();
    let mut quarantine = Quarantine::default();
    while let Some(item) = hook.next_item() {
        let guard = SettleGuard(item.key.is_some_and(|k| k.counted));
        let fx = &mut Fx {
            enabled: config.effects.enabled,
            emit: &mut on_effect,
        };
        process(&mut hook, &mut engine, item, verbose, &mut notify, fx);
        drop(guard);
        loop {
            match ctrl.try_recv() {
                Ok(Control::Quit) | Err(TryRecvError::Disconnected) => return,
                Ok(Control::SetAuto(on)) => {
                    set_auto(&hook, &mut engine, on);
                    notify(Notice::Toggled(on));
                }
                Ok(Control::SetNames(n)) => engine.set_user_names(n),
                Ok(Control::SetProfile(p)) => {
                    profile = p;
                    engine.set_profile(if config.learning.apply {
                        profile.clone()
                    } else {
                        std::sync::Arc::default()
                    });
                }
                Ok(Control::Apply(new)) => {
                    if apply(&hook, &mut engine, &config, &new) {
                        notify(Notice::NeedsRestart);
                    }
                    if config.learning.apply != new.learning.apply {
                        engine.set_profile(if new.learning.apply {
                            profile.clone()
                        } else {
                            std::sync::Arc::default()
                        });
                    }
                    config = *new;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        pump_learning(
            &hook,
            &mut engine,
            config.learn,
            &mut quarantine,
            &mut learn,
        );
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

/// Salida del efecto visual: solo se emite si está activado y el campo no está excluido.
struct Fx<'a> {
    enabled: bool,
    emit: &'a mut dyn FnMut(Effect),
}

impl Fx<'_> {
    fn show(&mut self, hook: &InputHook, effect: Option<Effect>) {
        if self.enabled
            && !hook.is_excluded()
            && let Some(effect) = effect
        {
            (self.emit)(effect);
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
    fx: &mut Fx<'_>,
) {
    if hook.is_excluded() {
        return;
    }
    if hook.pending_dead().is_some() {
        return; // la app tiene una composición a medias: no tocar
    }
    let prior = engine.last_edit().cloned();
    let actions = engine.on_command(command);
    let effect = match command {
        Command::UndoLast => prior.and_then(|e| word_effect(FxKind::Undo, &e.after, &e.before)),
        Command::CorrectOrCycleLast => engine
            .last_edit()
            .and_then(|e| word_effect(FxKind::Replace, &e.before, &e.after)),
    };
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
    } else {
        if !actions.is_empty() {
            fx.show(hook, effect);
        }
        if verbose {
            println!("{command:?}: {actions:?}");
        }
    }
}

fn process(
    hook: &mut InputHook,
    engine: &mut Engine,
    item: HookItem,
    verbose: bool,
    notify: &mut dyn FnMut(Notice),
    fx: &mut Fx<'_>,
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
                run_command(hook, engine, command, verbose, notify, fx);
            }
        }
        return;
    }

    let prior = engine.last_edit().cloned();
    let mut actions: Vec<EditAction> = Vec::new();
    for ev in &item.events {
        actions.extend(engine.on_event(sanitize(*ev)));
    }

    // Pulsación real que escribe y no provoca corrección: el efecto en pantalla puede irse.
    if actions.is_empty()
        && let Some(k) = item.key
        && k.counted
        && !k.up
        && crate::effect::is_typing_key(k.vk)
    {
        crate::effect::mark_typed();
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
    } else if !actions.is_empty() {
        // Con edición nueva es una corrección; sin ella, el Retroceso deshizo la anterior.
        let effect = match engine.last_edit() {
            Some(e) => word_effect(FxKind::Replace, &e.before, &e.after),
            None => prior.and_then(|e| word_effect(FxKind::Undo, &e.after, &e.before)),
        };
        fx.show(hook, effect);
        if verbose {
            println!("corregido: {actions:?}");
        }
    }
}
