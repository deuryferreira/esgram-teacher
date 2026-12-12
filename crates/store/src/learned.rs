//! Lo aprendido (puro): decide, a partir de los contadores guardados, qué correcciones pasan a
//! ser excepciones, qué palabras desconocidas se dan por válidas y qué formas prefiere el
//! usuario al ciclar. No toca SQLite: el almacén solo le pasa filas.

use std::collections::BTreeMap;

/// Umbrales de decisión (configurables en `[learning]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    /// Deshacer una corrección automática esta cantidad de veces la convierte en excepción.
    pub exceptions_after: i64,
    /// Una palabra desconocida vista esta cantidad de veces pasa al diccionario personal…
    pub known_after: i64,
    /// …si además se vio en al menos estos días distintos.
    pub known_min_days: i64,
    /// Orden personal al ciclar.
    pub personal_order: bool,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            exceptions_after: 2,
            known_after: 3,
            known_min_days: 2,
            personal_order: true,
        }
    }
}

/// Fila de `corrections` (`kind`: 1 auto, 2 contexto, 3 ciclo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrRow {
    pub typed: String,
    pub fixed: String,
    pub kind: i64,
    pub accepted: i64,
    pub undone: i64,
}

/// Fila de `unknown_words`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnkRow {
    pub word: String,
    pub count: i64,
    pub first_ts: i64,
    pub last_ts: i64,
}

/// El perfil personal resultante, en forma de datos simples.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Learned {
    /// (escrita, corregida) que ya no se autocorrigen.
    pub exceptions: Vec<(String, String)>,
    /// Palabras que el usuario escribe y deben respetarse.
    pub known: Vec<String>,
    /// (escrita, forma, saldo): formas que el usuario elige al ciclar, de más a menos.
    pub picks: Vec<(String, String, i64)>,
}

pub fn derive(corr: &[CorrRow], unk: &[UnkRow], t: &Thresholds) -> Learned {
    // (escrita, corregida) → (deshechas auto, aceptadas auto, aceptadas ciclo, deshechas ciclo)
    let mut by_pair: BTreeMap<(&str, &str), [i64; 4]> = BTreeMap::new();
    for r in corr {
        let e = by_pair.entry((&r.typed, &r.fixed)).or_default();
        if r.kind == 3 {
            e[2] += r.accepted;
            e[3] += r.undone;
        } else {
            e[0] += r.undone;
            e[1] += r.accepted;
        }
    }
    let mut out = Learned::default();
    for (&(typed, fixed), &[undone, accepted, back, cycle_undone]) in &by_pair {
        // Un deshacer suelto no basta; si la corrección se aceptó mucho, tampoco; y si el
        // usuario vuelve a pedir esa forma con el atajo, la excepción se apaga sola.
        if undone >= t.exceptions_after && undone > back + accepted / 4 {
            out.exceptions.push((typed.to_string(), fixed.to_string()));
        }
        let balance = back - cycle_undone;
        if t.personal_order && balance >= 2 {
            out.picks
                .push((typed.to_string(), fixed.to_string(), balance));
        }
    }
    out.picks.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.0.cmp(&b.0))
            .then_with(|| a.1.cmp(&b.1))
    });
    for u in unk {
        if u.count >= t.known_after && u.last_ts - u.first_ts >= t.known_min_days - 1 {
            out.known.push(u.word.clone());
        }
    }
    out.known.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(typed: &str, fixed: &str, kind: i64, accepted: i64, undone: i64) -> CorrRow {
        CorrRow {
            typed: typed.into(),
            fixed: fixed.into(),
            kind,
            accepted,
            undone,
        }
    }

    fn d(corr: &[CorrRow], unk: &[UnkRow]) -> Learned {
        derive(corr, unk, &Thresholds::default())
    }

    #[test]
    fn un_deshacer_no_basta_dos_si() {
        assert!(
            d(&[c("camion", "camión", 1, 0, 1)], &[])
                .exceptions
                .is_empty()
        );
        let l = d(&[c("camion", "camión", 1, 0, 2)], &[]);
        assert_eq!(l.exceptions, vec![("camion".into(), "camión".into())]);
    }

    #[test]
    fn muchas_aceptadas_protegen_de_un_error() {
        // 2 deshechas pero 20 aceptadas: 2 > 0 + 5 es falso.
        assert!(
            d(&[c("accion", "acción", 1, 20, 2)], &[])
                .exceptions
                .is_empty()
        );
        assert_eq!(
            d(&[c("accion", "acción", 1, 4, 2)], &[]).exceptions.len(),
            1
        );
    }

    #[test]
    fn contexto_y_auto_suman_y_el_ciclo_apaga() {
        let rows = [c("que", "qué", 2, 0, 1), c("que", "qué", 1, 0, 1)];
        assert_eq!(d(&rows, &[]).exceptions.len(), 1);
        let mut rows = rows.to_vec();
        rows.push(c("que", "qué", 3, 2, 0)); // el usuario vuelve a pedir «qué»
        assert!(d(&rows, &[]).exceptions.is_empty());
    }

    #[test]
    fn palabra_conocida_pide_veces_y_dias() {
        let u = |count, first, last| UnkRow {
            word: "esgram".into(),
            count,
            first_ts: first,
            last_ts: last,
        };
        assert!(d(&[], &[u(2, 10, 12)]).known.is_empty()); // pocas veces
        assert!(d(&[], &[u(5, 10, 10)]).known.is_empty()); // un solo día
        assert_eq!(d(&[], &[u(3, 10, 11)]).known, vec!["esgram".to_string()]);
    }

    #[test]
    fn orden_personal_por_saldo_de_ciclo() {
        let rows = [
            c("esta", "está", 3, 5, 1),
            c("esta", "estar", 3, 1, 0),
            c("el", "él", 3, 3, 0),
        ];
        let l = d(&rows, &[]);
        assert_eq!(
            l.picks,
            vec![
                ("esta".into(), "está".into(), 4),
                ("el".into(), "él".into(), 3)
            ]
        );
        let off = derive(
            &rows,
            &[],
            &Thresholds {
                personal_order: false,
                ..Thresholds::default()
            },
        );
        assert!(off.picks.is_empty());
    }
}
