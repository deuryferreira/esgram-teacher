//! Detección del idioma por oración (S18c), pura.
//!
//! Heurística conservadora con palabras funcionales **exclusivas** de cada idioma. Las palabras
//! comunes o ambiguas (`a`, `me`, `no`, `he`, `do`, `real`…) no están en las listas: no suman
//! a ningún lado. Cambiar de idioma exige evidencia repetida (ver [`Detector::observe`]).

use esgram_dictionary::{Language, strip_accents};

/// Palabras funcionales del español (sin tildes). Solo las que casi no existen en inglés.
const ES: &[&str] = &[
    "que", "el", "los", "las", "del", "y", "por", "para", "una", "es", "esta", "este", "esto",
    "eso", "pero", "como", "mas", "muy", "tambien", "porque", "cuando", "yo", "su", "sus", "lo",
    "se", "ya", "todo", "nada", "algo", "donde", "quien", "tiene", "estoy", "estamos", "gracias",
    "hola", "bien", "entonces", "ahora", "aqui", "tengo", "quiero", "puedo", "vamos",
];

/// Palabras funcionales del inglés. Incluye contracciones sin apóstrofo (en modo español el
/// apóstrofo parte la palabra, y `dont` también es evidencia).
const EN: &[&str] = &[
    "the", "and", "of", "to", "is", "are", "was", "were", "you", "it", "that", "this", "with",
    "for", "have", "my", "what", "not", "but", "be", "will", "would", "can", "just", "your",
    "they", "we", "i", "she", "there", "here", "from", "about", "how", "does", "did", "dont",
    "doesnt", "didnt", "im", "ive", "thats", "youre", "cant", "wont", "isnt", "hello", "thanks",
];

/// Un `¿` o `¡` decide: en inglés no existen.
const INVERTED_SIGN_WEIGHT: u8 = 3;

/// Evidencia acumulada en la oración en curso.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Detector {
    es: u8,
    en: u8,
}

fn in_list(list: &[&str], word: &str) -> bool {
    list.contains(&word)
}

impl Detector {
    /// Evidencia a favor de un idioma en la oración en curso.
    pub fn evidence(&self, language: Language) -> u8 {
        match language {
            Language::Es419 => self.es,
            Language::EnUs => self.en,
        }
    }

    /// Cuenta una palabra cerrada. Devuelve `Some(otro)` si hay que pasar al otro idioma:
    /// la evidencia del otro es ≥ 2 **y** supera en ≥ 2 a la del idioma actual. Las oraciones
    /// de una o dos palabras casi nunca cambian de idioma.
    pub fn observe(&mut self, word: &str, current: Language) -> Option<Language> {
        let key = strip_accents(&word.to_lowercase());
        if in_list(ES, &key) {
            self.es = self.es.saturating_add(1);
        }
        if in_list(EN, &key) {
            self.en = self.en.saturating_add(1);
        }
        self.decide(current)
    }

    /// `¿` o `¡`: esta oración es española.
    pub fn inverted_sign(&mut self, current: Language) -> Option<Language> {
        self.es = self.es.saturating_add(INVERTED_SIGN_WEIGHT);
        self.decide(current)
    }

    fn decide(&self, current: Language) -> Option<Language> {
        let other = match current {
            Language::Es419 => Language::EnUs,
            Language::EnUs => Language::Es419,
        };
        let (mine, theirs) = (self.evidence(current), self.evidence(other));
        (theirs >= 2 && theirs >= mine + 2).then_some(other)
    }

    /// Fin de oración: la evidencia se olvida (el idioma decidido sigue, es pegajoso).
    pub fn end_sentence(&mut self) {
        *self = Self::default();
    }

    /// Veto: la oración tiene evidencia del otro idioma y ninguna del actual. Con eso no se
    /// debe abrir `¿`, corregir typos ni aplicar contexto aprendido.
    pub fn contradicts(&self, current: Language) -> bool {
        let other = match current {
            Language::Es419 => Language::EnUs,
            Language::EnUs => Language::Es419,
        };
        self.evidence(other) > 0 && self.evidence(current) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(d: &mut Detector, words: &str, mut lang: Language) -> Language {
        for w in words.split_whitespace() {
            if let Some(next) = d.observe(w, lang) {
                lang = next;
            }
        }
        lang
    }

    #[test]
    fn dos_palabras_en_ingles_cambian_el_idioma() {
        let mut d = Detector::default();
        assert_eq!(d.observe("the", Language::Es419), None); // una sola no basta
        assert_eq!(d.observe("meeting", Language::Es419), None);
        assert_eq!(d.observe("is", Language::Es419), Some(Language::EnUs));
    }

    #[test]
    fn el_espanol_normal_nunca_cambia() {
        for frase in [
            "que bueno que viniste a la fiesta",
            "no me digas que es verdad",
            "ayer fui a casa de mi madre",
            "la reunion es manana por la tarde",
        ] {
            let mut d = Detector::default();
            assert_eq!(
                feed(&mut d, frase, Language::Es419),
                Language::Es419,
                "{frase}"
            );
        }
    }

    #[test]
    fn palabras_ambiguas_no_puntuan() {
        let mut d = Detector::default();
        // `a`, `me`, `no`, `he`, `do`, `real`, `son`, `pan` valen en los dos idiomas
        feed(&mut d, "a me no he do real son pan", Language::Es419);
        assert_eq!(d.evidence(Language::Es419), 0);
        assert_eq!(d.evidence(Language::EnUs), 0);
    }

    #[test]
    fn histeresis_exige_ventaja_de_dos() {
        let mut d = Detector::default();
        // 2 en vs 1 es: aún no
        assert_eq!(feed(&mut d, "the que is", Language::Es419), Language::Es419);
        // 3 en vs 1 es: ventaja de 2 → cambia
        assert_eq!(feed(&mut d, "you", Language::Es419), Language::EnUs);
    }

    #[test]
    fn volver_exige_la_misma_evidencia() {
        let mut d = Detector::default();
        let lang = feed(&mut d, "the dog is", Language::Es419);
        assert_eq!(lang, Language::EnUs);
        d.end_sentence();
        // una palabra española suelta no devuelve al español
        assert_eq!(feed(&mut d, "hola", Language::EnUs), Language::EnUs);
        assert_eq!(feed(&mut d, "que pasa", Language::EnUs), Language::Es419);
    }

    #[test]
    fn el_signo_invertido_decide_espanol() {
        let mut d = Detector::default();
        assert_eq!(d.inverted_sign(Language::EnUs), Some(Language::Es419));
        assert_eq!(d.inverted_sign(Language::Es419), None);
    }

    #[test]
    fn la_evidencia_se_olvida_al_acabar_la_oracion() {
        let mut d = Detector::default();
        d.observe("the", Language::Es419);
        d.end_sentence();
        assert_eq!(d.evidence(Language::EnUs), 0);
    }

    #[test]
    fn veto_con_evidencia_ajena_y_ninguna_propia() {
        let mut d = Detector::default();
        assert!(!d.contradicts(Language::Es419));
        d.observe("the", Language::Es419);
        assert!(d.contradicts(Language::Es419));
        d.observe("que", Language::Es419);
        assert!(!d.contradicts(Language::Es419));
    }

    #[test]
    fn las_listas_no_comparten_palabras_ni_tienen_tildes() {
        for w in ES {
            assert!(!EN.contains(w), "`{w}` está en las dos listas");
            assert_eq!(strip_accents(w), *w, "`{w}` lleva tilde");
        }
    }
}
