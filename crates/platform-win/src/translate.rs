//! Traducción de eventos crudos del hook a `InputEvent` del motor (puro).
//!
//! Reglas (en orden): ignorar lo propio; lo inyectado por otros resetea; los modificadores solo
//! cambian estado; los atajos (Ctrl o Alt solos, Win) resetean; las teclas de edición/navegación
//! se clasifican por VK **antes** de preguntar al sistema por un carácter; el resto se consulta
//! con `CharSource` (en Windows, `ToUnicodeEx` con flag 0x4, una sola vez por pulsación).

use esgram_engine::InputEvent;

use crate::dead::compose;
use crate::keys::{KeyClass, RawEvent, RawKey, classify};
use crate::mods::Modifiers;

/// Resultado de preguntar al sistema qué carácter produce una tecla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// Sin carácter (F1–F24, multimedia...).
    None,
    /// Tecla muerta: el acento espaciado (`´`).
    Dead(char),
    Chars(String),
}

pub trait CharSource {
    fn lookup(&mut self, vk: u16, scan: u16, state: &[u8; 256], hkl: usize) -> Lookup;
    /// ¿Está la tecla físicamente pulsada ahora? (para resincronizar modificadores).
    fn pressed(&self, _vk: u16) -> bool {
        false
    }
    fn caps_on(&self) -> bool {
        false
    }
}

#[derive(Debug, Default)]
pub struct Translator {
    mods: Modifiers,
    pending_dead: Option<char>,
}

impl Translator {
    pub fn feed(&mut self, ev: RawEvent, src: &mut impl CharSource, out: &mut Vec<InputEvent>) {
        match ev {
            RawEvent::Key(k) => self.key(k, src, out),
            RawEvent::MouseDown { own } => {
                if !own {
                    self.reset(out);
                }
            }
            RawEvent::Wake => {}
            RawEvent::Foreground => {
                self.mods.resync(|vk| src.pressed(vk), src.caps_on());
                self.reset(out);
            }
        }
    }

    pub fn modifiers(&self) -> &Modifiers {
        &self.mods
    }

    pub fn pending_dead(&self) -> Option<char> {
        self.pending_dead
    }

    fn reset(&mut self, out: &mut Vec<InputEvent>) {
        self.pending_dead = None;
        out.push(InputEvent::Reset);
    }

    fn key(&mut self, k: RawKey, src: &mut impl CharSource, out: &mut Vec<InputEvent>) {
        if k.own {
            return;
        }
        if k.swallow.is_some() {
            // Tecla de un atajo global: el consumidor la gestiona; no es texto ni invalida nada.
            return;
        }
        if k.injected {
            // Otro programa escribe (AutoHotkey, teclado en pantalla...): no sabemos qué hay.
            if !k.up {
                self.reset(out);
            }
            return;
        }
        let class = classify(k.vk);
        if let KeyClass::Modifier(m) = class {
            self.mods.apply(m, k.up);
            return;
        }
        if class == KeyClass::CapsLock {
            self.mods.caps_key(k.up);
            return;
        }
        if k.up || class == KeyClass::LockKey {
            return;
        }
        if self.mods.is_shortcut() {
            self.reset(out);
            return;
        }
        match class {
            KeyClass::Backspace => {
                if self.pending_dead.is_some() {
                    self.reset(out);
                } else {
                    out.push(InputEvent::Backspace);
                }
            }
            KeyClass::Enter => {
                self.pending_dead = None;
                out.push(InputEvent::Char('\n'));
            }
            KeyClass::Tab | KeyClass::Escape | KeyClass::Navigation => self.reset(out),
            KeyClass::Other => {
                let state = self.mods.key_state();
                let found = src.lookup(k.vk, k.scan, &state, k.hkl);
                self.text(found, out);
            }
            KeyClass::Modifier(_) | KeyClass::CapsLock | KeyClass::LockKey => {}
        }
    }

