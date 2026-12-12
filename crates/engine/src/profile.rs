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
        }
    }

    pub fn is_empty(&self) -> bool {
        self.exceptions.is_empty() && self.known.is_empty() && self.picks.is_empty()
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
