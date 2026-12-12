//! Errores de tecleo a distancia 1 (S14). Sin índices nuevos: se generan las variantes de la
//! palabra y se consultan en el `fst` existente (cada consulta cuesta menos de 1 µs).
//!
//! Todo se compara sobre la clave (minúscula, sin tildes); la forma final sale de pasar el
//! candidato por [`Dictionary::lookup`], como si el usuario lo hubiera escrito bien.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{Dictionary, Lookup, MAX_CYCLE, NO_RANK, match_case, strip_accents};

const TYPOS_TSV: &str = include_str!("../../../data/es-419/typos.tsv");
const NO_TOCAR: &str = include_str!("../../../data/es-419/typos_no_tocar.txt");

/// Reglas de confianza de la autocorrección (fijadas por el test de oro).
pub const AUTO_MAX_RANK: u16 = 20_000;
pub const AUTO_MAX_RANK_4: u16 = 5_000;
/// El mejor candidato debe ser ≥ 20 veces más frecuente que el segundo (rango ≈ 1/frecuencia).
pub const DOMINANCE: u32 = 20;
/// Las sugerencias del ciclo son más laxas.
pub const SUGGEST_MAX_RANK: u16 = 50_000;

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
}

impl Class {
    /// Longitud mínima de la palabra para autocorregir esta clase.
    fn min_len(self) -> usize {
        match self {
            Class::Transpose | Class::Duplicate => 4,
            Class::Substitute => 5,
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

/// Datos fijos del módulo: typos de 3 letras y palabras que no se tocan.
#[derive(Debug)]
pub struct TypoData {
    short: HashMap<String, String>,
    no_tocar: HashSet<String>,
}

impl Default for TypoData {
    fn default() -> Self {
        let short = TYPOS_TSV
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .filter_map(|l| l.split_once('\t'))
            .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
            .collect();
        let no_tocar = NO_TOCAR
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect();
        Self { short, no_tocar }
    }
}

struct Cand {
    key: String,
    rank: u16,
    class: Class,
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

    fn candidates(&self, typed: &str, lax: bool) -> Vec<Cand> {
        let key = strip_accents(&typed.to_lowercase());
        let chars: Vec<char> = key.chars().collect();
        let mut best: BTreeMap<String, Cand> = BTreeMap::new();
        for (text, class) in variants(&chars, lax) {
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

    /// Autocorrección de un typo: solo con muy alta confianza (ver las constantes del módulo).
    /// El llamador debe haber comprobado que la palabra es desconocida y no es de nadie.
    pub fn typo_fix(&self, typed: &str) -> Option<String> {
        let key = strip_accents(&typed.to_lowercase());
        if key != typed.to_lowercase() {
            return None; // lleva tildes tecleadas por el usuario: lo que quiso es suyo
        }
        if !typed.chars().all(char::is_alphabetic)
            || typed.chars().skip(1).any(char::is_uppercase)
            || self.typos.no_tocar.contains(&key)
            || self.index.get(&key).is_some()
        {
            return None;
        }
        let n = key.chars().count();
        if n == 3 {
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
        let cands: Vec<Cand> = self
            .candidates(typed, false)
            .into_iter()
            .filter(|c| c.rank <= max_rank)
            .collect();
        let best = cands.first()?;
        if n < best.class.min_len() {
            return None;
        }
        if let Some(second) = cands.get(1)
            && u32::from(second.rank) + 1 < DOMINANCE * (u32::from(best.rank) + 1)
        {
            return None; // empate: ninguno domina
        }
        self.typo_form(&best.key, typed)
    }

    /// Sugerencias para el ciclo del atajo: reglas laxas, hasta [`MAX_CYCLE`].
    pub fn typo_suggestions(&self, typed: &str) -> Vec<String> {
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
        out
    }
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
        assert_eq!(d.typo_fix("hóal"), None, "con tilde tecleada");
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
    fn sugerencias_laxas_para_el_ciclo() {
        let s = dict().typo_suggestions("qeu");
        assert_eq!(s.first().map(String::as_str), Some("que"));
        assert!(dict().typo_suggestions("zz").is_empty());
    }
}
