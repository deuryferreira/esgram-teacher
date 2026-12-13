//! Contexto de oración: tilde en interrogativos dentro de una pregunta abierta con `¿`.
//!
//! `que`, `como`, `donde`... son palabras válidas sin tilde, así que el diccionario nunca las
//! corrige solo. Dentro de una pregunta que el usuario abrió con `¿` casi siempre llevan tilde,
//! y esa es la única situación en la que se corrigen. Sin `¿` conocido no se toca nada, y la
//! exclamación `¡` tampoco corrige (`¡Que te vaya bien!` es correcto sin tilde).
//!
//! Lógica pura (sin diccionario): la reutilizará S4 al reescribir oraciones.

/// Interrogativos sin tilde → con tilde.
const INTERROGATIVES: [(&str, &str); 13] = [
    ("que", "qué"),
    ("como", "cómo"),
    ("cuando", "cuándo"),
    ("donde", "dónde"),
    ("adonde", "adónde"),
    ("quien", "quién"),
    ("quienes", "quiénes"),
    ("cual", "cuál"),
    ("cuales", "cuáles"),
    ("cuanto", "cuánto"),
    ("cuanta", "cuánta"),
    ("cuantos", "cuántos"),
    ("cuantas", "cuántas"),
];

/// Palabras que pueden preceder al interrogativo (`¿por qué`, `¿de dónde`, `¿hasta cuándo`).
const LINKS: [&str; 12] = [
    "por", "a", "de", "desde", "hasta", "para", "con", "en", "sin", "y", "e", "o",
];

/// Estado de la oración en curso.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sentence {
    /// Carácter que abrió la oración (`¿` o `¡`), si se vio.
    opener: Option<char>,
    /// Palabras de enlace vistas antes del interrogativo.
    links: u8,
    /// La regla ya actuó (o ya no puede actuar) en esta oración.
    done: bool,
    /// La palabra anterior fue un interrogativo (para `¿cómo estas?` → `estás`).
    after_interrogative: bool,
}

impl Sentence {
    /// Olvida todo: tras un clic o cambio de foco ya no se sabe si hay un `¿` abierto.
    pub fn reset(&mut self) {
        *self = Sentence::default();
    }

    /// Carácter que abrió la oración en curso (`¿` o `¡`), si se vio.
    pub fn opener(&self) -> Option<char> {
        self.opener
    }

    /// Actualiza el estado con un delimitador ya procesado: `¿`/`¡` abren, `? ! .` cierran.
    pub fn on_delimiter(&mut self, delimiter: char) {
        match delimiter {
            '¿' | '¡' => {
                *self = Sentence {
                    opener: Some(delimiter),
                    ..Sentence::default()
                };
            }
            '?' | '!' | '.' => self.reset(),
            _ => {}
        }
    }

    /// Evalúa la palabra que se cierra con `delimiter`. Devuelve su corrección, si procede.
    /// Siempre actualiza el estado; llamar **antes** de [`Sentence::on_delimiter`].
    pub fn fix_word(&mut self, typed: &str, delimiter: char) -> Option<String> {
        if self.opener != Some('¿') {
            return None;
        }
        let lower = typed.to_lowercase();
        let after_interrogative = std::mem::take(&mut self.after_interrogative);

        // `¿cómo estas?` / `¿dónde esta?`: justo tras el interrogativo y cerrando la pregunta.
        if after_interrogative && delimiter == '?' {
            let fixed = match lower.as_str() {
                "estas" => Some("estás"),
                "esta" => Some("está"),
                _ => None,
            };
            if let Some(fixed) = fixed {
                self.done = true;
                return Some(match_case(typed, fixed));
            }
        }
        if self.done {
            return None;
        }

        if lower == "porque" && self.links == 0 {
            self.done = true;
            self.after_interrogative = true;
            return Some(match_case(typed, "por qué"));
        }
        if let Some((plain, accented)) = INTERROGATIVES
            .iter()
            .find(|(plain, accented)| lower == *plain || lower == *accented)
        {
            self.done = true;
            self.after_interrogative = true;
            return (lower == *plain).then(|| match_case(typed, accented));
        }
        if self.links < 2 && LINKS.contains(&lower.as_str()) {
            self.links += 1;
            return None;
        }
        // Cualquier otra palabra: la pregunta ya empezó sin interrogativo inicial.
        self.done = true;
        None
    }
}

