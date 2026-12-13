//! `config.toml` (puro): valores por defecto, lectura, validación y recarga (S10).
//! Una configuración inválida nunca se aplica: se conserva la anterior y se avisa.

use std::path::{Path, PathBuf};

use esgram_dictionary::Language;
use esgram_engine::{EngineConfig, TyposMode};
use serde::Deserialize;

use crate::exclusions::ExclusionList;
use crate::hotkeys::{self, Hotkey, HotkeyAction};

pub const VERSION: u32 = 1;
pub const LANGUAGE: &str = "es-419";

/// Archivo del índice de un idioma: `es-419.esgdict`, `en-US.esgdict`.
pub fn dictionary_file(language: Language) -> String {
    format!("{}.esgdict", language.code())
}

/// Plantilla con comentarios que se escribe la primera vez (y solo si el archivo no existe).
pub const DEFAULT_TOML: &str = r#"# ESGRAM: este archivo se recarga solo al guardarlo.
# Borra el archivo para volver a los valores de fábrica.
version = 1
language = "es-419"    # "es-419" o "en-US"; se aplica solo al guardar
# dictionary = 'C:\ruta\es-419.esgdict'   # por defecto se busca junto al programa

[engine]
autocorrect = true   # estado al iniciar
retro_open  = true   # «?» o «!» sin apertura añade «¿» o «¡» al inicio de la oración
auto_close  = false  # «¿» o «¡» inserta también el cierre
inject_pace_ms = 6   # pausa entre teclas al escribir la corrección (0 = ráfaga); súbela si una app pierde letras

[hotkeys]            # "" desactiva un atajo; Ctrl+Alt no se permite (es AltGr)
correct = "Ctrl+Shift+Space"
undo    = "Ctrl+Shift+Backspace"
toggle  = "Ctrl+Shift+F9"

[exclusions]
apps   = []          # se suman a las de fábrica, p. ej. ["code.exe"]
remove = []          # quita de las de fábrica, p. ej. ["conhost.exe"]

[languages]          # idioma por aplicación (sobre `language`); se aplica solo, p. ej. ["slack.exe"]
detect = false       # detecta el idioma de cada oración (palabras frecuentes) si están instalados los dos
en-US  = []
es-419 = []

[startup]
enabled = false      # iniciar con Windows

[effects]
enabled = true       # animación junto al cursor al reemplazar y al deshacer
style   = "glass"    # "glass" o "minimal"
motion  = "light"    # "full" (~60 fps), "light" (usa fps) o "static" (solo un fundido breve)
clickable = false    # la pregunta de la píldora (typos = "ask") se contesta también con el ratón: clic = sí, clic derecho = no
fps     = 30         # fotogramas por segundo en "light" (10..=60)

[privacy]
learn = true         # aprende de tus correcciones; guarda solo palabras sueltas, nunca frases

[typos]
mode = "suggest"        # errores de tecleo (`porqeu`): "off", "suggest" (solo con el atajo), "ask" (pregunta en la píldora) o "auto"

[learning]
apply = true            # usa lo aprendido: excepciones, palabras propias y orden al ciclar
exceptions_after = 2    # deshacer una corrección tantas veces (2..=10) la desactiva
known_after = 3         # una palabra desconocida vista tantas veces (2..=20) se respeta…
known_min_days = 2      # …si además se vio en tantos días distintos (1..=30)
personal_order = true   # al ciclar, primero las formas que sueles elegir
context_order = true    # y según la palabra anterior (`todo esta` → `está` primero)
context_auto = true     # autocorrige por contexto solo con confianza muy alta
context_after = 4       # elecciones (en 2+ días, 3..=20) necesarias para autocorregir
"#;

