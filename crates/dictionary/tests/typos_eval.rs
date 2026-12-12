//! Evaluación de la corrección de typos (S14) contra el diccionario real: genera errores
//! sintéticos de las palabras más frecuentes y mide precisión y cobertura. Se omite (con aviso)
//! si faltan `data/build/es-419.esgdict` o `data/build/es_50k.txt`.

use std::path::PathBuf;

use esgram_dictionary::{Dictionary, Names, Overrides, strip_accents};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// Generador congruencial lineal: determinista y sin dependencias.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }
}

fn load() -> Option<(Dictionary, Vec<String>)> {
    let dict = Dictionary::load(repo("data/build/es-419.esgdict"))
        .ok()?
        .with_overrides(Overrides::builtin_es_419())
        .with_names(Names::builtin_es_419());
    let words = std::fs::read_to_string(repo("data/build/es_50k.txt")).ok()?;
    let words = words
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_string)
        .collect();
    Some((dict, words))
}

#[test]
fn precision_y_no_tocar_con_el_diccionario_real() {
    let Some((dict, words)) = load() else {
        eprintln!("AVISO: faltan los datos de data/build; evaluación omitida");
        return;
    };
    let mut rng = Lcg(42);
    let (mut made, mut fixed_ok, mut fixed_bad, mut tried) = (0, 0, 0, 0);
    for w in words
        .iter()
        .take(20_000)
        .filter(|w| w.chars().count() >= 5 && w.chars().all(char::is_alphabetic))
        .filter(|w| w.to_lowercase() == **w)
    {
        let chars: Vec<char> = w.chars().collect();
        let mut v = chars.clone();
        let i = rng.next(chars.len() - 1);
        match rng.next(3) {
            0 => v.swap(i, i + 1),
            1 => v.insert(i, chars[i]),
            _ => {
                v.remove(i);
            }
        }
        let typo: String = v.into_iter().collect();
        if typo == *w || dict.forms(&typo).iter().any(|f| f.text == typo) {
            continue; // el «error» es otra palabra válida: no es un typo
        }
        tried += 1;
        let _ = made;
        made += 1;
        match dict.typo_fix(&typo) {
            Some(f) if strip_accents(&f.to_lowercase()) == strip_accents(w) => fixed_ok += 1,
            Some(f) => {
                fixed_bad += 1;
                if std::env::var_os("TYPO_DEBUG").is_some() {
                    eprintln!("MAL {w} -> {typo} -> {f}");
                }
            }
            None => {}
        }
    }
    let precision = f64::from(fixed_ok) / f64::from((fixed_ok + fixed_bad).max(1));
    let coverage = f64::from(fixed_ok) / f64::from(tried.max(1));
    eprintln!(
        "typos: {tried} generados · acierta {fixed_ok} · se equivoca {fixed_bad} · precisión {:.2}% · cobertura {:.1}%",
        precision * 100.0,
        coverage * 100.0
    );
    assert!(precision >= 0.99, "precisión {precision}");
    assert!(coverage >= 0.40, "cobertura {coverage}");

    // Lo que ya es válido, o es de nadie más, no se toca.
    let untouched = words
        .iter()
        .take(5_000)
        .filter(|w| {
            let r = dict.typo_fix(w);
            if r.is_some() && std::env::var_os("TYPO_DEBUG").is_some() {
                eprintln!("TOCADA {w} -> {r:?}");
            }
            r.is_some()
        })
        .count();
    // Solo nombres y marcas extranjeros que RLA-ES no trae (bobby, clark…): el motor además
    // exige minúscula, así que en la práctica no los toca a mitad de oración.
    assert!(untouched <= 15, "{untouched} palabras frecuentes tocadas");
}
