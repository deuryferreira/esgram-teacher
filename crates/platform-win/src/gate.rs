//! Decisión (pura) de qué hace el hook con cada tecla real: dejarla pasar, retenerla para
//! reproducirla después de una corrección, o tragarla por ser parte de un atajo global.
//!
//! Por qué retener: si dejamos pasar el delimitador e inyectamos la corrección después, no hay
//! orden garantizado entre la tecla real y el `SendInput`. Así que el hook retiene los
//! delimitadores, el consumidor inyecta la corrección y **siempre** reproduce la tecla.
//! Las teclas de atajo se tragan y **nunca** se reproducen.

use crate::hotkeys::HotkeyAction;
use crate::keys::Swallow;

/// Teclas que pueden cerrar una palabra (espacio, Retroceso, dígitos, puntuación). Las letras,
/// Enter, Tab, Esc, navegación y F-keys nunca se retienen.
pub fn is_trigger_vk(vk: u16) -> bool {
    matches!(
        vk,
        0x20 | 0x08 | 0x30..=0x39 | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2
    )
}

#[derive(Debug, Clone, Copy)]
pub struct GateInput {
    pub vk: u16,
    pub up: bool,
    pub own: bool,
    /// Eventos contados que aún no ha procesado el consumidor.
    pub inflight_before: u32,
    /// Ctrl solo, Alt solo o Win pulsados (AltGr no cuenta).
    pub shortcut_mods: bool,
    /// La ventana en primer plano es de mayor privilegio: no podríamos reproducir la tecla.
    pub fg_elevated: bool,
    /// La autocorrección está encendida (retener delimitadores en reposo).
    pub auto: bool,
    /// Atajo cuya combinación (tecla + modificadores) coincide con este evento.
    pub hotkey: Option<HotkeyAction>,
    /// Tecla de atajo ya disparada cuyo *up* aún no hemos visto.
    pub swallowing: Option<u16>,
    /// Ventana o campo excluido: solo el interruptor (Toggle) sigue funcionando.
    pub excluded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// Retener y reproducir después.
    Hold,
    /// Tragar sin reproducir (atajo).
    Swallow(Swallow),
}

