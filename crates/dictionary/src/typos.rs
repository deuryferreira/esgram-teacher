//! Errores de tecleo a distancia 1 (S14). Sin índices nuevos: se generan las variantes de la
//! palabra y se consultan en el `fst` existente (cada consulta cuesta menos de 1 µs).
//!
//! Todo se compara sobre la clave (minúscula, sin tildes); la forma final sale de pasar el
//! candidato por [`Dictionary::lookup`], como si el usuario lo hubiera escrito bien.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{Dictionary, Language, Lookup, MAX_CYCLE, NO_RANK, match_case, strip_accents};

const TYPOS_TSV: &str = include_str!("../../../data/es-419/typos.tsv");
const NO_TOCAR: &str = include_str!("../../../data/es-419/typos_no_tocar.txt");
const NO_TOCAR_EN: &str = include_str!("../../../data/en-US/typos_no_tocar.txt");

/// Reglas de confianza de la autocorrección (fijadas por el test de oro).
pub const AUTO_MAX_RANK: u16 = 20_000;
pub const AUTO_MAX_RANK_4: u16 = 5_000;
/// El mejor candidato debe ganar al segundo por este margen de coste (en nats): con rango ≈
/// 1/frecuencia, `ln 20` equivale a «≥ 20 veces más frecuente» cuando las clases pesan igual.
pub const MARGIN: f32 = 3.0;
/// Las sugerencias del ciclo son más laxas.
pub const SUGGEST_MAX_RANK: u16 = 50_000;

const PEN_EASY: f32 = 0.0;
const PEN_SUBSTITUTE: f32 = 0.7;
const PEN_EXTRA: f32 = 0.9;
const PEN_OMISSION: f32 = 1.0;
const PEN_SPELLING: f32 = 0.6;

const ALPHABET: &str = "abcdefghijklmnopqrstuvwxyzñ";
const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjklñ", "zxcvbnm"];

/// Teclas vecinas en un teclado QWERTY latinoamericano.
fn neighbors(c: char) -> Vec<char> {
    let rows: Vec<Vec<char>> = ROWS.iter().map(|r| r.chars().collect()).collect();
    let mut out = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        let Some(col) = row.iter().position(|&k| k == c) else {
            continue;
        };
        let mut push = |rr: isize, cc: isize| {
            if rr >= 0
                && let Some(row) = rows.get(rr as usize)
                && cc >= 0
                && let Some(&k) = row.get(cc as usize)
            {
                out.push(k);
            }
        };
        let (r, col) = (r as isize, col as isize);
        push(r, col - 1);
        push(r, col + 1);
        push(r - 1, col);
        push(r - 1, col + 1);
        push(r + 1, col - 1);
        push(r + 1, col);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Transpose,
    Duplicate,
    Extra,
    Omission,
    Substitute,
    /// Confusión de grafemas del español (b/v, c/s/z, ll/y, g/j, h muda…).
    Spelling,
}

impl Class {
    /// Coste de la clase de error (nats; menor = error más probable). Con el coste de rango
    /// `ln(rango + 1)` forma el puntaje del canal ruidoso: `ln P(palabra) + ln P(error | palabra)`.
    fn penalty(self) -> f32 {
        match self {
            Class::Transpose | Class::Duplicate => PEN_EASY,
            Class::Substitute => PEN_SUBSTITUTE,
            Class::Extra => PEN_EXTRA,
            Class::Omission => PEN_OMISSION,
            Class::Spelling => PEN_SPELLING,
        }
    }

    /// Longitud mínima de la palabra para autocorregir esta clase.
    fn min_len(self) -> usize {
        match self {
            Class::Transpose | Class::Duplicate => 4,
            Class::Substitute | Class::Spelling => 5,
            Class::Extra | Class::Omission => 6,
        }
    }
}

