//! Réplica de lo que el motor sabe del texto reciente: la "línea".
//!
//! Es la **única fuente de verdad** sobre las palabras ya cerradas y los delimitadores escritos
//! tras ellas. De aquí se derivan la última palabra (ciclado, S3) y la oración actual
//! (apertura retroactiva de `¿`, S4).
//!
//! Invariante (probada en los tests del motor): `line.render() + word` coincide con la pantalla
//! desde el último inicio confiable. Ante cualquier duda la línea se vacía y se marca como no
//! confiable: el motor prefiere no actuar a actuar sobre texto que no conoce.

/// Máximo de caracteres que recuerda la línea; al superarlo se descartan los más antiguos.
pub const MAX_LINE_CHARS: usize = 512;

/// Máximo de caracteres de oración que se reescriben (con `¿` retroactivo).
pub const MAX_REWRITE_CHARS: usize = 160;

/// Origen de lo que se muestra de una palabra (para deshacer en S5 y para no pisar al usuario).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Tal como la escribió el usuario.
    Typed,
    /// El motor la autocorrigió al cerrarla.
    Auto,
    /// El motor la corrigió por el contexto (`¿que` → `¿qué`).
    Context,
    /// El usuario la cambió con el atajo de ciclado: nunca se vuelve a tocar.
    Cycled,
    /// El usuario deshizo una corrección: nada automático la vuelve a tocar (el atajo sí).
    Undone,
}

/// Un segmento de la línea.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seg {
    /// Una palabra cerrada: lo que tecleó el usuario y lo que se ve ahora.
    Word {
        typed: String,
        shown: String,
        origin: Origin,
    },
    /// Un delimitador suelto (espacio, coma, `¿`, dígito...).
    Punct(char),
}

impl Seg {
    fn shown_len(&self) -> usize {
        match self {
            Seg::Word { shown, .. } => shown.chars().count(),
            Seg::Punct(_) => 1,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Line {
    pub segs: Vec<Seg>,
    /// ¿Se conoce el carácter anterior al primer segmento? (Falso tras un clic o foco nuevo.)
    pub reliable_start: bool,
    /// Se descartaron segmentos antiguos: el inicio real ya no se conoce.
    pub truncated: bool,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            segs: Vec::new(),
            reliable_start: true,
            truncated: false,
        }
    }
}

impl Line {
    /// Vacía la línea. `reliable` indica si lo que venga a continuación empieza en un límite
    /// conocido (inicio de línea tras Enter, o campo vacío) o no (tras un clic).
    pub fn clear(&mut self, reliable: bool) {
        self.segs.clear();
        self.reliable_start = reliable;
        self.truncated = false;
    }

    pub fn push_word(&mut self, typed: String, shown: String, origin: Origin) {
        self.segs.push(Seg::Word {
            typed,
            shown,
            origin,
        });
        self.enforce_cap();
    }

    pub fn push_punct(&mut self, c: char) {
        self.segs.push(Seg::Punct(c));
        self.enforce_cap();
    }

    /// Quita el último delimitador si el último segmento lo es.
    pub fn pop_punct(&mut self) -> Option<char> {
        match self.segs.last() {
            Some(Seg::Punct(c)) => {
                let c = *c;
                self.segs.pop();
                Some(c)
            }
            _ => None,
        }
    }

    /// Si el último segmento es una palabra (el cursor está pegado a ella), la saca y devuelve
    /// lo que se ve de ella, para seguir editándola como palabra en curso.
    pub fn take_trailing_word(&mut self) -> Option<String> {
        match self.segs.last() {
            Some(Seg::Word { .. }) => match self.segs.pop() {
                Some(Seg::Word { shown, .. }) => Some(shown),
                _ => None,
            },
            _ => None,
        }
    }

