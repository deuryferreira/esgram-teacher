//! Paletas y preferencias del sistema (tema claro/oscuro, movimiento reducido, alto contraste).

use esgram_platform_win::config::FxStyle;
use esgram_platform_win::effect::FxKind;

use super::paint::Color;

const TEAL: [f32; 3] = [0.039, 0.624, 0.549]; // #0A9F8C
const AMBER: [f32; 3] = [0.961, 0.635, 0.118]; // #F5A21E
const SKY: [f32; 3] = [0.231, 0.510, 0.965]; // #3B82F6

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub bg_top: Color,
    pub bg_bottom: Color,
    pub border: Color,
    /// Intensidad del brillo interior superior.
    pub gloss: f32,
    pub text: Color,
    pub accent: Color,
    pub shadow_ambient: f32,
    pub shadow_contact: f32,
    pub minimal: bool,
}

fn rgb(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 0xFF) as f32 / 255.0,
        ((hex >> 8) & 0xFF) as f32 / 255.0,
        (hex & 0xFF) as f32 / 255.0,
    ]
}

fn with_alpha(c: [f32; 3], a: f32) -> Color {
    [c[0], c[1], c[2], a]
}

/// Elige la paleta. El alto contraste fuerza el estilo mínimo.
pub fn pick(light: bool, high_contrast: bool, style: FxStyle, kind: FxKind) -> Palette {
    let accent = with_alpha(
        match kind {
            FxKind::Replace => TEAL,
            FxKind::Undo => AMBER,
            FxKind::Ask => SKY,
        },
        1.0,
    );
    let minimal = high_contrast || style == FxStyle::Minimal;
    if light {
        Palette {
            bg_top: with_alpha(rgb(0xFFFFFF), 0.90),
            bg_bottom: with_alpha(rgb(0xF6F8FA), 0.92),
            border: with_alpha(rgb(0x000000), 0.08),
            gloss: 0.0,
            text: with_alpha(rgb(0x1B1F24), 1.0),
            accent,
            shadow_ambient: 0.22,
            shadow_contact: 0.12,
            minimal,
        }
    } else {
        Palette {
            bg_top: with_alpha(rgb(0x202226), 0.86),
            bg_bottom: with_alpha(rgb(0x181A1E), 0.90),
            border: with_alpha(rgb(0xFFFFFF), 0.10),
            gloss: 0.06,
            text: with_alpha(rgb(0xF3F5F7), 1.0),
            accent,
            shadow_ambient: 0.40,
            shadow_contact: 0.12,
            minimal,
        }
    }
}

/// Lee el sistema como mucho cada 5 s: tema, contraste y animaciones cambian muy rara vez y
/// cada lectura es una llamada al registro o a `SystemParametersInfo`.
#[cfg(windows)]
fn cached<T: Copy + 'static>(
    slot: &'static std::thread::LocalKey<std::cell::Cell<Option<(std::time::Instant, T)>>>,
    read: fn() -> T,
) -> T {
    const TTL: std::time::Duration = std::time::Duration::from_secs(5);
    if let Some((at, v)) = slot.get()
        && at.elapsed() < TTL
    {
        return v;
    }
    let v = read();
    slot.set(Some((std::time::Instant::now(), v)));
    v
}

#[cfg(windows)]
thread_local! {
    static LIGHT: std::cell::Cell<Option<(std::time::Instant, bool)>> = const { std::cell::Cell::new(None) };
    static REDUCED: std::cell::Cell<Option<(std::time::Instant, bool)>> = const { std::cell::Cell::new(None) };
    static CONTRAST: std::cell::Cell<Option<(std::time::Instant, bool)>> = const { std::cell::Cell::new(None) };
}

/// ¿El tema de las aplicaciones es claro? (con caché de 5 s)
#[cfg(windows)]
pub fn system_light() -> bool {
    cached(&LIGHT, read_system_light)
}

/// «Reducir animaciones» de Windows. (con caché de 5 s)
#[cfg(windows)]
pub fn motion_reduced() -> bool {
    cached(&REDUCED, read_motion_reduced)
}

/// Contraste alto de Windows. (con caché de 5 s)
#[cfg(windows)]
pub fn high_contrast() -> bool {
    cached(&CONTRAST, read_high_contrast)
}

#[cfg(windows)]
fn read_system_light() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let value: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: cadenas UTF-16 terminadas en nul y un búfer DWORD local del tamaño indicado.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            std::ptr::from_mut(&mut data).cast(),
            &mut size,
        )
    };
    rc != 0 || data != 0
}

/// «Reducir animaciones» de Windows (`SPI_GETCLIENTAREAANIMATION` apagado).
#[cfg(windows)]
fn read_motion_reduced() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW;
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut on: i32 = 1;
    // SAFETY: `on` es un BOOL local; la acción lo escribe.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::from_mut(&mut on).cast(),
            0,
        )
    };
    ok != 0 && on == 0
}

/// ¿Alto contraste activado?
#[cfg(windows)]
fn read_high_contrast() -> bool {
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW;
    const SPI_GETHIGHCONTRAST: u32 = 0x42;
    // SAFETY: estructura local con `cbSize` correcto.
    unsafe {
        let mut hc: HIGHCONTRASTW = std::mem::zeroed();
        hc.cbSize = std::mem::size_of::<HIGHCONTRASTW>() as u32;
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            std::ptr::from_mut(&mut hc).cast(),
            0,
        ) != 0
            && hc.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acentos_por_tipo() {
        for light in [false, true] {
            let r = pick(light, false, FxStyle::Glass, FxKind::Replace);
            let u = pick(light, false, FxStyle::Glass, FxKind::Undo);
            assert_eq!(r.accent[..3], TEAL);
            assert_eq!(u.accent[..3], AMBER);
            assert!(!r.minimal);
        }
    }

    #[test]
    fn tema_claro_y_oscuro_difieren() {
        let l = pick(true, false, FxStyle::Glass, FxKind::Replace);
        let d = pick(false, false, FxStyle::Glass, FxKind::Replace);
        assert!(l.text[0] < 0.5 && d.text[0] > 0.5);
        assert!(l.bg_top[0] > d.bg_top[0]);
    }

    #[test]
    fn alto_contraste_o_estilo_minimo_fuerzan_minimal() {
        assert!(pick(true, true, FxStyle::Glass, FxKind::Undo).minimal);
        assert!(pick(false, false, FxStyle::Minimal, FxKind::Replace).minimal);
    }
}