/// Variantes a distancia 1. `lax`: sustitución e inserción con todo el alfabeto.
fn variants(key: &[char], lax: bool) -> Vec<(String, Class)> {
    let mut out = Vec::new();
    let mut add =
        |chars: Vec<char>, class| out.push((chars.into_iter().collect::<String>(), class));
    let n = key.len();
    for i in 0..n.saturating_sub(1) {
        if key[i] != key[i + 1] {
            let mut v = key.to_vec();
            v.swap(i, i + 1);
            add(v, Class::Transpose);
        }
    }
    for i in 0..n {
        // Letra de más: repetida o vecina de teclado de una contigua.
        let dup = i + 1 < n && key[i] == key[i + 1];
        let near = (i > 0 && neighbors(key[i - 1]).contains(&key[i]))
            || (i + 1 < n && neighbors(key[i + 1]).contains(&key[i]));
        if dup || near || lax {
            let mut v = key.to_vec();
            v.remove(i);
            add(v, if dup { Class::Duplicate } else { Class::Extra });
        }
        // Letra cambiada por una vecina (o por cualquiera, en modo laxo).
        let subs: Vec<char> = if lax {
            ALPHABET.chars().collect()
        } else {
            neighbors(key[i])
        };
        for c in subs {
            if c != key[i] {
                let mut v = key.to_vec();
                v[i] = c;
                add(v, Class::Substitute);
            }
        }
    }
    // Letra omitida.
    for i in 0..=n {
        for c in ALPHABET.chars() {
            let mut v = key.to_vec();
            v.insert(i, c);
            add(v, Class::Omission);
        }
    }
    out
}

/// Confusiones de grafemas (en ambos sentidos) sobre la clave sin tildes. El léxico decide
/// después qué candidato existe; aquí solo se generan.
const SPELLING_RULES: &[(&str, &str)] = &[
    ("b", "v"),
    ("v", "b"),
    ("c", "s"),
    ("s", "c"),
    ("c", "z"),
    ("z", "c"),
    ("s", "z"),
    ("z", "s"),
    ("ll", "y"),
    ("y", "ll"),
    ("ge", "je"),
    ("je", "ge"),
    ("gi", "ji"),
    ("ji", "gi"),
    ("qu", "k"),
    ("k", "qu"),
    ("c", "k"),
    ("k", "c"),
    ("rr", "r"),
    ("r", "rr"),
    ("x", "s"),
    ("s", "x"),
    ("ns", "s"),
    ("h", ""),
];

/// Variantes por confusión de grafemas: una regla y, en palabras de 6+ letras, dos reglas.
/// Incluye la `h` muda (se quita, o se añade ante una vocal).
fn spelling_variants(key: &str) -> Vec<String> {
    fn once(word: &str, out: &mut Vec<String>) {
        for &(from, to) in SPELLING_RULES {
            let mut at = 0;
            while let Some(i) = word[at..].find(from) {
                let i = at + i;
                let mut v = String::with_capacity(word.len() + 1);
                v.push_str(&word[..i]);
                v.push_str(to);
                v.push_str(&word[i + from.len()..]);
                out.push(v);
                at = i + from.len().max(1);
                if at >= word.len() {
                    break;
                }
            }
        }
        // `h` muda: se añade delante de una vocal.
        let chars: Vec<(usize, char)> = word.char_indices().collect();
        for &(i, c) in &chars {
            if "aeiou".contains(c) {
                let mut v = word.to_string();
                v.insert(i, 'h');
                out.push(v);
            }
        }
    }
    let mut first = Vec::new();
    once(key, &mut first);
    let mut all = first.clone();
    if key.chars().count() >= 6 {
        for w in &first {
            once(w, &mut all);
        }
    }
    all.sort();
    all.dedup();
    all.retain(|w| !w.is_empty() && w != key);
    all
}

/// Datos fijos del módulo: typos de 3 letras y palabras que no se tocan.
#[derive(Debug)]
pub struct TypoData {
    short: HashMap<String, String>,
    /// Palabras pegadas de 4+ letras → las dos palabras (`aveces` → `a veces`).
    glued: HashMap<String, String>,
    no_tocar: HashSet<String>,
    /// Lo mismo para inglés (anglicismos no hay: jerga, marcas y términos técnicos).
    no_tocar_en: HashSet<String>,
}

