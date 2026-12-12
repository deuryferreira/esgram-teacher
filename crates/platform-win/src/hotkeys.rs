//! Atajos globales como datos puros: qué combinación dispara qué acción (S8).
//! Sin configuración en disco todavía (llega en S10): `defaults()` es la tabla por omisión.

use crate::plan::HeldMods;

pub const VK_SPACE: u16 = 0x20;
pub const VK_BACK: u16 = 0x08;
pub const VK_F9: u16 = 0x78;
/// Tamaño máximo de la tabla que lee el hook (sin bloqueos).
pub const MAX_HOTKEYS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    CorrectOrCycle,
    Undo,
    Toggle,
}

impl HotkeyAction {
    fn code(self) -> u32 {
        match self {
            HotkeyAction::CorrectOrCycle => 1,
            HotkeyAction::Undo => 2,
            HotkeyAction::Toggle => 3,
        }
    }

    fn from_code(c: u32) -> Option<Self> {
        match c {
            1 => Some(HotkeyAction::CorrectOrCycle),
            2 => Some(HotkeyAction::Undo),
            3 => Some(HotkeyAction::Toggle),
            _ => None,
        }
    }
}

/// Modificadores exigidos (sin distinguir lado izquierdo/derecho).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModMask {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
}

impl ModMask {
    pub fn from_held(h: &HeldMods) -> Self {
        Self {
            ctrl: h.lctrl || h.rctrl,
            shift: h.lshift || h.rshift,
            alt: h.lalt || h.ralt,
            win: h.lwin || h.rwin,
        }
    }

    fn bits(self) -> u32 {
        u32::from(self.ctrl)
            | u32::from(self.shift) << 1
            | u32::from(self.alt) << 2
            | u32::from(self.win) << 3
    }

