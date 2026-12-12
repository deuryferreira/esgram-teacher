//! Estado de los modificadores, seguido a partir de los eventos del hook (puro).

use crate::keys::{
    Mod, VK_CAPITAL, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};

#[derive(Debug, Default, Clone)]
pub struct Modifiers {
    lshift: bool,
    rshift: bool,
    lctrl: bool,
    rctrl: bool,
    lalt: bool,
    ralt: bool,
    lwin: bool,
    rwin: bool,
    caps_on: bool,
    caps_down: bool,
}

impl Modifiers {
    pub fn apply(&mut self, m: Mod, up: bool) {
        let down = !up;
        match m {
            Mod::LShift => self.lshift = down,
            Mod::RShift => self.rshift = down,
            Mod::LCtrl => self.lctrl = down,
            Mod::RCtrl => self.rctrl = down,
            Mod::LAlt => self.lalt = down,
            Mod::RAlt => self.ralt = down,
            Mod::LWin => self.lwin = down,
            Mod::RWin => self.rwin = down,
        }
    }

    /// Bloq Mayús: alterna al pulsar, sin repetirse por autorepeat.
    pub fn caps_key(&mut self, up: bool) {
        if up {
            self.caps_down = false;
        } else if !self.caps_down {
            self.caps_down = true;
            self.caps_on = !self.caps_on;
        }
    }

    pub fn shift(&self) -> bool {
        self.lshift || self.rshift
    }
    pub fn ctrl(&self) -> bool {
        self.lctrl || self.rctrl
    }
    pub fn alt(&self) -> bool {
        self.lalt || self.ralt
    }
    pub fn win(&self) -> bool {
        self.lwin || self.rwin
    }

    /// AltGr llega como Ctrl izquierdo falso + Alt derecho.
    pub fn is_altgr(&self) -> bool {
        self.ctrl() && self.alt()
    }

    /// Ctrl solo, Alt solo o Win: son atajos, no texto. (Ctrl+Alt = AltGr, no es atajo.)
    pub fn is_shortcut(&self) -> bool {
        (self.ctrl() ^ self.alt()) || self.win()
    }

    /// Modificadores pulsados ahora, por lado.
    pub fn held(&self) -> crate::plan::HeldMods {
        crate::plan::HeldMods {
            lshift: self.lshift,
            rshift: self.rshift,
            lctrl: self.lctrl,
            rctrl: self.rctrl,
            lalt: self.lalt,
            ralt: self.ralt,
            lwin: self.lwin,
            rwin: self.rwin,
        }
    }

    /// Tabla de estado de teclas para `ToUnicodeEx` (0x80 = pulsada; 0x01 en Caps = activo).
    pub fn key_state(&self) -> [u8; 256] {
        let mut s = [0u8; 256];
        let mut set = |vk: u16, on: bool| {
            if on {
                s[vk as usize] |= 0x80;
            }
        };
        set(VK_SHIFT, self.shift());
        set(VK_LSHIFT, self.lshift);
        set(VK_RSHIFT, self.rshift);
        set(VK_CONTROL, self.ctrl());
        set(VK_LCONTROL, self.lctrl);
        set(VK_RCONTROL, self.rctrl);
        set(VK_MENU, self.alt());
        set(VK_LMENU, self.lalt);
        set(VK_RMENU, self.ralt);
        set(VK_LWIN, self.lwin);
        set(VK_RWIN, self.rwin);
        if self.caps_on {
            s[VK_CAPITAL as usize] |= 0x01;
        }
        s
    }

    /// Reconcilia con el estado real tras un cambio de ventana (por si se perdió algún keyup:
    /// Win+L, Ctrl+Alt+Supr, UAC).
    pub fn resync(&mut self, pressed: impl Fn(u16) -> bool, caps_on: bool) {
        self.lshift = pressed(VK_LSHIFT);
        self.rshift = pressed(VK_RSHIFT);
        self.lctrl = pressed(VK_LCONTROL);
        self.rctrl = pressed(VK_RCONTROL);
        self.lalt = pressed(VK_LMENU);
        self.ralt = pressed(VK_RMENU);
        self.lwin = pressed(VK_LWIN);
        self.rwin = pressed(VK_RWIN);
        self.caps_on = caps_on;
        self.caps_down = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn altgr_no_es_atajo_pero_ctrl_solo_si() {
        let mut m = Modifiers::default();
        m.apply(Mod::LCtrl, false);
        assert!(m.is_shortcut());
        m.apply(Mod::RAlt, false);
        assert!(m.is_altgr() && !m.is_shortcut());
        m.apply(Mod::LCtrl, true);
        assert!(m.is_shortcut()); // Alt solo
    }

    #[test]
    fn el_estado_incluye_los_genericos() {
        let mut m = Modifiers::default();
        m.apply(Mod::LCtrl, false);
        m.apply(Mod::RAlt, false);
        let s = m.key_state();
        assert_eq!(s[VK_CONTROL as usize], 0x80);
        assert_eq!(s[VK_MENU as usize], 0x80);
        assert_eq!(s[VK_RMENU as usize], 0x80);
    }

    #[test]
    fn caps_no_se_repite_con_autorepeat() {
        let mut m = Modifiers::default();
        m.caps_key(false);
        m.caps_key(false); // autorepeat
        assert_eq!(m.key_state()[VK_CAPITAL as usize] & 1, 1);
        m.caps_key(true);
        m.caps_key(false);
        assert_eq!(m.key_state()[VK_CAPITAL as usize] & 1, 0);
    }
}
