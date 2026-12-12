//! Planificador (puro) que convierte `EditAction` en la secuencia de entradas de teclado a
//! inyectar. Aquí no se llama a `SendInput`: la FFI solo ejecuta lo que se planifica.

use esgram_engine::{EditAction, InputEvent};

use crate::keys::{RawKey, VK_PACKET};

pub const VK_LEFT: u16 = 0x25;
pub const VK_DELETE: u16 = 0x2E;
/// Tecla "sin asignar": se pulsa antes de soltar Alt/Win para que el sistema no abra menús.
pub const VK_MASK: u16 = 0xE8;
/// Tope de caracteres de una reescritura.
pub const MAX_EDIT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputDesc {
    /// `scan = 0`: la FFI lo resuelve con `MapVirtualKeyW`.
    Vk {
        vk: u16,
        scan: u16,
        extended: bool,
        up: bool,
    },
    /// Unidad UTF-16 enviada con `KEYEVENTF_UNICODE`.
    Unit { unit: u16, up: bool },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldMods {
    pub lshift: bool,
    pub rshift: bool,
    pub lctrl: bool,
    pub rctrl: bool,
    pub lalt: bool,
    pub ralt: bool,
    pub lwin: bool,
    pub rwin: bool,
}

impl HeldMods {
    pub fn any(&self) -> bool {
        self.list().next().is_some()
    }

    fn alt_or_win(&self) -> bool {
        self.lalt || self.ralt || self.lwin || self.rwin
    }

    /// Ctrl+Shift: Windows lo usa para cambiar de distribución al soltarlo "limpio".
    fn ctrl_and_shift(&self) -> bool {
        (self.lctrl || self.rctrl) && (self.lshift || self.rshift)
    }

    fn needs_mask(&self) -> bool {
        self.alt_or_win() || self.ctrl_and_shift()
    }

    /// (vk, extendida) de cada modificador pulsado.
    fn list(&self) -> impl Iterator<Item = (u16, bool)> {
        [
            (self.lshift, 0xA0, false),
            (self.rshift, 0xA1, false),
            (self.lctrl, 0xA2, false),
            (self.rctrl, 0xA3, true),
            (self.lalt, 0xA4, false),
            (self.ralt, 0xA5, true),
            (self.lwin, 0x5B, true),
            (self.rwin, 0x5C, true),
        ]
        .into_iter()
        .filter(|m| m.0)
        .map(|m| (m.1, m.2))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    ControlChar,
    TooLong,
}

/// El motor solo recibe caracteres BMP precompuestos: así n caracteres = n unidades UTF-16 = n
/// teclas Retroceso. Fuera de eso, `Reset` (ante la duda, no actuar).
pub fn sanitize(ev: InputEvent) -> InputEvent {
    match ev {
        InputEvent::Char(c) if c as u32 > 0xFFFF || ('\u{0300}'..='\u{036F}').contains(&c) => {
            InputEvent::Reset
        }
        other => other,
    }
}

/// Si la acción termina con el delimitador `d` (que aún no está escrito porque se retuvo), lo
/// quita para escribir la corrección sin él y reproducir después la tecla real.
pub fn fold_delimiter(actions: &[EditAction], delim: char) -> Option<Vec<EditAction>> {
    let [EditAction::Backspace(k), EditAction::Insert(s)] = actions else {
        return None;
    };
    if *k == 0 {
        return None;
    }
    let rest = s.strip_suffix(delim)?;
    let mut out = Vec::new();
    if *k > 1 {
        out.push(EditAction::Backspace(k - 1));
    }
    if !rest.is_empty() {
        out.push(EditAction::Insert(rest.to_string()));
    }
    Some(out)
}

pub fn replay_desc(raw: &RawKey) -> InputDesc {
    if raw.vk == VK_PACKET {
        InputDesc::Unit {
            unit: raw.scan,
            up: raw.up,
        }
    } else {
        InputDesc::Vk {
            vk: raw.vk,
            scan: raw.scan,
            extended: raw.extended,
            up: raw.up,
        }
    }
}

fn tap(out: &mut Vec<InputDesc>, vk: u16, extended: bool) {
    for up in [false, true] {
        out.push(InputDesc::Vk {
            vk,
            scan: 0,
            extended,
            up,
        });
    }
}

fn mods_state(out: &mut Vec<InputDesc>, mods: &HeldMods, up: bool) {
    for (vk, extended) in mods.list() {
        out.push(InputDesc::Vk {
            vk,
            scan: 0,
            extended,
            up,
        });
    }
}

fn edits(out: &mut Vec<InputDesc>, actions: &[EditAction]) -> Result<(), PlanError> {
    for action in actions {
        match action {
            EditAction::Backspace(n) | EditAction::CursorLeft(n) | EditAction::Delete(n) => {
                if *n > MAX_EDIT {
                    return Err(PlanError::TooLong);
                }
                let (vk, ext) = match action {
                    EditAction::Backspace(_) => (0x08, false),
                    EditAction::CursorLeft(_) => (VK_LEFT, true),
                    _ => (VK_DELETE, true),
                };
                for _ in 0..*n {
                    tap(out, vk, ext);
                }
            }
            EditAction::Insert(text) => {
                if text.chars().any(char::is_control) {
                    return Err(PlanError::ControlChar);
                }
                if text.chars().count() > MAX_EDIT {
                    return Err(PlanError::TooLong);
                }
                for unit in text.encode_utf16() {
                    out.push(InputDesc::Unit { unit, up: false });
                    out.push(InputDesc::Unit { unit, up: true });
                }
            }
        }
    }
    Ok(())
}

/// Secuencia completa. `folded`: la tecla reproducida va al final (el delimitador aún no está
/// escrito); si no, va primero (el motor asume que el delimitador ya está en pantalla).
/// Los modificadores pulsados se sueltan durante las ediciones y se restauran después.
pub fn build_plan(
    actions: &[EditAction],
    mods: HeldMods,
    replay: Option<RawKey>,
    folded: bool,
) -> Result<Vec<InputDesc>, PlanError> {
    let mut out = Vec::new();
    let replay = replay.as_ref().map(replay_desc);
    if actions.is_empty() {
        out.extend(replay);
        return Ok(out);
    }
    if !folded {
        out.extend(replay);
    }
    if mods.needs_mask() {
        tap(&mut out, VK_MASK, false);
    }
    mods_state(&mut out, &mods, true);
    edits(&mut out, actions)?;
    mods_state(&mut out, &mods, false);
    if mods.needs_mask() {
        tap(&mut out, VK_MASK, false);
    }
    if folded {
        out.extend(replay);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use esgram_dictionary::Dictionary;
    use esgram_engine::sim::Screen;
    use esgram_engine::{Engine, EngineConfig};

    use super::*;

    /// Aplica un plan a una pantalla simulada (con el cursor).
    fn apply_plan(screen: &mut Screen, plan: &[InputDesc], replay_char: Option<char>) {
        let mut units: Vec<u16> = Vec::new();
        let mut acts: Vec<EditAction> = Vec::new();
        let flush = |units: &mut Vec<u16>, acts: &mut Vec<EditAction>| {
            if !units.is_empty() {
                let text = String::from_utf16(units).unwrap();
                acts.push(EditAction::Insert(text));
                units.clear();
            }
        };
        for d in plan {
            match *d {
                InputDesc::Unit { unit, up: false } => units.push(unit),
                InputDesc::Unit { up: true, .. } => {}
                InputDesc::Vk { up: true, .. } => {}
                InputDesc::Vk { vk, .. } => {
                    flush(&mut units, &mut acts);
                    match vk {
                        0x08 => acts.push(EditAction::Backspace(1)),
                        VK_LEFT => acts.push(EditAction::CursorLeft(1)),
                        VK_DELETE => acts.push(EditAction::Delete(1)),
                        0xA0..=0xA5 | 0x5B | 0x5C | VK_MASK => {}
                        _ => acts.push(EditAction::Insert(replay_char.unwrap().to_string())),
                    }
                }
            }
        }
        flush(&mut units, &mut acts);
        screen.apply(&acts);
    }

    fn key(vk: u16, up: bool) -> RawKey {
        RawKey {
            vk,
            scan: 0,
            extended: false,
            up,
            injected: false,
            own: false,
            hkl: 0,
            counted: true,
            suppressed: true,
            swallow: None,
            excluded: false,
        }
    }

    #[test]
    fn plegar_quita_el_delimitador_final() {
        let a = vec![
            EditAction::Backspace(7),
            EditAction::Insert("acción ".into()),
        ];
        assert_eq!(
            fold_delimiter(&a, ' '),
            Some(vec![
                EditAction::Backspace(6),
                EditAction::Insert("acción".into())
            ])
        );
        assert_eq!(fold_delimiter(&a, ','), None);
        assert_eq!(fold_delimiter(&[EditAction::Delete(1)], ' '), None);
        let one = vec![EditAction::Backspace(1), EditAction::Insert("x ".into())];
        assert_eq!(
            fold_delimiter(&one, ' '),
            Some(vec![EditAction::Insert("x".into())])
        );
    }

    /// Reproduce el flujo del ejecutor con el motor real de juguete y compara con el simulador.
    fn live(config: EngineConfig, text: &str) -> String {
        let mut engine = Engine::with_config(Dictionary::toy_es(), config);
        let mut screen = Screen::new();
        for c in text.chars() {
            let is_trigger = !c.is_alphabetic();
            let actions = engine.on_event(InputEvent::Char(c));
            if !is_trigger {
                assert!(actions.is_empty());
                screen.apply(&[EditAction::Insert(c.to_string())]);
                continue;
            }
            // El delimitador se suprime: la pantalla aún no lo tiene.
            let folded = fold_delimiter(&actions, c);
            let (acts, is_folded) = match &folded {
                Some(f) => (f.as_slice(), true),
                None => (actions.as_slice(), false),
            };
            let plan =
                build_plan(acts, HeldMods::default(), Some(key(0x20, false)), is_folded).unwrap();
            apply_plan(&mut screen, &plan, Some(c));
        }
        screen.text()
    }

    #[test]
    fn el_plan_reproduce_lo_que_hace_el_simulador() {
        let off = EngineConfig::default();
        let retro = EngineConfig {
            retro_open: true,
            ..off
        };
        assert_eq!(live(off, "la accion de hoy "), "la acción de hoy ");
        assert_eq!(live(off, "accion, camion. "), "acción, camión. ");
        assert_eq!(live(retro, "como estas?"), "¿cómo estás?");
        assert_eq!(live(off, "hola mundo "), "hola mundo ");
    }

    fn ctrl_shift() -> HeldMods {
        HeldMods {
            lctrl: true,
            lshift: true,
            ..HeldMods::default()
        }
    }

    #[test]
    fn el_atajo_de_ciclar_corrige_y_vuelve_con_ctrl_shift_pulsados() {
        let mut engine = Engine::with_config(Dictionary::toy_es(), EngineConfig::default());
        engine.set_auto(false);
        let mut screen = Screen::new();
        for c in "accion ".chars() {
            assert!(engine.on_event(InputEvent::Char(c)).is_empty());
            screen.apply(&[EditAction::Insert(c.to_string())]);
        }
        let acts = engine.on_command(esgram_engine::Command::CorrectOrCycleLast);
        let plan = build_plan(&acts, ctrl_shift(), None, false).unwrap();
        apply_plan(&mut screen, &plan, None);
        assert_eq!(screen.text(), "acción ");
        let acts = engine.on_command(esgram_engine::Command::CorrectOrCycleLast);
        let plan = build_plan(&acts, ctrl_shift(), None, false).unwrap();
        apply_plan(&mut screen, &plan, None);
        assert_eq!(screen.text(), "accion ");
    }

    #[test]
    fn el_atajo_de_deshacer_revierte_la_autocorreccion() {
        let mut engine = Engine::with_config(Dictionary::toy_es(), EngineConfig::default());
        let mut screen = Screen::new();
        for c in "accion".chars() {
            engine.on_event(InputEvent::Char(c));
            screen.apply(&[EditAction::Insert(c.to_string())]);
        }
        let acts = engine.on_event(InputEvent::Char(' '));
        let folded = fold_delimiter(&acts, ' ').unwrap();
        let plan = build_plan(&folded, HeldMods::default(), Some(key(0x20, false)), true).unwrap();
        apply_plan(&mut screen, &plan, Some(' '));
        assert_eq!(screen.text(), "acción ");
        let acts = engine.on_command(esgram_engine::Command::UndoLast);
        let plan = build_plan(&acts, ctrl_shift(), None, false).unwrap();
        apply_plan(&mut screen, &plan, None);
        assert_eq!(screen.text(), "accion ");
    }

    #[test]
    fn ctrl_y_shift_llevan_la_tecla_mascara_y_sin_acciones_no_hay_plan() {
        let plan = build_plan(&[EditAction::Backspace(1)], ctrl_shift(), None, false).unwrap();
        let masks = plan
            .iter()
            .filter(|d| matches!(d, InputDesc::Vk { vk: VK_MASK, .. }))
            .count();
        assert_eq!(masks, 4); // pulsar+soltar antes y después
        assert!(
            build_plan(&[], ctrl_shift(), None, false)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn con_modificadores_se_sueltan_y_se_restauran() {
        let mods = HeldMods {
            lshift: true,
            ..HeldMods::default()
        };
        let plan = build_plan(
            &[EditAction::Backspace(1)],
            mods,
            Some(key(0xBF, false)),
            true,
        )
        .unwrap();
        let shift_up = InputDesc::Vk {
            vk: 0xA0,
            scan: 0,
            extended: false,
            up: true,
        };
        let shift_down = InputDesc::Vk {
            vk: 0xA0,
            scan: 0,
            extended: false,
            up: false,
        };
        assert_eq!(plan.first(), Some(&shift_up));
        let pos_down = plan.iter().position(|d| *d == shift_down).unwrap();
        assert!(matches!(
            plan[pos_down + 1],
            InputDesc::Vk {
                vk: 0xBF,
                up: false,
                ..
            }
        ));
    }

    #[test]
    fn alt_o_win_llevan_la_tecla_mascara() {
        let mods = HeldMods {
            lalt: true,
            ..HeldMods::default()
        };
        let plan = build_plan(&[EditAction::Delete(1)], mods, None, false).unwrap();
        assert!(matches!(
            plan[0],
            InputDesc::Vk {
                vk: VK_MASK,
                up: false,
                ..
            }
        ));
        assert!(matches!(
            plan[plan.len() - 1],
            InputDesc::Vk {
                vk: VK_MASK,
                up: true,
                ..
            }
        ));
    }

    #[test]
    fn rechaza_controles_y_ediciones_enormes() {
        let ctrl = [EditAction::Insert("a\nb".into())];
        assert_eq!(
            build_plan(&ctrl, HeldMods::default(), None, false),
            Err(PlanError::ControlChar)
        );
        let big = [EditAction::Backspace(MAX_EDIT + 1)];
        assert_eq!(
            build_plan(&big, HeldMods::default(), None, false),
            Err(PlanError::TooLong)
        );
    }

    #[test]
    fn los_pares_sustitutos_son_dos_unidades() {
        let plan = build_plan(
            &[EditAction::Insert("😀".into())],
            HeldMods::default(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(plan.len(), 4);
    }

    #[test]
    fn solo_reproducir_si_no_hay_acciones_y_vk_packet_va_como_unidad() {
        let plan = build_plan(&[], HeldMods::default(), Some(key(0x20, false)), false).unwrap();
        assert_eq!(plan.len(), 1);
        let mut packet = key(VK_PACKET, false);
        packet.scan = 0x00E1;
        assert_eq!(
            replay_desc(&packet),
            InputDesc::Unit {
                unit: 0x00E1,
                up: false
            }
        );
    }

    #[test]
    fn sanea_lo_que_no_es_bmp_precompuesto() {
        assert_eq!(sanitize(InputEvent::Char('😀')), InputEvent::Reset);
        assert_eq!(sanitize(InputEvent::Char('\u{0301}')), InputEvent::Reset);
        assert_eq!(sanitize(InputEvent::Char('á')), InputEvent::Char('á'));
    }
}
