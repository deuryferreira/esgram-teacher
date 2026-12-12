//! Ejecutor: convierte `InputDesc` en `INPUT` y los envía con un solo `SendInput`.
//! Todo lleva `dwExtraInfo = ESGRAM_EXTRA_INFO`, así el hook ignora lo propio.
//! Nunca se llama desde el hilo del hook (provocaría un interbloqueo con nuestro propio LL hook).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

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
    let pace = PACE_MS.load(Ordering::SeqCst);
    if pace == 0 || descs.len() <= 2 {
        return send_batch(descs);
    }
    // Deja que la app termine de procesar la última tecla real antes de la ráfaga: el Bloc de
    // notas, con la cola atrasada, resolvía los paquetes Unicode con el carácter de esa tecla.
    std::thread::sleep(Duration::from_millis(u64::from(pace) * 3));
    let mut start = 0;
    for (i, d) in descs.iter().enumerate() {
        let is_up = matches!(
            d,
            InputDesc::Vk { up: true, .. } | InputDesc::Unit { up: true, .. }
        );
        if is_up || i + 1 == descs.len() {
            send_batch(&descs[start..=i])?;
            start = i + 1;
            if start < descs.len() {
                std::thread::sleep(Duration::from_millis(u64::from(pace)));
            }
        }
    }
    Ok(())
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
