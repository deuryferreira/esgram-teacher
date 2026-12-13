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
    /// Orden del ciclo según la palabra anterior (bigramas).
    pub context_order: bool,
    /// Autocorrección según la palabra anterior (bigramas), con confianza alta.
    pub context_auto: bool,
    /// Elecciones necesarias (en ≥ 2 días) para autocorregir por contexto.
    pub context_after: i64,
    /// Veces que un error de tecleo se aceptó (o se eligió con el atajo) para autocorregirlo
    /// siempre, incluso con `[typos] mode = "suggest"`.
    pub typo_after: i64,
    /// Sube o baja la exigencia de la autocorrección de typos según la tasa de deshacer.
    pub typo_adaptive: bool,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            exceptions_after: 2,
            known_after: 3,
            known_min_days: 2,
            personal_order: true,
            context_order: true,
            context_auto: true,
            context_after: 4,
            typo_after: 3,
            typo_adaptive: true,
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

/// Fila de `bigrams`: con la palabra anterior `prev`, `typed` se cambió a `form`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BigramRow {
    pub prev: String,
    pub typed: String,
    pub form: String,
    pub chosen: i64,
    pub rejected: i64,
    pub days: i64,
}

/// Fila de `user_words`: la respuesta a una pregunta de la píldora.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserWordRow {
    pub word: String,
    pub accepted: bool,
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
    /// (anterior, escrita, forma, saldo): orden del ciclo según el contexto.
    pub ctx_order: Vec<(String, String, String, i64)>,
    /// (anterior, escrita, forma): contextos con confianza para autocorregir.
    pub ctx_auto: Vec<(String, String, String)>,
    /// (escrita, forma): errores de tecleo que el usuario siempre acepta; se autocorrigen.
    pub typo_auto: Vec<(String, String)>,
    /// Escalones (de 0,5 nat) de margen extra para la autocorrección de typos, de -1 a 2:
    /// positivo si el usuario deshace muchos, negativo si casi nunca.
    pub typo_margin_steps: i32,
    /// Palabras por las que el usuario pidió no volver a preguntar.
    pub ask_blocked: Vec<String>,
}

pub fn derive(corr: &[CorrRow], unk: &[UnkRow], big: &[BigramRow], t: &Thresholds) -> Learned {
    derive_with_words(corr, unk, big, &[], t)
}

