//! Construye el «sprite» del efecto: sombra + píldora + texto, a la escala de DPI dada. Se pinta
//! una vez por efecto; cada fotograma solo añade el subrayado y remuestrea.

use esgram_platform_win::effect::{Effect, FxKind, diff_span};

use super::paint::{Canvas, Color, Rect};
use super::text;
use super::theme::Palette;

/// Alto de la píldora a 96 DPI.
const PILL_H: f32 = 32.0;
const PAD: f32 = 12.0;
const TEXT_PX: f32 = 17.3; // 13 pt
const ICON_W: f32 = 14.0;
const ICON_GAP: f32 = 6.0;
const MARGIN: f32 = 28.0;
const WEIGHT: i32 = 600;

#[derive(Debug, Clone)]
pub struct Sprite {
    pub canvas: Canvas,
    /// Centro de la píldora dentro del lienzo (ancla de la escala).
    pub anchor: (f32, f32),
    /// Tamaño (ancho, alto) de la píldora en px.
    pub pill: (i32, i32),
    pub margin: i32,
    /// Subrayado: (x0, x1, y, grosor).
    pub underline: Option<(f32, f32, f32, f32)>,
    pub accent: Color,
}

fn undo_arrow(c: &mut Canvas, x0: f32, cy: f32, s: f32, color: Color) {
    let w = 1.7 * s;
    let p = |dx: f32, dy: f32| (x0 + dx * s, cy + dy * s);
    c.stroke(p(1.0, -1.0), p(4.2, -4.2), w, color);
    c.stroke(p(1.0, -1.0), p(4.2, 2.2), w, color);
    c.stroke(p(1.0, -1.0), p(7.0, -1.0), w, color);
    c.stroke(p(7.0, -1.0), p(10.2, 1.0), w, color);
    c.stroke(p(10.2, 1.0), p(8.6, 4.4), w, color);
    c.stroke(p(8.6, 4.4), p(4.0, 5.0), w, color);
}

/// Texto del contador de correcciones seguidas (`×2`… `×9+`), si hay más de una.
pub fn badge_text(count: u32) -> Option<String> {
    match count {
        0 | 1 => None,
        2..=9 => Some(format!("×{count}")),
        _ => Some("×9+".to_string()),
    }
}

