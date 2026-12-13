//! Ejecutor: convierte `InputDesc` en `INPUT` y los envía con un solo `SendInput`.
//! Todo lleva `dwExtraInfo = ESGRAM_EXTRA_INFO`, así el hook ignora lo propio.
//! Nunca se llama desde el hilo del hook (provocaría un interbloqueo con nuestro propio LL hook).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VK_CAPITAL,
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

/// Pausa, en ms, entre tecla y tecla al inyectar (0 = todo en un solo `SendInput`).
static PACE_MS: AtomicU32 = AtomicU32::new(DEFAULT_PACE_MS);
pub const DEFAULT_PACE_MS: u32 = 6;
pub const MAX_PACE_MS: u32 = 20;

pub(crate) fn set_pace(ms: u32) {
    PACE_MS.store(ms.min(MAX_PACE_MS), Ordering::SeqCst);
}

/// Envía las entradas. Con pausa > 0 cada pulsación (bajada + subida) va en su propio
/// `SendInput` con una pausa corta detrás: las apps con TSF (el Bloc de notas moderno) pierden o
/// repiten caracteres cuando reciben ráfagas largas de paquetes Unicode. Sin pausa, todo junto
/// (no se intercala con otras entradas). `Err` lleva `GetLastError`.
pub(crate) fn send_inputs(descs: &[InputDesc]) -> Result<(), u32> {
    let lowered = lower_ascii(descs);
    let descs = &lowered[..];
    let pace = PACE_MS.load(Ordering::SeqCst);
    if pace == 0 || descs.len() <= 2 {
        return send_batch(descs);
    }
    // Deja que la app termine de procesar la última tecla real antes de la ráfaga: el Bloc de
    // notas, con la cola atrasada, resolvía los paquetes Unicode con el carácter de esa tecla.
    super::hook::touch();
    std::thread::sleep(Duration::from_millis(u64::from(pace) * 3));
    let mut start = 0;
    for (i, d) in descs.iter().enumerate() {
        let is_up = matches!(
            d,
            InputDesc::Vk { up: true, vk, .. } if *vk != VK_SHIFT
        ) || matches!(d, InputDesc::Unit { up: true, .. });
        if is_up || i + 1 == descs.len() {
            send_batch(&descs[start..=i])?;
            start = i + 1;
            super::hook::touch();
            if start < descs.len() {
                std::thread::sleep(Duration::from_millis(u64::from(pace)));
            }
        }
    }
    Ok(())
}

const VK_SHIFT: u16 = 0xA0;

/// Letras ASCII, dígitos y espacio salen como teclas reales (VK) en vez de paquetes Unicode:
/// el Bloc de notas resuelve los paquetes en ráfaga con el carácter equivocado (`tttás`).
/// Los caracteres con tilde y signos siguen siendo paquetes. Respeta Bloq Mayús.
fn lower_ascii(descs: &[InputDesc]) -> Vec<InputDesc> {
    // SAFETY: llamada sin punteros.
    let caps = unsafe { GetKeyState(i32::from(VK_CAPITAL)) } & 1 != 0;
    let vk = |c: char| InputDesc::Vk {
        vk: c.to_ascii_uppercase() as u16,
        scan: 0,
        extended: false,
        up: false,
    };
    let shift = |up: bool| InputDesc::Vk {
        vk: VK_SHIFT,
        scan: 0,
        extended: false,
        up,
    };
    let mut out = Vec::with_capacity(descs.len() + 8);
    for d in descs {
        let InputDesc::Unit { unit, up } = *d else {
            out.push(*d);
            continue;
        };
        let c = char::from_u32(u32::from(unit)).unwrap_or('\0');
        if !(c.is_ascii_alphanumeric() || c == ' ') {
            out.push(*d);
            continue;
        }
        let key = vk(c);
        let InputDesc::Vk {
            vk: v,
            scan,
            extended,
            ..
        } = key
        else {
            unreachable!()
        };
        let key = InputDesc::Vk {
            vk: v,
            scan,
            extended,
            up,
        };
        let needs_shift = c.is_ascii_alphabetic() && (c.is_ascii_uppercase() != caps);
        match (needs_shift, up) {
            (true, false) => {
                out.push(shift(false));
                out.push(key);
            }
            (true, true) => {
                out.push(key);
                out.push(shift(true));
            }
            (false, _) => out.push(key),
        }
    }
    out
}

fn send_batch(descs: &[InputDesc]) -> Result<(), u32> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(c: char, up: bool) -> InputDesc {
        InputDesc::Unit { unit: c as u16, up }
    }

    #[test]
    fn ascii_pasa_a_teclas_y_la_tilde_sigue_siendo_paquete() {
        let out = lower_ascii(&[
            unit('e', false),
            unit('e', true),
            unit('ó', false),
            unit('ó', true),
        ]);
        assert!(matches!(
            out[0],
            InputDesc::Vk {
                vk: 0x45,
                up: false,
                ..
            }
        ));
        assert!(matches!(
            out[1],
            InputDesc::Vk {
                vk: 0x45,
                up: true,
                ..
            }
        ));
        assert_eq!(out[2], unit('ó', false));
        assert_eq!(out[3], unit('ó', true));
    }
}
