//! Diccionarios de ESGRAM.
//!
//! Slice 1: índice de des-acentuación sobre un diccionario de juguete embebido.
//! Clave = palabra en minúsculas sin tildes → formas válidas. Ver `docs/ARQUITECTURA.md` §5.

pub mod esgdict;
pub mod names;
pub mod overrides;
pub mod pack;
pub mod typos;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use esgdict::Index;
pub use esgdict::{Form, NO_RANK};
pub use names::{NameEntry, Names, Resolved};
pub use overrides::{Overrides, Rule};

/// Lista de juguete embebida en el binario (reemplazada por el índice `fst` en el Slice 2).
const TOY_ES: &str = include_str!("../data/toy-es.txt");

/// Quita las tildes (y la diéresis) de una palabra; conserva la `ñ`.
pub fn strip_accents(word: &str) -> String {
    word.chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'Á' => 'A',
            'É' => 'E',
            'Í' => 'I',
            'Ó' => 'O',
            'Ú' | 'Ü' => 'U',
            other => other,
        })
        .collect()
}

/// Idioma de un diccionario: decide cómo se normaliza la clave de búsqueda y qué reglas aplica
/// el motor (`¿¡` solo en español, apóstrofos en inglés).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    Es419,
    EnUs,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Language::Es419 => "es-419",
            Language::EnUs => "en-US",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code.trim() {
            "es-419" => Some(Language::Es419),
            "en-US" => Some(Language::EnUs),
            _ => None,
        }
    }

    /// Clave de búsqueda de una palabra (en minúscula o no): sin tildes en español, sin
    /// apóstrofos en inglés (`don't` → `dont`).
    pub fn key(self, word: &str) -> String {
        match self {
            Language::Es419 => strip_accents(word),
            Language::EnUs => word.chars().filter(|c| !is_apostrophe(*c)).collect(),
        }
    }
}

/// `'` recto o `’` tipográfico.
pub fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}')
}

/// Resultado de consultar una palabra escrita por el usuario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// Existe una única forma válida y es distinta de lo escrito: se puede autocorregir.
    Unambiguous(String),
    /// Hay varias formas válidas (`esta`/`está`): no se toca sin intervención del usuario.
    Ambiguous,
    /// La palabra ya es válida tal cual (o ya trae tilde).
    Correct,
    /// No está en el diccionario.
    Unknown,
}

/// Diccionario sobre un índice [`esgdict::Index`] (cargado de archivo o construido en memoria).
#[derive(Debug)]
pub struct Dictionary {
    index: Index,
    overrides: Overrides,
    names: Names,
    typos: typos::TypoData,
    language: Language,
}