/// Construye el sprite de `effect` con la paleta `pal` a la escala `s` (DPI / 96). `count`: nº
/// de correcciones seguidas que esta píldora resume (≥ 2 añade un distintivo «×N»).
pub fn build(effect: &Effect, pal: &Palette, s: f32, count: u32) -> Sprite {
    let m = (MARGIN * s).round();
    let asking = effect.kind == FxKind::Ask;
    let text = effect.to.as_deref().filter(|_| !pal.minimal || asking);

    // Estilo mínimo (o sin texto): una cápsula de color.
    let Some(text) = text else {
        let (cw, ch) = ((18.0 * s).round(), (4.0 * s).round().max(3.0));
        let (w, h) = ((cw + 2.0 * m) as usize, (ch + 2.0 * m) as usize);
        let mut c = Canvas::new(w, h);
        let r = Rect {
            x: m,
            y: m,
            w: cw,
            h: ch,
        };
        c.shadow(r, ch / 2.0, 4.0 * s, 1.5 * s, pal.shadow_ambient * 0.6);
        c.stroke(
            (m + ch / 2.0, m + ch / 2.0),
            (m + cw - ch / 2.0, m + ch / 2.0),
            ch,
            pal.accent,
        );
        return Sprite {
            anchor: (w as f32 / 2.0, h as f32 / 2.0),
            pill: (cw as i32, ch as i32),
            margin: m as i32,
            underline: None,
            accent: pal.accent,
            canvas: c,
        };
    };

    let h_pill = (PILL_H * s).round();
    let pad = (PAD * s).round();
    let px = (TEXT_PX * s).round() as i32;
    let (tw, th) = text::measure(text, px, WEIGHT);
    let icon = if effect.kind == FxKind::Undo {
        ((ICON_W + ICON_GAP) * s).round()
    } else {
        0.0
    };
    let badge = badge_text(count).filter(|_| !asking);
    let hint = effect.hint.as_deref().filter(|_| asking);
    let hpx = (px as f32 * 0.78).round() as i32;
    let hgap = (10.0 * s).round();
    let (hw, hh) = hint.map_or((0, 0), |h| text::measure(h, hpx, 400));
    let bgap = (8.0 * s).round();
    let (bw, bh) = badge.as_deref().map_or((0, 0), |b| {
        text::measure(b, (px as f32 * 0.82).round() as i32, WEIGHT)
    });
    let extra = if badge.is_some() {
        bgap + bw as f32
    } else if hint.is_some() {
        hgap + hw as f32
    } else {
        0.0
    };
    let w_pill = 2.0 * pad + icon + tw as f32 + extra;
    let (w, h) = ((w_pill + 2.0 * m) as usize, (h_pill + 2.0 * m) as usize);
    let mut c = Canvas::new(w, h);
    let r = Rect {
        x: m,
        y: m,
        w: w_pill,
        h: h_pill,
    };
    c.shadow(r, h_pill / 2.0, 10.0 * s, 4.0 * s, pal.shadow_ambient);
    c.shadow(r, h_pill / 2.0, 3.0 * s, 1.0 * s, pal.shadow_contact);
    c.pill(
        r,
        h_pill / 2.0,
        pal.bg_top,
        pal.bg_bottom,
        pal.border,
        pal.gloss,
        s,
    );

    let cy = m + h_pill / 2.0;
    if effect.kind == FxKind::Undo {
        undo_arrow(&mut c, m + pad, cy, s, pal.accent);
    }

    let tx = m + pad + icon;
    let ty = (cy - th as f32 / 2.0 - 1.5 * s).round();
    let range = effect
        .from
        .as_deref()
        .map(|f| diff_span(f, text))
        .filter(|r| r.start < r.end);
    if let Some(masks) = text::render(text, range, px, WEIGHT, tw as usize + 4, th as usize + 2) {
        let mut main = masks.main.clone();
        if let Some(acc) = &masks.accent {
            for (m, a) in main.iter_mut().zip(acc) {
                *m = (u32::from(*m) * (255 - u32::from(*a)) / 255) as u8;
            }
        }
        let at = (tx.round() as i32, ty as i32);
        c.mask(&main, masks.w, masks.h, at, pal.text);
        if let Some(acc) = &masks.accent {
            c.mask(acc, masks.w, masks.h, at, pal.accent);
        }
    }

    if let Some(b) = badge.as_deref() {
        let bpx = (px as f32 * 0.82).round() as i32;
        if let Some(masks) = text::render(b, None, bpx, WEIGHT, bw as usize + 4, bh as usize + 2) {
            let bx = (tx + tw as f32 + bgap).round() as i32;
            let by = (cy - bh as f32 / 2.0 - 1.0 * s).round() as i32;
            let mut dim = pal.text;
            dim[3] *= 0.55;
            c.mask(&masks.main, masks.w, masks.h, (bx, by), dim);
        }
    }

    if let Some(h) = hint
        && let Some(masks) = text::render(h, None, hpx, 400, hw as usize + 4, hh as usize + 2)
    {
        let hx = (tx + tw as f32 + hgap).round() as i32;
        let hy = (cy - hh as f32 / 2.0 - 1.0 * s).round() as i32;
        let mut dim = pal.text;
        dim[3] *= 0.6;
        c.mask(&masks.main, masks.w, masks.h, (hx, hy), dim);
    }

    let th_line = (2.0 * s).max(2.0);
    Sprite {
        anchor: (w as f32 / 2.0, h as f32 / 2.0),
        pill: (w_pill as i32, h_pill as i32),
        margin: m as i32,
        underline: Some((tx, tx + tw as f32, m + h_pill - 4.0 * s, th_line)),
        accent: pal.accent,
        canvas: c,
    }
}

