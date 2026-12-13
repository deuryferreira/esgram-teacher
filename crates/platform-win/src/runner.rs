//! Bucle del corrector: toma lo que entrega el hook, consulta al motor e inyecta las
//! ediciones. Lo comparten `esgram` (bandeja) y `esgram-live` (consola).

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

use esgram_dictionary::{Dictionary, Language};
use esgram_engine::{Command, EditAction, Engine, InputEvent, Question};
use esgram_store::Record;

use crate::config::Config;
use crate::effect::{Effect, FxKind, word_effect};
use crate::ffi::{HookItem, InputHook, settle};
use crate::hotkeys::HotkeyAction;
use crate::keys::Swallow;
use crate::learn::{Quarantine, to_record};
use crate::plan::{build_plan, fold_delimiter, sanitize};

type Profile = std::sync::Arc<esgram_engine::profile::PersonalProfile>;

/// Órdenes que recibe el bucle desde otro hilo (la bandeja).
pub enum Control {
    /// Nueva configuración ya validada.
    Apply(Box<Config>),
    /// Autocorrección para esta sesión (no reescribe el archivo).
    SetAuto(bool),
    /// Perfil personal de un idioma recalculado (excepciones, palabras propias, orden al ciclar).
    SetProfile(Language, Profile),
    /// El diccionario de otro idioma terminó de cargar (se carga en segundo plano).
    AddDictionary(Box<Dictionary>),
    /// Cambia a mano al otro idioma cargado (hasta que se cambie de programa).
    ToggleLanguage,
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
    /// Cambió algo que solo se aplica al reiniciar (la ruta del diccionario, o un idioma sin
    /// diccionario cargado).
    NeedsRestart,
    /// El idioma activo cambió (por la aplicación, la detección o a mano).
    Language(Language),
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
    if old.detect_language != new.detect_language {
        engine.set_detect(new.detect_language);
    }
    let mut restart = old.dictionary != new.dictionary;
    if old.language != new.language && !engine.set_language(new.language) {
        restart = true; // el diccionario de ese idioma aún no está cargado (o no está instalado)
    }
    restart
}

/// Qué idioma toca según el programa en primer plano y el cambio manual de la bandeja (puro).
#[derive(Debug, Default)]
struct LanguageSync {
    /// Último programa que no es ESGRAM.
    app: Option<String>,
    /// Cambio manual: el programa en que se hizo y el idioma elegido. Vale mientras se siga en él.
    manual: Option<(Option<String>, Language)>,
}

impl LanguageSync {
    /// El primer plano cambió. `None` = no tocar el idioma (ventanas propias: el menú de la
    /// bandeja o la de ajustes roban el foco un momento y no deben reiniciar nada).
    fn on_focus(&mut self, app: Option<String>, config: &Config) -> Option<Language> {
        if matches!(app.as_deref(), Some("esgram.exe" | "esgram-settings.exe")) {
            return None;
        }
        if self.manual.as_ref().is_some_and(|(from, _)| *from != app) {
            self.manual = None;
        }
        self.app = app;
        Some(self.wanted(config))
    }

    fn wanted(&self, config: &Config) -> Language {
        match &self.manual {
            Some((_, language)) => *language,
            None => config.language_for_app(self.app.as_deref()),
        }
    }

    /// Cambio manual al otro idioma; devuelve el elegido.
    fn toggle(&mut self, current: Language) -> Language {
        let other = match current {
            Language::Es419 => Language::EnUs,
            Language::EnUs => Language::Es419,
        };
        self.manual = Some((self.app.clone(), other));
        other
    }
}

