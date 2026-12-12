//! Excepciones curadas sobre el diccionario base (`data/es-419/overrides.tsv`).
//!
//! Resuelven lo que la frecuencia no puede: formas **válidas pero raras** que el usuario casi
//! siempre quiere con tilde (`pagina` → `página`), el orden del atajo de ciclado, y las formas
//! que nunca deben tocarse. Misma estructura que usarán las capas aprendidas (S11–S13).
//!
//! Formato, una regla por línea (`#` comenta):
//! ```text
//! escrito <TAB> auto  <TAB> forma
//! escrito <TAB> ciclo <TAB> forma1, forma2, ...
//! escrito <TAB> nunca
//! ```
//! `escrito` va en minúsculas y **con** las tildes tal como se teclea.

use std::collections::HashMap;
use std::fmt;

use crate::Language;

/// Texto de las excepciones curadas, embebido (dato propio y pequeño, sin licencia ajena).
const BUILTIN_ES_419: &str = include_str!("../../../data/es-419/overrides.tsv");
const BUILTIN_EN_US: &str = include_str!("../../../data/en-US/overrides.tsv");

/// Qué hacer con una palabra escrita.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// Autocorregir a esta forma aunque lo escrito sea válido.
    Auto(String),
    /// Solo fija el orden de las formas para el atajo de ciclado; nunca autocorrige.
    Cycle(Vec<String>),
    /// No tocar jamás, aunque la base dijera que se puede corregir.
    Never,
}

/// Error de lectura, siempre con el número de línea.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverridesError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for OverridesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "overrides, línea {}: {}", self.line, self.message)
    }
}

impl std::error::Error for OverridesError {}

/// Conjunto de reglas indexadas por la palabra escrita (minúsculas).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    rules: HashMap<String, Rule>,
}

impl Overrides {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reglas curadas de es-419 embebidas en el binario.
    pub fn builtin_es_419() -> Self {
        Self::parse(BUILTIN_ES_419).expect("overrides.tsv embebido debe ser válido")
    }

    /// Reglas curadas de en-US (contracciones sin apóstrofo) embebidas en el binario.
    pub fn builtin_en_us() -> Self {
        Self::parse_in(Language::EnUs, BUILTIN_EN_US)
            .expect("overrides.tsv de en-US embebido debe ser válido")
    }

    /// Parsea el formato TSV de es-419. Falla con el número de línea si algo no cuadra.
    pub fn parse(text: &str) -> Result<Self, OverridesError> {
        Self::parse_in(Language::Es419, text)
    }

    /// Parsea el formato TSV de un idioma. En inglés las formas conservan sus mayúsculas
    /// (`I'm`) y se comparan con la palabra escrita sin apóstrofos (`im`).
    pub fn parse_in(language: Language, text: &str) -> Result<Self, OverridesError> {
        let mut rules = HashMap::new();
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            let content = raw.trim();
            if content.is_empty() || content.starts_with('#') {
                continue;
            }
            let err = |message: String| OverridesError { line, message };
            let cols: Vec<&str> = content.split('\t').map(str::trim).collect();
            let key = cols[0].to_lowercase();
            if key.is_empty() {
                return Err(err("palabra vacía".into()));
            }
            let rule = match (cols.get(1).copied(), cols.get(2).copied()) {
                (Some("auto"), Some(form)) if !form.is_empty() && !form.contains(',') => {
                    Rule::Auto(check_form(language, &key, form).map_err(err)?)
                }
                (Some("auto"), _) => {
                    return Err(err(format!("`{key}`: `auto` lleva exactamente una forma")));
                }
                (Some("ciclo"), Some(list)) if !list.is_empty() => {
                    let forms = list
                        .split(',')
                        .map(|f| check_form(language, &key, f.trim()))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(err)?;
                    Rule::Cycle(forms)
                }
                (Some("ciclo"), _) => return Err(err(format!("`{key}`: `ciclo` sin formas"))),
                (Some("nunca"), None | Some("")) => Rule::Never,
                (Some("nunca"), Some(_)) => {
                    return Err(err(format!("`{key}`: `nunca` no lleva formas")));
                }
                (Some(other), _) => return Err(err(format!("regla desconocida `{other}`"))),
                (None, _) => return Err(err(format!("`{key}`: falta la regla"))),
            };
            if rules.insert(key.clone(), rule).is_some() {
                return Err(err(format!("`{key}` repetida")));
            }
        }
        Ok(Self { rules })
    }

    /// Combina capas: la primera que defina una palabra gana.
    pub fn layered(layers: impl IntoIterator<Item = Overrides>) -> Self {
        let mut merged = Overrides::new();
        for layer in layers {
            for (key, rule) in layer.rules {
                merged.rules.entry(key).or_insert(rule);
            }
        }
        merged
    }

    /// Regla para una palabra escrita (la búsqueda ignora mayúsculas).
    pub fn get(&self, typed: &str) -> Option<&Rule> {
        self.rules.get(&typed.to_lowercase())
    }

    pub fn len(&self) -> usize {
        self.rules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Todas las reglas (para validar contra el diccionario real).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Rule)> {
        self.rules.iter().map(|(k, r)| (k.as_str(), r))
    }
}

