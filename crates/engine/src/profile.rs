//! Perfil personal (S12): lo que el usuario ha enseñado con el uso. Es inmutable y compartido
//! (`Arc`); el motor solo lo consulta, así que sigue siendo determinista. Vacío = sin cambios.

use std::collections::{HashMap, HashSet};

/// Claves siempre en minúsculas; las consultas normalizan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonalProfile {
    exceptions: HashSet<(String, String)>,
    known: HashSet<String>,
    /// escrita → formas con su saldo (de mayor a menor).
    picks: HashMap<String, Vec<(String, i64)>>,
    /// (anterior, escrita) → formas elegidas con ese contexto (de más a menos).
    context_order: HashMap<(String, String), Vec<(String, i64)>>,
    /// (anterior, escrita) → forma que se autocorrige con ese contexto.
    context_auto: HashMap<(String, String), String>,
    /// escrita → forma de un typo que el usuario siempre acepta.
    typo_auto: HashMap<String, String>,
    /// Escalones de margen extra para la autocorrección de typos (-1..=2).
    typo_steps: i32,
    /// Palabras por las que el usuario pidió no volver a preguntar.
    ask_blocked: HashSet<String>,
}

impl PersonalProfile {
    pub fn new(
        exceptions: impl IntoIterator<Item = (String, String)>,
        known: impl IntoIterator<Item = String>,
        picks: impl IntoIterator<Item = (String, String, i64)>,
    ) -> Self {
        let mut by_word: HashMap<String, Vec<(String, i64)>> = HashMap::new();
        for (typed, form, balance) in picks {
            by_word
                .entry(typed.to_lowercase())
                .or_default()
                .push((form.to_lowercase(), balance));
        }
        for forms in by_word.values_mut() {
            forms.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        Self {
            exceptions: exceptions
                .into_iter()
                .map(|(t, f)| (t.to_lowercase(), f.to_lowercase()))
                .collect(),
            known: known.into_iter().map(|w| w.to_lowercase()).collect(),
            picks: by_word,
            ..Self::default()
        }
    }

    /// Añade lo aprendido por contexto (S13).
    pub fn with_context(
        mut self,
        order: impl IntoIterator<Item = (String, String, String, i64)>,
        auto: impl IntoIterator<Item = (String, String, String)>,
    ) -> Self {
        for (prev, typed, form, balance) in order {
            self.context_order
                .entry((prev.to_lowercase(), typed.to_lowercase()))
                .or_default()
                .push((form.to_lowercase(), balance));
        }
        for forms in self.context_order.values_mut() {
            forms.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        for (prev, typed, form) in auto {
            self.context_auto.insert(
                (prev.to_lowercase(), typed.to_lowercase()),
                form.to_lowercase(),
            );
        }
        self
    }

    /// Añade lo aprendido sobre errores de tecleo (S21f).
    pub fn with_typos(
        mut self,
        auto: impl IntoIterator<Item = (String, String)>,
        margin_steps: i32,
    ) -> Self {
        self.typo_auto = auto
            .into_iter()
            .map(|(t, f)| (t.to_lowercase(), f.to_lowercase()))
            .collect();
        self.typo_steps = margin_steps.clamp(-1, 2);
        self
    }

    /// Forma a la que se autocorrige un typo que el usuario siempre acepta.
    pub fn typo_fix(&self, typed: &str) -> Option<&str> {
        if self.typo_auto.is_empty() {
            return None;
        }
        self.typo_auto
            .get(&typed.to_lowercase())
            .map(String::as_str)
    }

    /// Escalones de 0,5 nat que se suman al margen de la autocorrección de typos.
    pub fn typo_margin_steps(&self) -> i32 {
        self.typo_steps
    }

    /// Añade las palabras por las que no se debe preguntar más (S21i).
    pub fn with_ask_blocked(mut self, words: impl IntoIterator<Item = String>) -> Self {
        self.ask_blocked = words.into_iter().map(|w| w.to_lowercase()).collect();
        self
    }

    /// ¿El usuario pidió no volver a preguntar por esta palabra?
    pub fn ask_blocked(&self, word: &str) -> bool {
        !self.ask_blocked.is_empty() && self.ask_blocked.contains(&word.to_lowercase())
    }

    pub fn is_empty(&self) -> bool {
        self.ask_blocked.is_empty()
            && self.typo_auto.is_empty()
            && self.typo_steps == 0
            && self.exceptions.is_empty()
            && self.known.is_empty()
            && self.picks.is_empty()
            && self.context_order.is_empty()
            && self.context_auto.is_empty()
    }

    /// Forma a la que se autocorrige `typed` cuando va tras `prev` (confianza alta).
    pub fn context_fix(&self, prev: &str, typed: &str) -> Option<&str> {
        if self.context_auto.is_empty() {
            return None;
        }
        self.context_auto
            .get(&(prev.to_lowercase(), typed.to_lowercase()))
            .map(String::as_str)
    }

    /// Como `reorder`, pero según la palabra anterior; va después del orden personal, así que
    /// el contexto manda.
    pub fn reorder_in_context(&self, prev: &str, typed: &str, forms: &mut [String]) {
        let Some(ranked) = self
            .context_order
            .get(&(prev.to_lowercase(), typed.to_lowercase()))
        else {
            return;
        };
        let rank = |f: &str| {
            ranked
                .iter()
                .position(|(r, _)| *r == f.to_lowercase())
                .unwrap_or(usize::MAX)
        };
        forms.sort_by_key(|f| rank(f));
    }

    /// ¿El usuario rechazó repetidamente corregir `typed` → `fixed`?
    pub fn is_exception(&self, typed: &str, fixed: &str) -> bool {
        !self.exceptions.is_empty()
            && self
                .exceptions
                .contains(&(typed.to_lowercase(), fixed.to_lowercase()))
    }

    /// ¿Es una palabra que el usuario escribe a menudo (se respeta como válida)?
    pub fn knows(&self, word: &str) -> bool {
        !self.known.is_empty() && self.known.contains(&word.to_lowercase())
    }

    /// Reordena las formas del ciclo de `typed`: primero las que el usuario elige, de más a
    /// menos; el resto conserva su orden. Nunca añade ni quita formas.
    pub fn reorder(&self, typed: &str, forms: &mut [String]) {
        let Some(ranked) = self.picks.get(&typed.to_lowercase()) else {
            return;
        };
        let rank = |f: &str| {
            ranked
                .iter()
                .position(|(r, _)| *r == f.to_lowercase())
                .unwrap_or(usize::MAX)
        };
        forms.sort_by_key(|f| rank(f)); // estable: lo no elegido mantiene su orden
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contexto_ordena_y_autocorrige() {
        let p = PersonalProfile::default().with_context(
            [("todo".into(), "esta".into(), "estar".into(), 3)],
            [("todo".into(), "esta".into(), "está".into())],
        );
        assert!(!p.is_empty());
        assert_eq!(p.context_fix("Todo", "ESTA"), Some("está"));
        assert_eq!(p.context_fix("la", "esta"), None);
        let mut f = vec!["está".to_string(), "estar".to_string()];
        p.reorder_in_context("todo", "esta", &mut f);
        assert_eq!(f, ["estar", "está"]);
        p.reorder_in_context("la", "esta", &mut f);
        assert_eq!(f, ["estar", "está"]);
    }

    #[test]
    fn vacio_no_cambia_nada() {
        let p = PersonalProfile::default();
        assert!(p.is_empty());
        assert!(!p.is_exception("camion", "camión"));
        assert!(!p.knows("esgram"));
        let mut f = vec!["a".to_string(), "b".to_string()];
        p.reorder("x", &mut f);
        assert_eq!(f, ["a", "b"]);
    }

    #[test]
    fn excepciones_y_conocidas_ignoran_mayusculas() {
        let p = PersonalProfile::new(
            [("camion".to_string(), "camión".to_string())],
            ["Esgram".to_string()],
            [],
        );
        assert!(p.is_exception("Camion", "Camión"));
        assert!(!p.is_exception("camion", "camiones"));
        assert!(p.knows("ESGRAM"));
    }

    #[test]
    fn reordena_estable_y_sin_perder_formas() {
        let p = PersonalProfile::new(
            [],
            [],
            [
                ("esta".to_string(), "estar".to_string(), 2),
                ("esta".to_string(), "está".to_string(), 5),
            ],
        );
        let mut forms: Vec<String> = ["ésta", "estar", "está", "esta"].map(String::from).to_vec();
        p.reorder("Esta", &mut forms);
        assert_eq!(forms, ["está", "estar", "ésta", "esta"]);
    }
}
