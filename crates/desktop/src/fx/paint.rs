//! Pintura por software con alfa premultiplicado: píldora redondeada, sombras suaves y trazos,
//! todo con distancias con signo (SDF) para bordes limpios sin supersampling.

/// Píxel premultiplicado (r, g, b, a) en 0..1.
pub type Px = [f32; 4];

#[derive(Debug, Clone)]
pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
}

/// Color sin premultiplicar (r, g, b, a) en 0..1.
pub type Color = [f32; 4];

#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            px: vec![[0.0; 4]; w * h],
        }
    }

    /// Compone `src` (premultiplicado) sobre el píxel con «over».
    fn over(&mut self, x: usize, y: usize, src: Px) {
        let d = &mut self.px[y * self.w + x];
        let k = 1.0 - src[3];
        for i in 0..4 {
            d[i] = src[i] + d[i] * k;
        }
    }

    /// Rellena el campo `f(x, y) -> cobertura` con un color, sobre el rectángulo `bounds`.
    fn fill(&mut self, bounds: Rect, color: Color, f: impl Fn(f32, f32) -> f32) {
        let x0 = (bounds.x.floor().max(0.0)) as usize;
        let y0 = (bounds.y.floor().max(0.0)) as usize;
        let x1 = ((bounds.x + bounds.w).ceil().max(0.0) as usize).min(self.w);
        let y1 = ((bounds.y + bounds.h).ceil().max(0.0) as usize).min(self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let cov = f(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0) * color[3];
                if cov > 0.0 {
                    self.over(x, y, [color[0] * cov, color[1] * cov, color[2] * cov, cov]);
                }
            }
        }
    }

    /// Sombra suave de un rectángulo redondeado (gaussiana de la distancia con signo).
    pub fn shadow(&mut self, r: Rect, radius: f32, sigma: f32, dy: f32, alpha: f32) {
        let pad = sigma * 3.2;
        let bounds = Rect {
            x: r.x - pad,
            y: r.y + dy - pad,
            w: r.w + 2.0 * pad,
            h: r.h + 2.0 * pad,
        };
        let shifted = Rect { y: r.y + dy, ..r };
        self.fill(bounds, [0.0, 0.0, 0.0, alpha], |x, y| {
            let d = sdf_round_rect(x, y, shifted, radius);
            0.5 * erfc(d / (sigma * std::f32::consts::SQRT_2))
        });
    }

    /// Píldora con degradado vertical, borde de 1 px y brillo interior superior.
    #[allow(clippy::too_many_arguments)] // geometría + colores del estilo
    pub fn pill(
        &mut self,
        r: Rect,
        radius: f32,
        top: Color,
        bottom: Color,
        border: Color,
        gloss: f32,
        scale: f32,
    ) {
        let bounds = Rect {
            x: r.x - 1.0,
            y: r.y - 1.0,
            w: r.w + 2.0,
            h: r.h + 2.0,
        };
        let line = scale.max(1.0);
        for y in bounds.y as usize..((bounds.y + bounds.h) as usize).min(self.h) {
            for x in bounds.x as usize..((bounds.x + bounds.w) as usize).min(self.w) {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let d = sdf_round_rect(fx, fy, r, radius);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let t = ((fy - r.y) / r.h).clamp(0.0, 1.0);
                let mut c = [0.0f32; 4];
                for i in 0..4 {
                    c[i] = top[i] + (bottom[i] - top[i]) * t;
                }
                let mut p = premul(c, cov);
                // Brillo interior: una línea clara pegada al borde superior.
                let rim = (1.0 - ((fy - r.y) / (line * 2.5)).clamp(0.0, 1.0)) * gloss * cov;
                if rim > 0.0 {
                    p = over_px(p, [rim, rim, rim, rim]);
                }
                // Borde de 1 px (anillo entre d = -line y d = 0).
                let ring = (1.0 - ((-d) / line).clamp(0.0, 1.0)) * cov;
                if ring > 0.0 {
                    p = over_px(p, premul(border, ring));
                }
                self.over(x, y, p);
            }
        }
    }

    /// Segmento con extremos redondos.
    pub fn stroke(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: Color) {
        let pad = width + 1.0;
        let bounds = Rect {
            x: a.0.min(b.0) - pad,
            y: a.1.min(b.1) - pad,
            w: (a.0 - b.0).abs() + 2.0 * pad,
            h: (a.1 - b.1).abs() + 2.0 * pad,
        };
        self.fill(bounds, color, |x, y| {
            0.5 - (sdf_segment(x, y, a, b) - width / 2.0)
        });
    }

    /// Compone una máscara de cobertura (0..255) con un color.
    pub fn mask(&mut self, mask: &[u8], mw: usize, mh: usize, at: (i32, i32), color: Color) {
        for my in 0..mh {
            for mx in 0..mw {
                let cov = f32::from(mask[my * mw + mx]) / 255.0 * color[3];
                let (x, y) = (at.0 + mx as i32, at.1 + my as i32);
                if cov > 0.0 && x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
                    self.over(
                        x as usize,
                        y as usize,
                        [color[0] * cov, color[1] * cov, color[2] * cov, cov],
                    );
                }
            }
        }
    }

    /// Remuestrea con escala `scale` alrededor de `anchor` y desplazamiento `dy`, aplica
    /// `opacity` y devuelve BGRA premultiplicado de 8 bits (de arriba abajo).
    pub fn to_bgra(&self, anchor: (f32, f32), scale: f32, dy: f32, opacity: f32) -> Vec<u8> {
        let mut out = vec![0u8; self.w * self.h * 4];
        let inv = 1.0 / scale.max(0.01);
        let identity = (scale - 1.0).abs() < 1e-6 && dy.abs() < 1e-6;
        for y in 0..self.h {
            for x in 0..self.w {
                let p = if identity {
                    self.px[y * self.w + x]
                } else {
                    let sx = anchor.0 + (x as f32 + 0.5 - anchor.0) * inv - 0.5;
                    let sy = anchor.1 + (y as f32 + 0.5 - anchor.1 - dy) * inv - 0.5;
                    self.sample(sx, sy)
                };
                let i = (y * self.w + x) * 4;
                let a = (p[3] * opacity).clamp(0.0, 1.0);
                // premultiplicado válido: r, g, b ≤ a
                out[i] = ((p[2] * opacity).clamp(0.0, a) * 255.0 + 0.5) as u8;
                out[i + 1] = ((p[1] * opacity).clamp(0.0, a) * 255.0 + 0.5) as u8;
                out[i + 2] = ((p[0] * opacity).clamp(0.0, a) * 255.0 + 0.5) as u8;
                out[i + 3] = (a * 255.0 + 0.5) as u8;
            }
        }
        out
    }

    /// Muestreo bilineal (fuera del lienzo es transparente).
    fn sample(&self, x: f32, y: f32) -> Px {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |ix: f32, iy: f32| -> Px {
            if ix < 0.0 || iy < 0.0 || ix >= self.w as f32 || iy >= self.h as f32 {
                [0.0; 4]
            } else {
                self.px[iy as usize * self.w + ix as usize]
            }
        };
        let (a, b, c, d) = (
            at(x0, y0),
            at(x0 + 1.0, y0),
            at(x0, y0 + 1.0),
            at(x0 + 1.0, y0 + 1.0),
        );
        let mut o = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bot = c[i] + (d[i] - c[i]) * fx;
            o[i] = top + (bot - top) * fy;
        }
        o
    }
}