/// ¿Es un interrogativo (con o sin tilde) o `porque`? Sirve para decidir dónde abrir un `¿`.
pub fn is_interrogative(word: &str) -> bool {
    let lower = word.to_lowercase();
    lower == "porque"
        || INTERROGATIVES
            .iter()
            .any(|(plain, accented)| lower == *plain || lower == *accented)
}

/// Aplica a `word` la capitalización de `model`: `Que → Qué`, `QUE → QUÉ`, `que → qué`.
fn match_case(model: &str, word: &str) -> String {
    let letters: Vec<char> = model.chars().filter(|c| c.is_alphabetic()).collect();
    let all_upper = letters.len() > 1 && letters.iter().all(|c| c.is_uppercase());
    if all_upper {
        return word.to_uppercase();
    }
    match (
        letters.first().is_some_and(|c| c.is_uppercase()),
        word.chars().next(),
    ) {
        (true, Some(first)) => first.to_uppercase().chain(word.chars().skip(1)).collect(),
        _ => word.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Procesa `text` como lo haría el motor: palabras y delimitadores. Devuelve las correcciones.
    fn run(text: &str) -> Vec<(String, String)> {
        let mut s = Sentence::default();
        let mut fixes = Vec::new();
        let mut word = String::new();
        for c in text.chars() {
            if c.is_alphabetic() {
                word.push(c);
                continue;
            }
            if !word.is_empty() {
                if let Some(fixed) = s.fix_word(&word, c) {
                    fixes.push((word.clone(), fixed));
                }
                word.clear();
            }
            s.on_delimiter(c);
        }
        fixes
    }

    fn fix(from: &str, to: &str) -> (String, String) {
        (from.to_string(), to.to_string())
    }

    #[test]
    fn interrogativo_tras_apertura() {
        assert_eq!(run("¿que "), [fix("que", "qué")]);
        assert_eq!(run("¿Que?"), [fix("Que", "Qué")]);
        assert_eq!(run("¿QUIEN "), [fix("QUIEN", "QUIÉN")]);
    }

    #[test]
    fn con_palabra_de_enlace_delante() {
        assert_eq!(run("¿de donde vienes?"), [fix("donde", "dónde")]);
        assert_eq!(run("¿hasta cuando "), [fix("cuando", "cuándo")]);
        assert_eq!(run("¿por que no?"), [fix("que", "qué")]);
    }

    #[test]
    fn porque_pasa_a_por_que() {
        assert_eq!(run("¿porque no vienes?"), [fix("porque", "por qué")]);
        assert_eq!(run("¿Porque "), [fix("Porque", "Por qué")]);
    }

    #[test]
    fn estas_y_esta_tras_el_interrogativo_al_cerrar() {
        assert_eq!(
            run("¿como estas?"),
            [fix("como", "cómo"), fix("estas", "estás")]
        );
        assert_eq!(
            run("¿donde esta?"),
            [fix("donde", "dónde"), fix("esta", "está")]
        );
        // Si no cierra la pregunta justo ahí, no se toca.
        assert_eq!(run("¿como estas tu?"), [fix("como", "cómo")]);
    }

    #[test]
    fn la_regla_solo_actua_una_vez_por_pregunta() {
        // `vienes` abre la pregunta sin interrogativo: lo que sigue ya no se corrige.
        assert!(run("¿vienes que ").is_empty());
        assert_eq!(run("¿que quieres que "), [fix("que", "qué")]);
    }

    #[test]
    fn sin_apertura_o_con_exclamacion_no_corrige() {
        assert!(run("que haces? ").is_empty());
        assert!(run("¡que te vaya bien! ").is_empty());
        assert!(run("¡como quieras! ").is_empty());
    }

    #[test]
    fn el_cierre_termina_la_pregunta() {
        assert_eq!(run("¿que? que "), [fix("que", "qué")]);
        assert_eq!(run("¿que. que "), [fix("que", "qué")]);
    }

    #[test]
    fn ya_acentuado_no_cambia_pero_cuenta() {
        assert!(run("¿qué ").is_empty());
        // Tras `qué` la pregunta ya se resolvió: `que` posterior no se toca.
        assert!(run("¿qué dices que ").is_empty());
    }

    #[test]
    fn reset_olvida_la_apertura() {
        let mut s = Sentence::default();
        s.on_delimiter('¿');
        assert_eq!(s.opener, Some('¿'));
        s.reset();
        assert_eq!(s.opener, None);
        assert_eq!(s.fix_word("que", ' '), None);
    }

    #[test]
    fn reconoce_interrogativos() {
        assert!(is_interrogative("que"));
        assert!(is_interrogative("Cómo"));
        assert!(is_interrogative("porque"));
        assert!(!is_interrogative("casa"));
    }

    #[test]
    fn dos_enlaces_como_maximo() {
        assert_eq!(run("¿de a donde "), [fix("donde", "dónde")]);
        assert!(run("¿de a y donde ").is_empty());
    }
}

/// Tilde diacrítica con reglas fijas (S22): `el`/`él`, `tu`/`tú`, `mas`/`más`, `se`/`sé`…
/// Son palabras válidas sin tilde, así que el diccionario nunca las corrige; aquí solo se corrige
/// cuando la situación no deja duda, y nunca más allá:
///
/// - **Signo de puntuación pegado** (`, ; : ? !`): `el`, `tu`, `si`, `te`, `se`, `aun`, `mas`
///   nunca terminan una frase sin tilde (`para él,` `no lo sé?`). Se omite el punto (`el.txt`) y
///   `mi` solo tras preposición (`do, re, mi,` es música).
/// - **Palabra anterior que lo decide**: `nada mas` → `más`, `me de` → `me dé`, `yo se` → `yo sé`,
///   `eres tu` → `eres tú`.
///
/// `prev` va en minúsculas. Devuelve la forma sin ajustar mayúsculas.
pub fn diacritic_fix(prev: Option<&str>, typed: &str, delimiter: char) -> Option<&'static str> {
    let word = typed.to_lowercase();
    let after_punct = matches!(delimiter, ',' | ';' | ':' | '?' | '!');
    let prev = prev.unwrap_or("");
    let by_prev = |set: &[&str]| set.contains(&prev);
    match word.as_str() {
        "el" if after_punct => Some("él"),
        "tu" if after_punct || by_prev(&["eres", "fuiste", "eras", "serás", "seras"]) => {
            Some("tú")
        }
        "si" if after_punct => Some("sí"),
        "te" if after_punct => Some("té"),
        "se" if after_punct || by_prev(&["yo", "lo"]) => Some("sé"),
        "aun" if after_punct => Some("aún"),
        "mi" if after_punct && by_prev(&PREPOSITIONS) => Some("mí"),
        "mas"
            if after_punct
                || by_prev(&[
                    "nada", "nadie", "algo", "alguien", "vez", "mucho", "mucha", "muchos",
                    "muchas", "poco", "nunca", "siempre", "por", "ni", "no", "ya",
                ]) =>
        {
            Some("más")
        }
        "de" if by_prev(&["me", "te", "le", "nos", "les"]) => Some("dé"),
        _ => None,
    }
}