impl Dictionary {
    /// Carga un archivo `.esgdict` generado por `esgram-dict build`.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        let bytes = std::fs::read(path).map_err(LoadError::Io)?;
        Self::from_bytes(bytes)
    }

    /// Crea el diccionario desde los bytes de un `.esgdict`.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, LoadError> {
        Ok(Self {
            index: Index::from_bytes(bytes).map_err(LoadError::Format)?,
            overrides: Overrides::new(),
            names: Names::new(),
            typos: typos::TypoData::default(),
            language: Language::Es419,
        })
    }

    /// Construye un diccionario en memoria desde palabras válidas (sin frecuencias).
    pub fn from_words<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
        Self::from_words_in(Language::Es419, words)
    }

    /// Como [`Dictionary::from_words`] para un idioma. En inglés se conservan las mayúsculas
    /// de cada forma (`I`, `Monday`); en español todo va en minúscula.
    pub fn from_words_in<'a>(language: Language, words: impl IntoIterator<Item = &'a str>) -> Self {
        let mut grouped: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for word in words {
            let word = word.trim();
            let word = if language == Language::Es419 {
                word.to_lowercase()
            } else {
                word.to_string()
            };
            if !word.is_empty() {
                grouped
                    .entry(language.key(&word.to_lowercase()))
                    .or_default()
                    .insert(word);
            }
        }
        let entries = grouped.into_iter().map(|(key, forms)| {
            let forms = forms
                .into_iter()
                .map(|text| Form {
                    text,
                    rank: NO_RANK,
                })
                .collect();
            (key, forms)
        });
        let bytes = esgdict::encode(entries).expect("las claves de un BTreeMap están ordenadas");
        Self::from_bytes(bytes)
            .expect("el índice recién codificado es válido")
            .with_language(language)
    }

    /// Idioma del diccionario (por defecto español).
    pub fn with_language(mut self, language: Language) -> Self {
        self.language = language;
        self
    }

    pub fn language(&self) -> Language {
        self.language
    }

    /// Construye un diccionario en memoria desde entradas `(clave, formas)` ya ordenadas por clave.
    pub fn from_entries(entries: Vec<(String, Vec<Form>)>) -> Result<Self, LoadError> {
        Self::from_bytes(esgdict::encode(entries).map_err(LoadError::Format)?)
    }

    /// Diccionario de juguete embebido (Slice 1), útil para pruebas.
    pub fn toy_es() -> Self {
        let words = TOY_ES
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'));
        Self::from_words(words)
    }

    /// Añade excepciones curadas (o capas combinadas con [`Overrides::layered`]).
    pub fn with_overrides(mut self, overrides: Overrides) -> Self {
        self.overrides = overrides;
        self
    }

    /// Lista curada de nombres y apellidos (S12.5).
    pub fn with_names(mut self, names: Names) -> Self {
        self.names = names;
        self
    }

    /// Rango de frecuencia de una palabra tal cual (minúscula): menor = más frecuente.
    pub fn rank(&self, word: &str) -> Option<u16> {
        let lower = word.to_lowercase();
        self.forms(word)
            .iter()
            .filter(|f| f.text == lower && f.rank != NO_RANK)
            .map(|f| f.rank)
            .min()
    }

    /// Palabras para las que se aprende contexto (S13): conjunto cerrado de pares de tilde
    /// diacrítica y formas con regla `ciclo`. Nada fuera de él genera bigramas.
    pub fn is_context_word(&self, word: &str) -> bool {
        const CLOSED: [&str; 14] = [
            "el", "tu", "mi", "si", "se", "te", "de", "mas", "aun", "solo", "esta", "estas",
            "este", "estos",
        ];
        let lower = word.to_lowercase();
        CLOSED.contains(&lower.as_str()) || matches!(self.overrides.get(word), Some(Rule::Cycle(_)))
    }

    /// ¿Está en la lista curada de nombres? (no es una palabra «desconocida»).
    pub fn is_name(&self, word: &str) -> bool {
        self.names.get(word).is_some()
    }

    /// Autocorrección de un nombre propio de la lista curada. Solo si: la entrada es `auto`,
    /// se tecleó con mayúscula inicial y sin tildes, y la minúscula sin tilde NO es una palabra
    /// válida (`Tomas` es un verbo: solo ciclo; `Jose` no es palabra: `José`).
    fn name_fix(&self, typed: &str) -> Option<String> {
        let entry = self.names.get(typed)?;
        let starts_upper = typed.chars().next().is_some_and(char::is_uppercase);
        if !entry.auto || !starts_upper || strip_accents(typed) != typed {
            return None;
        }
        let key = self.language.key(&typed.to_lowercase());
        if self
            .forms(typed)
            .iter()
            .any(|f| f.text == key && is_lowercase(&f.text))
        {
            return None;
        }
        let fixed = match_case(typed, &entry.form);
        (fixed != typed).then_some(fixed)
    }

    /// Formas candidatas para el atajo de ciclado, en orden de preferencia y con la
    /// capitalización de lo escrito. No incluye lo escrito: el motor lo añade al final.
    ///
    /// Orden: regla `ciclo` si existe; si no, la forma `auto` (si hay) y luego por frecuencia.
    /// Sin nombres propios si se escribió en minúscula, sin formas sin dato de frecuencia
    /// (salvo que ninguna lo tenga) y como máximo [`MAX_CYCLE`].
    pub fn cycle_forms(&self, typed: &str) -> Vec<String> {
        let lower = typed.to_lowercase();
        let mut texts: Vec<String> = match self.overrides.get(typed) {
            Some(Rule::Cycle(forms)) => forms.clone(),
            other => {
                let mut forms = self.forms(typed);
                if !typed.chars().next().is_some_and(char::is_uppercase)
                    && forms.iter().any(|f| is_lowercase(&f.text))
                {
                    forms.retain(|f| is_lowercase(&f.text));
                }
                if forms.iter().any(|f| f.rank != NO_RANK) {
                    forms.retain(|f| f.rank != NO_RANK);
                }
                let mut texts: Vec<String> = forms.into_iter().map(|f| f.text).collect();
                if let Some(Rule::Auto(preferred)) = other {
                    texts.retain(|t| t != preferred);
                    texts.insert(0, preferred.clone());
                }
                texts
            }
        };
        if let Some(entry) = self.names.get(typed) {
            texts.insert(0, entry.form.clone()); // el nombre propio primero
        }
        texts.retain(|t| t.to_lowercase() != lower);
        let mut seen = BTreeSet::new();
        texts.retain(|t| seen.insert(t.to_lowercase()));
        texts.truncate(MAX_CYCLE);
        texts.iter().map(|t| match_case(typed, t)).collect()
    }

    /// Palabras desconocidas escritas con `n` donde el español lleva `ñ` (`manana`, `senor`,
    /// `espanol`, `companero`): se prueba cada subconjunto de las `n` (hasta 6) como `ñ` y se
    /// queda con las que existen en el léxico. Una sola → corrección; varias → ambigua.
    ///
    /// `typed_rank`: si lo escrito ya es una palabra válida (`anos`, `ano`), solo se cambia
    /// cuando la forma con `ñ` es al menos `ENIE_DOMINANCE` veces más frecuente.
    fn enie_fix(&self, typed: &str, typed_rank: Option<u16>) -> Option<Lookup> {
        if self.language != Language::Es419 || typed.contains('ñ') || typed.contains('Ñ') {
            return None;
        }
        // Solo palabras de 4+ letras que no sean un nombre propio (`Dana`).
        if typed.chars().count() < 4 || self.is_name(typed) {
            return None;
        }
        let lower = typed.to_lowercase();
        let ns: Vec<usize> = lower
            .char_indices()
            .filter(|&(_, c)| c == 'n')
            .map(|(i, _)| i)
            .collect();
        if ns.is_empty() || ns.len() > 6 {
            return None;
        }
        let mut found: Vec<Form> = Vec::new();
        for mask in 1u32..(1 << ns.len()) {
            let mut v = lower.clone();
            // De derecha a izquierda para no desplazar los índices (`ñ` ocupa 2 bytes).
            for (bit, &i) in ns.iter().enumerate().rev() {
                if mask & (1 << bit) != 0 {
                    v.replace_range(i..=i, "ñ");
                }
            }
            for f in self.forms(&v) {
                let frequent = f.rank != NO_RANK
                    && f.rank <= ENIE_MAX_RANK
                    && typed_rank.is_none_or(|r| u32::from(f.rank) * ENIE_DOMINANCE < u32::from(r));
                // Minúscula (`mañana`) o nombre propio frecuente (`espana` → `España`).
                let word_like = is_lowercase(&f.text) || is_capitalized(&f.text);
                if word_like && frequent && !found.iter().any(|g| g.text == f.text) {
                    found.push(f);
                }
            }
        }
        match prune_rare(found).as_slice() {
            [] => None,
            [only] => Some(Lookup::Unambiguous(match_case(typed, &only.text))),
            _ => Some(Lookup::Ambiguous),
        }
    }

    /// Formas válidas de la palabra escrita (con o sin tildes), más frecuentes primero.
    pub fn forms(&self, typed: &str) -> Vec<Form> {
        self.index
            .get(&self.language.key(&typed.to_lowercase()))
            .unwrap_or_default()
    }

    /// Consulta una palabra tal como la escribió el usuario.
    ///
    /// La corrección devuelta conserva la capitalización: `Accion → Acción`, `ACCION → ACCIÓN`.
    pub fn lookup(&self, typed: &str) -> Lookup {
        // `don’t` (apóstrofo tipográfico) vale como `don't`; si se corrige, se conserva el tipográfico.
        if self.language == Language::EnUs && typed.contains('\u{2019}') {
            return match self.lookup(&typed.replace('\u{2019}', "'")) {
                Lookup::Unambiguous(f) => Lookup::Unambiguous(f.replace('\'', "\u{2019}")),
                other => other,
            };
        }
        // Las excepciones curadas mandan sobre la política base.
        match self.overrides.get(typed) {
            Some(Rule::Auto(form)) => {
                let fixed = match_case(typed, form);
                // `I` ya escrito bien con la regla `i → I`: no hay nada que corregir.
                return if fixed == typed {
                    Lookup::Correct
                } else {
                    Lookup::Unambiguous(fixed)
                };
            }
            Some(Rule::Never) => return Lookup::Correct,
            Some(Rule::Cycle(_)) | None => {}
        }

        if let Some(fixed) = self.name_fix(typed) {
            return Lookup::Unambiguous(fixed);
        }
        let lower = typed.to_lowercase();
        let mut candidates = self.forms(typed);
        if candidates.is_empty() {
            // `manana` → `mañana`: una palabra desconocida con `n` que existe con `ñ`.
            return self.enie_fix(typed, None).unwrap_or(Lookup::Unknown);
        }
        let typed_capitalized = typed.chars().next().is_some_and(char::is_uppercase);

        // Un nombre propio (`Dificil`) solo compite con la minúscula si el usuario la capitalizó.
        // Si es la única forma (`mexico` → `México`) se conserva.
        if !typed_capitalized && candidates.iter().any(|f| is_lowercase(&f.text)) {
            candidates.retain(|f| is_lowercase(&f.text));
        }

        // Lo escrito es válido pero rarísimo y existe su versión con `ñ` mucho más frecuente
        // (`anos` → `años`): casi seguro es la `ñ` sin teclear.
        let typed_rank = candidates
            .iter()
            .filter(|f| f.text.to_lowercase() == lower)
            .map(|f| if f.rank == NO_RANK { u16::MAX } else { f.rank })
            .min();
        if let Some(r) = typed_rank
            && let Some(fix) = self.enie_fix(typed, Some(r))
        {
            return fix;
        }

        // Lo escrito ya es válido: no se toca. (Aunque existan otras formas, el usuario pudo
        // querer cualquiera; ante la duda no se corrige.)
        if candidates
            .iter()
            .any(|f| f.text.to_lowercase() == lower && (typed_capitalized || is_lowercase(&f.text)))
        {
            return Lookup::Correct;
        }

        match prune_rare(candidates).as_slice() {
            [only] => Lookup::Unambiguous(match_case(typed, &only.text)),
            _ => Lookup::Ambiguous,
        }
    }
}