fn premul(c: Color, k: f32) -> Px {
    let a = c[3] * k;
    [c[0] * a, c[1] * a, c[2] * a, a]
}

fn over_px(dst: Px, src: Px) -> Px {
    let k = 1.0 - src[3];
    [
        src[0] + dst[0] * k,
        src[1] + dst[1] * k,
        src[2] + dst[2] * k,
        src[3] + dst[3] * k,
    ]
}

/// Distancia con signo (negativa dentro) a un rectángulo redondeado.
pub fn sdf_round_rect(x: f32, y: f32, r: Rect, radius: f32) -> f32 {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (hw, hh) = (r.w / 2.0 - radius, r.h / 2.0 - radius);
    let (qx, qy) = ((x - cx).abs() - hw, (y - cy).abs() - hh);
    let outside = (qx.max(0.0)).hypot(qy.max(0.0));
    outside + qx.max(qy).min(0.0) - radius
}

fn sdf_segment(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (px, py) = (x - a.0, y - a.1);
    let (bx, by) = (b.0 - a.0, b.1 - a.1);
    let len2 = bx * bx + by * by;
    let t = if len2 == 0.0 {
        0.0
    } else {
        ((px * bx + py * by) / len2).clamp(0.0, 1.0)
    };
    (px - bx * t).hypot(py - by * t)
}

