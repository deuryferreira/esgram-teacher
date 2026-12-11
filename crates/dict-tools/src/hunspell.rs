//! Parser y expansor mínimo de diccionarios Hunspell (`.aff` + `.dic`).
//!
//! Solo soporta lo que usa RLA-ES: `FLAG UTF-8` (una bandera = un carácter), reglas PFX/SFX
//! con condición, producto cruzado y banderas de continuación en sufijos. Las demás
//! directivas (REP, MAP, TRY...) se ignoran: solo importa generar las formas válidas.

use std::collections::HashMap;

/// Un elemento de la condición de una regla: `.`, un carácter, o `[abc]` / `[^abc]`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum CondItem {
    Any,
    Char(char),
    Set { negated: bool, chars: Vec<char> },
}

impl CondItem {
    fn matches(&self, c: char) -> bool {
        match self {
            CondItem::Any => true,
            CondItem::Char(x) => *x == c,
            CondItem::Set { negated, chars } => chars.contains(&c) != *negated,
        }
    }
}

fn parse_condition(cond: &str) -> Result<Vec<CondItem>, String> {
    let mut items = Vec::new();
    let mut chars = cond.chars();
    while let Some(c) = chars.next() {
        match c {
            '.' => items.push(CondItem::Any),
            '[' => {
                let mut set = Vec::new();
                let mut negated = false;
                let mut closed = false;
                for c in chars.by_ref() {
                    match c {
                        ']' => {
                            closed = true;
                            break;
                        }
                        '^' if set.is_empty() && !negated => negated = true,
                        other => set.push(other),
                    }
                }
                if !closed {
                    return Err(format!("condición sin cerrar: `{cond}`"));
                }
                items.push(CondItem::Set {
                    negated,
                    chars: set,
                });
            }
            other => items.push(CondItem::Char(other)),
        }
    }
    Ok(items)
}

#[derive(Debug, Clone)]
struct Rule {
    /// Texto a quitar de la raíz (puede ser vacío).
    strip: String,
    /// Texto a añadir.
    add: String,
    /// Banderas de continuación (afijos que pueden aplicarse encima).
    cont: Vec<char>,
    condition: Vec<CondItem>,
}

impl Rule {
    fn matches_suffix(&self, word: &[char]) -> bool {
        let n = self.condition.len();
        word.len() >= n
            && self
                .condition
                .iter()
                .zip(&word[word.len() - n..])
                .all(|(item, &c)| item.matches(c))
    }

    fn matches_prefix(&self, word: &[char]) -> bool {
        let n = self.condition.len();
        word.len() >= n
            && self
                .condition
                .iter()
                .zip(word)
                .all(|(item, &c)| item.matches(c))
    }
}

#[derive(Debug, Default)]
struct RuleGroup {
    cross_product: bool,
    rules: Vec<Rule>,
}

/// Diccionario Hunspell cargado: raíces con sus banderas y los grupos de afijos.
#[derive(Debug, Default)]
pub struct Hunspell {
    prefixes: HashMap<char, RuleGroup>,
    suffixes: HashMap<char, RuleGroup>,
    /// (raíz, banderas), en el orden del `.dic`.
    stems: Vec<(String, Vec<char>)>,
}

impl Hunspell {
    /// Parsea el contenido de un `.aff` y un `.dic`.
    pub fn parse(aff: &str, dic: &str) -> Result<Self, String> {
        let mut h = Hunspell::default();
        h.parse_aff(aff)?;
        h.parse_dic(dic);
        Ok(h)
    }

    pub fn stem_count(&self) -> usize {
        self.stems.len()
    }

    fn parse_aff(&mut self, aff: &str) -> Result<(), String> {
        for (n, raw) in aff.lines().enumerate() {
            let line = raw.trim_start_matches('\u{feff}').trim();
            let kind = match line.split_whitespace().next() {
                Some(k @ ("PFX" | "SFX")) => k,
                _ => continue,
            };
            let parts: Vec<&str> = line.split_whitespace().collect();
            let flag =
                first_char(parts.get(1).copied()).ok_or(format!("línea {}: sin bandera", n + 1))?;
            let groups = if kind == "PFX" {
                &mut self.prefixes
            } else {
                &mut self.suffixes
            };

            // Cabecera: `PFX flag Y|N count`. Regla: `PFX flag strip add[/cont] cond`.
            if parts.len() == 4
                && matches!(parts[2], "Y" | "N")
                && parts[3].parse::<usize>().is_ok()
            {
                groups.entry(flag).or_default().cross_product = parts[2] == "Y";
                continue;
            }
            if parts.len() < 5 {
                return Err(format!("línea {}: regla incompleta: `{line}`", n + 1));
            }
            let strip = if parts[2] == "0" { "" } else { parts[2] };
            let (add, cont) = match parts[3].split_once('/') {
                Some((add, cont)) => (add, cont.chars().collect()),
                None => (parts[3], Vec::new()),
            };
            let add = if add == "0" { "" } else { add };
            let condition =
                parse_condition(parts[4]).map_err(|e| format!("línea {}: {e}", n + 1))?;
            groups.entry(flag).or_default().rules.push(Rule {
                strip: strip.to_string(),
                add: add.to_string(),
                cont,
                condition,
            });
        }
        Ok(())
    }