/// Un candidato se considera una rareza si no tiene dato de frecuencia o es más de
/// [`RARITY_FACTOR`] veces menos frecuente que el mejor (la frecuencia es ~1/rango, ley de Zipf).
const RARITY_FACTOR: u32 = 50;

/// Máximo de alternativas que ofrece el atajo de ciclado (sin contar lo escrito).
pub const MAX_CYCLE: usize = 4;

/// La forma con `ñ` debe ser al menos tantas veces más frecuente para corregir una palabra válida.
const ENIE_DOMINANCE: u32 = 20;
/// …y la forma con `ñ` debe ser una palabra común (rango ≤ 20 000).
const ENIE_MAX_RANK: u16 = 20_000;

fn prune_rare(candidates: Vec<Form>) -> Vec<Form> {
    let Some(best) = candidates
        .iter()
        .map(|f| f.rank)
        .filter(|&r| r != NO_RANK)
        .min()
    else {
        return candidates; // ninguno tiene frecuencia: no hay base para descartar
    };
    let limit = RARITY_FACTOR * (u32::from(best) + 1);
    candidates
        .into_iter()
        .filter(|f| f.rank != NO_RANK && u32::from(f.rank) <= limit)
        .collect()
}

/// `España`: primera letra en mayúscula y el resto en minúscula.
fn is_capitalized(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(char::is_uppercase) && chars.all(char::is_lowercase)
}