/// erfc con la aproximación de Abramowitz-Stegun 7.1.26 (error < 1,5e-7).
pub fn erfc(x: f32) -> f32 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let poly = t
        * (0.254_829_6
            + t * (-0.284_496_74 + t * (1.421_413_8 + t * (-1.453_152_1 + t * 1.061_405_4))));
    let erf = 1.0 - poly * (-z * z).exp();
    if x >= 0.0 { 1.0 - erf } else { 1.0 + erf }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rect = Rect {
        x: 20.0,
        y: 20.0,
        w: 60.0,
        h: 30.0,
    };

    fn pill_canvas() -> Canvas {
        let mut c = Canvas::new(100, 70);
        c.shadow(R, 15.0, 6.0, 3.0, 0.3);
        c.pill(
            R,
            15.0,
            [0.1, 0.1, 0.12, 0.9],
            [0.08, 0.08, 0.1, 0.9],
            [1.0, 1.0, 1.0, 0.1],
            0.06,
            1.0,
        );
        c
    }

    #[test]
    fn erfc_es_correcta() {
        assert!((erfc(0.0) - 1.0).abs() < 1e-6);
        assert!(erfc(3.0) < 3e-5);
        assert!((erfc(-3.0) - 2.0).abs() < 3e-5);
        assert!((erfc(1.0) - 0.157_299).abs() < 1e-4);
    }

    #[test]
    fn sdf_de_la_pildora() {
        assert!(sdf_round_rect(50.0, 35.0, R, 15.0) < -14.0);
        assert!(
            sdf_round_rect(20.0, 20.0, R, 15.0) > 0.0,
            "la esquina queda fuera del radio"
        );
        assert!(
            sdf_round_rect(50.0, 20.0, R, 15.0).abs() < 1e-4,
            "el borde superior vale 0"
        );
    }

    #[test]
    fn la_pildora_pinta_y_es_premultiplicada() {
        let c = pill_canvas();
        assert!(c.px.iter().any(|p| p[3] > 0.5));
        for p in &c.px {
            assert!(p[0] <= p[3] + 1e-4 && p[1] <= p[3] + 1e-4 && p[2] <= p[3] + 1e-4);
        }
        // el centro es opaco ~90 %
        let mid = c.px[35 * c.w + 50];
        assert!((mid[3] - 0.9).abs() < 0.08, "alfa central {}", mid[3]);
        // una esquina lejana no tiene nada (sombra caída a ~3σ)
        assert_eq!(c.px[0][3], 0.0);
        // fuera del borde solo hay sombra; dentro, la píldora
        let (out, inside) = (c.px[18 * c.w + 50][3], c.px[21 * c.w + 50][3]);
        assert!(out < 0.4 && inside > 0.8, "borde {out} / {inside}");
    }

    #[test]
    fn bgra_valido_y_la_identidad_no_cambia_nada() {
        let c = pill_canvas();
        let id = c.to_bgra((50.0, 35.0), 1.0, 0.0, 1.0);
        for px in id.as_chunks::<4>().0 {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        }
        let mid = (35 * c.w + 50) * 4;
        assert_eq!(id[mid + 3], (c.px[35 * c.w + 50][3] * 255.0 + 0.5) as u8);
        let faded = c.to_bgra((50.0, 35.0), 1.0, 0.0, 0.0);
        assert!(faded.iter().all(|b| *b == 0));
        let moved = c.to_bgra((50.0, 35.0), 0.9, 4.0, 1.0);
        assert!(moved.iter().any(|b| *b > 0));
    }

    #[test]
    fn trazo_y_mascara() {
        let mut c = Canvas::new(20, 10);
        c.stroke((3.0, 5.0), (16.0, 5.0), 2.0, [1.0, 0.0, 0.0, 1.0]);
        assert!(c.px[5 * 20 + 10][3] > 0.9);
        assert_eq!(c.px[0][3], 0.0);
        let mut m = Canvas::new(4, 4);
        m.mask(&[255; 4], 2, 2, (1, 1), [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(m.px[4 + 1][3], 1.0);
        assert_eq!(m.px[0][3], 0.0);
    }
}