    fn parse_dic(&mut self, dic: &str) {
        // La primera línea es el recuento de entradas.
        for line in dic.lines().skip(1) {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            // `palabra/BANDERAS` seguido opcionalmente de campos morfológicos tras un espacio.
            let head = line.split_whitespace().next().unwrap_or("");
            let (stem, flags) = match head.split_once('/') {
                Some((stem, flags)) => (stem, flags.chars().collect()),
                None => (head, Vec::new()),
            };
            // Tras la palabra solo se admiten campos morfológicos (`po:noun`). Si hay otra
            // palabra suelta es una locución (`por favor`), inútil para corregir palabra a palabra.
            let is_phrase = line.split_whitespace().skip(1).any(|t| !t.contains(':'));
            if stem.is_empty() || is_phrase {
                continue;
            }
            self.stems.push((stem.to_string(), flags));
        }
    }

    /// Genera todas las formas de una raíz con sus banderas (incluida la propia raíz).
    pub fn expand_entry(&self, stem: &str, flags: &[char], out: &mut Vec<String>) {
        out.push(stem.to_string());

        // Formas con sufijo (y sufijos de continuación), ya con su permiso de producto cruzado.
        let mut suffixed: Vec<(String, bool)> = Vec::new();
        for flag in flags {
            if let Some(group) = self.suffixes.get(flag) {
                self.apply_suffixes(stem, group, 0, &mut suffixed);
            }
        }
        for (form, _) in &suffixed {
            out.push(form.clone());
        }

        // Prefijos sobre la raíz y, con producto cruzado, sobre las formas con sufijo.
        for flag in flags {
            let Some(group) = self.prefixes.get(flag) else {
                continue;
            };
            self.apply_prefixes(stem, group, out);
            if group.cross_product {
                for (form, cross) in &suffixed {
                    if *cross {
                        self.apply_prefixes(form, group, out);
                    }
                }
            }
        }
    }

    fn apply_suffixes(
        &self,
        word: &str,
        group: &RuleGroup,
        depth: usize,
        out: &mut Vec<(String, bool)>,
    ) {
        let chars: Vec<char> = word.chars().collect();
        for rule in &group.rules {
            if !rule.matches_suffix(&chars) || !word.ends_with(&rule.strip) {
                continue;
            }
            let base = &word[..word.len() - rule.strip.len()];
            let form = format!("{base}{}", rule.add);
            out.push((form.clone(), group.cross_product));
            // Un sufijo puede traer banderas que habilitan otros sufijos encima.
            if depth < 2 {
                for flag in &rule.cont {
                    if let Some(next) = self.suffixes.get(flag) {
                        self.apply_suffixes(&form, next, depth + 1, out);
                    }
                }
            }
        }
    }

    fn apply_prefixes(&self, word: &str, group: &RuleGroup, out: &mut Vec<String>) {
        let chars: Vec<char> = word.chars().collect();
        for rule in &group.rules {
            if rule.matches_prefix(&chars) && word.starts_with(&rule.strip) {
                out.push(format!("{}{}", rule.add, &word[rule.strip.len()..]));
            }
        }
    }

    /// Todas las formas de todas las raíces (con repetidos; deduplicar fuera).
    pub fn expand_all(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(self.stems.len() * 8);
        for (stem, flags) in &self.stems {
            self.expand_entry(stem, flags, &mut out);
        }
        out
    }
}

