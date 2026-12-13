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
            (None, _) if std::env::var_os("TYPO_MISS").is_some() && chars.len() >= 7 => {
                eprintln!("MISS {kind:?} {w} -> {typo}");
            }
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

// ---------------------------------------------------------------------------------------------
// Errores ortográficos del español (S21e): confusiones de grafemas sobre las 20 000 palabras
// más frecuentes. Una confusión por palabra, en una posición al azar donde aplique.
// ---------------------------------------------------------------------------------------------

/// (nombre, grafema correcto, error, ¿solo ante e/i?)
const CONFUSIONS: &[(&str, &str, &str, bool)] = &[
    ("b→v", "b", "v", false),
    ("v→b", "v", "b", false),
    ("c→s (ce/ci)", "c", "s", true),
    ("s→c (se/si)", "s", "c", true),
    ("z→s", "z", "s", false),
    ("ll→y", "ll", "y", false),
    ("y→ll", "y", "ll", false),
    ("g→j (ge/gi)", "g", "j", true),
    ("j→g (je/ji)", "j", "g", true),
    ("qu→k", "qu", "k", false),
    ("c→k", "c", "k", false),
    ("h muda", "h", "", false),
    ("rr→r", "rr", "r", false),
    ("x→s", "x", "s", false),
];

/// Todas las posiciones (índice de byte) donde aplica la confusión.
fn positions(word: &str, from: &str, front_vowel: bool) -> Vec<usize> {
    word.match_indices(from)
        .map(|(i, _)| i)
        .filter(|&i| {
            !front_vowel
                || word[i + from.len()..]
                    .chars()
                    .next()
                    .is_some_and(|c| "eiéí".contains(c))
        })
        .collect()
}

#[test]
fn evaluador_ortografia_fonetica() {
    let Some((dict, words)) = load() else {
        eprintln!("AVISO: faltan los datos de data/build; evaluación omitida");
        return;
    };
    let mut rng = Lcg(77);
    let mut by = vec![Cell::default(); CONFUSIONS.len() + 1]; // +1: «h añadida»
    let mut total = Cell::default();
    for w in words
        .iter()
        .take(20_000)
        .filter(|w| w.chars().count() >= 5 && w.chars().all(char::is_alphabetic))
        .filter(|w| w.to_lowercase() == **w)
    {
        // Elige una confusión que aplique.
        let n = CONFUSIONS.len() + 1;
        let start = rng.next(n);
        let mut done = None;
        for k in 0..n {
            let idx = (start + k) % n;
            if idx == CONFUSIONS.len() {
                // h añadida ante una vocal inicial.
                if w.starts_with(|c| "aeiou".contains(c)) {
                    done = Some((idx, format!("h{w}")));
                    break;
                }
                continue;
            }
            let (_, from, to, fv) = CONFUSIONS[idx];
            let pos = positions(w, from, fv);
            if pos.is_empty() {
                continue;
            }
            let i = pos[rng.next(pos.len())];
            done = Some((idx, format!("{}{}{}", &w[..i], to, &w[i + from.len()..])));
            break;
        }
        let Some((idx, typo)) = done else { continue };
        if typo == *w || dict.forms(&typo).iter().any(|f| f.text == typo) {
            continue; // el «error» es otra palabra válida
        }
        let hit = dict.typo_fix(&typo);
        let good = hit
            .as_ref()
            .is_some_and(|f| strip_accents(&f.to_lowercase()) == strip_accents(w));
        for c in [&mut by[idx], &mut total] {
            c.made += 1;
            match (&hit, good) {
                (Some(_), true) => c.ok += 1,
                (Some(_), false) => c.bad += 1,
                _ => {}
            }
        }
        if let (Some(f), false) = (&hit, good)
            && std::env::var_os("TYPO_DEBUG").is_some()
        {
            eprintln!("MAL ORTO {w} -> {typo} -> {f}");
        }
    }
    eprintln!("ortografía: precisión% / cobertura% (generados, mal) por confusión");
    for (i, c) in by.iter().enumerate() {
        let name = CONFUSIONS.get(i).map_or("h añadida", |c| c.0);
        eprintln!(
            "  {name:<14} {:>5.1} / {:>5.1}  ({:>4}, mal {:>2})",
            c.precision() * 100.0,
            c.coverage() * 100.0,
            c.made,
            c.bad
        );
    }
    eprintln!(
        "ortografía global: {} generados · precisión {:.2}% · cobertura {:.1}% · errores {}",
        total.made,
        total.precision() * 100.0,
        total.coverage() * 100.0,
        total.bad
    );
    assert!(
        total.precision() >= 0.99,
        "precisión ortográfica {}",
        total.precision()
    );
}

