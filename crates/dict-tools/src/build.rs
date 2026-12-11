//! `esgram-dict build`: expande RLA-ES, le añade frecuencias y escribe el índice `.esgdict`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Instant;

use esgram_dictionary::esgdict::{self, Form, NO_RANK};
use esgram_dictionary::strip_accents;
use sha2::{Digest, Sha256};

use crate::hunspell::Hunspell;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Rango (0 = más frecuente) de cada palabra de la lista de frecuencias.
/// Formato de línea: `palabra conteo`. Se conserva la primera aparición.
pub fn parse_frequencies(text: &str) -> HashMap<String, u16> {
    let mut ranks = HashMap::new();
    for (i, line) in text.lines().enumerate() {
        let Some(word) = line.split_whitespace().next() else {
            continue;
        };
        let rank = u16::try_from(i).unwrap_or(NO_RANK - 1).min(NO_RANK - 1);
        ranks.entry(word.to_lowercase()).or_insert(rank);
    }
    ranks
}

/// Convierte formas válidas en entradas ordenadas `(clave sin tildes, formas por frecuencia)`.
///
/// - Se descartan las formas con caracteres que no son letras: el motor nunca las vería como palabra.
/// - Si existe la variante minúscula se prefiere sobre `Capitalizada`; si solo existe la
///   capitalizada (nombre propio, `México`) se conserva tal cual.
pub fn build_entries(
    valid_forms: impl IntoIterator<Item = String>,
    ranks: &HashMap<String, u16>,
) -> Vec<(String, Vec<Form>)> {
    // clave → (forma en minúsculas → ¿existe exactamente así?, mejor variante con mayúscula)
    #[derive(Default)]
    struct Variants {
        lowercase: bool,
        capitalized: BTreeSet<String>,
    }
    let mut grouped: BTreeMap<String, BTreeMap<String, Variants>> = BTreeMap::new();

    for form in valid_forms {
        if form.is_empty() || !form.chars().all(char::is_alphabetic) {
            continue;
        }
        let lower = form.to_lowercase();
        let key = strip_accents(&lower);
        let variants = grouped
            .entry(key)
            .or_default()
            .entry(lower.clone())
            .or_default();
        if form == lower {
            variants.lowercase = true;
        } else {
            variants.capitalized.insert(form);
        }
    }

    grouped
        .into_iter()
        .map(|(key, by_lower)| {
            let mut forms: Vec<Form> = by_lower
                .into_iter()
                .map(|(lower, v)| {
                    let text = if v.lowercase {
                        lower.clone()
                    } else {
                        v.capitalized
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| lower.clone())
                    };
                    Form {
                        text,
                        rank: ranks.get(&lower).copied().unwrap_or(NO_RANK),
                    }
                })
                .collect();
            forms.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.text.cmp(&b.text)));
            (key, forms)
        })
        .collect()
}

/// Construye `out` a partir de los datos descargados en `data/build/`.
pub fn run(root: &Path, out: &Path) -> Result<()> {
    let started = Instant::now();
    let dir = root.join("data/build");
    let aff = fs::read_to_string(dir.join("rla-es/es.aff"))
        .map_err(|e| format!("falta rla-es/es.aff (¿ejecutaste `esgram-dict fetch`?): {e}"))?;
    let dic = fs::read_to_string(dir.join("rla-es/es.dic"))?;
    let freq = fs::read_to_string(dir.join("es_50k.txt"))
        .map_err(|e| format!("falta es_50k.txt (¿ejecutaste `esgram-dict fetch`?): {e}"))?;

    let hunspell = Hunspell::parse(&aff, &dic)?;
    let mut valid = hunspell.expand_all();
    valid.sort_unstable();
    valid.dedup();
    let ranks = parse_frequencies(&freq);
    let entries = build_entries(valid, &ranks);

    let keys = entries.len();
    let forms: usize = entries.iter().map(|(_, f)| f.len()).sum();
    let bytes = esgdict::encode(entries)?;
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, &bytes)?;

    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    println!(
        "{}: {keys} claves · {forms} formas · {:.2} MB · sha256 {}… · {:.1?}",
        out.display(),
        bytes.len() as f64 / 1_048_576.0,
        &hash[..16],
        started.elapsed()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(forms: &[&str], freq: &str) -> Vec<(String, Vec<Form>)> {
        build_entries(
            forms.iter().map(|s| s.to_string()),
            &parse_frequencies(freq),
        )
    }

    #[test]
    fn agrupa_por_clave_sin_tildes_y_ordena_por_frecuencia() {
        let e = entries(&["esta", "está", "ésta"], "está 90\nesta 50\n");
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].0, "esta");
        let texts: Vec<_> = e[0].1.iter().map(|f| f.text.as_str()).collect();
        // está (rango 0), esta (rango 1), ésta (sin dato) al final.
        assert_eq!(texts, ["está", "esta", "ésta"]);
        assert_eq!(e[0].1[2].rank, NO_RANK);
    }

    #[test]
    fn prefiere_minuscula_y_conserva_nombres_propios() {
        let e = entries(&["Abad", "abad", "México"], "méxico 10\n");
        let abad = e.iter().find(|(k, _)| k == "abad").unwrap();
        assert_eq!(abad.1.len(), 1);
        assert_eq!(abad.1[0].text, "abad");
        let mexico = e.iter().find(|(k, _)| k == "mexico").unwrap();
        assert_eq!(mexico.1[0].text, "México");
        assert_eq!(mexico.1[0].rank, 0); // rango tomado de `méxico`
    }

    #[test]
    fn descarta_formas_que_no_son_solo_letras() {
        let e = entries(&["casa", "ex-alumno", "d'or", "a.m", ""], "");
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].0, "casa");
    }

    #[test]
    fn frecuencias_conservan_la_primera_aparicion() {
        let ranks = parse_frequencies("de 100\nque 90\nde 1\n");
        assert_eq!(ranks["de"], 0);
        assert_eq!(ranks["que"], 1);
    }

    #[test]
    fn salida_ordenada_y_valida_para_el_formato() {
        let e = entries(&["zeta", "acción", "casa", "camión"], "");
        let keys: Vec<_> = e.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["accion", "camion", "casa", "zeta"]);
        assert!(esgdict::encode(e).is_ok());
    }
}
