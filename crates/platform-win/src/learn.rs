//! Aprendizaje (S11): convierte las señales del motor en registros del almacén y las retiene
//! un momento en cuarentena. Así, si el campo resulta ser una contraseña (la detección por UI
//! Automation tarda ~300 ms), lo escrito hasta entonces se descarta sin haber salido de memoria.

use esgram_engine::profile::PersonalProfile;
use esgram_store::{Learned, Thresholds};
use std::time::{Duration, Instant};

use esgram_engine::{FixKind, Signal};
use esgram_store::{Kind, Outcome, Record};

/// Cuánto se retiene una señal antes de poder guardarse.
pub const HOLD: Duration = Duration::from_millis(1500);

fn kind(k: FixKind) -> Kind {
    match k {
        FixKind::Auto => Kind::Auto,
        FixKind::Context => Kind::Context,
        FixKind::Cycle => Kind::Cycle,
        FixKind::Typo => Kind::Typo,
    }
}

pub fn to_record(signal: Signal) -> Record {
    match signal {
        Signal::CorrectionKept {
            typed,
            fixed,
            kind: k,
        } => Record::Correction {
            typed,
            fixed,
            kind: kind(k),
            outcome: Outcome::Accepted,
        },
        Signal::CorrectionUndone {
            typed,
            fixed,
            kind: k,
        } => Record::Correction {
            typed,
            fixed,
            kind: kind(k),
            outcome: Outcome::Undone,
        },
        Signal::UnknownWord { word } => Record::Unknown { word },
        Signal::ContextChoice {
            prev,
            typed,
            form,
            undone,
        } => Record::Context {
            prev,
            typed,
            form,
            outcome: if undone {
                Outcome::Undone
            } else {
                Outcome::Accepted
            },
        },
    }
}

/// Señales a la espera de que pase `HOLD`.
#[derive(Debug, Default)]
pub struct Quarantine {
    held: Vec<(Instant, Signal)>,
}

impl Quarantine {
    pub fn push(&mut self, at: Instant, signal: Signal) {
        self.held.push((at, signal));
    }

    /// Las señales que ya cumplieron el plazo, en orden.
    pub fn release(&mut self, now: Instant) -> Vec<Signal> {
        let split = self
            .held
            .iter()
            .position(|(at, _)| now.duration_since(*at) < HOLD)
            .unwrap_or(self.held.len());
        self.held.drain(..split).map(|(_, s)| s).collect()
    }

    /// Descarta todo lo retenido (campo excluido o contraseña).
    pub fn clear(&mut self) {
        self.held.clear();
    }

    pub fn len(&self) -> usize {
        self.held.len()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

/// Perfil personal del motor a partir de lo aprendido.
pub fn to_profile(l: Learned) -> PersonalProfile {
    PersonalProfile::new(l.exceptions, l.known, l.picks).with_context(l.ctx_order, l.ctx_auto)
}

/// Umbrales del almacén a partir de `[learning]`.
pub fn thresholds(c: &crate::config::LearningCfg) -> Thresholds {
    Thresholds {
        exceptions_after: i64::from(c.exceptions_after),
        known_after: i64::from(c.known_after),
        known_min_days: i64::from(c.known_min_days),
        personal_order: c.personal_order,
        context_order: c.context_order,
        context_auto: c.context_auto,
        context_after: i64::from(c.context_after),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unknown(w: &str) -> Signal {
        Signal::UnknownWord { word: w.into() }
    }

    #[test]
    fn libera_solo_tras_el_plazo() {
        let t0 = Instant::now();
        let mut q = Quarantine::default();
        q.push(t0, unknown("uno"));
        q.push(t0 + Duration::from_secs(1), unknown("dos"));
        assert!(q.release(t0 + Duration::from_millis(1000)).is_empty());
        assert_eq!(
            q.release(t0 + Duration::from_millis(1600)),
            vec![unknown("uno")]
        );
        assert_eq!(q.len(), 1);
        assert_eq!(q.release(t0 + Duration::from_secs(3)), vec![unknown("dos")]);
        assert!(q.is_empty());
    }

    #[test]
    fn clear_descarta_todo() {
        let mut q = Quarantine::default();
        q.push(Instant::now(), unknown("uno"));
        q.clear();
        assert!(
            q.release(Instant::now() + Duration::from_secs(9))
                .is_empty()
        );
    }

    #[test]
    fn to_record_cubre_los_tres_casos() {
        let kept = Signal::CorrectionKept {
            typed: "camion".into(),
            fixed: "camión".into(),
            kind: FixKind::Cycle,
        };
        assert_eq!(
            to_record(kept),
            Record::Correction {
                typed: "camion".into(),
                fixed: "camión".into(),
                kind: Kind::Cycle,
                outcome: Outcome::Accepted
            }
        );
        let undone = Signal::CorrectionUndone {
            typed: "a".into(),
            fixed: "b".into(),
            kind: FixKind::Context,
        };
        assert!(matches!(
            to_record(undone),
            Record::Correction {
                kind: Kind::Context,
                outcome: Outcome::Undone,
                ..
            }
        ));
        assert_eq!(
            to_record(unknown("zz")),
            Record::Unknown { word: "zz".into() }
        );
    }

    #[test]
    fn convierte_lo_aprendido_en_perfil_y_umbrales() {
        let p = to_profile(Learned {
            exceptions: vec![("camion".into(), "camión".into())],
            known: vec!["esgram".into()],
            picks: vec![],
            ctx_order: vec![],
            ctx_auto: vec![("todo".into(), "esta".into(), "está".into())],
        });
        assert_eq!(p.context_fix("todo", "esta"), Some("está"));
        assert!(p.is_exception("camion", "camión") && p.knows("esgram"));
        let t = thresholds(&crate::config::Config::default().learning);
        assert_eq!(t, Thresholds::default());
    }
}
