//! Línea de tiempo del efecto: funciones puras del tiempo (en ms), sin reloj ni ventana.

use esgram_platform_win::config::FxMotion;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// 0 (invisible) a 1.
    pub opacity: f32,
    /// Desplazamiento vertical en px a 96 DPI (positivo = hacia abajo).
    pub dy: f32,
    /// Progreso del subrayado, de 0 a 1.
    pub underline: f32,
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_in_cubic(t: f32) -> f32 {
    t.clamp(0.0, 1.0).powi(3)
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Normaliza `t` dentro de `[from, to]` a 0..1.
fn span(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0.0, 1.0)
}

/// Movimiento efectivo: la configuración, rebajada a «estático» en escritorio remoto o con
/// ahorro de batería (pintar a mano por RDP es caro y en portátil gasta batería).
pub fn effective_motion(cfg: FxMotion, remote: bool, saver: bool) -> FxMotion {
    if remote || saver {
        FxMotion::Static
    } else {
        cfg
    }
}

/// Milisegundos entre fotogramas para un movimiento y unos `fps` configurados.
pub fn frame_ms(motion: FxMotion, fps: u32) -> u32 {
    match motion {
        FxMotion::Full => 16,
        FxMotion::Light => (1000 / fps.clamp(10, 60)).max(1),
        FxMotion::Static => 66,
    }
}

// Tiempos en ms.
// Sin escala (S21b): el zoom obligaba a remuestrear todos los píxeles en cada fotograma; ahora
// solo cambian opacidad (alfa constante), posición (de la ventana) y el subrayado.
const OPACITY_IN: f32 = 100.0;
const SLIDE_IN: f32 = 130.0;
const UNDERLINE: (f32, f32) = (70.0, 260.0);
const EXIT_START: f32 = 640.0;
const EXIT_END: f32 = 780.0;
const SLIDE_PX: f32 = 6.0;
const EXIT_SLIDE_PX: f32 = 4.0;
/// Al seguir escribiendo: la píldora se ve al menos esto y sale en `DISMISS_EXIT` ms.
const DISMISS_MIN_VISIBLE: f32 = 380.0;
const DISMISS_EXIT: f32 = 140.0;

// Movimiento reducido: solo un fundido corto.
const REDUCED_IN: f32 = 80.0;
const REDUCED_EXIT_START: f32 = 760.0;
const REDUCED_EXIT_END: f32 = 870.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timeline {
    /// Instante (ms) en que empezó.
    start: f32,
    undo: bool,
    reduced: bool,
    /// Se salta la entrada (un efecto nuevo encima de otro ya visible).
    skip_entry: bool,
    /// Salida adelantada (inicio, fin) en tiempo local, por `dismiss`.
    exit: Option<(f32, f32)>,
    /// Permanencia extra (ms): una pregunta (`Ask`) espera la respuesta más que un aviso.
    hold: f32,
}

impl Timeline {
    pub fn new(now_ms: f32, undo: bool, reduced: bool) -> Self {
        Self {
            start: now_ms,
            undo,
            reduced,
            skip_entry: false,
            exit: None,
            hold: 0.0,
        }
    }

    /// Alarga la permanencia `ms` milisegundos (la salida adelantada por teclear no cambia).
    pub fn with_hold(mut self, ms: f32) -> Self {
        self.hold = ms.max(0.0);
        self
    }

    /// Un efecto nuevo mientras hay otro: si el actual ya se ve (opacidad > 0,5) y no está
    /// saliendo, se salta la entrada y se reinicia la permanencia; si no, empieza de cero.
    pub fn retarget(&self, now_ms: f32, undo: bool) -> Self {
        let local = self.local(now_ms);
        let visible = self
            .sample(now_ms)
            .is_some_and(|f| f.opacity > 0.5 && local < self.exit_start());
        Self {
            start: now_ms,
            undo,
            reduced: self.reduced,
            skip_entry: visible,
            exit: None,
            hold: 0.0,
        }
    }

    /// La misma línea de tiempo, con el origen en `start` (el reloj de un efecto nuevo).
    pub fn rebased(mut self, start: f32) -> Self {
        self.start = start;
        self
    }

    fn local(&self, now_ms: f32) -> f32 {
        let t = now_ms - self.start;
        if self.skip_entry { t + SLIDE_IN } else { t }
    }

    fn exit_start(&self) -> f32 {
        if let Some((a, _)) = self.exit {
            return a;
        }
        self.hold
            + if self.reduced {
                REDUCED_EXIT_START
            } else {
                EXIT_START
            }
    }

    fn exit_end(&self) -> f32 {
        if let Some((_, b)) = self.exit {
            return b;
        }
        self.hold
            + if self.reduced {
                REDUCED_EXIT_END
            } else {
                EXIT_END
            }
    }

