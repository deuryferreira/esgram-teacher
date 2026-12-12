//! `ToUnicodeEx` con el flag 0x4: pregunta el carácter sin modificar el estado de teclas
//! muertas del sistema (requiere Windows 10 1607 o posterior).

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, ToUnicodeEx, VK_CAPITAL,
};

use crate::translate::{CharSource, Lookup};

/// Sin este flag, `ToUnicodeEx` consume la tecla muerta pendiente del teclado y la app destino
/// dejaría de componer `´` + `a` = `á`. Con él no tocamos el estado: la composición es nuestra.
const TOUNICODE_NO_STATE_CHANGE: u32 = 0x4;

pub(crate) struct WinCharSource;

impl CharSource for WinCharSource {
    fn lookup(&mut self, vk: u16, scan: u16, state: &[u8; 256], hkl: usize) -> Lookup {
        let mut buf = [0u16; 8];
        // SAFETY: `state` apunta a 256 bytes y `buf` a 8 u16 válidos durante la llamada; el HKL
        // es un identificador de distribución (o 0, y entonces se usa la del hilo actual).
        let n = unsafe {
            let hkl = if hkl == 0 {
                GetKeyboardLayout(0)
            } else {
                hkl as _
            };
            ToUnicodeEx(
                u32::from(vk),
                u32::from(scan),
                state.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as i32,
                TOUNICODE_NO_STATE_CHANGE,
                hkl,
            )
        };
        match n {
            n if n < 0 => char::from_u32(u32::from(buf[0])).map_or(Lookup::None, Lookup::Dead),
            0 => Lookup::None,
            n => Lookup::Chars(String::from_utf16_lossy(&buf[..n as usize])),
        }
    }

    fn pressed(&self, vk: u16) -> bool {
        // SAFETY: llamada sin punteros.
        unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
    }

    fn caps_on(&self) -> bool {
        // SAFETY: llamada sin punteros.
        unsafe { GetKeyState(i32::from(VK_CAPITAL)) & 1 != 0 }
    }
}