/// Plantilla de `nombres.txt` (ver `esgram_dictionary::Names::parse_user`).
pub const NAMES_TEMPLATE: &str = "\
# Nombres y apellidos propios de ESGRAM. Una palabra por línea; `#` comenta.
#   Martínez          -> corrige `martinez` a Martínez (aunque lo escribas en minúscula)
#   jose -> José      -> lo mismo, indicando la forma (también vale la flecha →)
#   Oscar             -> sin tilde: respeta tal cual, nunca lo cambia a Óscar
# Se aplica solo al guardar el archivo (en un par de segundos). Una palabra por entrada,
# solo letras (sin guiones ni apóstrofos).
";

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawConfig {
    version: u32,
    language: String,
    dictionary: Option<PathBuf>,
    engine: RawEngine,
    hotkeys: RawHotkeys,
    exclusions: RawExclusions,
    languages: RawLanguages,
    startup: RawStartup,
    privacy: RawPrivacy,
    learning: RawLearning,
    typos: RawTypos,
    effects: RawEffects,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawEffects {
    enabled: bool,
    style: String,
    motion: String,
    fps: u32,
    clickable: bool,
}

impl Default for RawEffects {
    fn default() -> Self {
        Self {
            enabled: true,
            style: "glass".into(),
            motion: "light".into(),
            fps: 30,
            clickable: false,
        }
    }
}

/// Estilo del efecto visual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxStyle {
    Glass,
    Minimal,
}

/// Cuánto se mueve el efecto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxMotion {
    /// ~60 fotogramas por segundo.
    Full,
    /// `fps` fotogramas por segundo (por defecto 30).
    Light,
    /// Solo un fundido breve, sin movimiento ni subrayado animado.
    Static,
}

/// Opciones del efecto visual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectsCfg {
    pub enabled: bool,
    pub style: FxStyle,
    pub motion: FxMotion,
    pub fps: u32,
    /// La píldora de una pregunta recibe clics (sí / no) sin quitar el foco a la aplicación.
    pub clickable: bool,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawTypos {
    mode: String,
}