const PREPOSITIONS: [&str; 9] = [
    "a", "para", "por", "sin", "de", "en", "entre", "hacia", "ante",
];

#[cfg(test)]
mod diacritic_tests {
    use super::diacritic_fix as f;

    #[test]
    fn con_puntuacion_pegada() {
        assert_eq!(f(Some("para"), "el", ','), Some("él"));
        assert_eq!(f(None, "si", '?'), Some("sí"));
        assert_eq!(f(Some("no"), "se", '!'), Some("sé"));
        assert_eq!(f(Some("y"), "tu", ':'), Some("tú"));
        assert_eq!(f(Some("todavia"), "aun", ','), Some("aún"));
        assert_eq!(f(Some("nada"), "mas", ';'), Some("más"));
        assert_eq!(f(Some("a"), "mi", ','), Some("mí"));
    }

    #[test]
    fn sin_ella_o_con_punto_no_se_toca() {
        assert_eq!(f(Some("para"), "el", ' '), None);
        assert_eq!(f(Some("para"), "el", '.'), None); // el.txt
        assert_eq!(f(Some("re"), "mi", ','), None); // do, re, mi,
        assert_eq!(f(None, "mi", ','), None);
        assert_eq!(f(Some("casa"), "de", ','), None);
    }

    #[test]
    fn la_palabra_anterior_decide() {
        assert_eq!(f(Some("nada"), "mas", ' '), Some("más"));
        assert_eq!(f(Some("cada"), "vez", ' '), None);
        assert_eq!(f(Some("vez"), "mas", ' '), Some("más"));
        assert_eq!(f(Some("me"), "de", ' '), Some("dé"));
        assert_eq!(f(Some("yo"), "se", ' '), Some("sé"));
        assert_eq!(f(Some("eres"), "tu", ' '), Some("tú"));
        assert_eq!(f(Some("es"), "tu", ' '), None);
        assert_eq!(f(Some("lo"), "de", ' '), None); // lo de ayer
    }
}