impl Default for TypoData {
    fn default() -> Self {
        let (short, glued): (HashMap<String, String>, HashMap<String, String>) = TYPOS_TSV
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .filter_map(|l| l.split_once('\t'))
            .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
            .partition(|(a, _)| a.chars().count() == 3);
        let list = |text: &str| -> HashSet<String> {
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(str::to_string)
                .collect()
        };
        Self {
            short,
            glued,
            no_tocar: list(NO_TOCAR),
            no_tocar_en: list(NO_TOCAR_EN),
        }
    }
}

/// ¿La forma final conserva todas las tildes tecleadas (con su multiplicidad)?
fn keeps_accents(typed: &[char], form: &str) -> bool {
    let form = form.to_lowercase();
    let mut left: Vec<char> = form.chars().collect();
    typed.iter().all(|t| {
        left.iter()
            .position(|c| c == t)
            .map(|i| left.swap_remove(i))
            .is_some()
    })
}

struct Cand {
    key: String,
    rank: u16,
    class: Class,
}

impl Cand {
    /// Coste total: frecuencia y plausibilidad del error (menor = mejor).
    fn cost(&self) -> f32 {
        (f32::from(self.rank) + 1.0).ln() + self.class.penalty()
    }
}

impl Dictionary {
    /// Mejor rango (más frecuente) de las formas en minúscula de una clave; `None` si no existe
    /// o solo tiene nombres propios / formas sin dato de frecuencia.
    fn key_rank(&self, key: &str) -> Option<u16> {
        self.index
            .get(key)?
            .iter()
            .filter(|f| f.rank != NO_RANK && !f.text.chars().any(char::is_uppercase))
            .map(|f| f.rank)
            .min()
    }

    /// Palabras que nunca son typo, según el idioma del diccionario.
    fn no_tocar(&self) -> &HashSet<String> {
        if self.language == Language::EnUs {
            &self.typos.no_tocar_en
        } else {
            &self.typos.no_tocar
        }
    }