#[test]
fn la_enie_no_cambia_palabras_frecuentes_validas() {
    let Some((dict, words)) = load() else {
        eprintln!("AVISO: faltan los datos de data/build; evaluación omitida");
        return;
    };
    let changed: Vec<String> = words
        .iter()
        .take(20_000)
        .filter(|w| w.contains('n') && !w.contains('ñ'))
        .filter_map(|w| match dict.lookup(w) {
            esgram_dictionary::Lookup::Unambiguous(f) if f.contains('ñ') => {
                Some(format!("{w} -> {f}"))
            }
            _ => None,
        })
        .collect();
    eprintln!(
        "palabras frecuentes con n que pasan a ñ: {} {changed:?}",
        changed.len()
    );
    assert!(changed.len() <= 25, "demasiados cambios a ñ: {changed:?}");
}

/// Herramienta de curación (S21g): `cargo test -p esgram-dictionary --test typos_eval
/// candidatos_de_3_letras -- --ignored --nocapture` imprime errores de las palabras de 3 letras
/// más frecuentes (transposición o letra vecina) que no son palabras y apuntan a una sola.
#[test]
#[ignore = "herramienta de curación, no una prueba"]
fn candidatos_de_3_letras() {
    let Some((dict, words)) = load() else {
        return;
    };
    let top: Vec<&String> = words
        .iter()
        .take(2_000)
        .filter(|w| w.chars().count() == 3 && w.chars().all(char::is_alphabetic))
        .take(80)
        .collect();
    let mut lines = Vec::new();
    for w in &top {
        let chars: Vec<char> = w.chars().collect();
        let mut typos: Vec<String> = Vec::new();
        for i in 0..2 {
            let mut v = chars.clone();
            v.swap(i, i + 1);
            typos.push(v.into_iter().collect());
        }
        for i in 0..3 {
            for n in neighbors(chars[i]) {
                let mut v = chars.clone();
                v[i] = n;
                typos.push(v.into_iter().collect());
            }
        }
        for t in typos {
            if t == **w || !dict.forms(&t).is_empty() {
                continue;
            }
            // ¿Apunta a otra palabra frecuente de 3 letras también?
            let rivals = top
                .iter()
                .filter(|o| o.as_str() != w.as_str())
                .filter(|o| {
                    let (a, b): (Vec<char>, Vec<char>) = (t.chars().collect(), o.chars().collect());
                    a.iter().zip(&b).filter(|(x, y)| x != y).count() <= 1
                        || (a[0] == b[1] && a[1] == b[0] && a[2] == b[2])
                        || (a[1] == b[2] && a[2] == b[1] && a[0] == b[0])
                })
                .count();
            if rivals == 0 {
                lines.push(format!("{t}\t{w}"));
            }
        }
    }
    eprintln!("{}", lines.join("\n"));
}