fn first_char(token: Option<&str>) -> Option<char> {
    token.and_then(|t| t.chars().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(aff: &str, dic: &str) -> Vec<String> {
        let h = Hunspell::parse(aff, dic).unwrap();
        let mut forms = h.expand_all();
        forms.sort();
        forms.dedup();
        forms
    }

    #[test]
    fn sufijo_con_condicion_y_strip() {
        let aff = "SFX A Y 2\nSFX A r ción ar\nSFX A 0 es [^a]\n";
        // `ar` quita la `r` y añade `ción`; `es` solo si no termina en `a`.
        assert_eq!(
            expand(aff, "1\nactuar/A\n"),
            vec!["actuación", "actuar", "actuares"]
        );
    }

    #[test]
    fn condicion_negada_excluye() {
        let aff = "SFX A Y 1\nSFX A 0 s [^s]\n";
        assert_eq!(
            expand(aff, "2\ncasa/A\ncrisis/A\n"),
            vec!["casa", "casas", "crisis"]
        );
    }

    #[test]
    fn conjunto_positivo() {
        let aff = "SFX A Y 1\nSFX A 0 s [aeiou]\n";
        assert_eq!(
            expand(aff, "2\ncasa/A\nlibro/A\ncolor/A\n"),
            vec!["casa", "casas", "color", "libro", "libros"]
        );
    }

    #[test]
    fn prefijo_y_producto_cruzado() {
        let aff = "PFX a Y 1\nPFX a 0 anti .\nSFX B Y 1\nSFX B 0 s .\n";
        let forms = expand(aff, "1\nvirus/aB\n");
        assert_eq!(forms, vec!["antivirus", "antiviruss", "virus", "viruss"]);
    }

    #[test]
    fn sin_producto_cruzado() {
        let aff = "PFX a N 1\nPFX a 0 anti .\nSFX B Y 1\nSFX B 0 s .\n";
        // Prefijo con N: no se combina con el sufijo.
        assert_eq!(expand(aff, "1\nx/aB\n"), vec!["antix", "x", "xs"]);
    }

    #[test]
    fn sufijo_con_continuacion() {
        // `ción/S`: tras añadir `ción` se pueden aplicar los sufijos de la bandera S (plural).
        let aff = "SFX A Y 1\nSFX A r ción/S ar\nSFX S Y 1\nSFX S 0 es n\n";
        assert_eq!(
            expand(aff, "1\ncantar/A\n"),
            vec!["cantación", "cantaciónes", "cantar"]
        );
    }

    #[test]
    fn strip_debe_coincidir_con_el_final() {
        let aff = "SFX A Y 1\nSFX A er ición .\n";
        // La condición `.` acepta todo, pero el strip `er` debe ser realmente el final.
        assert_eq!(
            expand(aff, "2\nceder/A\ncasa/A\n"),
            vec!["casa", "ceder", "cedición"]
        );
    }

    #[test]
    fn ignora_locuciones_y_conserva_morfologia() {
        let forms = expand("SET UTF-8\n", "3\nhola\npor favor\ncasa po:noun\n");
        assert_eq!(forms, vec!["casa", "hola"]);
    }

    #[test]
    fn bandera_emoji_se_indexa_por_su_primer_caracter() {
        let aff = "PFX ☎️ Y 1\nPFX ☎️ 0 tele .\n";
        // En el .dic la bandera aparece como `☎` + selector de variación U+FE0F.
        let forms = expand(aff, "1\nfono/☎\u{fe0f}\n");
        assert_eq!(forms, vec!["fono", "telefono"]);
    }

    #[test]
    fn regla_incompleta_es_error() {
        assert!(Hunspell::parse("SFX A r ción\n", "0\n").is_err());
    }

    /// Pruebas contra el diccionario real. Se omiten (con aviso) si no se ha ejecutado `fetch`.
    mod real_data {
        use super::*;
        use std::path::PathBuf;

        fn load() -> Option<(String, String)> {
            let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/build/rla-es");
            let aff = std::fs::read_to_string(dir.join("es.aff")).ok()?;
            let dic = std::fs::read_to_string(dir.join("es.dic")).ok()?;
            Some((aff, dic))
        }

        #[test]
        fn formas_clave_estan_en_el_lexico() {
            let Some((aff, dic)) = load() else {
                eprintln!(
                    "AVISO: falta data/build/rla-es (ejecuta `esgram-dict fetch`); prueba omitida"
                );
                return;
            };
            let forms: std::collections::HashSet<String> = Hunspell::parse(&aff, &dic)
                .unwrap()
                .expand_all()
                .into_iter()
                .collect();
            // Pares de tilde diacrítica y palabras que S1 trató mal: ambas formas deben existir.
            let required = [
                "mi",
                "mí",
                "tu",
                "tú",
                "el",
                "él",
                "si",
                "sí",
                "se",
                "sé",
                "te",
                "té",
                "mas",
                "más",
                "aun",
                "aún",
                "como",
                "cómo",
                "que",
                "qué",
                "esta",
                "está",
                "publico",
                "público",
                "publicó",
                "solo",
                "sólo",
                "acción",
                "información",
                "camión",
                "también",
            ];
            let missing: Vec<_> = required.iter().filter(|w| !forms.contains(**w)).collect();
            eprintln!("formas únicas: {} · faltan: {missing:?}", forms.len());
            assert!(missing.is_empty(), "faltan formas esperadas: {missing:?}");
        }

        #[test]
        fn muestra_de_formas_pasa_el_verificador_independiente() {
            let Some((aff, dic)) = load() else {
                eprintln!(
                    "AVISO: falta data/build/rla-es (ejecuta `esgram-dict fetch`); prueba omitida"
                );
                return;
            };
            let mut forms = Hunspell::parse(&aff, &dic).unwrap().expand_all();
            forms.sort_unstable();
            forms.dedup();
            let checker = spellbook::Dictionary::new(&aff, &dic).unwrap();
            let sample: Vec<&String> = forms.iter().step_by(70).collect();
            let rejected: Vec<&&String> = sample.iter().filter(|w| !checker.check(w)).collect();
            eprintln!(
                "muestra: {} · rechazadas por spellbook: {}",
                sample.len(),
                rejected.len()
            );
            assert!(
                rejected.len() * 100 <= sample.len(),
                "más del 1% rechazado, p. ej.: {:?}",
                &rejected[..rejected.len().min(15)]
            );
        }
    }
}