    fn from_bits(b: u32) -> Self {
        Self {
            ctrl: b & 1 != 0,
            shift: b & 2 != 0,
            alt: b & 4 != 0,
            win: b & 8 != 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyError {
    /// Ctrl+Alt es AltGr en teclados en español: rompería `@`, `\`, etc.
    AltGr,
    /// La tecla principal no puede ser un modificador.
    ModifierKey,
    /// Sin modificadores, el atajo se comería la escritura normal.
    NoModifier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub vk: u16,
    pub mods: ModMask,
    pub action: HotkeyAction,
}

fn is_modifier_vk(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

impl Hotkey {
    pub fn new(vk: u16, mods: ModMask, action: HotkeyAction) -> Result<Self, HotkeyError> {
        if is_modifier_vk(vk) {
            return Err(HotkeyError::ModifierKey);
        }
        if mods.ctrl && mods.alt {
            return Err(HotkeyError::AltGr);
        }
        if mods.bits() == 0 {
            return Err(HotkeyError::NoModifier);
        }
        Ok(Self { vk, mods, action })
    }

    /// vk en los bits 0–15, modificadores en 16–19, acción en 24–25. `0` = vacío.
    pub fn pack(&self) -> u32 {
        u32::from(self.vk) | self.mods.bits() << 16 | self.action.code() << 24
    }

    pub fn unpack(v: u32) -> Option<Self> {
        let action = HotkeyAction::from_code(v >> 24 & 0x3)?;
        Some(Self {
            vk: (v & 0xFFFF) as u16,
            mods: ModMask::from_bits(v >> 16 & 0xF),
            action,
        })
    }
}

/// Ctrl+Shift+Espacio (corregir/ciclar), Ctrl+Shift+Retroceso (deshacer), Ctrl+Shift+F9 (interruptor).
pub fn defaults() -> [Hotkey; 3] {
    let m = ModMask {
        ctrl: true,
        shift: true,
        alt: false,
        win: false,
    };
    [
        Hotkey {
            vk: VK_SPACE,
            mods: m,
            action: HotkeyAction::CorrectOrCycle,
        },
        Hotkey {
            vk: VK_BACK,
            mods: m,
            action: HotkeyAction::Undo,
        },
        Hotkey {
            vk: VK_F9,
            mods: m,
            action: HotkeyAction::Toggle,
        },
    ]
}

/// Acción cuyo atajo coincide exactamente con la tecla y los modificadores pulsados.
pub fn find(table: &[Hotkey], vk: u16, held: ModMask) -> Option<HotkeyAction> {
    table
        .iter()
        .find(|h| h.vk == vk && h.mods == held)
        .map(|h| h.action)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Empty,
    UnknownKey(String),
    Invalid(HotkeyError),
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::Empty => write!(f, "atajo vacío o sin tecla principal"),
            ParseError::UnknownKey(k) => write!(f, "tecla desconocida «{k}»"),
            ParseError::Invalid(HotkeyError::AltGr) => {
                write!(
                    f,
                    "Ctrl+Alt no se permite (en teclados en español es AltGr)"
                )
            }
            ParseError::Invalid(HotkeyError::ModifierKey) => {
                write!(f, "la tecla principal no puede ser un modificador")
            }
            ParseError::Invalid(HotkeyError::NoModifier) => {
                write!(f, "falta un modificador (Ctrl, Shift, Alt o Win)")
            }
        }
    }
}

const NAMED_KEYS: &[(&str, u16)] = &[
    ("space", 0x20),
    ("backspace", 0x08),
    ("tab", 0x09),
    ("insert", 0x2D),
    ("delete", 0x2E),
    ("home", 0x24),
    ("end", 0x23),
    ("pageup", 0x21),
    ("pagedown", 0x22),
    ("left", 0x25),
    ("up", 0x26),
    ("right", 0x27),
    ("down", 0x28),
];

/// Alias en español (y variantes) → nombre canónico.
fn canonical(word: &str) -> String {
    match word {
        "espacio" => "space",
        "retroceso" => "backspace",
        "supr" | "suprimir" | "del" => "delete",
        "inicio" => "home",
        "fin" => "end",
        "repag" | "retrocederpagina" | "pgup" => "pageup",
        "avpag" | "avanzarpagina" | "pgdn" => "pagedown",
        "izquierda" => "left",
        "arriba" => "up",
        "derecha" => "right",
        "abajo" => "down",
        "ins" => "insert",
        other => other,
    }
    .to_string()
}

fn key_vk(word: &str) -> Option<u16> {
    let w = canonical(word);
    if let Some(&(_, vk)) = NAMED_KEYS.iter().find(|(n, _)| *n == w) {
        return Some(vk);
    }
    let mut chars = w.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_lowercase() => Some(c.to_ascii_uppercase() as u16),
        (Some(c), None) if c.is_ascii_digit() => Some(c as u16),
        (Some('f'), Some(_)) => {
            let n: u16 = w[1..].parse().ok()?;
            (1..=24).contains(&n).then_some(0x70 + n - 1)
        }
        _ => None,
    }
}

/// "Ctrl+Shift+Space" (también en español: "Ctrl+Mayús+Espacio") → `Hotkey`.
pub fn parse(text: &str, action: HotkeyAction) -> Result<Hotkey, ParseError> {
    let mut mods = ModMask::default();
    let mut key: Option<u16> = None;
    for part in text.split('+') {
        let w = part.trim().to_lowercase().replace([' ', '-'], "");
        match w.as_str() {
            "" => return Err(ParseError::Empty),
            "ctrl" | "control" | "ctl" => mods.ctrl = true,
            "shift" | "mayus" | "mayús" => mods.shift = true,
            "alt" => mods.alt = true,
            "win" | "windows" | "super" => mods.win = true,
            _ => {
                if key.is_some() {
                    return Err(ParseError::UnknownKey(part.trim().to_string()));
                }
                key = Some(
                    key_vk(&w).ok_or_else(|| ParseError::UnknownKey(part.trim().to_string()))?,
                );
            }
        }
    }
    let vk = key.ok_or(ParseError::Empty)?;
    Hotkey::new(vk, mods, action).map_err(ParseError::Invalid)
}

/// Inverso de `parse` (nombres canónicos en inglés).
pub fn format(h: &Hotkey) -> String {
    let mut parts: Vec<String> = Vec::new();
    if h.mods.ctrl {
        parts.push("Ctrl".into());
    }
    if h.mods.shift {
        parts.push("Shift".into());
    }
    if h.mods.alt {
        parts.push("Alt".into());
    }
    if h.mods.win {
        parts.push("Win".into());
    }
    let key = match h.vk {
        vk @ 0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        vk @ (0x30..=0x39 | 0x41..=0x5A) => (vk as u8 as char).to_string(),
        vk => match vk {
            0x20 => "Space",
            0x08 => "Backspace",
            0x09 => "Tab",
            0x2D => "Insert",
            0x2E => "Delete",
            0x24 => "Home",
            0x23 => "End",
            0x21 => "PageUp",
            0x22 => "PageDown",
            0x25 => "Left",
            0x26 => "Up",
            0x27 => "Right",
            0x28 => "Down",
            _ => "",
        }
        .to_string(),
    };
    parts.push(key);
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cs() -> ModMask {
        ModMask {
            ctrl: true,
            shift: true,
            alt: false,
            win: false,
        }
    }

    #[test]
    fn new_rechaza_altgr_modificadores_y_sin_modificador() {
        let altgr = ModMask {
            ctrl: true,
            alt: true,
            ..ModMask::default()
        };
        assert_eq!(
            Hotkey::new(0x51, altgr, HotkeyAction::Undo),
            Err(HotkeyError::AltGr)
        );
        assert_eq!(
            Hotkey::new(0xA0, cs(), HotkeyAction::Undo),
            Err(HotkeyError::ModifierKey)
        );
        assert_eq!(
            Hotkey::new(0x20, ModMask::default(), HotkeyAction::Undo),
            Err(HotkeyError::NoModifier)
        );
        assert!(Hotkey::new(0x20, cs(), HotkeyAction::Undo).is_ok());
    }

    #[test]
    fn pack_y_unpack_son_inversos_y_cero_es_vacio() {
        for h in defaults() {
            assert_eq!(Hotkey::unpack(h.pack()), Some(h));
        }
        assert_eq!(Hotkey::unpack(0), None);
    }

    #[test]
    fn find_exige_los_modificadores_exactos() {
        let t = defaults();
        assert_eq!(find(&t, 0x20, cs()), Some(HotkeyAction::CorrectOrCycle));
        assert_eq!(find(&t, 0x08, cs()), Some(HotkeyAction::Undo));
        assert_eq!(find(&t, 0x78, cs()), Some(HotkeyAction::Toggle));
        let solo_ctrl = ModMask {
            ctrl: true,
            ..ModMask::default()
        };
        assert_eq!(find(&t, 0x20, solo_ctrl), None);
        let con_alt = ModMask { alt: true, ..cs() };
        assert_eq!(find(&t, 0x20, con_alt), None);
    }

    #[test]
    fn el_lado_del_modificador_no_importa() {
        let h = HeldMods {
            rctrl: true,
            rshift: true,
            ..HeldMods::default()
        };
        assert_eq!(
            find(&defaults(), 0x20, ModMask::from_held(&h)),
            Some(HotkeyAction::CorrectOrCycle)
        );
    }

    #[test]
    fn parse_acepta_ingles_espanol_y_mayusculas() {
        let a = parse("Ctrl+Shift+Space", HotkeyAction::CorrectOrCycle).unwrap();
        assert_eq!(
            a,
            parse("ctrl + mayús + espacio", HotkeyAction::CorrectOrCycle).unwrap()
        );
        assert_eq!(a.vk, 0x20);
        assert_eq!(
            parse("Ctrl+Shift+F9", HotkeyAction::Toggle).unwrap().vk,
            0x78
        );
        assert_eq!(
            parse("Ctrl+Shift+Retroceso", HotkeyAction::Undo)
                .unwrap()
                .vk,
            0x08
        );
        assert_eq!(parse("Win+Q", HotkeyAction::Toggle).unwrap().vk, 0x51);
    }

    #[test]
    fn parse_rechaza_altgr_vacios_y_teclas_raras() {
        assert_eq!(
            parse("Ctrl+Alt+Q", HotkeyAction::Undo),
            Err(ParseError::Invalid(HotkeyError::AltGr))
        );
        assert_eq!(parse("Shift+", HotkeyAction::Undo), Err(ParseError::Empty));
        assert_eq!(parse("", HotkeyAction::Undo), Err(ParseError::Empty));
        assert!(matches!(
            parse("Ctrl+Shift+Foo", HotkeyAction::Undo),
            Err(ParseError::UnknownKey(_))
        ));
        assert_eq!(
            parse("Q", HotkeyAction::Undo),
            Err(ParseError::Invalid(HotkeyError::NoModifier))
        );
        assert!(matches!(
            parse("Ctrl+Shift+F25", HotkeyAction::Undo),
            Err(ParseError::UnknownKey(_))
        ));
    }

    #[test]
    fn format_es_inverso_de_parse() {
        for s in [
            "Ctrl+Shift+Space",
            "Ctrl+Shift+Backspace",
            "Ctrl+Shift+F9",
            "Win+Q",
            "Ctrl+Shift+PageUp",
            "Alt+5",
        ] {
            let h = parse(s, HotkeyAction::Undo).unwrap();
            assert_eq!(format(&h), s);
        }
    }
}
