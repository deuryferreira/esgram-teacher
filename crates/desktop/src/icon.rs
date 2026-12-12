//! Iconos de la bandeja: el logo «é» de ESGRAM (máscaras incrustadas) con el color del estado.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconState {
    Active,
    Paused,
    Excluded,
    Error,
}

impl IconState {
    /// (cuerpo de la «e», acento) por estado.
    fn colors(self) -> ([u8; 3], [u8; 3]) {
        match self {
            IconState::Active => ([0x0A, 0x9F, 0x8C], [0xF5, 0xA2, 0x1E]),
            IconState::Paused => ([0x8B, 0x8B, 0x8B], [0xB8, 0xB8, 0xB8]),
            IconState::Excluded => ([0xC9, 0x84, 0x10], [0xF2, 0xA3, 0x3A]),
            IconState::Error => ([0xD1, 0x2F, 0x2F], [0xF0, 0x7A, 0x7A]),
        }
    }
}

// El símbolo sale de máscaras de 64 × 64 (cuerpo de la «e» y acento) extraídas del logo
// (`brand/source/logo-3d.png`): primero el cuerpo y luego el acento, 4096 bytes cada una.
const MASKS: &[u8] = include_bytes!("tray_masks.bin");
const MASK_SIZE: usize = 64;

/// Cobertura (0–1) de la máscara `layer` (0 cuerpo, 1 acento) sobre el píxel (`px`, `py`) de un
/// icono de `size` píxeles: promedio de la zona de la máscara que cae dentro del píxel.
fn mask_coverage(layer: usize, px: usize, py: usize, size: usize) -> f32 {
    let base = layer * MASK_SIZE * MASK_SIZE;
    let span = |i: usize| {
        let lo = i * MASK_SIZE / size;
        let hi = ((i + 1) * MASK_SIZE)
            .div_ceil(size)
            .clamp(lo + 1, MASK_SIZE);
        (lo, hi)
    };
    let ((x0, x1), (y0, y1)) = (span(px), span(py));
    let mut sum = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            sum += u32::from(MASKS[base + y * MASK_SIZE + x]);
        }
    }
    sum as f32 / (255.0 * ((x1 - x0) * (y1 - y0)) as f32)
}

/// Cobertura (0–1) de la forma sobre un píxel. Devuelve (cuerpo, acento).
fn coverage(px: usize, py: usize, size: usize) -> (f32, f32) {
    (
        mask_coverage(0, px, py, size),
        mask_coverage(1, px, py, size),
    )
}

/// Píxeles RGBA (`size * size * 4`) del logo «é» con los colores del estado.
pub fn icon_rgba(state: IconState, size: usize) -> Vec<u8> {
    let (body_rgb, accent_rgb) = state.colors();
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let (b, a) = coverage(x, y, size);
            let alpha = (b + a).min(1.0);
            if alpha <= 0.0 {
                continue;
            }
            let i = (y * size + x) * 4;
            for c in 0..3 {
                let mix = (f32::from(body_rgb[c]) * b + f32::from(accent_rgb[c]) * a) / (b + a);
                out[i + c] = mix as u8;
            }
            out[i + 3] = (alpha * 255.0) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tamano_esquinas_y_formas() {
        let px = icon_rgba(IconState::Active, 32);
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0); // esquina transparente
        let opacos = px.as_chunks::<4>().0.iter().filter(|p| p[3] > 200).count();
        assert!(opacos > 100, "debe verse la e y el acento ({opacos})");
    }

    #[test]
    fn cada_estado_tiene_su_color() {
        let colores: Vec<[u8; 3]> = [
            IconState::Active,
            IconState::Paused,
            IconState::Excluded,
            IconState::Error,
        ]
        .iter()
        .map(|s| {
            let p = icon_rgba(*s, 32);
            // primer píxel del cuerpo (opaco) en orden de lectura
            let i = p
                .as_chunks::<4>()
                .0
                .iter()
                .position(|q| q[3] > 200)
                .unwrap()
                * 4;
            [p[i], p[i + 1], p[i + 2]]
        })
        .collect();
        for i in 0..colores.len() {
            for j in i + 1..colores.len() {
                assert_ne!(colores[i], colores[j]);
            }
        }
    }
}