    /// El usuario sigue escribiendo: la píldora sale antes (tras un mínimo visible), con una
    /// salida corta. Si ya está saliendo, no cambia nada.
    pub fn dismiss(&self, now_ms: f32) -> Self {
        let t = self.local(now_ms);
        if t >= self.exit_start() {
            return *self;
        }
        let a = t.max(DISMISS_MIN_VISIBLE);
        if a + DISMISS_EXIT >= self.exit_end() {
            return *self; // ya iba a salir antes que eso
        }
        Self {
            exit: Some((a, a + DISMISS_EXIT)),
            ..*self
        }
    }

    /// Milisegundos que faltan para que el fotograma vuelva a cambiar, si ahora está en la
    /// permanencia (todo quieto: no hace falta repintar); `None` mientras entra o sale.
    pub fn hold_remaining(&self, now_ms: f32) -> Option<f32> {
        let t = self.local(now_ms);
        let hold_from = if self.reduced {
            REDUCED_IN
        } else {
            UNDERLINE.1
        };
        (t >= hold_from && t < self.exit_start()).then(|| self.exit_start() - t)
    }

    /// Duración total (ms) desde `start`.
    pub fn duration(&self) -> f32 {
        let end = self.exit_end();
        if self.skip_entry { end - SLIDE_IN } else { end }
    }

    /// ¿Se saltó la entrada? (hay otra píldora ya visible).
    pub fn skips_entry(&self) -> bool {
        self.skip_entry
    }