impl Default for RawTypos {
    fn default() -> Self {
        Self {
            mode: "suggest".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawLearning {
    apply: bool,
    exceptions_after: u32,
    known_after: u32,
    known_min_days: u32,
    personal_order: bool,
    context_order: bool,
    context_auto: bool,
    context_after: u32,
}

impl Default for RawLearning {
    fn default() -> Self {
        Self {
            apply: true,
            exceptions_after: 2,
            known_after: 3,
            known_min_days: 2,
            personal_order: true,
            context_order: true,
            context_auto: true,
            context_after: 4,
        }
    }
}

/// Cómo se usa lo aprendido (S12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LearningCfg {
    pub apply: bool,
    pub exceptions_after: u32,
    pub known_after: u32,
    pub known_min_days: u32,
    pub personal_order: bool,
    pub context_order: bool,
    pub context_auto: bool,
    pub context_after: u32,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawPrivacy {
    learn: bool,
}

impl Default for RawPrivacy {
    fn default() -> Self {
        Self { learn: true }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawEngine {
    autocorrect: bool,
    retro_open: bool,
    auto_close: bool,
    inject_pace_ms: u32,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawHotkeys {
    correct: String,
    undo: String,
    toggle: String,
}

/// Idioma por aplicación: una lista de programas por idioma.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawLanguages {
    detect: bool,
    #[serde(rename = "en-US")]
    en_us: Vec<String>,
    #[serde(rename = "es-419")]
    es_419: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawExclusions {
    apps: Vec<String>,
    remove: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawStartup {
    enabled: bool,
}

impl Default for RawConfig {
    fn default() -> Self {
        Self {
            version: VERSION,
            language: LANGUAGE.into(),
            dictionary: None,
            engine: RawEngine::default(),
            hotkeys: RawHotkeys::default(),
            exclusions: RawExclusions::default(),
            languages: RawLanguages::default(),
            startup: RawStartup::default(),
            privacy: RawPrivacy::default(),
            learning: RawLearning::default(),
            typos: RawTypos::default(),
            effects: RawEffects::default(),
        }
    }
}

impl Default for RawEngine {
    fn default() -> Self {
        Self {
            autocorrect: true,
            retro_open: true,
            auto_close: false,
            inject_pace_ms: 6,
        }
    }
}

impl Default for RawHotkeys {
    fn default() -> Self {
        Self {
            correct: "Ctrl+Shift+Space".into(),
            undo: "Ctrl+Shift+Backspace".into(),
            toggle: "Ctrl+Shift+F9".into(),
        }
    }
}

/// Configuración ya validada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub language: Language,
    pub dictionary: Option<PathBuf>,
    pub autocorrect: bool,
    pub retro_open: bool,
    pub auto_close: bool,
    /// Pausa entre teclas al inyectar (ms).
    pub inject_pace_ms: u32,
    /// Atajos activos (los desactivados con `""` no aparecen).
    pub hotkeys: Vec<Hotkey>,
    /// Los atajos de corregir y deshacer, tal como se escriben (para la pregunta de la píldora).
    pub ask_keys: (String, String),
    pub exclusion_apps: Vec<String>,
    pub exclusion_remove: Vec<String>,
    /// Idioma de ciertas aplicaciones (nombre normalizado de su `.exe`), sobre `language`.
    pub app_languages: Vec<(String, Language)>,
    /// Detección del idioma por oración (S18c).
    pub detect_language: bool,
    pub startup: bool,
    /// Registrar señales de aprendizaje (solo palabras sueltas).
    pub learn: bool,
    pub learning: LearningCfg,
    pub typos: TyposMode,
    pub effects: EffectsCfg,
}

impl Default for Config {
    fn default() -> Self {
        validate(RawConfig::default()).expect("los valores por defecto son válidos")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// Error de sintaxis o de campo desconocido (el texto incluye la línea).
    Syntax(String),
    Invalid(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Syntax(m) | ConfigError::Invalid(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for ConfigError {}

pub fn parse(text: &str) -> Result<Config, ConfigError> {
    let raw: RawConfig = toml::from_str(text).map_err(|e| {
        let line = e
            .span()
            .map(|s| text[..s.start.min(text.len())].matches('\n').count() + 1);
        let msg = e.message().to_string();
        ConfigError::Syntax(match line {
            Some(l) => format!("línea {l}: {msg}"),
            None => msg,
        })
    })?;
    validate(raw)
}

fn validate(raw: RawConfig) -> Result<Config, ConfigError> {
    if raw.version != VERSION {
        return Err(ConfigError::Invalid(format!(
            "version = {} no es compatible (se esperaba {VERSION})",
            raw.version
        )));
    }
    let Some(language) = Language::from_code(&raw.language) else {
        return Err(ConfigError::Invalid(format!(
            "language = «{}» no está disponible (usa \"es-419\" o \"en-US\")",
            raw.language
        )));
    };
    let mut table: Vec<Hotkey> = Vec::new();
    for (name, text, action) in [
        (
            "correct",
            &raw.hotkeys.correct,
            HotkeyAction::CorrectOrCycle,
        ),
        ("undo", &raw.hotkeys.undo, HotkeyAction::Undo),
        ("toggle", &raw.hotkeys.toggle, HotkeyAction::Toggle),
    ] {
        if text.trim().is_empty() {
            continue;
        }
        let h = hotkeys::parse(text, action)
            .map_err(|e| ConfigError::Invalid(format!("[hotkeys] {name}: {e}")))?;
        if let Some(other) = table.iter().find(|o| o.vk == h.vk && o.mods == h.mods) {
            return Err(ConfigError::Invalid(format!(
                "[hotkeys] {name}: «{text}» ya lo usa otra acción ({})",
                hotkeys::format(other)
            )));
        }
        table.push(h);
    }
    if raw.engine.inject_pace_ms > 20 {
        return Err(ConfigError::Invalid(
            "[engine] inject_pace_ms: máximo 20".into(),
        ));
    }
    let typos = match raw.typos.mode.as_str() {
        "off" => TyposMode::Off,
        "suggest" => TyposMode::Suggest,
        "ask" => TyposMode::Ask,
        "auto" => TyposMode::Auto,
        other => {
            return Err(ConfigError::Invalid(format!(
                "[typos] mode: «{other}» no existe (usa \"off\", \"suggest\", \"ask\" o \"auto\")"
            )));
        }
    };
    let mut app_languages: Vec<(String, Language)> = Vec::new();
    for (language, apps) in [
        (Language::EnUs, &raw.languages.en_us),
        (Language::Es419, &raw.languages.es_419),
    ] {
        for app in apps {
            let name = crate::exclusions::normalize(app).ok_or_else(|| {
                ConfigError::Invalid(format!(
                    "[languages] {}: nombre de programa vacío",
                    language.code()
                ))
            })?;
            if let Some((_, other)) = app_languages.iter().find(|(n, _)| *n == name) {
                return Err(ConfigError::Invalid(if *other == language {
                    format!("[languages] «{name}» está repetido")
                } else {
                    format!("[languages] «{name}» aparece en dos idiomas")
                }));
            }
            app_languages.push((name, language));
        }
    }
    let l = &raw.learning;
    for (name, v, lo, hi) in [
        ("exceptions_after", l.exceptions_after, 2, 10),
        ("known_after", l.known_after, 2, 20),
        ("known_min_days", l.known_min_days, 1, 30),
        ("context_after", l.context_after, 3, 20),
    ] {
        if !(lo..=hi).contains(&v) {
            return Err(ConfigError::Invalid(format!(
                "[learning] {name}: debe estar entre {lo} y {hi}"
            )));
        }
    }
    Ok(Config {
        language,
        dictionary: raw.dictionary,
        autocorrect: raw.engine.autocorrect,
        retro_open: raw.engine.retro_open,
        auto_close: raw.engine.auto_close,
        inject_pace_ms: raw.engine.inject_pace_ms,
        hotkeys: table,
        ask_keys: (
            raw.hotkeys.correct.trim().to_string(),
            raw.hotkeys.undo.trim().to_string(),
        ),
        exclusion_apps: raw.exclusions.apps,
        exclusion_remove: raw.exclusions.remove,
        app_languages,
        detect_language: raw.languages.detect,
        startup: raw.startup.enabled,
        learn: raw.privacy.learn,
        typos,
        learning: LearningCfg {
            apply: raw.learning.apply,
            exceptions_after: raw.learning.exceptions_after,
            known_after: raw.learning.known_after,
            known_min_days: raw.learning.known_min_days,
            personal_order: raw.learning.personal_order,
            context_order: raw.learning.context_order,
            context_auto: raw.learning.context_auto,
            context_after: raw.learning.context_after,
        },
        effects: EffectsCfg {
            enabled: raw.effects.enabled,
            style: match raw.effects.style.as_str() {
                "glass" => FxStyle::Glass,
                "minimal" => FxStyle::Minimal,
                other => {
                    return Err(ConfigError::Invalid(format!(
                        "[effects] style: «{other}» no existe (usa \"glass\" o \"minimal\")"
                    )));
                }
            },
            motion: match raw.effects.motion.as_str() {
                "full" => FxMotion::Full,
                "light" => FxMotion::Light,
                "static" => FxMotion::Static,
                other => {
                    return Err(ConfigError::Invalid(format!(
                        "[effects] motion: «{other}» no existe (usa \"full\", \"light\" o \"static\")"
                    )));
                }
            },
            clickable: raw.effects.clickable,
            fps: if (10..=60).contains(&raw.effects.fps) {
                raw.effects.fps
            } else {
                return Err(ConfigError::Invalid(
                    "[effects] fps: debe estar entre 10 y 60".into(),
                ));
            },
        },
    })
}

impl Config {
    /// Idioma que corresponde a un programa (`code.exe`, con o sin ruta): el de su entrada en
    /// `[languages]` o, si no tiene, el idioma por defecto.
    pub fn language_for_app(&self, exe: Option<&str>) -> Language {
        exe.and_then(crate::exclusions::normalize)
            .and_then(|name| {
                self.app_languages
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, l)| *l)
            })
            .unwrap_or(self.language)
    }

    pub fn engine_config(&self) -> EngineConfig {
        EngineConfig {
            auto_close: self.auto_close,
            retro_open: self.retro_open,
            typos: self.typos,
        }
    }

    /// Las de fábrica, más `apps`, menos `remove`.
    pub fn exclusion_list(&self) -> ExclusionList {
        let mut list = ExclusionList::defaults();
        for app in &self.exclusion_apps {
            list.insert(app);
        }
        for app in &self.exclusion_remove {
            list.remove(app);
        }
        list
    }

    /// Dónde buscar el diccionario, por orden. Una ruta relativa de la config cuelga de
    /// `config_dir`; los últimos candidatos son para desarrollo (`data/build` junto al código).
    pub fn dictionary_candidates(&self, exe_dir: &Path, config_dir: &Path) -> Vec<PathBuf> {
        self.dictionary_candidates_for(self.language, exe_dir, config_dir)
    }

    /// Como [`Config::dictionary_candidates`] para otro idioma. La ruta `dictionary = '…'` de la
    /// configuración solo vale para el idioma por defecto.
    pub fn dictionary_candidates_for(
        &self,
        language: Language,
        exe_dir: &Path,
        config_dir: &Path,
    ) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if language == self.language
            && let Some(p) = &self.dictionary
        {
            out.push(if p.is_absolute() {
                p.clone()
            } else {
                config_dir.join(p)
            });
        }
        let file = dictionary_file(language);
        out.push(exe_dir.join(&file));
        out.push(config_dir.join(&file));
        for dir in exe_dir.ancestors().take(5) {
            out.push(dir.join("data").join("build").join(&file));
        }
        out
    }
}

/// Detección pura de cambios del archivo: pide recargar solo cuando (fecha, tamaño) cambió
/// respecto a lo ya aplicado **y** se repite en dos lecturas seguidas (no está a medio escribir).
#[derive(Debug, Default)]
pub struct ReloadState {
    applied: Option<(u64, u64)>,
    seen: Option<(u64, u64)>,
}

impl ReloadState {
    /// Registra lo que ya está aplicado (p. ej. tras el arranque).
    pub fn mark_applied(&mut self, stamp: Option<(u64, u64)>) {
        self.applied = stamp;
        self.seen = stamp;
    }

    pub fn tick(&mut self, stamp: Option<(u64, u64)>) -> bool {
        let stable = stamp == self.seen;
        self.seen = stamp;
        if stable && stamp.is_some() && stamp != self.applied {
            self.applied = stamp;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_plantilla_es_la_configuracion_por_defecto() {
        assert_eq!(parse(DEFAULT_TOML).unwrap(), Config::default());
        assert_eq!(parse("").unwrap(), Config::default());
        assert_eq!(Config::default().hotkeys.len(), 3);
    }

    #[test]
    fn claves_desconocidas_y_sintaxis_dan_error_con_linea() {
        let e = parse("version = 1\n[engine]\nretro_opne = true\n").unwrap_err();
        assert!(
            matches!(&e, ConfigError::Syntax(m) if m.contains("línea 3")),
            "{e}"
        );
        assert!(parse("[engine\n").is_err());
    }

    #[test]
    fn version_e_idioma_se_validan() {
        assert!(matches!(parse("version = 2"), Err(ConfigError::Invalid(_))));
        assert!(matches!(
            parse("language = \"en\""),
            Err(ConfigError::Invalid(_))
        ));
        assert_eq!(
            parse("language = \"en-US\"").unwrap().language,
            Language::EnUs
        );
        assert_eq!(Config::default().language, Language::Es419);
    }

    #[test]
    fn idioma_por_aplicacion() {
        let c =
            parse("language = \"es-419\"\n[languages]\nen-US = [\"Slack\", \"C:/x/Teams.exe\"]\n")
                .unwrap();
        assert_eq!(c.language_for_app(Some("slack.exe")), Language::EnUs);
        assert_eq!(
            c.language_for_app(Some("C:\\apps\\TEAMS.EXE")),
            Language::EnUs
        );
        assert_eq!(c.language_for_app(Some("word.exe")), Language::Es419);
        assert_eq!(c.language_for_app(None), Language::Es419);
        // con inglés por defecto, es posible fijar apps en español
        let c = parse("language = \"en-US\"\n[languages]\nes-419 = [\"outlook.exe\"]\n").unwrap();
        assert_eq!(c.language_for_app(Some("outlook.exe")), Language::Es419);
        assert_eq!(c.language_for_app(Some("slack.exe")), Language::EnUs);
        assert!(Config::default().app_languages.is_empty());
    }

    #[test]
    fn deteccion_de_idioma_es_opt_in() {
        assert!(!Config::default().detect_language);
        assert!(
            parse("[languages]\ndetect = true\n")
                .unwrap()
                .detect_language
        );
        assert!(parse("[languages]\ndetect = \"si\"\n").is_err());
    }

    #[test]
    fn idioma_por_aplicacion_invalido() {
        let dos = "[languages]\nen-US = [\"a.exe\"]\nes-419 = [\"A\"]\n";
        assert!(matches!(parse(dos), Err(ConfigError::Invalid(m)) if m.contains("dos idiomas")));
        let repetido = "[languages]\nen-US = [\"a.exe\", \"a\"]\n";
        assert!(matches!(parse(repetido), Err(ConfigError::Invalid(m)) if m.contains("repetido")));
        assert!(parse("[languages]\nen-US = [\"\"]\n").is_err());
        assert!(parse("[languages]\nfr = [\"a.exe\"]\n").is_err());
    }

    #[test]
    fn atajos_invalidos_duplicados_y_desactivados() {
        let e = parse("[hotkeys]\nundo = \"Ctrl+Alt+Q\"\n").unwrap_err();
        assert!(
            e.to_string().contains("AltGr") || e.to_string().contains("Ctrl+Alt"),
            "{e}"
        );
        let dup = parse("[hotkeys]\nundo = \"Ctrl+Shift+Space\"\n").unwrap_err();
        assert!(dup.to_string().contains("ya lo usa"), "{dup}");
        let off = parse("[hotkeys]\nundo = \"\"\n").unwrap();
        assert_eq!(off.hotkeys.len(), 2);
        assert!(off.hotkeys.iter().all(|h| h.action != HotkeyAction::Undo));
    }

    #[test]
    fn exclusiones_suman_y_quitan_sobre_las_de_fabrica() {
        let c = parse("[exclusions]\napps = [\"Code\"]\nremove = [\"conhost.exe\"]\n").unwrap();
        let l = c.exclusion_list();
        assert!(l.matches("code.exe"));
        assert!(!l.matches("conhost.exe"));
        assert!(l.matches("cmd.exe"));
    }

    #[test]
    fn candidatos_de_diccionario_en_orden() {
        let c = parse("dictionary = \"mi.esgdict\"\n").unwrap();
        let exe = Path::new("C:/app/target/debug");
        let cfg = Path::new("C:/cfg");
        let v = c.dictionary_candidates(exe, cfg);
        assert_eq!(v[0], cfg.join("mi.esgdict"));
        assert_eq!(v[1], exe.join("es-419.esgdict"));
        assert_eq!(v[2], cfg.join("es-419.esgdict"));
        assert!(
            v[3..]
                .iter()
                .all(|p| p.ends_with("data/build/es-419.esgdict")
                    || p.ends_with(r"data\build\es-419.esgdict"))
        );
        let sin = Config::default().dictionary_candidates(exe, cfg);
        assert_eq!(sin[0], exe.join("es-419.esgdict"));
        let en = parse("language = \"en-US\"\n")
            .unwrap()
            .dictionary_candidates(exe, cfg);
        assert_eq!(en[0], exe.join("en-US.esgdict"));
        assert_eq!(en[1], cfg.join("en-US.esgdict"));
        assert!(
            en[2].ends_with("data/build/en-US.esgdict")
                || en[2].ends_with(r"data\build\en-US.esgdict")
        );
    }

    #[test]
    fn recarga_solo_cuando_cambia_y_se_estabiliza() {
        let mut r = ReloadState::default();
        r.mark_applied(Some((10, 100)));
        assert!(!r.tick(Some((10, 100)))); // sin cambios
        assert!(!r.tick(Some((20, 120)))); // cambió: aún puede estar escribiéndose
        assert!(!r.tick(Some((20, 130)))); // sigue cambiando
        assert!(r.tick(Some((20, 130)))); // estable: recargar
        assert!(!r.tick(Some((20, 130)))); // ya aplicado
        assert!(!r.tick(None)); // archivo desaparecido: no pasa nada
        assert!(!r.tick(None));
    }

    #[test]
    fn privacidad_aprender() {
        assert!(Config::default().learn);
        assert!(!parse("[privacy]\nlearn = false\n").unwrap().learn);
        assert!(parse("[privacy]\nlearnn = false\n").is_err());
        assert!(
            parse("version = 1\n").unwrap().learn,
            "sin [privacy] sigue valiendo"
        );
    }

    #[test]
    fn efectos() {
        let d = Config::default().effects;
        assert!(d.enabled && d.style == FxStyle::Glass);
        let c = parse("[effects]\nenabled = false\nstyle = \"minimal\"\n").unwrap();
        assert!(!c.effects.enabled && c.effects.style == FxStyle::Minimal);
        assert!(parse("[effects]\nstyle = \"neon\"\n").is_err());
        assert_eq!((d.motion, d.fps), (FxMotion::Light, 30));
        let m = parse("[effects]\nmotion = \"static\"\nfps = 15\n")
            .unwrap()
            .effects;
        assert_eq!((m.motion, m.fps), (FxMotion::Static, 15));
        assert!(parse("[effects]\nmotion = \"loco\"\n").is_err());
        assert!(!parse("").unwrap().effects.clickable);
        assert!(
            parse("[effects]\nclickable = true\n")
                .unwrap()
                .effects
                .clickable
        );
        assert!(parse("[effects]\nfps = 5\n").is_err());
        assert!(parse("[effects]\nfps = 120\n").is_err());
        assert!(parse("[effects]\ncolor = 1\n").is_err());
    }

    #[test]
    fn pausa_de_inyeccion() {
        assert_eq!(Config::default().inject_pace_ms, 6);
        assert_eq!(
            parse("[engine]\ninject_pace_ms = 0\n")
                .unwrap()
                .inject_pace_ms,
            0
        );
        assert!(parse("[engine]\ninject_pace_ms = 50\n").is_err());
    }

    #[test]
    fn typos_modo() {
        assert_eq!(Config::default().typos, TyposMode::Suggest);
        assert_eq!(
            parse("[typos]\nmode = \"ask\"\n").unwrap().typos,
            TyposMode::Ask
        );
        assert_eq!(
            parse("[typos]\nmode = \"off\"\n").unwrap().typos,
            TyposMode::Off,
            "quien tiene `off` explícito no cambia"
        );
        assert_eq!(
            parse("[typos]\nmode = \"auto\"\n").unwrap().typos,
            TyposMode::Auto
        );
        assert_eq!(
            parse("[typos]\nmode = \"suggest\"\n")
                .unwrap()
                .engine_config()
                .typos,
            TyposMode::Suggest
        );
        assert!(parse("[typos]\nmode = \"si\"\n").is_err());
        assert!(parse("[typos]\nmodo = \"auto\"\n").is_err());
    }

    #[test]
    fn aprendizaje_valores_y_rangos() {
        let d = Config::default().learning;
        assert!(d.apply && d.personal_order);
        assert_eq!(
            (d.exceptions_after, d.known_after, d.known_min_days),
            (2, 3, 2)
        );
        let c = parse("[learning]\napply = false\nexceptions_after = 4\n").unwrap();
        assert!(!c.learning.apply);
        assert_eq!(c.learning.exceptions_after, 4);
        assert!(parse("[learning]\nexceptions_after = 1\n").is_err());
        assert!(parse("[learning]\nknown_after = 99\n").is_err());
        assert!(parse("[learning]\ncontext_after = 2\n").is_err());
        let c = Config::default().learning;
        assert!(c.context_order && c.context_auto && c.context_after == 4);
        assert!(parse("[learning]\nnope = 1\n").is_err());
    }

    #[test]
    fn la_plantilla_de_nombres_es_valida_y_vacia() {
        let n = esgram_dictionary::Names::parse_user(NAMES_TEMPLATE).unwrap();
        assert!(n.is_empty());
    }
}