    fn candidates(&self, typed: &str, lax: bool) -> Vec<Cand> {
        let key = strip_accents(&typed.to_lowercase());
        let chars: Vec<char> = key.chars().collect();
        let mut best: BTreeMap<String, Cand> = BTreeMap::new();
        // Las confusiones de grafemas son del español; en inglés solo hay errores de teclado.
        let spelling = if self.language == Language::Es419 {
            spelling_variants(&key)
        } else {
            Vec::new()
        }
        .into_iter()
        .map(|t| (t, Class::Spelling));
        for (text, class) in variants(&chars, lax).into_iter().chain(spelling) {
            if text == key || text.is_empty() {
                continue;
            }
            let Some(rank) = self.key_rank(&text) else {
                continue;
            };
            best.entry(text.clone()).or_insert(Cand {
                key: text,
                rank,
                class,
            });
        }
        let mut v: Vec<Cand> = best.into_values().collect();
        v.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.key.cmp(&b.key)));
        v
    }

    /// Forma final de una clave candidata (con tilde si el léxico la exige); `None` si es ambigua.
    fn typo_form(&self, key: &str, typed: &str) -> Option<String> {
        match self.lookup(key) {
            Lookup::Correct => Some(match_case(typed, key)),
            Lookup::Unambiguous(f) => Some(match_case(typed, &f)),
            Lookup::Ambiguous | Lookup::Unknown => None,
        }
    }

    /// Dos palabras escritas juntas (`aveces` → `a veces`), de la lista curada. Vale aunque lo
    /// pegado figure en el léxico como palabra rara.
    pub fn glued_fix(&self, typed: &str) -> Option<String> {
        if self.language != Language::Es419 {
            return None;
        }
        if !typed.chars().all(char::is_alphabetic) || typed.chars().skip(1).any(char::is_uppercase)
        {
            return None;
        }
        let key = strip_accents(&typed.to_lowercase());
        self.typos.glued.get(&key).map(|two| match_case(typed, two))
    }

    /// Autocorrección de un typo: solo con muy alta confianza (ver las constantes del módulo).
    /// El llamador debe haber comprobado que la palabra es desconocida y no es de nadie.
    pub fn typo_fix(&self, typed: &str) -> Option<String> {
        self.typo_fix_with(typed, 0.0)
    }

    /// Como [`Dictionary::typo_fix`], con `extra_margin` nats más (o menos) de exigencia entre
    /// el mejor candidato y el segundo (lo aprendido del usuario: si deshace mucho, sube).
    pub fn typo_fix_with(&self, typed: &str, extra_margin: f32) -> Option<String> {
        let key = strip_accents(&typed.to_lowercase());
        // Tildes tecleadas por el usuario: lo que quiso es suyo, así que solo se corrige si la
        // forma final las conserva todas (`aumenntó` → `aumentó`, pero `tambíen` se deja).
        let typed_accents: Vec<char> = typed
            .to_lowercase()
            .chars()
            .filter(|c| strip_accents(&c.to_string()) != c.to_string())
            .collect();
        if !typed_accents.is_empty() && key.chars().count() < 5 {
            return None; // con tildes y pocas letras no hay base para adivinar
        }
        if !typed.chars().all(char::is_alphabetic)
            || typed.chars().skip(1).any(char::is_uppercase)
            || self.no_tocar().contains(&key)
        {
            return None;
        }
        let spanish = self.language == Language::Es419;
        // Dos palabras pegadas (`aveces`): lista curada, aunque lo pegado figure en el léxico.
        if spanish && let Some(two) = self.typos.glued.get(&key) {
            return Some(match_case(typed, two));
        }
        if self.index.get(&key).is_some() {
            return None;
        }
        let n = key.chars().count();
        if n == 3 {
            if !spanish {
                return None;
            }
            let f = self.typos.short.get(&key)?;
            return Some(match_case(typed, f));
        }
        if n < 4 {
            return None;
        }
        let max_rank = if n == 4 {
            AUTO_MAX_RANK_4
        } else {
            AUTO_MAX_RANK
        };
        let mut cands: Vec<Cand> = self
            .candidates(typed, false)
            .into_iter()
            .filter(|c| c.rank <= max_rank)
            .collect();
        cands.sort_by(|a, b| {
            a.cost()
                .total_cmp(&b.cost())
                .then_with(|| a.key.cmp(&b.key))
        });
        let best = cands.first()?;
        if n < best.class.min_len() {
            return None;
        }
        if let Some(second) = cands.get(1)
            && second.cost() - best.cost() < MARGIN + extra_margin
        {
            return None; // empate: ninguno domina
        }
        let form = self.typo_form(&best.key, typed)?;
        keeps_accents(&typed_accents, &form).then_some(form)
    }

    /// Sugerencias para el ciclo del atajo: reglas laxas, hasta [`MAX_CYCLE`].
    pub fn typo_suggestions(&self, typed: &str) -> Vec<String> {
        self.suggestions(typed, true)
    }

    /// Como [`Dictionary::typo_suggestions`] sin la distancia 2 (≈ 0,3 ms en vez de ≈ 11 ms):
    /// para lo que se calcula en cada palabra que se escribe (las preguntas de la píldora).
    pub fn typo_suggestions_quick(&self, typed: &str) -> Vec<String> {
        self.suggestions(typed, false)
    }

    fn suggestions(&self, typed: &str, deep: bool) -> Vec<String> {
        let key = strip_accents(&typed.to_lowercase());
        if key.chars().count() < 3 || !typed.chars().all(char::is_alphabetic) {
            return Vec::new();
        }
        let mut out: Vec<String> = Vec::new();
        for c in self.candidates(typed, true) {
            if c.rank > SUGGEST_MAX_RANK {
                continue;
            }
            let form = match self.lookup(&c.key) {
                Lookup::Unambiguous(f) => f,
                _ => c.key.clone(),
            };
            let form = match_case(typed, &form);
            if !out.contains(&form) {
                out.push(form);
            }
            if out.len() == MAX_CYCLE {
                break;
            }
        }
        // Distancia 2 (S21m): solo si la 1 no dio nada, solo para sugerir (nunca autocorrige) y
        // solo en palabras de 6+ letras, donde dos errores son verosímiles y no todo está a 2.
        if deep && out.is_empty() && key.chars().count() >= 6 {
            out = self.distance_two(typed, &key);
        }
        out
    }

    /// Candidatos a dos errores (S21m): inserción, omisión, sustitución o transposición, como
    /// en Damerau-Levenshtein. Se buscan en el `fst` con un autómata de Levenshtein (la palabra
    /// y sus transposiciones, que el autómata cuenta como dos cambios), se miden con la
    /// distancia exacta y se ordenan por (distancia, frecuencia). Sin recorrer el diccionario.
    fn distance_two(&self, typed: &str, key: &str) -> Vec<String> {
        const CAP: usize = 4_000;
        let chars: Vec<char> = key.chars().collect();
        let mut seeds: Vec<(String, u32)> = vec![(key.to_string(), 2)];
        for i in 0..chars.len().saturating_sub(1) {
            if chars[i] != chars[i + 1] {
                let mut v = chars.clone();
                v.swap(i, i + 1);
                seeds.push((v.into_iter().collect(), 1));
            }
        }
        let mut found: BTreeMap<String, (u8, u16)> = BTreeMap::new();
        for (seed, d) in &seeds {
            for cand in self.index.fuzzy(seed, *d, CAP) {
                if cand == key || found.contains_key(&cand) {
                    continue;
                }
                let dist = osa_distance(&chars, &cand.chars().collect::<Vec<_>>());
                if dist > 2 {
                    continue;
                }
                if let Some(rank) = self.key_rank(&cand)
                    && rank <= AUTO_MAX_RANK
                {
                    found.insert(cand, (dist as u8, rank));
                }
            }
        }
        let mut v: Vec<(u8, u16, String)> =
            found.into_iter().map(|(k, (d, r))| (d, r, k)).collect();
        v.sort();
        v.into_iter()
            .take(MAX_CYCLE)
            .map(|(_, _, k)| {
                let form = match self.lookup(&k) {
                    Lookup::Unambiguous(f) => f,
                    _ => k,
                };
                match_case(typed, &form)
            })
            .collect()
    }
}