/// Pone el idioma pedido. Si ese idioma no está cargado, se queda el actual.
fn apply_language(engine: &mut Engine, wanted: Language) {
    if wanted != engine.language() {
        engine.set_language(wanted);
    }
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
    learn: &mut impl FnMut(Language, Record),
) {
    let signals = engine.drain_signals_tagged();
    if !learning || hook.is_excluded() {
        quarantine.clear();
        return;
    }
    let now = Instant::now();
    for (language, s) in signals {
        quarantine.push(now, language, s);
    }
    for (language, s) in quarantine.release(now) {
        learn(language, to_record(s));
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
    mut learn: impl FnMut(Language, Record),
    mut on_effect: impl FnMut(Effect),
) {
    engine.set_config(config.engine_config());
    set_auto(&hook, &mut engine, config.autocorrect);
    engine.set_detect(config.detect_language);
    hook.set_hotkeys(&config.hotkeys);
    hook.set_inject_pace(config.inject_pace_ms);
    hook.set_exclusions(config.exclusion_list());
    hook.set_hotkeys_enabled(true);

    // Últimos perfiles recibidos (se conservan por si `[learning] apply` se apaga y se vuelve a encender).
    let mut profiles: Vec<(Language, Profile)> = Vec::new();
    let effective = |config: &Config, profiles: &[(Language, Profile)], language: Language| {
        if config.learning.apply {
            profiles
                .iter()
                .find(|(l, _)| *l == language)
                .map(|(_, p)| p.clone())
                .unwrap_or_default()
        } else {
            std::sync::Arc::default()
        }
    };
    let mut warned = false;
    let mut last_reason = String::new();
    let mut quarantine = Quarantine::default();
    let mut shown_language = engine.language();
    notify(Notice::Language(shown_language));
    let mut fg_seq = 0u64;
    let mut asked = 0u64;
    let mut lang_sync = LanguageSync::default();
    while let Some(item) = hook.next_item() {
        // Idioma de la aplicación en primer plano (antes de procesar la tecla).
        let (seq, app) = hook.foreground_app();
        if seq != fg_seq {
            fg_seq = seq;
            if let Some(wanted) = lang_sync.on_focus(app, &config) {
                apply_language(&mut engine, wanted);
            }
        }
        let guard = SettleGuard(item.key.is_some_and(|k| k.counted));
        let fx = &mut Fx {
            enabled: config.effects.enabled,
            emit: &mut on_effect,
        };
        process(&mut hook, &mut engine, item, verbose, &mut notify, fx);
        if let Some(yes) = crate::effect::take_answer()
            && engine.question().is_some()
        {
            let command = if yes {
                Command::CorrectOrCycleLast
            } else {
                Command::UndoLast
            };
            run_command(&mut hook, &mut engine, command, verbose, &mut notify, fx);
        }
        fx.ask(&hook, &engine, &mut asked, &config.ask_keys);
        drop(guard);
        loop {
            match ctrl.try_recv() {
                Ok(Control::Quit) | Err(TryRecvError::Disconnected) => return,
                Ok(Control::SetAuto(on)) => {
                    set_auto(&hook, &mut engine, on);
                    notify(Notice::Toggled(on));
                }
                Ok(Control::ToggleLanguage) => {
                    let other = lang_sync.toggle(engine.language());
                    engine.set_language(other);
                }
                Ok(Control::SetNames(n)) => engine.set_user_names_for(Language::Es419, n),
                Ok(Control::SetProfile(language, p)) => {
                    profiles.retain(|(l, _)| *l != language);
                    profiles.push((language, p));
                    engine.set_profile_for(language, effective(&config, &profiles, language));
                }
                Ok(Control::AddDictionary(dictionary)) => {
                    engine.add_dictionary(*dictionary);
                    // Si la configuración ya pedía ese idioma, se activa ahora.
                    if engine.language() != config.language {
                        engine.set_language(config.language);
                    }
                }
                Ok(Control::Apply(new)) => {
                    if apply(&hook, &mut engine, &config, &new) {
                        notify(Notice::NeedsRestart);
                    }
                    if config.learning.apply != new.learning.apply {
                        for language in [Language::Es419, Language::EnUs] {
                            engine.set_profile_for(language, effective(&new, &profiles, language));
                        }
                    }
                    config = *new;
                    apply_language(&mut engine, lang_sync.wanted(&config));
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        if engine.language() != shown_language {
            shown_language = engine.language();
            notify(Notice::Language(shown_language));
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
    /// Si el motor acaba de plantear una pregunta (S21j), la píldora la muestra con los atajos.
    fn ask(&mut self, hook: &InputHook, engine: &Engine, asked: &mut u64, keys: &(String, String)) {
        let seq = engine.question_seq();
        if seq == *asked {
            return;
        }
        *asked = seq;
        let effect = engine.question().and_then(|q| ask_to_effect(q, keys));
        self.show(hook, effect);
    }

    fn show(&mut self, hook: &InputHook, effect: Option<Effect>) {
        if self.enabled
            && !hook.is_excluded()
            && let Some(effect) = effect
        {
            (self.emit)(effect);
        }
    }
}

/// El efecto de una pregunta del motor. Sin atajos configurados no hay cómo contestar: nada.
fn ask_to_effect(q: &Question, keys: &(String, String)) -> Option<Effect> {
    if keys.0.is_empty() || keys.1.is_empty() {
        return None;
    }
    let (from, to, lead) = match q {
        Question::ConfirmFix { typed, fixed } => {
            (Some(typed.as_str()), fixed.as_str(), "¿corregir?")
        }
        Question::LearnWord { word } => (None, word.as_str(), "¿aprender?"),
    };
    let hint = format!("{lead} {} sí · {} no", keys.0, keys.1);
    crate::effect::ask_effect(from, to, &hint)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    #[test]
    fn la_pregunta_se_convierte_en_efecto_con_los_atajos() {
        let keys = (
            "Ctrl+Shift+Space".to_string(),
            "Ctrl+Shift+Backspace".to_string(),
        );
        let e = ask_to_effect(
            &Question::ConfirmFix {
                typed: "hoal".into(),
                fixed: "hola".into(),
            },
            &keys,
        )
        .unwrap();
        assert_eq!(e.kind, FxKind::Ask);
        assert_eq!(e.from.as_deref(), Some("hoal"));
        assert_eq!(e.to.as_deref(), Some("hola"));
        assert!(e.hint.as_deref().unwrap().contains("Ctrl+Shift+Space sí"));
        let l = ask_to_effect(
            &Question::LearnWord {
                word: "zorplax".into(),
            },
            &keys,
        )
        .unwrap();
        assert_eq!(l.from, None);
        assert!(l.hint.as_deref().unwrap().starts_with("¿aprender?"));
        // Sin atajo de deshacer no hay cómo decir «no»: no se pregunta.
        assert!(
            ask_to_effect(
                &Question::LearnWord { word: "x".into() },
                &(keys.0, String::new())
            )
            .is_none()
        );
    }

    fn cfg() -> Config {
        config::parse("[languages]\nen-US = [\"slack.exe\"]\n").unwrap()
    }

    #[test]
    fn el_idioma_sigue_al_programa_en_primer_plano() {
        let c = cfg();
        let mut s = LanguageSync::default();
        assert_eq!(
            s.on_focus(Some("slack.exe".into()), &c),
            Some(Language::EnUs)
        );
        assert_eq!(
            s.on_focus(Some("word.exe".into()), &c),
            Some(Language::Es419)
        );
        assert_eq!(s.on_focus(None, &c), Some(Language::Es419));
    }

    #[test]
    fn las_ventanas_propias_no_cambian_nada() {
        let c = cfg();
        let mut s = LanguageSync::default();
        s.on_focus(Some("slack.exe".into()), &c);
        assert_eq!(s.on_focus(Some("esgram.exe".into()), &c), None);
        assert_eq!(s.on_focus(Some("esgram-settings.exe".into()), &c), None);
        assert_eq!(
            s.on_focus(Some("slack.exe".into()), &c),
            Some(Language::EnUs)
        );
    }

    #[test]
    fn el_cambio_manual_aguanta_el_menu_de_la_bandeja_y_acaba_al_cambiar_de_programa() {
        let c = cfg();
        let mut s = LanguageSync::default();
        s.on_focus(Some("word.exe".into()), &c);
        assert_eq!(s.toggle(Language::Es419), Language::EnUs);
        // el menú roba el foco y lo devuelve a Word: sigue en inglés
        assert_eq!(s.on_focus(Some("esgram.exe".into()), &c), None);
        assert_eq!(
            s.on_focus(Some("word.exe".into()), &c),
            Some(Language::EnUs)
        );
        // al cambiar de programa vuelve a mandar la configuración
        assert_eq!(
            s.on_focus(Some("slack.exe".into()), &c),
            Some(Language::EnUs)
        );
        assert_eq!(
            s.on_focus(Some("word.exe".into()), &c),
            Some(Language::Es419)
        );
    }
}
