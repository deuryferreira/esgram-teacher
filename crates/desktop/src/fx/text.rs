//! Texto con GDI: se dibuja en blanco sobre negro con suavizado en escala de grises y la
//! cobertura (canal verde) sirve de máscara alfa. ClearType no tiene alfa válida sobre una
//! ventana transparente.

use std::ops::Range;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetTextExtentPoint32W, GetTextFaceW, OUT_TT_PRECIS, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT, TextOutW,
};

/// Máscara de cobertura de un texto (y, opcionalmente, de un tramo resaltado).
#[derive(Debug, Clone)]
pub struct TextMasks {
    pub w: usize,
    pub h: usize,
    pub main: Vec<u8>,
    pub accent: Option<Vec<u8>>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Crea la fuente: Segoe UI Variable Text si existe, si no Segoe UI.
fn make_font(px: i32, weight: i32, hdc: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    let create = |face: &str| {
        let mut f = wide(face);
        f.push(0);
        // SAFETY: nombre de cara terminado en nul; el resto son enteros.
        unsafe {
            CreateFontW(
                -px,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                u32::from(DEFAULT_CHARSET),
                u32::from(OUT_TT_PRECIS),
                u32::from(CLIP_DEFAULT_PRECIS),
                u32::from(ANTIALIASED_QUALITY),
                0,
                f.as_ptr(),
            )
        }
    };
    let wanted = "Segoe UI Variable Text";
    let font = create(wanted);
    if !font.is_null() {
        // SAFETY: `hdc` y `font` son válidos; el búfer tiene 64 elementos.
        let installed = unsafe {
            let old = SelectObject(hdc, font);
            let mut buf = [0u16; 64];
            let n = GetTextFaceW(hdc, 64, buf.as_mut_ptr()) as usize;
            SelectObject(hdc, old);
            String::from_utf16_lossy(&buf[..n.saturating_sub(1)]) == wanted
        };
        if installed {
            return font;
        }
        // SAFETY: el objeto lo creamos nosotros arriba.
        unsafe { DeleteObject(font) };
    }
    create("Segoe UI")
}

/// Ancho y alto, en píxeles, del texto con la fuente a `px` de alto.
pub fn measure(text: &str, px: i32, weight: i32) -> (i32, i32) {
    // SAFETY: GDI con objetos propios, liberados al terminar.
    unsafe {
        let hdc = CreateCompatibleDC(null_mut());
        let font = make_font(px, weight, hdc);
        let old = SelectObject(hdc, font);
        let w = wide(text);
        let mut size = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(hdc, w.as_ptr(), w.len() as i32, &mut size);
        SelectObject(hdc, old);
        DeleteObject(font);
        DeleteDC(hdc);
        (size.cx, size.cy)
    }
}

/// Dibuja `text` (y `accent`, un rango en caracteres, por separado) en máscaras de `w × h`.
pub fn render(
    text: &str,
    accent: Option<Range<usize>>,
    px: i32,
    weight: i32,
    w: usize,
    h: usize,
) -> Option<TextMasks> {
    if w == 0 || h == 0 {
        return None;
    }
    // SAFETY: GDI con objetos propios (DC, DIB, fuente) que se liberan al final; el búfer del
    // DIB tiene `w * h` píxeles de 32 bits.
    unsafe {
        let hdc = CreateCompatibleDC(null_mut());
        if hdc.is_null() {
            return None;
        }
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut std::ffi::c_void = null_mut();
        let dib = CreateDIBSection(hdc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            DeleteDC(hdc);
            return None;
        }
        let old_bmp = SelectObject(hdc, dib);
        let font = make_font(px, weight, hdc);
        let old_font = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, 0x00FF_FFFF);

        let chars: Vec<char> = text.chars().collect();
        let coverage = |bits: *mut std::ffi::c_void| -> Vec<u8> {
            let px32 = std::slice::from_raw_parts(bits as *const u32, w * h);
            px32.iter().map(|p| ((p >> 8) & 0xFF) as u8).collect()
        };
        let all = wide(text);
        std::ptr::write_bytes(bits as *mut u8, 0, w * h * 4);
        TextOutW(hdc, 0, 0, all.as_ptr(), all.len() as i32);
        let main = coverage(bits);

        let accent_mask = accent
            .filter(|r| r.start < r.end && r.end <= chars.len())
            .map(|r| {
                let prefix: String = chars[..r.start].iter().collect();
                let part: String = chars[r.clone()].iter().collect();
                let pw = wide(&prefix);
                let mut size = SIZE { cx: 0, cy: 0 };
                GetTextExtentPoint32W(hdc, pw.as_ptr(), pw.len() as i32, &mut size);
                std::ptr::write_bytes(bits as *mut u8, 0, w * h * 4);
                let part_w = wide(&part);
                TextOutW(hdc, size.cx, 0, part_w.as_ptr(), part_w.len() as i32);
                coverage(bits)
            });

        SelectObject(hdc, old_font);
        DeleteObject(font);
        SelectObject(hdc, old_bmp);
        DeleteObject(dib);
        DeleteDC(hdc);
        Some(TextMasks {
            w,
            h,
            main,
            accent: accent_mask,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mide_y_dibuja() {
        let (w, h) = measure("camión", 17, 600);
        assert!(w > 20 && h > 10, "{w}x{h}");
        let m = render(
            "camión",
            Some(4..5),
            17,
            600,
            w as usize + 4,
            h as usize + 2,
        )
        .unwrap();
        assert!(m.main.iter().any(|c| *c > 128), "hay texto");
        let acc = m.accent.unwrap();
        assert!(acc.iter().any(|c| *c > 128), "la ó se dibuja aparte");
        let tinta = |v: &[u8]| v.iter().filter(|c| **c > 0).count();
        assert!(tinta(&acc) < tinta(&m.main));
    }

    #[test]
    fn texto_vacio_o_sin_tamano() {
        assert!(render("a", None, 17, 600, 0, 10).is_none());
    }
}