#[test]
#[ignore = "herramienta de curación, no una prueba"]
fn pegadas_en_el_lexico() {
    let Some((dict, _)) = load() else {
        return;
    };
    for w in [
        "aveces",
        "osea",
        "porfavor",
        "enserio",
        "talvez",
        "sinembargo",
        "apesar",
        "deveras",
        "almenos",
        "atravez",
        "nose",
        "ahorita",
        "porsupuesto",
        "aparte",
        "sinoque",
        "porlomenos",
        "ala",
        "alos",
        "dela",
        "delos",
    ] {
        eprintln!(
            "{w}: formas {:?}",
            dict.forms(w)
                .iter()
                .map(|f| (&f.text, f.rank))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn typos_tsv_esta_bien_curado() {
    let Some((dict, _)) = load() else {
        eprintln!("AVISO: faltan los datos de data/build; evaluación omitida");
        return;
    };
    let text = std::fs::read_to_string(repo("data/es-419/typos.tsv")).unwrap();
    let mut seen = std::collections::HashSet::new();
    let (mut short, mut glued) = (0, 0);
    let mut bad: Vec<String> = Vec::new();
    for line in text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let (typo, form) = line.split_once('\t').expect("typo<TAB>forma");
        assert!(seen.insert(typo.to_string()), "repetido: {typo}");
        for w in form.split(' ') {
            assert!(
                dict.forms(w).iter().any(|f| f.text == w),
                "{typo}: la forma `{w}` no existe en el léxico"
            );
        }
        if typo.chars().count() == 3 {
            short += 1;
            if !dict.forms(typo).is_empty() {
                bad.push(format!(
                    "{typo}: es una palabra válida; no puede ser un typo"
                ));
            } else if dict.typo_fix(typo).as_deref() != Some(form) {
                bad.push(format!("{typo}: no se corrige a `{form}`"));
            }
        } else {
            glued += 1;
            if !form.contains(' ') {
                bad.push(format!("{typo}: una pegada vale dos palabras"));
            } else if dict.typo_fix(typo).as_deref() != Some(form) {
                bad.push(format!("{typo}: no se corrige a `{form}`"));
            }
        }
    }
    assert!(bad.is_empty(), "entradas mal curadas: {bad:#?}");
    eprintln!("typos.tsv: {short} de 3 letras · {glued} pegadas");
    assert!(short + glued >= 60, "al menos 60 entradas curadas");
}

// ---- Inglés (S21l) ----

fn load_en() -> Option<(Dictionary, Vec<String>)> {
    use esgram_dictionary::Language;
    let dict = Dictionary::load(repo("data/build/en-US.esgdict"))
        .ok()?
        .with_language(Language::EnUs)
        .with_overrides(Overrides::builtin_en_us());
    let words = std::fs::read_to_string(repo("data/build/en-US/en_50k.txt")).ok()?;
    let words = words
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_string)
        .collect();
    Some((dict, words))
}

/// Errores sintéticos de las 20 000 palabras inglesas más frecuentes: transposición, letra
/// repetida, letra omitida y letra vecina. Mide precisión y cobertura de la autocorrección.
#[test]
fn evaluador_ingles() {
    let Some((dict, words)) = load_en() else {
        eprintln!("AVISO: faltan los datos en-US de data/build; evaluación omitida");
        return;
    };
    let mut rng = Lcg(7);
    let kinds = ["transpose", "duplicate", "omission", "substitute"];
    let mut stats = [(0u32, 0u32, 0u32); 4]; // (generados, bien, mal)
    for w in words
        .iter()
        .take(20_000)
        .filter(|w| w.chars().count() >= 5 && w.chars().all(|c| c.is_ascii_lowercase()))
    {
        let chars: Vec<char> = w.chars().collect();
        for (k, stat) in stats.iter_mut().enumerate() {
            let mut v = chars.clone();
            let i = rng.next(chars.len() - 1) + usize::from(k == 3);
            let i = i.min(chars.len() - 1);
            match k {
                0 => v.swap(i.min(chars.len() - 2), i.min(chars.len() - 2) + 1),
                1 => v.insert(i, chars[i]),
                2 => {
                    v.remove(i);
                }
                _ => {
                    let row = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
                    let Some(r) = row.iter().find(|r| r.contains(chars[i])) else {
                        continue;
                    };
                    let rc: Vec<char> = r.chars().collect();
                    let p = rc.iter().position(|c| *c == chars[i]).unwrap();
                    let q = if p + 1 < rc.len() { p + 1 } else { p - 1 };
                    v[i] = rc[q];
                }
            }
            let typo: String = v.into_iter().collect();
            if typo == *w || !dict.forms(&typo).is_empty() {
                continue;
            }
            stat.0 += 1;
            match dict.typo_fix(&typo) {
                Some(f) if f.to_lowercase() == *w => stat.1 += 1,
                Some(f) => {
                    stat.2 += 1;
                    if std::env::var_os("TYPO_DEBUG").is_some() {
                        eprintln!("MAL-EN {w} -> {typo} -> {f}");
                    }
                }
                None => {}
            }
        }
    }
    let (mut made, mut ok, mut bad) = (0, 0, 0);
    for (k, (m, o, b)) in stats.iter().enumerate() {
        let prec = f64::from(*o) / f64::from((*o + *b).max(1));
        eprintln!(
            "en {:10} generados {m:5}  bien {o:5}  mal {b:3}  precisión {:.2} %  cobertura {:.1} %",
            kinds[k],
            prec * 100.0,
            f64::from(*o) / f64::from((*m).max(1)) * 100.0
        );
        made += m;
        ok += o;
        bad += b;
    }
    let precision = f64::from(ok) / f64::from((ok + bad).max(1));
    eprintln!(
        "en global: {made} generados, precisión {:.2} %, cobertura {:.1} %",
        precision * 100.0,
        f64::from(ok) / f64::from(made.max(1)) * 100.0
    );
    assert!(
        precision >= 0.97,
        "precisión en inglés {precision:.4} < 0.97"
    );
}

/// Palabras inglesas válidas que no están (o son raras) en el léxico: no deben tocarse.
#[test]
fn ingles_no_toca_jerga_ni_marcas() {
    let Some((dict, _)) = load_en() else {
        return;
    };
    let text = std::fs::read_to_string(repo("data/en-US/typos_neg.txt")).unwrap_or_default();
    let mut touched = Vec::new();
    for w in text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if let Some(f) = dict.typo_fix(w)
            && f != w
        {
            touched.push(format!("{w} -> {f}"));
        }
    }
    assert!(touched.is_empty(), "palabras tocadas: {touched:?}");
}