pub fn decide(g: &GateInput) -> Verdict {
    if g.own || g.fg_elevated {
        return Verdict::Pass;
    }
    if g.swallowing == Some(g.vk) {
        if g.up {
            return Verdict::Swallow(Swallow::Release);
        }
        if g.hotkey.is_some() {
            return Verdict::Swallow(Swallow::Repeat);
        }
        // Se perdió el *up* y los modificadores ya no coinciden: seguir con las reglas normales.
    }
    if !g.up
        && let Some(action) = g.hotkey
        && (!g.excluded || action == HotkeyAction::Toggle)
    {
        return Verdict::Swallow(Swallow::Fire(action)); // el consumidor procesa en orden
    }
    if g.inflight_before > 0 {
        return Verdict::Hold; // conservar el orden mientras el consumidor trabaja
    }
    if g.excluded {
        return Verdict::Pass;
    }
    if g.up || g.shortcut_mods || !g.auto {
        return Verdict::Pass;
    }
    if is_trigger_vk(g.vk) {
        Verdict::Hold
    } else {
        Verdict::Pass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(vk: u16) -> GateInput {
        GateInput {
            vk,
            up: false,
            own: false,
            inflight_before: 0,
            shortcut_mods: false,
            fg_elevated: false,
            auto: true,
            hotkey: None,
            swallowing: None,
            excluded: false,
        }
    }

    fn hold(g: &GateInput) -> bool {
        decide(g) == Verdict::Hold
    }

    #[test]
    fn solo_los_delimitadores_se_retienen_en_reposo() {
        assert!(!hold(&input(0x41))); // A
        assert!(hold(&input(0x20))); // espacio
        assert!(hold(&input(0x08))); // Retroceso
        assert!(hold(&input(0xBC))); // coma
        assert!(!hold(&input(0x0D))); // Enter
        assert!(!hold(&input(0x09))); // Tab
        assert!(!hold(&input(0x74))); // F5
    }

    #[test]
    fn atajos_subidas_y_ventanas_elevadas_pasan() {
        let mut g = input(0x08);
        g.shortcut_mods = true; // Ctrl+Retroceso sin Shift
        assert_eq!(decide(&g), Verdict::Pass);
        let mut g = input(0x20);
        g.up = true;
        assert_eq!(decide(&g), Verdict::Pass);
        let mut g = input(0x20);
        g.fg_elevated = true;
        assert_eq!(decide(&g), Verdict::Pass);
        g.hotkey = Some(HotkeyAction::Undo);
        assert_eq!(decide(&g), Verdict::Pass); // ventana elevada: el atajo pasa intacto
    }

    #[test]
    fn mientras_hay_trabajo_en_curso_se_retiene_todo_menos_lo_propio() {
        let mut g = input(0x41);
        g.inflight_before = 1;
        assert!(hold(&g));
        g.up = true;
        assert!(hold(&g));
        g.own = true;
        assert_eq!(decide(&g), Verdict::Pass);
    }

    #[test]
    fn el_atajo_se_traga_con_o_sin_autocorreccion_y_con_trabajo_en_curso() {
        let fire = Verdict::Swallow(Swallow::Fire(HotkeyAction::CorrectOrCycle));
        let mut g = input(0x20);
        g.hotkey = Some(HotkeyAction::CorrectOrCycle);
        g.shortcut_mods = true;
        assert_eq!(decide(&g), fire);
        g.auto = false;
        assert_eq!(decide(&g), fire);
        g.inflight_before = 3;
        assert_eq!(decide(&g), fire);
    }

    #[test]
    fn el_up_y_el_autorepeat_del_atajo_se_tragan() {
        let mut g = input(0x20);
        g.swallowing = Some(0x20);
        g.up = true; // aunque Ctrl ya esté suelto
        assert_eq!(decide(&g), Verdict::Swallow(Swallow::Release));
        g.up = false;
        g.hotkey = Some(HotkeyAction::CorrectOrCycle);
        assert_eq!(decide(&g), Verdict::Swallow(Swallow::Repeat));
    }

    #[test]
    fn un_swallowing_obsoleto_no_se_come_un_espacio_normal() {
        let mut g = input(0x20);
        g.swallowing = Some(0x20); // se perdió el up y ya no hay modificadores
        assert_eq!(decide(&g), Verdict::Hold);
        g.auto = false;
        assert_eq!(decide(&g), Verdict::Pass);
    }

    #[test]
    fn sin_autocorreccion_el_espacio_pasa_salvo_que_haya_trabajo_en_curso() {
        let mut g = input(0x20);
        g.auto = false;
        assert_eq!(decide(&g), Verdict::Pass);
        g.inflight_before = 1;
        assert_eq!(decide(&g), Verdict::Hold);
    }

    #[test]
    fn excluido_no_retiene_pero_conserva_el_orden_y_el_interruptor() {
        let mut g = input(0x20);
        g.excluded = true;
        assert_eq!(decide(&g), Verdict::Pass);
        g.vk = 0x08;
        assert_eq!(decide(&g), Verdict::Pass);
        g.inflight_before = 2;
        assert_eq!(decide(&g), Verdict::Hold); // no desordenar una ráfaga anterior
        g.inflight_before = 0;
        g.hotkey = Some(HotkeyAction::CorrectOrCycle);
        assert_eq!(decide(&g), Verdict::Pass); // el atajo llega intacto a la app
        g.hotkey = Some(HotkeyAction::Undo);
        assert_eq!(decide(&g), Verdict::Pass);
        g.hotkey = Some(HotkeyAction::Toggle);
        assert_eq!(
            decide(&g),
            Verdict::Swallow(Swallow::Fire(HotkeyAction::Toggle))
        );
        let mut up = input(0x20);
        up.excluded = true;
        up.up = true;
        up.swallowing = Some(0x20);
        assert_eq!(decide(&up), Verdict::Swallow(Swallow::Release));
    }
}