fn is_lowercase(word: &str) -> bool {
    !word.chars().any(char::is_uppercase)
}

/// Error al cargar un diccionario.
#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    Format(esgdict::FormatError),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "no se pudo leer el diccionario: {e}"),
            LoadError::Format(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// Aplica a `word` la capitalización de `model`.
fn match_case(model: &str, word: &str) -> String {
    // Un nombre propio (`México`) ya trae su capitalización: solo se respeta el modo `TODO MAYÚSCULAS`.
    let proper_noun = word.chars().any(char::is_uppercase);
    let mut letters = model.chars().filter(|c| c.is_alphabetic());
    let first_upper = letters.next().is_some_and(char::is_uppercase);
    let rest: Vec<char> = letters.collect();
    let all_upper = first_upper && !rest.is_empty() && rest.iter().all(|c| c.is_uppercase());

    if all_upper {
        word.to_uppercase()
    } else if proper_noun {
        word.to_string()
    } else if first_upper {
        let mut chars = word.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => String::new(),
        }
    } else {
        word.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict() -> Dictionary {
        Dictionary::toy_es()
    }

    #[test]
    fn strip_accents_quita_tildes_y_conserva_enie() {
        assert_eq!(strip_accents("canción"), "cancion");
        assert_eq!(strip_accents("PINGÜINO"), "PINGUINO");
        assert_eq!(strip_accents("año"), "año");
    }

    #[test]
    fn autocorrige_palabra_univoca() {
        assert_eq!(
            dict().lookup("accion"),
            Lookup::Unambiguous("acción".into())
        );
        assert_eq!(
            dict().lookup("camion"),
            Lookup::Unambiguous("camión".into())
        );
    }

    #[test]
    fn respeta_mayusculas() {
        assert_eq!(
            dict().lookup("Accion"),
            Lookup::Unambiguous("Acción".into())
        );
        assert_eq!(
            dict().lookup("ACCION"),
            Lookup::Unambiguous("ACCIÓN".into())
        );
    }

    #[test]
    fn palabra_ya_acentuada_es_correcta() {
        assert_eq!(dict().lookup("acción"), Lookup::Correct);
        assert_eq!(dict().lookup("ACCIÓN"), Lookup::Correct);
    }

    #[test]
    fn palabra_sin_tilde_valida_no_se_toca() {
        assert_eq!(dict().lookup("casa"), Lookup::Correct);
    }

    #[test]
    fn ambiguas_con_forma_sin_tilde_valida_no_se_tocan() {
        // `esta` es válida (y también `está`): se deja como está.
        assert_eq!(dict().lookup("esta"), Lookup::Correct);
        assert_eq!(dict().lookup("como"), Lookup::Correct);
        assert_eq!(dict().lookup("mi"), Lookup::Correct);
    }

    #[test]
    fn ambiguedad_sin_forma_escrita_valida() {
        let d = Dictionary::from_words(["público", "publicó"]);
        assert_eq!(d.lookup("publico"), Lookup::Ambiguous);
    }

    #[test]
    fn desconocida() {
        assert_eq!(dict().lookup("zxqwv"), Lookup::Unknown);
    }

    fn form(text: &str, rank: u16) -> Form {
        Form {
            text: text.into(),
            rank,
        }
    }

    #[test]
    fn nombre_propio_no_vuelve_valida_la_minuscula() {
        // `Dificil` (apellido) existe, pero `dificil` en minúscula debe corregirse a `difícil`.
        let d = Dictionary::from_entries(vec![(
            "dificil".into(),
            vec![form("difícil", 400), form("Dificil", 4500)],
        )])
        .unwrap();
        assert_eq!(d.lookup("dificil"), Lookup::Unambiguous("difícil".into()));
        assert_eq!(d.lookup("Dificil"), Lookup::Correct);
        assert_eq!(d.lookup("Difícil"), Lookup::Correct);
    }

    #[test]
    fn nombre_propio_unico_se_conserva() {
        let d =
            Dictionary::from_entries(vec![("mexico".into(), vec![form("México", 100)])]).unwrap();
        assert_eq!(d.lookup("mexico"), Lookup::Unambiguous("México".into()));
        assert_eq!(d.lookup("MEXICO"), Lookup::Unambiguous("MÉXICO".into()));
    }

    #[test]
    fn descarta_candidatos_raros_o_sin_frecuencia() {
        let d = Dictionary::from_entries(vec![(
            "cantaria".into(),
            vec![
                form("cantaría", 800),
                form("cantária", 60_000),
                form("cantariá", NO_RANK),
            ],
        )])
        .unwrap();
        assert_eq!(d.lookup("cantaria"), Lookup::Unambiguous("cantaría".into()));
    }

    #[test]
    fn dos_candidatos_frecuentes_siguen_siendo_ambiguos() {
        let d = Dictionary::from_entries(vec![(
            "termino".into(),
            vec![form("término", 700), form("terminó", 900)],
        )])
        .unwrap();
        assert_eq!(d.lookup("termino"), Lookup::Ambiguous);
    }

    fn with_rules(entries: Vec<(String, Vec<Form>)>, rules: &str) -> Dictionary {
        Dictionary::from_entries(entries)
            .unwrap()
            .with_overrides(Overrides::parse(rules).unwrap())
    }

    fn publico_entries() -> Vec<(String, Vec<Form>)> {
        vec![(
            "publico".into(),
            vec![
                form("público", 1089),
                form("publico", 11931),
                form("publicó", 13563),
            ],
        )]
    }

    #[test]
    fn regla_auto_corrige_aunque_lo_escrito_sea_valido() {
        let d = with_rules(
            vec![(
                "pagina".into(),
                vec![form("página", 2381), form("pagina", 18514)],
            )],
            "pagina\tauto\tpágina\n",
        );
        assert_eq!(d.lookup("pagina"), Lookup::Unambiguous("página".into()));
        assert_eq!(d.lookup("Pagina"), Lookup::Unambiguous("Página".into()));
        assert_eq!(d.lookup("PAGINA"), Lookup::Unambiguous("PÁGINA".into()));
        assert_eq!(d.lookup("página"), Lookup::Correct);
    }

    #[test]
    fn regla_nunca_impide_la_correccion() {
        let entries = vec![("guion".into(), vec![form("guión", 3000)])];
        let sin = Dictionary::from_entries(entries.clone()).unwrap();
        assert_eq!(sin.lookup("guion"), Lookup::Unambiguous("guión".into()));
        let con = with_rules(entries, "guion\tnunca\n");
        assert_eq!(con.lookup("guion"), Lookup::Correct);
    }

    #[test]
    fn regla_ciclo_no_autocorrige_pero_ordena_el_atajo() {
        let d = with_rules(
            publico_entries(),
            "publico\tciclo\tpúblico, publicó, publico\n",
        );
        assert_eq!(d.lookup("publico"), Lookup::Correct);
        assert_eq!(d.cycle_forms("publico"), ["público", "publicó"]);
        assert_eq!(d.cycle_forms("Publico"), ["Público", "Publicó"]);
        assert_eq!(d.cycle_forms("PUBLICO"), ["PÚBLICO", "PUBLICÓ"]);
    }

    #[test]
    fn ciclo_sin_regla_ordena_por_frecuencia_y_omite_lo_escrito() {
        let d = Dictionary::from_entries(publico_entries()).unwrap();
        assert_eq!(d.cycle_forms("publico"), ["público", "publicó"]);
        assert_eq!(d.cycle_forms("público"), ["publico", "publicó"]);
        assert!(d.cycle_forms("zzz").is_empty());
    }

    #[test]
    fn ciclo_omite_nombres_propios_y_formas_sin_frecuencia() {
        let d = Dictionary::from_entries(vec![(
            "dificil".into(),
            vec![
                form("difícil", 403),
                form("Dificil", 4557),
                form("difició", NO_RANK),
            ],
        )])
        .unwrap();
        assert_eq!(d.cycle_forms("dificil"), ["difícil"]);
    }

    #[test]
    fn la_forma_auto_va_primero_en_el_ciclo() {
        let d = with_rules(publico_entries(), "publico\tauto\tpublicó\n");
        assert_eq!(d.cycle_forms("publico"), ["publicó", "público"]);
    }

    // ---- Nombres propios (S12.5) ----
    fn with_names() -> Dictionary {
        let form = |t: &str, r: u16| Form {
            text: t.into(),
            rank: r,
        };
        Dictionary::from_entries(vec![
            ("jose".into(), vec![form("José", 4401), form("Jose", 20451)]),
            ("rosa".into(), vec![form("rosa", 2130)]),
            (
                "tomas".into(),
                vec![form("tomas", 2006), form("tomás", 12634)],
            ),
        ])
        .unwrap()
        .with_names(
            Names::parse_curated(
                "jose\tJosé\tauto\ntomas\tTomás\tauto\nefrain\tEfraín\tauto\noscar\tÓscar\tciclo\n",
            )
            .unwrap(),
        )
    }

    #[test]
    fn nombre_curado_se_corrige_si_se_capitaliza() {
        let d = with_names();
        assert_eq!(d.lookup("Jose"), Lookup::Unambiguous("José".into()));
        assert_eq!(d.lookup("JOSE"), Lookup::Unambiguous("JOSÉ".into()));
        assert_eq!(d.lookup("Efrain"), Lookup::Unambiguous("Efraín".into()));
        // En minúscula no se capitaliza por su cuenta.
        assert_ne!(d.lookup("efrain"), Lookup::Unambiguous("Efraín".into()));
        assert!(d.is_name("efrain") && !d.is_name("pedro"));
    }

    #[test]
    fn nombre_que_es_palabra_o_modo_ciclo_no_se_autocorrige() {
        let d = with_names();
        assert_ne!(d.lookup("Tomas"), Lookup::Unambiguous("Tomás".into()));
        assert_eq!(d.lookup("Rosa"), Lookup::Correct);
        assert_eq!(d.lookup("Oscar"), Lookup::Unknown);
    }

    #[test]
    fn el_nombre_va_primero_en_el_ciclo() {
        let d = with_names();
        assert_eq!(d.cycle_forms("jose")[0], "José");
        assert_eq!(d.cycle_forms("Tomas")[0], "Tomás");
        assert_eq!(d.cycle_forms("Oscar"), ["Óscar"]);
    }
}