    fn text(&mut self, found: Lookup, out: &mut Vec<InputEvent>) {
        match found {
            Lookup::None => self.reset(out),
            Lookup::Dead(d) => {
                if let Some(p) = self.pending_dead.take() {
                    out.push(InputEvent::Char(p));
                    out.push(InputEvent::Char(d));
                } else {
                    self.pending_dead = Some(d);
                }
            }
            Lookup::Chars(s) => {
                if s.chars().any(char::is_control) {
                    self.reset(out);
                    return;
                }
                let mut chars = s.chars();
                if let Some(p) = self.pending_dead.take() {
                    match chars.next() {
                        Some(' ') | None => out.push(InputEvent::Char(p)),
                        Some(c) => match compose(p, c) {
                            Some(composed) => out.push(InputEvent::Char(composed)),
                            None => {
                                out.push(InputEvent::Char(p));
                                out.push(InputEvent::Char(c));
                            }
                        },
                    }
                }
                out.extend(chars.map(InputEvent::Char));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::keys::{VK_BACK, VK_CAPITAL, VK_LCONTROL, VK_LSHIFT, VK_LWIN, VK_RETURN, VK_RMENU};

    const A: u16 = 0x41;
    const K: u16 = 0x4B;
    const Q: u16 = 0x51;
    const R: u16 = 0x52;
    const SPACE: u16 = 0x20;
    const ACUTE: u16 = 0xDB; // tecla muerta ´
    const DIAERESIS: u16 = 0xDC;
    const LEFT: u16 = 0x25;
    const F5: u16 = 0x74;

    /// Fuente falsa: (vk, shift, altgr) → resultado; el estado de teclas llega de `Modifiers`.
    #[derive(Default)]
    struct Fake {
        map: HashMap<(u16, bool, bool), Lookup>,
        seen_caps: Option<u8>,
    }

    impl Fake {
        fn latam() -> Self {
            let mut f = Fake::default();
            let ch = |s: &str| Lookup::Chars(s.into());
            f.map.insert((A, false, false), ch("a"));
            f.map.insert((A, true, false), ch("A"));
            f.map.insert((K, false, false), ch("k"));
            f.map.insert((SPACE, false, false), ch(" "));
            f.map.insert((Q, false, true), ch("@"));
            f.map.insert((ACUTE, false, false), Lookup::Dead('´'));
            f.map.insert((DIAERESIS, false, false), Lookup::Dead('¨'));
            f.map.insert((0x55, false, false), ch("u"));
            f
        }
    }

    impl CharSource for Fake {
        fn lookup(&mut self, vk: u16, _scan: u16, state: &[u8; 256], _hkl: usize) -> Lookup {
            self.seen_caps = Some(state[VK_CAPITAL as usize]);
            let shift = state[0x10] & 0x80 != 0;
            let altgr = state[0x11] & 0x80 != 0 && state[0x12] & 0x80 != 0;
            self.map
                .get(&(vk, shift, altgr))
                .cloned()
                .unwrap_or(Lookup::None)
        }
    }

    fn key(vk: u16, up: bool) -> RawEvent {
        RawEvent::Key(RawKey {
            vk,
            scan: 0,
            extended: false,
            up,
            injected: false,
            own: false,
            hkl: 0,
            counted: false,
            suppressed: false,
            swallow: None,
            excluded: false,
        })
    }

    /// Pulsa y suelta cada tecla (o solo pulsa si es modificador marcado con `(vk, true)`).
    fn run(src: &mut Fake, evs: &[RawEvent]) -> Vec<InputEvent> {
        let mut t = Translator::default();
        let mut out = Vec::new();
        for ev in evs {
            t.feed(*ev, src, &mut out);
        }
        out
    }

    fn tap(vk: u16) -> [RawEvent; 2] {
        [key(vk, false), key(vk, true)]
    }

    fn typed(vks: &[u16]) -> Vec<RawEvent> {
        vks.iter().flat_map(|&v| tap(v)).collect()
    }

    use InputEvent::{Backspace, Char, Reset};

    #[test]
    fn letra_simple_y_las_liberaciones_no_emiten() {
        assert_eq!(run(&mut Fake::latam(), &typed(&[A])), vec![Char('a')]);
    }

    #[test]
    fn tecla_muerta_compone_sin_emitir_la_pulsacion_muerta() {
        assert_eq!(
            run(&mut Fake::latam(), &typed(&[ACUTE, A])),
            vec![Char('á')]
        );
        assert_eq!(
            run(&mut Fake::latam(), &typed(&[DIAERESIS, 0x55])),
            vec![Char('ü')]
        );
    }

    #[test]
    fn shift_entre_la_muerta_y_la_base_da_mayuscula() {
        let mut evs = typed(&[ACUTE]).to_vec();
        evs.push(key(VK_LSHIFT, false));
        evs.extend(typed(&[A]));
        evs.push(key(VK_LSHIFT, true));
        assert_eq!(run(&mut Fake::latam(), &evs), vec![Char('Á')]);
    }

    #[test]
    fn muerta_mas_espacio_o_letra_sin_composicion() {
        assert_eq!(
            run(&mut Fake::latam(), &typed(&[ACUTE, SPACE])),
            vec![Char('´')]
        );
        assert_eq!(
            run(&mut Fake::latam(), &typed(&[ACUTE, K])),
            vec![Char('´'), Char('k')]
        );
    }

    #[test]
    fn muerta_pendiente_se_descarta_con_navegacion_o_retroceso() {
        assert_eq!(
            run(&mut Fake::latam(), &typed(&[ACUTE, LEFT, A])),
            vec![Reset, Char('a')]
        );
        assert_eq!(
            run(&mut Fake::latam(), &typed(&[ACUTE, VK_BACK, A])),
            vec![Reset, Char('a')]
        );
    }

    #[test]
    fn ctrl_c_win_r_y_ctrl_retroceso_resetean() {
        let mut ctrl_c = vec![key(VK_LCONTROL, false)];
        ctrl_c.extend(typed(&[0x43]));
        assert_eq!(run(&mut Fake::latam(), &ctrl_c), vec![Reset]);
        let mut win_r = vec![key(VK_LWIN, false)];
        win_r.extend(typed(&[R]));
        assert_eq!(run(&mut Fake::latam(), &win_r), vec![Reset]);
        let mut ctrl_bs = vec![key(VK_LCONTROL, false)];
        ctrl_bs.extend(typed(&[VK_BACK]));
        assert_eq!(run(&mut Fake::latam(), &ctrl_bs), vec![Reset]);
    }

    #[test]
    fn altgr_produce_caracteres_no_reset() {
        let mut evs = vec![key(VK_LCONTROL, false), key(VK_RMENU, false)];
        evs.extend(typed(&[Q]));
        assert_eq!(run(&mut Fake::latam(), &evs), vec![Char('@')]);
        // AltGr + tecla sin carácter: Reset.
        let mut evs = vec![key(VK_LCONTROL, false), key(VK_RMENU, false)];
        evs.extend(typed(&[A]));
        assert_eq!(run(&mut Fake::latam(), &evs), vec![Reset]);
    }

    #[test]
    fn retroceso_enter_y_teclas_de_navegacion() {
        assert_eq!(run(&mut Fake::latam(), &typed(&[VK_BACK])), vec![Backspace]);
        assert_eq!(
            run(&mut Fake::latam(), &typed(&[VK_RETURN])),
            vec![Char('\n')]
        );
        for vk in [
            0x09, 0x1B, 0x2E, 0x24, 0x23, 0x21, 0x22, 0x25, 0x26, 0x27, 0x28,
        ] {
            assert_eq!(
                run(&mut Fake::latam(), &typed(&[vk])),
                vec![Reset],
                "vk {vk:#x}"
            );
        }
        assert_eq!(run(&mut Fake::latam(), &typed(&[F5])), vec![Reset]); // sin carácter
    }

    #[test]
    fn lo_inyectado_por_otros_resetea_y_lo_propio_se_ignora() {
        let mut k = match key(A, false) {
            RawEvent::Key(k) => k,
            _ => unreachable!(),
        };
        k.injected = true;
        assert_eq!(run(&mut Fake::latam(), &[RawEvent::Key(k)]), vec![Reset]);
        k.up = true;
        assert_eq!(run(&mut Fake::latam(), &[RawEvent::Key(k)]), vec![]);
        k.up = false;
        k.own = true;
        assert_eq!(run(&mut Fake::latam(), &[RawEvent::Key(k)]), vec![]);
    }

    #[test]
    fn la_tecla_de_un_atajo_tragado_no_resetea_ni_toca_la_muerta() {
        use crate::hotkeys::HotkeyAction;
        use crate::keys::Swallow;
        let swallowed = |vk: u16, up: bool, sw: Swallow| match key(vk, up) {
            RawEvent::Key(mut k) => {
                k.swallow = Some(sw);
                RawEvent::Key(k)
            }
            other => other,
        };
        let fire = Swallow::Fire(HotkeyAction::CorrectOrCycle);
        let evs = [
            key(ACUTE, false),
            key(ACUTE, true),
            key(0xA2, false), // Ctrl
            key(0xA0, false), // Shift
            swallowed(0x20, false, fire),
            swallowed(0x20, false, Swallow::Repeat),
            swallowed(0x20, true, Swallow::Release),
        ];
        let mut t = Translator::default();
        let mut out = Vec::new();
        let mut src = Fake::latam();
        for ev in evs {
            t.feed(ev, &mut src, &mut out);
        }
        assert_eq!(out, vec![]);
        assert!(t.pending_dead().is_some());
        // Sin marca, Ctrl+Espacio sigue siendo un atajo de la app: Reset.
        let mut t = Translator::default();
        let mut out = Vec::new();
        for ev in [key(0xA2, false), key(0x20, false)] {
            t.feed(ev, &mut src, &mut out);
        }
        assert_eq!(out, vec![Reset]);
    }

    #[test]
    fn mouse_y_foco_resetean_y_limpian_la_muerta() {
        assert_eq!(
            run(&mut Fake::latam(), &[RawEvent::MouseDown { own: false }]),
            vec![Reset]
        );
        assert_eq!(
            run(&mut Fake::latam(), &[RawEvent::MouseDown { own: true }]),
            vec![]
        );
        let mut evs = typed(&[ACUTE]).to_vec();
        evs.push(RawEvent::Foreground);
        evs.extend(typed(&[A]));
        assert_eq!(run(&mut Fake::latam(), &evs), vec![Reset, Char('a')]);
    }

    #[test]
    fn caps_activo_llega_al_estado() {
        let mut src = Fake::latam();
        let mut evs = typed(&[VK_CAPITAL]).to_vec();
        evs.extend(typed(&[A]));
        run(&mut src, &evs);
        assert_eq!(src.seen_caps, Some(1));
    }
}