/// Distancia de Damerau-Levenshtein restringida (transposición de dos letras contiguas = 1).
fn osa_distance(a: &[char], b: &[char]) -> usize {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[n][m]
}

#[cfg(test)]
mod tests {
    use crate::{Dictionary, Form};

    fn dict() -> Dictionary {
        let f = |t: &str, r: u16| Form {
            text: t.into(),
            rank: r,
        };
        let mut entries = vec![
            ("hola".to_string(), vec![f("hola", 300)]),
            ("trabajo".to_string(), vec![f("trabajo", 400)]),
            (
                "porque".to_string(),
                vec![f("porque", 50), f("porqué", 3000)],
            ),
            ("rara".to_string(), vec![f("rara", 30_000)]),
            ("casa".to_string(), vec![f("casa", 100)]),
            ("cosa".to_string(), vec![f("cosa", 110)]),
            ("pagina".to_string(), vec![f("página", 800)]),
            ("que".to_string(), vec![f("que", 1)]),
        ];
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Dictionary::from_entries(entries).unwrap()
    }

    #[test]
    fn corrige_transposiciones_duplicados_y_omisiones() {
        let d = dict();
        assert_eq!(d.typo_fix("hoal").as_deref(), Some("hola"));
        assert_eq!(d.typo_fix("Hoal").as_deref(), Some("Hola"));
        assert_eq!(d.typo_fix("tarbajo").as_deref(), Some("trabajo"));
        assert_eq!(d.typo_fix("trabjo").as_deref(), Some("trabajo"));
        assert_eq!(d.typo_fix("trabajjo").as_deref(), Some("trabajo"));
        assert_eq!(d.typo_fix("porqeu").as_deref(), Some("porque"));
    }

    #[test]
    fn restaura_la_tilde_de_la_forma_final() {
        assert_eq!(dict().typo_fix("paigna").as_deref(), Some("página"));
    }