    /// Fotograma en `now_ms`, o `None` cuando terminó.
    pub fn sample(&self, now_ms: f32) -> Option<Frame> {
        let t = self.local(now_ms);
        let (ex0, end) = (self.exit_start(), self.exit_end());
        if t >= end {
            return None;
        }
        let dir = if self.undo { -1.0 } else { 1.0 };
        let t = t.max(0.0);
        if self.reduced {
            let fade_in = span(t, 0.0, REDUCED_IN);
            let fade_out = 1.0 - span(t, ex0, end);
            return Some(Frame {
                opacity: fade_in.min(fade_out),
                dy: 0.0,
                underline: if self.undo { 0.0 } else { 1.0 },
            });
        }
        let opacity_in = ease_out_cubic(span(t, 0.0, OPACITY_IN));
        let opacity_out = 1.0 - ease_in_cubic(span(t, ex0, end));
        let enter_dy = (1.0 - ease_out_cubic(span(t, 0.0, SLIDE_IN))) * SLIDE_PX * dir;
        let exit_dy = -ease_in_cubic(span(t, ex0, end)) * EXIT_SLIDE_PX * dir;
        let u = ease_in_out_cubic(span(t, UNDERLINE.0, UNDERLINE.1));
        Some(Frame {
            opacity: opacity_in.min(opacity_out),
            dy: enter_dy + exit_dy,
            underline: if self.undo { 1.0 - u } else { u },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_pregunta_espera_mas_y_se_va_al_seguir_escribiendo() {
        let t = Timeline::new(0.0, false, false).with_hold(3500.0);
        assert!(t.sample(2000.0).unwrap().opacity > 0.99);
        assert!(t.sample(4100.0).unwrap().opacity > 0.0);
        assert!(t.sample(4400.0).is_none());
        assert!(t.duration() > 4000.0);
        // Teclear la despide igual de rápido que a un aviso.
        let d = t.dismiss(500.0);
        assert!(d.sample(500.0 + 380.0 + 150.0).is_none());
    }

    #[test]
    fn easings_van_de_0_a_1() {
        for f in [ease_out_cubic, ease_in_cubic, ease_in_out_cubic] {
            assert_eq!(f(0.0), 0.0);
            assert!((f(1.0) - 1.0).abs() < 1e-6);
            let mut prev = 0.0;
            for i in 0..=100 {
                let v = f(i as f32 / 100.0);
                assert!(v + 1e-6 >= prev, "monótona");
                prev = v;
            }
        }
    }

    #[test]
    fn reemplazo_entra_permanece_y_sale() {
        let tl = Timeline::new(0.0, false, false);
        let f0 = tl.sample(0.0).unwrap();
        assert_eq!(f0.opacity, 0.0);
        assert!((f0.dy - SLIDE_PX).abs() < 1e-4);
        assert_eq!(f0.underline, 0.0);
        let f130 = tl.sample(130.0).unwrap();
        assert!((f130.opacity - 1.0).abs() < 1e-4 && f130.dy.abs() < 1e-4);
        let hold = tl.sample(500.0).unwrap();
        assert!((hold.opacity - 1.0).abs() < 1e-4);
        assert!((hold.underline - 1.0).abs() < 1e-4);
        let out = tl.sample(770.0).unwrap();
        assert!(out.opacity < 0.5 && out.dy < 0.0);
        assert!(tl.sample(780.0).is_none() && tl.sample(900.0).is_none());
    }

    #[test]
    fn deshacer_es_el_inverso() {
        let tl = Timeline::new(0.0, true, false);
        assert!((tl.sample(0.0).unwrap().dy + SLIDE_PX).abs() < 1e-4);
        assert!((tl.sample(500.0).unwrap().underline).abs() < 1e-4);
        assert!((tl.sample(100.0).unwrap().underline - 1.0) < 0.05);
    }

    #[test]
    fn movimiento_reducido_solo_funde() {
        let tl = Timeline::new(0.0, false, true);
        for t in [0.0, 40.0, 80.0, 500.0, 850.0] {
            let f = tl.sample(t).unwrap();
            assert_eq!(f.dy, 0.0, "t={t}");
        }
        assert_eq!(tl.sample(0.0).unwrap().opacity, 0.0);
        assert!((tl.sample(500.0).unwrap().opacity - 1.0).abs() < 1e-6);
        assert!(tl.sample(900.0).is_none());
    }

    #[test]
    fn el_movimiento_se_rebaja_en_remoto_o_con_ahorro() {
        use FxMotion::*;
        assert_eq!(effective_motion(Full, false, false), Full);
        assert_eq!(effective_motion(Light, true, false), Static);
        assert_eq!(effective_motion(Full, false, true), Static);
        assert_eq!(
            (frame_ms(Full, 30), frame_ms(Light, 30), frame_ms(Light, 60)),
            (16, 33, 16)
        );
        assert!(frame_ms(Static, 30) > frame_ms(Light, 30));
    }

    #[test]
    fn en_la_permanencia_no_hay_nada_que_repintar() {
        let tl = Timeline::new(0.0, false, false);
        assert_eq!(tl.hold_remaining(100.0), None, "entrando");
        assert_eq!(tl.hold_remaining(250.0), None, "subrayando");
        let left = tl.hold_remaining(300.0).unwrap();
        assert!((left - 340.0).abs() < 1e-3);
        assert_eq!(tl.hold_remaining(700.0), None, "saliendo");
        // En la permanencia todos los fotogramas son iguales.
        let (a, b) = (tl.sample(300.0).unwrap(), tl.sample(600.0).unwrap());
        assert_eq!(a, b);
        let reduced = Timeline::new(0.0, false, true);
        assert!(reduced.hold_remaining(200.0).is_some());
    }

    #[test]
    fn retarget_en_permanencia_no_repite_la_entrada() {
        let tl = Timeline::new(0.0, false, false);
        let next = tl.retarget(500.0, false);
        let f = next.sample(500.0).unwrap();
        assert!((f.opacity - 1.0).abs() < 1e-4 && f.dy.abs() < 1e-4);
        assert!(next.sample(500.0 + next.duration()).is_none());
    }

    #[test]
    fn retarget_durante_la_salida_empieza_de_cero() {
        let tl = Timeline::new(0.0, false, false);
        let next = tl.retarget(700.0, true);
        assert_eq!(next.sample(700.0).unwrap().opacity, 0.0);
    }

    #[test]
    fn dismiss_adelanta_la_salida_con_minimo_visible() {
        let tl = Timeline::new(0.0, false, false);
        let d = tl.dismiss(100.0);
        assert!(
            (d.sample(300.0).unwrap().opacity - 1.0).abs() < 1e-4,
            "mínimo visible"
        );
        assert!(d.sample(510.0).unwrap().opacity < 0.5);
        assert!(d.sample(525.0).is_none());
        assert!(d.duration() < tl.duration());
    }

    #[test]
    fn dismiss_tardio_o_repetido_no_cambia_nada() {
        let tl = Timeline::new(0.0, false, false);
        assert_eq!(tl.dismiss(700.0), tl); // ya está saliendo
        let d = tl.dismiss(100.0);
        assert_eq!(d.dismiss(200.0), d);
        let late = tl.dismiss(400.0); // saldría a los 400+140 < 640: sí adelanta
        assert!(late.duration() < tl.duration());
    }

    #[test]
    fn dismiss_con_movimiento_reducido_sigue_siendo_fundido() {
        let tl = Timeline::new(0.0, false, true).dismiss(50.0);
        let f = tl.sample(450.0).unwrap();
        assert_eq!(f.dy, 0.0);
        assert!(tl.sample(540.0).is_none());
    }

    #[test]
    fn retarget_tras_dismiss_empieza_de_cero() {
        let d = Timeline::new(0.0, false, false).dismiss(100.0);
        let next = d.retarget(480.0, false);
        assert!(!next.skips_entry());
        assert_eq!(next.sample(480.0).unwrap().opacity, 0.0);
    }
}