impl Sprite {
    /// Lienzo de un fotograma: el sprite con el subrayado a `progress` (0..1).
    pub fn frame_canvas(&self, progress: f32) -> Canvas {
        let mut c = self.canvas.clone();
        if let Some((x0, x1, y, th)) = self.underline
            && progress > 0.01
        {
            c.stroke((x0, y), (x0 + (x1 - x0) * progress, y), th, self.accent);
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::theme::pick;
    use esgram_platform_win::config::FxStyle;

    #[test]
    fn la_pregunta_lleva_los_atajos_y_ensancha_la_pildora() {
        let pal = pick(false, false, FxStyle::Glass, FxKind::Ask);
        let plain = build(&effect(FxKind::Ask, "hoal", "hola"), &pal, 1.0, 1);
        let mut ask = effect(FxKind::Ask, "hoal", "hola");
        ask.hint = Some("¿corregir? Ctrl+Shift+Space sí · Ctrl+Shift+Backspace no".into());
        let with_hint = build(&ask, &pal, 1.0, 1);
        assert!(with_hint.pill.0 > plain.pill.0 + 100);
        // Con el estilo mínimo la pregunta conserva su texto (si no, no se podría leer).
        let min = pick(false, false, FxStyle::Minimal, FxKind::Ask);
        assert!(build(&ask, &min, 1.0, 1).pill.1 > 10);
    }

    fn effect(kind: FxKind, from: &str, to: &str) -> Effect {
        Effect {
            kind,
            from: Some(from.into()),
            to: Some(to.into()),
            hint: None,
        }
    }

    #[test]
    fn sprite_de_reemplazo() {
        let pal = pick(false, false, FxStyle::Glass, FxKind::Replace);
        let s = build(&effect(FxKind::Replace, "camion", "camión"), &pal, 1.0, 1);
        assert!(s.pill.0 > 60 && s.pill.1 == 32);
        assert_eq!(s.canvas.w as i32, s.pill.0 + 2 * s.margin);
        assert!(s.underline.is_some());
        // hay píxeles del color de acento (la ó) y premultiplicado válido
        let teal = s
            .canvas
            .px
            .iter()
            .filter(|p| p[1] > p[0] * 2.0 && p[3] > 0.5)
            .count();
        assert!(teal > 5, "acento visible ({teal})");
        assert!(s.canvas.px.iter().all(|p| p[0] <= p[3] + 1e-3));
    }

    #[test]
    fn deshacer_lleva_flecha_y_es_mas_ancho() {
        let pal_r = pick(false, false, FxStyle::Glass, FxKind::Replace);
        let pal_u = pick(false, false, FxStyle::Glass, FxKind::Undo);
        let r = build(&effect(FxKind::Replace, "camion", "camión"), &pal_r, 1.0, 1);
        let u = build(&effect(FxKind::Undo, "camión", "camion"), &pal_u, 1.0, 1);
        assert!(u.pill.0 > r.pill.0 - 4);
        let amber = u
            .canvas
            .px
            .iter()
            .filter(|p| p[0] > p[2] * 2.0 && p[3] > 0.4)
            .count();
        assert!(amber > 5, "flecha ámbar ({amber})");
    }

    #[test]
    fn sin_texto_o_minimal_es_una_capsula() {
        let pal = pick(false, false, FxStyle::Glass, FxKind::Replace);
        let e = Effect {
            kind: FxKind::Replace,
            from: None,
            to: None,
            hint: None,
        };
        let s = build(&e, &pal, 1.0, 1);
        assert_eq!(s.pill.0, 18);
        assert!(s.underline.is_none());
        let min = pick(false, false, FxStyle::Minimal, FxKind::Replace);
        let s = build(&effect(FxKind::Replace, "a", "b"), &min, 1.5, 1);
        assert_eq!(s.pill.0, 27);
    }

    #[test]
    fn el_subrayado_crece() {
        let pal = pick(false, false, FxStyle::Glass, FxKind::Replace);
        let s = build(&effect(FxKind::Replace, "camion", "camión"), &pal, 1.0, 1);
        let count = |p: f32| {
            s.frame_canvas(p)
                .px
                .iter()
                .filter(|q| q[1] > q[0] * 2.0 && q[3] > 0.5)
                .count()
        };
        assert!(count(1.0) > count(0.3));
    }

    #[test]
    fn el_contador_ensancha_y_se_limita() {
        assert_eq!(badge_text(1), None);
        assert_eq!(badge_text(2).as_deref(), Some("×2"));
        assert_eq!(badge_text(12).as_deref(), Some("×9+"));
        let pal = pick(false, false, FxStyle::Glass, FxKind::Replace);
        let e = effect(FxKind::Replace, "camion", "camión");
        let one = build(&e, &pal, 1.0, 1);
        let three = build(&e, &pal, 1.0, 3);
        assert!(three.pill.0 > one.pill.0 + 10);
        assert_eq!(one.pill.1, three.pill.1);
    }
}