    /// Delimitadores escritos tras la última palabra.
    pub fn trailer(&self) -> String {
        let mut chars: Vec<char> = self
            .segs
            .iter()
            .rev()
            .map_while(|s| match s {
                Seg::Punct(c) => Some(*c),
                Seg::Word { .. } => None,
            })
            .collect();
        chars.reverse();
        chars.into_iter().collect()
    }

    /// Índice de la última palabra cerrada, si la hay.
    pub fn last_word_index(&self) -> Option<usize> {
        self.segs
            .iter()
            .rposition(|s| matches!(s, Seg::Word { .. }))
    }

    /// Texto que muestra la pantalla para `segs[from..]`.
    pub fn render_from(&self, from: usize) -> String {
        self.segs[from.min(self.segs.len())..]
            .iter()
            .map(|s| match s {
                Seg::Word { shown, .. } => shown.clone(),
                Seg::Punct(c) => c.to_string(),
            })
            .collect()
    }

    #[cfg(test)]
    pub fn render(&self) -> String {
        self.render_from(0)
    }

    fn char_len(&self) -> usize {
        self.segs.iter().map(Seg::shown_len).sum()
    }

    fn enforce_cap(&mut self) {
        let mut len = self.char_len();
        while len > MAX_LINE_CHARS && !self.segs.is_empty() {
            len -= self.segs.remove(0).shown_len();
            self.truncated = true;
        }
    }

    /// Índice del primer segmento de la oración en curso, o `None` si su inicio no se conoce.
    ///
    /// Un límite es `. ` (un solo punto, y no tras una abreviatura de ≤ 3 letras), `: `, o
    /// `? `/`! ` seguido de mayúscula. Sin límite visible vale el inicio de la línea, pero solo
    /// si es confiable y no se truncó. `Some(len)` significa que la oración empieza con la
    /// palabra aún en curso.
    pub fn sentence_start(&self, pending: &str) -> Option<usize> {
        let n = self.segs.len();
        for j in (0..n.saturating_sub(1)).rev() {
            let Seg::Punct(c) = &self.segs[j] else {
                continue;
            };
            if !matches!(c, '.' | '?' | '!' | ':') || self.segs[j + 1] != Seg::Punct(' ') {
                continue;
            }
            // Primer segmento tras los espacios.
            let start = (j + 1..n)
                .find(|&k| self.segs[k] != Seg::Punct(' '))
                .unwrap_or(n);
            let counts = match c {
                '.' => !self.is_ellipsis_or_abbreviation(j),
                '?' | '!' => self.starts_uppercase(start, pending),
                _ => true,
            };
            if counts {
                return Some(start);
            }
        }
        (self.reliable_start && !self.truncated).then_some(0)
    }

    fn is_ellipsis_or_abbreviation(&self, dot: usize) -> bool {
        match dot.checked_sub(1).map(|i| &self.segs[i]) {
            Some(Seg::Punct('.')) => true,                           // `...`
            Some(Seg::Word { typed, .. }) => is_abbreviation(typed), // `Sr.`, `Dra.`, `etc.`
            _ => false,
        }
    }

