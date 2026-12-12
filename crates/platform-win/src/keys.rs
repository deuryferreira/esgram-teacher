//! Teclas crudas del hook y su clasificación (puro).

pub const VK_BACK: u16 = 0x08;
pub const VK_TAB: u16 = 0x09;
pub const VK_RETURN: u16 = 0x0D;
pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_CAPITAL: u16 = 0x14;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;
pub const VK_NUMLOCK: u16 = 0x90;
pub const VK_SCROLL: u16 = 0x91;
pub const VK_LSHIFT: u16 = 0xA0;
pub const VK_RSHIFT: u16 = 0xA1;
pub const VK_LCONTROL: u16 = 0xA2;
pub const VK_RCONTROL: u16 = 0xA3;
pub const VK_LMENU: u16 = 0xA4;
pub const VK_RMENU: u16 = 0xA5;
pub const VK_PACKET: u16 = 0xE7;
pub const VK_F9: u16 = 0x78;

/// Tecla de un atajo global que el hook se tragó: nunca se reproduce ni llega al motor como texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swallow {
    /// Pulsación que dispara la acción.
    Fire(crate::hotkeys::HotkeyAction),
    /// Autorepeat de una tecla de atajo ya disparada.
    Repeat,
    /// Liberación de la tecla de atajo.
    Release,
}

/// Una pulsación o liberación de tecla capturada por el hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKey {
    pub vk: u16,
    pub scan: u16,
    pub extended: bool,
    pub up: bool,
    /// Inyectada por algún programa (no por el teclado físico).
    pub injected: bool,
    /// Inyectada por ESGRAM (lleva nuestra marca): se ignora por completo.
    pub own: bool,
    /// Distribución de teclado de la ventana en primer plano (`HKL` como entero).
    pub hkl: usize,
    /// El hook lo contó en `INFLIGHT`: el consumidor debe llamar a `settle` al terminar.
    pub counted: bool,
    /// El hook se tragó la tecla real: el consumidor debe reproducirla siempre.
    pub suppressed: bool,
    /// El hook se tragó la tecla por ser (parte de) un atajo global: no se reproduce.
    pub swallow: Option<Swallow>,
    /// Ventana o campo excluido (terminal, contraseña...): no se debe leer ni actuar.
    pub excluded: bool,
}

/// Evento crudo que el hook encola para el traductor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawEvent {
    Key(RawKey),
    MouseDown {
        own: bool,
    },
    Foreground,
    /// Despierta al consumidor (para que atienda órdenes de otro hilo). No es una tecla.
    Wake,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mod {
    LShift,
    RShift,
    LCtrl,
    RCtrl,
    LAlt,
    RAlt,
    LWin,
    RWin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyClass {
    Modifier(Mod),
    CapsLock,
    /// Bloq Num / Bloq Despl: no afectan al texto.
    LockKey,
    Backspace,
    Enter,
    Tab,
    Escape,
    /// Flechas, Inicio, Fin, RePág, AvPág, Insert, Supr: mueven o cambian el texto sin que lo veamos.
    Navigation,
    Other,
}

pub fn classify(vk: u16) -> KeyClass {
    match vk {
        VK_LSHIFT | VK_SHIFT => KeyClass::Modifier(Mod::LShift),
        VK_RSHIFT => KeyClass::Modifier(Mod::RShift),
        VK_LCONTROL | VK_CONTROL => KeyClass::Modifier(Mod::LCtrl),
        VK_RCONTROL => KeyClass::Modifier(Mod::RCtrl),
        VK_LMENU | VK_MENU => KeyClass::Modifier(Mod::LAlt),
        VK_RMENU => KeyClass::Modifier(Mod::RAlt),
        VK_LWIN => KeyClass::Modifier(Mod::LWin),
        VK_RWIN => KeyClass::Modifier(Mod::RWin),
        VK_CAPITAL => KeyClass::CapsLock,
        VK_NUMLOCK | VK_SCROLL => KeyClass::LockKey,
        VK_BACK => KeyClass::Backspace,
        VK_RETURN => KeyClass::Enter,
        VK_TAB => KeyClass::Tab,
        VK_ESCAPE => KeyClass::Escape,
        0x21..=0x28 | 0x2D | 0x2E => KeyClass::Navigation,
        _ => KeyClass::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clasifica_las_teclas_clave() {
        assert_eq!(classify(0x41), KeyClass::Other);
        assert_eq!(classify(VK_BACK), KeyClass::Backspace);
        assert_eq!(classify(0x25), KeyClass::Navigation); // flecha izquierda
        assert_eq!(classify(0x2E), KeyClass::Navigation); // Supr
        assert_eq!(classify(VK_RMENU), KeyClass::Modifier(Mod::RAlt));
        assert_eq!(classify(VK_CAPITAL), KeyClass::CapsLock);
    }
}