    #[test]
    fn no_corrige_con_poca_confianza() {
        let d = dict();
        assert_eq!(d.typo_fix("casu"), None, "dos candidatos próximos: empate");
        assert_eq!(
            d.typo_fix("rarq"),
            None,
            "4 letras y candidato poco frecuente"
        );
        assert_eq!(d.typo_fix("qe"), None, "demasiado corta");
        assert_eq!(d.typo_fix("hola"), None, "ya es válida");
        assert_eq!(d.typo_fix("Hoal"), Some("Hola".into()));
        assert_eq!(d.typo_fix("HOAL"), None, "mayúsculas: no se toca");
        assert_eq!(d.typo_fix("hoal2"), None);
        assert_eq!(
            d.typo_fix("hóal"),
            None,
            "tilde tecleada que la forma final pierde"
        );
        assert_eq!(
            d.typo_fix("páigna").as_deref(),
            Some("página"),
            "la forma final conserva la tilde tecleada"
        );
        assert_eq!(
            d.typo_fix("óigna"),
            None,
            "la tilde tecleada no está en la forma final"
        );
    }

    #[test]
    fn tres_letras_solo_la_lista_curada_y_no_tocar() {
        let d = dict();
        assert_eq!(d.typo_fix("qeu").as_deref(), Some("que"));
        assert_eq!(d.typo_fix("lso").as_deref(), Some("los"));
        assert_eq!(d.typo_fix("xyz"), None);
        assert_eq!(d.typo_fix("github"), None);
    }

    #[test]
    fn el_margen_extra_no_cambia_lo_inequivoco() {
        let d = dict();
        // Con un solo candidato no hay segundo contra quien medir el margen.
        for extra in [-3.0, 0.0, 5.0] {
            assert_eq!(d.typo_fix_with("hoal", extra).as_deref(), Some("hola"));
        }
        assert_eq!(d.typo_fix("hoal"), d.typo_fix_with("hoal", 0.0));
        // Las reglas de longitud y rango siguen mandando aunque el margen se afloje.
        assert_eq!(d.typo_fix_with("casu", -99.0), None);
    }

    #[test]
    fn la_distancia_2_solo_sugiere() {
        let d = dict();
        // `trbaajoo`: transposición y letra repetida a la vez → `trabajo`.
        assert_eq!(d.typo_fix("trbaajoo"), None, "nunca se autocorrige");
        assert_eq!(
            d.typo_suggestions("trbaajoo").first().map(String::as_str),
            Some("trabajo")
        );
        // Palabras cortas: no se adivina a dos errores.
        assert!(d.typo_suggestions("hlao").is_empty() || d.typo_suggestions("hlao")[0] == "hola");
    }

    #[test]
    fn palabras_pegadas_valen_dos_palabras() {
        let d = dict();
        assert_eq!(d.typo_fix("porfavor").as_deref(), Some("por favor"));
        assert_eq!(d.typo_fix("Porfavor").as_deref(), Some("Por favor"));
        assert_eq!(d.typo_fix("atravez").as_deref(), Some("a través"));
        assert_eq!(d.typo_fix("PORFAVOR"), None, "mayúsculas: no se toca");
        assert_eq!(d.typo_fix("porfavor1"), None);
    }

    #[test]
    fn confusiones_de_grafemas() {
        let d = dict();
        assert_eq!(d.typo_fix("pajina").as_deref(), Some("página"));
        assert_eq!(d.typo_fix("kasa"), None, "4 letras: demasiado corta");
        let v = super::spelling_variants("hacer");
        assert!(v.contains(&"aser".to_string()) || v.contains(&"acer".to_string()));
        assert!(super::spelling_variants("vaca").contains(&"baca".to_string()));
        assert!(super::spelling_variants("aser").contains(&"haser".to_string()));
    }

    #[test]
    fn sugerencias_laxas_para_el_ciclo() {
        let s = dict().typo_suggestions("qeu");
        assert_eq!(s.first().map(String::as_str), Some("que"));
        assert!(dict().typo_suggestions("zz").is_empty());
    }
}
