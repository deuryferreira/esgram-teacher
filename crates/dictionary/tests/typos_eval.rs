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

// ---------------------------------------------------------------------------------------------
// Evaluador v2 (S21a): mezcla realista de errores, matriz clase × longitud, palabras con tilde en
// el origen y un conjunto negativo de palabras válidas que el léxico no trae.
// ---------------------------------------------------------------------------------------------

const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjklñ", "zxcvbnm"];

/// Vecinas de teclado (misma fila y filas contiguas), como en `typos.rs`.
fn neighbors(c: char) -> Vec<char> {
    let rows: Vec<Vec<char>> = ROWS.iter().map(|r| r.chars().collect()).collect();
    let mut out = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        let Some(col) = row.iter().position(|&k| k == c) else {
            continue;
        };
        let (r, col) = (r as isize, col as isize);
        for (rr, cc) in [
            (r, col - 1),
            (r, col + 1),
            (r - 1, col),
            (r - 1, col + 1),
            (r + 1, col - 1),
            (r + 1, col),
        ] {
            if rr >= 0
                && cc >= 0
                && let Some(k) = rows.get(rr as usize).and_then(|row| row.get(cc as usize))
            {
                out.push(*k);
            }
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Substitute,
    Omission,
    Extra,
    Transpose,
    Duplicate,
}

const KINDS: [Kind; 5] = [
    Kind::Substitute,
    Kind::Omission,
    Kind::Extra,
    Kind::Transpose,
    Kind::Duplicate,
];

/// Pesos de la mezcla (suman 100): sustitución 35, omisión 25, inserción 20, transposición 10,
/// duplicado 10.
fn pick_kind(rng: &mut Lcg) -> Kind {
    match rng.next(100) {
        0..35 => Kind::Substitute,
        35..60 => Kind::Omission,
        60..80 => Kind::Extra,
        80..90 => Kind::Transpose,
        _ => Kind::Duplicate,
    }
}

/// Aplica un error de la clase dada; `None` si no se puede (p. ej. sin vecinas).
fn corrupt(chars: &[char], kind: Kind, rng: &mut Lcg) -> Option<String> {
    let mut v = chars.to_vec();
    let i = rng.next(chars.len() - 1);
    let key = |c: char| strip_accents(&c.to_string()).chars().next().unwrap_or(c);
    match kind {
        Kind::Transpose => v.swap(i, i + 1),
        Kind::Duplicate => v.insert(i, chars[i]),
        Kind::Omission => {
            v.remove(i);
        }
        Kind::Substitute => {
            let n = neighbors(key(chars[i]));
            if n.is_empty() {
                return None;
            }
            v[i] = n[rng.next(n.len())];
        }
        Kind::Extra => {
            let n = neighbors(key(chars[i]));
            if n.is_empty() {
                return None;
            }
            v.insert(i + 1, n[rng.next(n.len())]);
        }
    }
    Some(v.into_iter().collect())
}

fn bucket(len: usize) -> usize {
    match len {
        0..=4 => 0,
        5 => 1,
        6 => 2,
        _ => 3,
    }
}
const BUCKETS: [&str; 4] = ["4", "5", "6", "7+"];

#[derive(Default, Clone, Copy)]
struct Cell {
    made: u32,
    ok: u32,
    bad: u32,
}

impl Cell {
    fn precision(self) -> f64 {
        f64::from(self.ok) / f64::from((self.ok + self.bad).max(1))
    }
    fn coverage(self) -> f64 {
        f64::from(self.ok) / f64::from(self.made.max(1))
    }
}

#[test]
fn evaluador_v2_matriz_por_clase_y_longitud() {
    let Some((dict, words)) = load() else {
        eprintln!("AVISO: faltan los datos de data/build; evaluación omitida");
        return;
    };
    let mut rng = Lcg(2121);
    // [clase][longitud]; y, aparte, las palabras origen con tilde.
    let mut grid = [[Cell::default(); 4]; 5];
    let mut accented = Cell::default();
    let mut total = Cell::default();
    for w in words
        .iter()
        .take(20_000)
        .filter(|w| w.chars().count() >= 4 && w.chars().all(char::is_alphabetic))
        .filter(|w| w.to_lowercase() == **w)
    {
        let chars: Vec<char> = w.chars().collect();
        let kind = pick_kind(&mut rng);
        let Some(typo) = corrupt(&chars, kind, &mut rng) else {
            continue;
        };
        if typo == *w || typo.is_empty() || dict.forms(&typo).iter().any(|f| f.text == typo) {
            continue; // el «error» es otra palabra válida: no es un typo
        }
        let has_accent = chars
            .iter()
            .any(|c| strip_accents(&c.to_string()) != c.to_string());
        let hit = dict.typo_fix(&typo);
        let good = hit
            .as_ref()
            .is_some_and(|f| strip_accents(&f.to_lowercase()) == strip_accents(w));
        let mut cells = vec![&mut total];
        if has_accent {
            cells.push(&mut accented);
        }
        for c in cells {
            c.made += 1;
            match (&hit, good) {
                (Some(_), true) => c.ok += 1,
                (Some(_), false) => c.bad += 1,
                _ => {}
            }
        }
        let cell = &mut grid[KINDS.iter().position(|k| *k == kind).unwrap()][bucket(chars.len())];
        cell.made += 1;
        match (&hit, good) {
            (Some(_), true) => cell.ok += 1,
            (Some(f), false) => {
                cell.bad += 1;
                if std::env::var_os("TYPO_DEBUG").is_some() {
                    eprintln!("MAL {kind:?} {w} -> {typo} -> {f}");
                }
            }
            _ => {}
        }
    }

    eprintln!("typos v2: precisión% / cobertura% (generados) por clase × longitud");
    eprintln!("{:<11}{:>20}{:>20}{:>20}{:>20}", "", "4", "5", "6", "7+");
    for (k, row) in KINDS.iter().zip(grid.iter()) {
        let cols: Vec<String> = row
            .iter()
            .map(|c| {
                let prec = if c.ok + c.bad == 0 {
                    "    -".to_string()
                } else {
                    format!("{:>5.1}", c.precision() * 100.0)
                };
                format!(
                    "{prec}/{:>5.1} ({:>4}, mal {:>2})",
                    c.coverage() * 100.0,
                    c.made,
                    c.bad
                )
            })
            .collect();
        eprintln!("{:<11}{}", format!("{k:?}"), cols.join(" "));
    }
    eprintln!(
        "global: {} generados · precisión {:.2}% · cobertura {:.1}% · errores {}",
        total.made,
        total.precision() * 100.0,
        total.coverage() * 100.0,
        total.bad
    );
    eprintln!(
        "origen con tilde: {} generados · precisión {:.2}% · cobertura {:.1}%",
        accented.made,
        accented.precision() * 100.0,
        accented.coverage() * 100.0
    );
    let _ = BUCKETS;

    assert!(
        total.precision() >= 0.99,
        "precisión global {}",
        total.precision()
    );
    for (k, row) in KINDS.iter().zip(grid.iter()) {
        let all = row.iter().fold(Cell::default(), |a, c| Cell {
            made: a.made + c.made,
            ok: a.ok + c.ok,
            bad: a.bad + c.bad,
        });
        // Suelo = línea base medida en S21a (Omission 97,9 %). La meta de 98,5 % por clase es de
        // S21d (puntuación por clase de error); sube este suelo cuando se logre.
        if all.ok + all.bad >= 50 {
            assert!(
                all.precision() >= 0.975,
                "{k:?}: precisión {}",
                all.precision()
            );
        }
    }
}

#[test]
fn negativos_palabras_validas_fuera_del_lexico_no_se_tocan() {
    let Some((dict, _)) = load() else {
        eprintln!("AVISO: faltan los datos de data/build; evaluación omitida");
        return;
    };
    let list = std::fs::read_to_string(repo("data/es-419/typos_neg.txt")).unwrap();
    let words: Vec<&str> = list
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let touched: Vec<String> = words
        .iter()
        .filter_map(|w| dict.typo_fix(w).map(|f| format!("{w} -> {f}")))
        .collect();
    eprintln!(
        "negativos: {} palabras · tocadas {} {touched:?}",
        words.len(),
        touched.len()
    );
    let max = (words.len() as f64 * 0.003).floor() as usize;
    assert!(
        touched.len() <= max,
        "{} tocadas (máx. {max}): {touched:?}",
        touched.len()
    );
}