    /// ¿La palabra que empieza en `start` (o la `pending` en curso) lleva mayúscula inicial?
    fn starts_uppercase(&self, start: usize, pending: &str) -> bool {
        let first = match self.segs.get(start) {
            Some(Seg::Word { typed, .. }) => typed.chars().next(),
            _ => pending.chars().next(), // la oración empieza con la palabra en curso
        };
        first.is_some_and(char::is_uppercase)
    }
}

/// Abreviaturas que terminan en punto sin cerrar la oración. Conservador: ante la duda se
/// considera abreviatura, y entonces la apertura retroactiva simplemente no actúa.
fn is_abbreviation(word: &str) -> bool {
    const KNOWN: [&str; 17] = [
        "etc", "ej", "vs", "pag", "pág", "aprox", "tel", "ud", "uds", "vd", "vds", "sr", "sra",
        "dr", "dra", "ing", "lic",
    ];
    let capitalized_short =
        word.chars().count() <= 3 && word.chars().next().is_some_and(char::is_uppercase);
    capitalized_short || KNOWN.contains(&word.to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(w: &str) -> Seg {
        Seg::Word {
            typed: w.into(),
            shown: w.into(),
            origin: Origin::Typed,
        }
    }

    /// Construye una línea desde texto simple: letras → palabras, el resto → delimitadores.
    fn line(text: &str) -> Line {
        let mut l = Line::default();
        let mut w = String::new();
        for c in text.chars() {
            if c.is_alphabetic() {
                w.push(c);
            } else {
                if !w.is_empty() {
                    l.push_word(w.clone(), w.clone(), Origin::Typed);
                    w.clear();
                }
                l.push_punct(c);
            }
        }
        if !w.is_empty() {
            l.push_word(w.clone(), w, Origin::Typed);
        }
        l
    }

    #[test]
    fn render_une_lo_que_se_ve() {
        let mut l = line("hola, ");
        l.segs[0] = Seg::Word {
            typed: "hola".into(),
            shown: "HOLA".into(),
            origin: Origin::Auto,
        };
        assert_eq!(l.render(), "HOLA, ");
        assert_eq!(l.trailer(), ", ");
        assert_eq!(l.last_word_index(), Some(0));
    }

    #[test]
    fn inicio_de_oracion_sin_limite_es_el_inicio_si_es_confiable() {
        assert_eq!(line("como estas ").sentence_start(""), Some(0));
        let mut l = line("como estas ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start(""), None);
    }

    #[test]
    fn limite_de_punto_con_espacio() {
        let l = line("Hola. como estas ");
        assert_eq!(l.sentence_start(""), Some(3)); // tras `. `
        assert_eq!(l.segs[3], word("como"));
    }

    #[test]
    fn puntos_suspensivos_y_abreviaturas_no_son_limite() {
        let mut l = line("jaja... en serio ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start(""), None);
        let mut l = line("Sr. Lopez como estas ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start(""), None);
    }

    #[test]
    fn una_palabra_corta_normal_si_cierra_la_oracion() {
        let mut l = line("Me voy. Vienes ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start(""), Some(5)); // `voy.` no es abreviatura
        let mut l = line("ok. como estas ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start(""), Some(3));
        let mut l = line("Ver etc. como estas ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start(""), None); // `etc.` sí lo es
    }

    #[test]
    fn signos_de_cierre_exigen_mayuscula_despues() {
        let mut l = line("Que? Como estas ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start(""), Some(3));
        let mut l = line("que? como estas ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start(""), None);
    }

    #[test]
    fn tras_cierre_la_palabra_en_curso_tambien_debe_ir_en_mayuscula() {
        let mut l = line("Que? ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start("Como"), Some(3));
        assert_eq!(l.sentence_start("como"), None);
    }

    #[test]
    fn dos_puntos_con_espacio_es_limite_pero_sin_espacio_no() {
        let l = line("nota: como estas ");
        assert_eq!(l.sentence_start(""), Some(3));
        let mut l = line("10:30 como estas ");
        l.reliable_start = false;
        assert_eq!(l.sentence_start(""), None);
    }

    #[test]
    fn la_oracion_puede_empezar_con_la_palabra_en_curso() {
        assert_eq!(line("Hola. ").sentence_start(""), Some(3));
    }

    #[test]
    fn el_tope_descarta_lo_antiguo_y_pierde_la_confianza() {
        let mut l = Line::default();
        for _ in 0..600 {
            l.push_punct('x');
        }
        assert!(l.truncated);
        assert!(l.char_len() <= MAX_LINE_CHARS);
        assert_eq!(l.sentence_start(""), None);
    }

    #[test]
    fn take_trailing_word_solo_si_esta_pegada() {
        let mut l = line("casa ");
        assert_eq!(l.take_trailing_word(), None);
        l.pop_punct();
        assert_eq!(l.take_trailing_word(), Some("casa".into()));
        assert!(l.segs.is_empty());
    }
}