/// Como [`derive`], con las respuestas a las preguntas de la píldora: «sí» → palabra propia al
/// instante; «no» → no se vuelve a preguntar por ella.
pub fn derive_with_words(
    corr: &[CorrRow],
    unk: &[UnkRow],
    big: &[BigramRow],
    words: &[UserWordRow],
    t: &Thresholds,
) -> Learned {
    // (escrita, corregida) → (deshechas auto, aceptadas auto, aceptadas ciclo, deshechas ciclo)
    let mut by_pair: BTreeMap<(&str, &str), [i64; 4]> = BTreeMap::new();
    // (escrita, corregida) → typos aceptados automáticamente (`kind` 4).
    let mut typo_accepted: BTreeMap<(&str, &str), i64> = BTreeMap::new();
    let (mut typo_ok, mut typo_undone) = (0i64, 0i64);
    for r in corr {
        if r.kind == 4 {
            *typo_accepted.entry((&r.typed, &r.fixed)).or_default() += r.accepted;
            typo_ok += r.accepted;
            typo_undone += r.undone;
        }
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
        // Un typo que el usuario acepta o elige siempre, sin deshacerlo nunca: se autocorrige.
        let chosen = typo_accepted.get(&(typed, fixed)).copied().unwrap_or(0) + balance.max(0);
        if t.typo_after > 0 && chosen >= t.typo_after && undone == 0 && cycle_undone == 0 {
            out.typo_auto.push((typed.to_string(), fixed.to_string()));
        }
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
    for w in words {
        if w.accepted {
            out.known.push(w.word.clone());
        } else {
            out.ask_blocked.push(w.word.clone());
        }
    }
    out.known.sort();
    out.known.dedup();
    out.ask_blocked.sort();
    // Umbral adaptativo: con suficiente historial, la tasa de deshacer de los typos automáticos
    // endurece (> 5 %, > 12 %) o afloja (< 1 % con 50+ casos) el margen de decisión.
    let total = typo_ok + typo_undone;
    if t.typo_adaptive && total >= 20 {
        let rate = typo_undone as f64 / total as f64;
        out.typo_margin_steps = if rate > 0.12 {
            2
        } else if rate > 0.05 {
            1
        } else if rate < 0.01 && total >= 50 {
            -1
        } else {
            0
        };
    }
    derive_context(big, t, &mut out);
    out
}

fn derive_context(big: &[BigramRow], t: &Thresholds, out: &mut Learned) {
    let mut by_ctx: BTreeMap<(&str, &str), Vec<&BigramRow>> = BTreeMap::new();
    for r in big {
        by_ctx.entry((&r.prev, &r.typed)).or_default().push(r);
    }
    for (&(prev, typed), rows) in &by_ctx {
        let total_chosen: i64 = rows.iter().map(|r| r.chosen).sum();
        let total_rejected: i64 = rows.iter().map(|r| r.rejected).sum();
        for r in rows {
            let balance = r.chosen - r.rejected;
            if t.context_order && balance >= 2 {
                out.ctx_order
                    .push((prev.into(), typed.into(), r.form.clone(), balance));
            }
            // Auto: elegida muchas veces, en varios días, casi siempre esta forma y sin que
            // el usuario la haya deshecho (dos deshacer la apagan para este contexto).
            if t.context_auto
                && r.chosen >= t.context_after
                && r.days >= 2
                && r.rejected < 2
                && (r.chosen * 10) >= 9 * (total_chosen + total_rejected)
            {
                out.ctx_auto
                    .push((prev.into(), typed.into(), r.form.clone()));
            }
        }
    }
    out.ctx_order
        .sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.cmp(b)));
    out.ctx_auto.sort();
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
        derive(corr, unk, &[], &Thresholds::default())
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
    fn las_respuestas_de_la_pildora_pasan_al_perfil() {
        let words = [
            UserWordRow {
                word: "esgram".into(),
                accepted: true,
            },
            UserWordRow {
                word: "blablá".into(),
                accepted: false,
            },
        ];
        let l = derive_with_words(&[], &[], &[], &words, &Thresholds::default());
        assert_eq!(l.known, vec!["esgram".to_string()]);
        assert_eq!(l.ask_blocked, vec!["blablá".to_string()]);
    }

    #[test]
    fn typos_que_siempre_acepta_se_autocorrigen() {
        let l = d(&[c("porqeu", "porque", 4, 3, 0)], &[]);
        assert_eq!(
            l.typo_auto,
            vec![("porqeu".to_string(), "porque".to_string())]
        );
        // Elegidos con el atajo de ciclo también cuentan.
        let l = d(&[c("porqeu", "porque", 3, 3, 0)], &[]);
        assert_eq!(l.typo_auto.len(), 1);
        // Pocas veces, o con un deshacer: no.
        assert!(
            d(&[c("porqeu", "porque", 4, 2, 0)], &[])
                .typo_auto
                .is_empty()
        );
        assert!(
            d(&[c("porqeu", "porque", 4, 5, 1)], &[])
                .typo_auto
                .is_empty()
        );
        assert!(
            d(&[c("porqeu", "porque", 3, 5, 1)], &[])
                .typo_auto
                .is_empty()
        );
    }

    #[test]
    fn el_margen_se_adapta_a_la_tasa_de_deshacer() {
        let steps = |ok, undone| d(&[c("a", "b", 4, ok, undone)], &[]).typo_margin_steps;
        assert_eq!(steps(10, 2), 0, "pocos datos");
        assert_eq!(steps(30, 1), 0, "3 %: sin cambio");
        assert_eq!(steps(25, 3), 1, "10 %: más exigente");
        assert_eq!(steps(20, 10), 2, "33 %: mucho más exigente");
        assert_eq!(steps(80, 0), -1, "casi nunca deshace");
        let off = derive(
            &[c("a", "b", 4, 20, 10)],
            &[],
            &[],
            &Thresholds {
                typo_adaptive: false,
                ..Thresholds::default()
            },
        );
        assert_eq!(off.typo_margin_steps, 0);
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
            &[],
            &Thresholds {
                personal_order: false,
                ..Thresholds::default()
            },
        );
        assert!(off.picks.is_empty());
    }

    fn b(prev: &str, typed: &str, form: &str, chosen: i64, rejected: i64, days: i64) -> BigramRow {
        BigramRow {
            prev: prev.into(),
            typed: typed.into(),
            form: form.into(),
            chosen,
            rejected,
            days,
        }
    }

    fn ctx(rows: &[BigramRow]) -> Learned {
        derive(&[], &[], rows, &Thresholds::default())
    }

    #[test]
    fn contexto_orden_con_saldo_y_auto_con_confianza_alta() {
        assert!(
            ctx(&[b("todo", "esta", "está", 1, 0, 1)])
                .ctx_order
                .is_empty()
        );
        let l = ctx(&[b("todo", "esta", "está", 3, 0, 1)]);
        assert_eq!(l.ctx_order.len(), 1);
        assert!(l.ctx_auto.is_empty(), "3 elecciones, un día: solo orden");
        let l = ctx(&[b("todo", "esta", "está", 4, 0, 2)]);
        assert_eq!(
            l.ctx_auto,
            vec![("todo".into(), "esta".into(), "está".into())]
        );
        // Cuatro elecciones en un solo día no bastan.
        assert!(
            ctx(&[b("todo", "esta", "está", 4, 0, 1)])
                .ctx_auto
                .is_empty()
        );
    }

    #[test]
    fn contexto_dos_deshacer_o_baja_proporcion_apagan_el_auto() {
        assert!(
            ctx(&[b("todo", "esta", "está", 6, 2, 3)])
                .ctx_auto
                .is_empty()
        );
        // Otra forma muy elegida en el mismo contexto: la proporción baja de 0,9.
        let l = ctx(&[
            b("la", "esta", "está", 4, 0, 2),
            b("la", "esta", "ésta", 1, 0, 1),
        ]);
        assert!(l.ctx_auto.is_empty());
        assert_eq!(l.ctx_order.len(), 1, "solo la forma con saldo >= 2");
    }
}
