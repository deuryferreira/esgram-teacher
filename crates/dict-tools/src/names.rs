//! `names-fetch` y `names` (S12.5): lista curada de nombres y apellidos a partir de Wikidata (CC0).
//!
//! `names-fetch` (manual, con red) guarda un snapshot en `data/es-419/names/wikidata.tsv`;
//! `names` (determinista, sin red) lo convierte en `data/es-419/nombres.tsv`.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const ENDPOINT: &str = "https://query.wikidata.org/sparql";
const FAMILY: &str = "SELECT ?l WHERE { ?g wdt:P31 wd:Q101352; wdt:P407 wd:Q1321. \
    ?g rdfs:label ?l. FILTER(LANG(?l)=\"es\") } LIMIT 30000";
const GIVEN: &str = "SELECT ?l WHERE { VALUES ?t { wd:Q12308941 wd:Q11879590 wd:Q3409032 } \
    ?g wdt:P31 ?t; wdt:P407 wd:Q1321. ?g rdfs:label ?l. FILTER(LANG(?l)=\"es\") } LIMIT 30000";

fn snapshot_path(root: &Path) -> std::path::PathBuf {
    root.join("data/es-419/names/wikidata.tsv")
}

pub fn fetch(root: &Path) -> Result<()> {
    let mut rows = Vec::new();
    for (kind, query) in [("apellido", FAMILY), ("nombre", GIVEN)] {
        println!("[wikidata] consultando {kind}s (puede tardar un par de minutos)…");
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(180)))
            .user_agent("esgram-dict/0.1 (offline dictionary builder)")
            .build()
            .into();
        let mut resp = agent
            .get(ENDPOINT)
            .query("query", query)
            .header("Accept", "text/tab-separated-values")
            .call()?;
        let body = resp.body_mut().read_to_string()?;
        for line in body.lines().skip(1) {
            if let Some(label) = line.strip_prefix('"').and_then(|l| l.strip_suffix("\"@es")) {
                rows.push(format!("{kind}\t{label}"));
            }
        }
    }
    rows.sort();
    let text = format!(
        "# Snapshot de Wikidata (CC0) obtenido con `esgram-dict names-fetch`.\n\
         # kind<TAB>etiqueta en español; se conservan los duplicados (son «votos» de la forma).\n{}\n",
        rows.join("\n")
    );
    let path = snapshot_path(root);
    fs::create_dir_all(path.parent().ok_or("ruta inválida")?)?;
    fs::write(&path, text)?;
    println!("[wikidata] {} etiquetas en {}", rows.len(), path.display());
    Ok(())
}

pub fn build(root: &Path) -> Result<()> {
    let mut snapshot = fs::read_to_string(snapshot_path(root))?;
    if let Ok(extra) = fs::read_to_string(root.join("data/es-419/names/extra.tsv")) {
        snapshot.push('\n');
        snapshot.push_str(&extra);
    }
    let text = convert(&snapshot);
    let out = root.join("data/es-419/nombres.tsv");
    fs::write(&out, &text)?;
    println!(
        "{} entradas en {}",
        text.lines().filter(|l| !l.starts_with('#')).count(),
        out.display()
    );
    Ok(())
}

fn strip(word: &str) -> String {
    esgram_dictionary::strip_accents(&word.to_lowercase())
}

/// Una etiqueta válida: una sola palabra, inicial mayúscula y el resto minúsculas.
fn plausible(label: &str) -> bool {
    let n = label.chars().count();
    let mut it = label.chars();
    (3..=20).contains(&n)
        && it.next().is_some_and(char::is_uppercase)
        && it.all(|c| c.is_alphabetic() && c.is_lowercase())
}

/// Snapshot → `nombres.tsv`. Determinista: ordenado y con desempates por votos y alfabeto.
pub fn convert(snapshot: &str) -> String {
    // clave → forma → votos; y claves cuya forma sin tilde existe como nombre.
    let mut accented: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
    let mut bare = std::collections::BTreeSet::new();
    for line in snapshot.lines() {
        let Some((_, label)) = line.split_once('\t') else {
            continue;
        };
        if line.starts_with('#') || !plausible(label) {
            continue;
        }
        let key = strip(label);
        if label.to_lowercase() == key {
            bare.insert(key);
        } else {
            *accented
                .entry(key)
                .or_default()
                .entry(label.to_string())
                .or_default() += 1;
        }
    }
    let mut out = String::from(
        "# Nombres y apellidos con tilde (clave sin tilde, forma, modo). Generado por\n\
         # `esgram-dict names` a partir de data/es-419/names/wikidata.tsv (Wikidata, CC0).\n\
         # `ciclo`: la forma sin tilde también existe como nombre (Oscar/Óscar): solo ciclo.\n",
    );
    for (key, forms) in &accented {
        let (form, _) = forms
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
            .expect("al menos una forma");
        let mode = if bare.contains(key) { "ciclo" } else { "auto" };
        out.push_str(&format!("{key}\t{form}\t{mode}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convierte_filtra_y_es_determinista() {
        let snap = "# c\nnombre\tJosé\napellido\tPérez\nnombre\tÓscar\nnombre\tOscar\n\
                    nombre\tJosé\nnombre\tAna María\nnombre\tO'Brien\nnombre\tANA\nnombre\tÁl\n";
        let a = convert(snap);
        assert_eq!(a, convert(snap));
        assert!(a.contains("jose\tJosé\tauto"));
        assert!(a.contains("perez\tPérez\tauto"));
        assert!(a.contains("oscar\tÓscar\tciclo"));
        assert!(!a.contains("ana") && !a.contains("brien"));
    }

    #[test]
    fn el_resultado_lo_acepta_el_parser() {
        let a = convert("nombre\tJosé\napellido\tDíaz\n");
        assert!(esgram_dictionary::names::Names::parse_curated(&a).is_ok());
    }
}
