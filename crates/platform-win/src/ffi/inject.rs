//! Ejecutor: convierte `InputDesc` en `INPUT` y los envía con un solo `SendInput`.
//! Todo lleva `dwExtraInfo = ESGRAM_EXTRA_INFO`, así el hook ignora lo propio.
//! Nunca se llama desde el hilo del hook (provocaría un interbloqueo con nuestro propio LL hook).

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput,
};

use crate::ESGRAM_EXTRA_INFO;
use crate::plan::InputDesc;

fn keyboard(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: ESGRAM_EXTRA_INFO,
            },
        },
    }
}

fn to_input(d: &InputDesc) -> INPUT {
    match *d {
        InputDesc::Vk {
            vk,
            scan,
            extended,
            up,
        } => {
            let scan = if scan != 0 {
                scan
            } else {
                // SAFETY: llamada sin punteros.
                unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) as u16 }
            };
            let mut flags = 0;
            if extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if up {
                flags |= KEYEVENTF_KEYUP;
            }
            keyboard(vk, scan, flags)
        }
        InputDesc::Unit { unit, up } => {
            let mut flags = KEYEVENTF_UNICODE;
            if up {
                flags |= KEYEVENTF_KEYUP;
            }
            keyboard(0, unit, flags)
        }
    }
}

/// Envía todas las entradas de una vez (no se intercalan con otras). `Err` lleva `GetLastError`.
pub(crate) fn send_inputs(descs: &[InputDesc]) -> Result<(), u32> {
    if descs.is_empty() {
        return Ok(());
    }
    let inputs: Vec<INPUT> = descs.iter().map(to_input).collect();
    // SAFETY: `inputs` es un arreglo válido de `INPUT`; `cbSize` es el tamaño de un `INPUT`.
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if (sent as usize) < inputs.len() {
        // SAFETY: llamada sin punteros.
        Err(unsafe { windows_sys::Win32::Foundation::GetLastError() })
    } else {
        Ok(())
    }
}
