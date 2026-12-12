//! Idiomas que sabe construir `esgram-dict`: dónde están sus fuentes y sus archivos.

use esgram_dictionary::Language;

/// Descripción de un idioma para `fetch` y `build`. Las rutas son relativas a `data/build/`.
#[derive(Debug, Clone, Copy)]
pub struct Spec {
    /// Código y carpeta de datos: `data/<code>/SOURCES.toml`.
    pub code: &'static str,
    pub language: Language,
    pub aff: &'static str,
    pub dic: &'static str,
    pub freq: &'static str,
}

const ES_419: Spec = Spec {
    code: "es-419",
    language: Language::Es419,
    aff: "rla-es/es.aff",
    dic: "rla-es/es.dic",
    freq: "es_50k.txt",
};

const EN_US: Spec = Spec {
    code: "en-US",
    language: Language::EnUs,
    aff: "en-US/en_US.aff",
    dic: "en-US/en_US.dic",
    freq: "en-US/en_50k.txt",
};

impl Spec {
    /// Busca el idioma por su código (`es-419`, `en-US`).
    pub fn find(code: &str) -> Result<Spec, String> {
        [ES_419, EN_US]
            .into_iter()
            .find(|s| s.code == code)
            .ok_or_else(|| format!("idioma desconocido `{code}` (disponibles: es-419, en-US)"))
    }

    pub fn default_out(&self) -> String {
        format!("data/build/{}.esgdict", self.code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busca_por_codigo() {
        assert_eq!(Spec::find("en-US").unwrap().language, Language::EnUs);
        assert_eq!(Spec::find("es-419").unwrap().code, "es-419");
        assert!(Spec::find("fr").is_err());
    }
}