/// Herramienta de curación (S22): palabras con tilde de las más frecuentes cuya forma sin tilde
/// también es válida pero mucho más rara (candidatas a regla `auto` en `overrides.tsv`).
#[test]
#[ignore = "herramienta de curación, no una prueba"]
fn candidatos_de_tilde() {
    let Some((dict, words)) = load() else {
        return;
    };
    for w in words.iter().take(30_000) {
        let plain = strip_accents(w);
        if plain == *w {
            continue;
        }
        let forms = dict.forms(&plain);
        let rank_of = |t: &str| forms.iter().find(|f| f.text == t).map(|f| f.rank);
        if let (Some(a), Some(p)) = (rank_of(w), rank_of(&plain))
            && u32::from(p) >= u32::from(a).max(1) * 8
        {
            eprintln!("TILDE\t{plain}\t{w}\t{a}\t{p}");
        }
    }
}

/// Ejemplos de la especificación externa del corrector (kasa, tecaldo…): qué hace hoy cada uno
/// con la autocorrección y con las sugerencias, y cuánto tarda la distancia 2.
#[test]
fn ejemplos_de_la_especificacion() {
    let Some((dict, _)) = load() else {
        return;
    };
    for w in [
        "kasa",
        "tecaldo",
        "algortimo",
        "desarollo",
        "cancion",
        "espana",
        "teclado",
        "desarrollo",
    ] {
        let t0 = std::time::Instant::now();
        let auto = dict.typo_fix(w);
        let sug = dict.typo_suggestions(w);
        eprintln!(
            "SPEC {w:12} auto={auto:?} sugerencias={sug:?} lookup={:?} ({:?})",
            dict.lookup(w),
            t0.elapsed()
        );
    }
    // Distancia 2: palabras largas con dos errores, sin candidato a distancia 1.
    for w in [
        "tecalodo",
        "algortiimo",
        "desarolllo",
        "corrcetor",
        "computdaora",
        "programacoin",
    ] {
        let t0 = std::time::Instant::now();
        let sug = dict.typo_suggestions(w);
        eprintln!("SPEC2 {w:14} {sug:?} {:?}", t0.elapsed());
    }
}

#[test]
#[ignore = "herramienta de curación, no una prueba"]
fn formas_de_espana() {
    let Some((dict, _)) = load() else {
        return;
    };
    for w in [
        "españa", "espana", "mexico", "méxico", "peru", "perú", "colombia", "panama",
    ] {
        eprintln!(
            "FORMS {w}: {:?}",
            dict.forms(w)
                .iter()
                .map(|f| (&f.text, f.rank))
                .collect::<Vec<_>>()
        );
    }
}