/// Una forma debe ser la propia palabra con o sin tildes (o apóstrofos en inglés):
/// `language.key(forma) == language.key(clave)`.
fn check_form(language: Language, key: &str, form: &str) -> Result<String, String> {
    let form = match language {
        Language::Es419 => form.to_lowercase(),
        Language::EnUs => form.to_string(),
    };
    if form.is_empty() {
        return Err(format!("`{key}`: forma vacía"));
    }
    if language.key(&form.to_lowercase()) != language.key(key) {
        return Err(format!(
            "`{key}`: la forma `{form}` no corresponde a la palabra"
        ));
    }
    Ok(form)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_las_tres_reglas_y_comentarios() {
        let o = Overrides::parse(
            "# comentario\n\npagina\tauto\tpágina\npublico\tciclo\tpúblico, publicó, publico\nguion\tnunca\n",
        )
        .unwrap();
        assert_eq!(o.len(), 3);
        assert_eq!(o.get("pagina"), Some(&Rule::Auto("página".into())));
        assert_eq!(
            o.get("publico"),
            Some(&Rule::Cycle(vec![
                "público".into(),
                "publicó".into(),
                "publico".into()
            ]))
        );
        assert_eq!(o.get("guion"), Some(&Rule::Never));
        assert_eq!(o.get("Pagina"), o.get("pagina"));
        assert_eq!(o.get("casa"), None);
    }

    #[test]
    fn errores_con_numero_de_linea() {
        let e = Overrides::parse("a\tauto\ta\nb\tauto\tb, c\n").unwrap_err();
        assert_eq!(e.line, 2);
        assert!(Overrides::parse("x\tauto\n").is_err());
        assert!(Overrides::parse("x\tciclo\n").is_err());
        assert!(Overrides::parse("x\tnunca\ty\n").is_err());
        assert!(Overrides::parse("x\tquiza\ty\n").is_err());
        assert!(Overrides::parse("x\n").is_err());
        assert_eq!(Overrides::parse("\n\nx\ty\tz\n").unwrap_err().line, 3);
    }

    #[test]
    fn rechaza_clave_repetida() {
        let e = Overrides::parse("pagina\tauto\tpágina\nPagina\tnunca\n").unwrap_err();
        assert_eq!(e.line, 2);
        assert!(e.message.contains("repetida"));
    }

    #[test]
    fn rechaza_forma_que_no_corresponde_a_la_palabra() {
        let e = Overrides::parse("pagina\tauto\tnúmero\n").unwrap_err();
        assert!(e.message.contains("no corresponde"));
    }

    #[test]
    fn la_primera_capa_gana() {
        let user = Overrides::parse("pagina\tnunca\n").unwrap();
        let curated = Overrides::parse("pagina\tauto\tpágina\nnumero\tauto\tnúmero\n").unwrap();
        let merged = Overrides::layered([user, curated]);
        assert_eq!(merged.get("pagina"), Some(&Rule::Never));
        assert_eq!(merged.get("numero"), Some(&Rule::Auto("número".into())));
    }

    #[test]
    fn las_reglas_embebidas_son_validas() {
        assert!(!Overrides::builtin_es_419().is_empty());
    }
}
