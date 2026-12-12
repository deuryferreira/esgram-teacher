//! Icono de la bandeja: el logo de ESGRAM (la «e» blanca sobre fondo verde, tal cual el icono de
//! la app) con una marca según el estado. Activo: tal cual; pausado: en grises; excluido: punto
//! ámbar; error: punto rojo.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconState {
    Active,
    Paused,
    Excluded,
    Error,
}

/// RGBA recto de 64 × 64 generado desde `brand/esgram-app-icon-1024.png`.
const SOURCE: &[u8] = include_bytes!("tray_icon.bin");
const SOURCE_SIZE: usize = 64;

/// Promedio (con alfa premultiplicado) de la zona del original que cae dentro del píxel.
fn sample(px: usize, py: usize, size: usize) -> [f32; 4] {
    let span = |i: usize| {
        let lo = i * SOURCE_SIZE / size;
        let hi = ((i + 1) * SOURCE_SIZE)
            .div_ceil(size)
            .clamp(lo + 1, SOURCE_SIZE);
        (lo, hi)
    };
    let ((x0, x1), (y0, y1)) = (span(px), span(py));
    let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * SOURCE_SIZE + x) * 4;
            let alpha = f32::from(SOURCE[i + 3]) / 255.0;
            r += f32::from(SOURCE[i]) * alpha;
            g += f32::from(SOURCE[i + 1]) * alpha;
            b += f32::from(SOURCE[i + 2]) * alpha;
            a += alpha;
        }
    }
    let n = ((x1 - x0) * (y1 - y0)) as f32;
    if a <= 0.0 {
        return [0.0; 4];
    }
    [r / a, g / a, b / a, a / n]
}

fn badge(state: IconState) -> Option<[f32; 3]> {
    match state {
        IconState::Excluded => Some([245.0, 162.0, 30.0]),
        IconState::Error => Some([209.0, 47.0, 47.0]),
        _ => None,
    }
}

/// Píxeles RGBA rectos (`size * size * 4`) del icono para el estado.
pub fn icon_rgba(state: IconState, size: usize) -> Vec<u8> {
    let mut out = vec![0u8; size * size * 4];
    let badge_color = badge(state);
    let (cx, cy, radius) = (size as f32 * 0.74, size as f32 * 0.74, size as f32 * 0.24);
    for y in 0..size {
        for x in 0..size {
            let [mut r, mut g, mut b, mut a] = sample(x, y, size);
            if state == IconState::Paused {
                let gray = 0.299 * r + 0.587 * g + 0.114 * b;
                (r, g, b) = (gray, gray, gray);
                a *= 0.75;
            }
            if let Some(c) = badge_color {
                let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
                // aro blanco de 1 px alrededor del punto para que se vea sobre el verde
                let dot = (radius - d + 0.5).clamp(0.0, 1.0);
                let ring = (radius + 1.0 - d + 0.5).clamp(0.0, 1.0);
                if ring > 0.0 {
                    let mix = |base: f32, over: f32, t: f32| base * (1.0 - t) + over * t;
                    let na = a.max(ring);
                    r = mix(mix(r, 255.0, ring), c[0], dot);
                    g = mix(mix(g, 255.0, ring), c[1], dot);
                    b = mix(mix(b, 255.0, ring), c[2], dot);
                    a = na;
                }
            }
            let i = (y * size + x) * 4;
            out[i] = r as u8;
            out[i + 1] = g as u8;
            out[i + 2] = b as u8;
            out[i + 3] = (a.clamp(0.0, 1.0) * 255.0) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tamano_esquina_transparente_y_fondo_verde_opaco() {
        let px = icon_rgba(IconState::Active, 32);
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0); // esquina redondeada: transparente
        let borde = (16 * 32 + 2) * 4; // dentro del icono, fuera de la «e»
        assert_eq!(px[borde + 3], 255, "el fondo verde es opaco");
        assert!(px[borde + 1] > px[borde], "el fondo es verde");
    }

    #[test]
    fn hay_blanco_de_la_e() {
        let px = icon_rgba(IconState::Active, 32);
        let blancos = px
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 230 && p[1] > 230 && p[2] > 230 && p[3] == 255)
            .count();
        assert!(blancos > 40, "debe verse la e blanca ({blancos})");
    }

    #[test]
    fn cada_estado_se_distingue() {
        let estados = [
            IconState::Active,
            IconState::Paused,
            IconState::Excluded,
            IconState::Error,
        ];
        let imgs: Vec<Vec<u8>> = estados.iter().map(|s| icon_rgba(*s, 32)).collect();
        for i in 0..imgs.len() {
            for j in i + 1..imgs.len() {
                assert_ne!(imgs[i], imgs[j]);
            }
        }
    }
}
